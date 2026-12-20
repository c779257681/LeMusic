use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::{Local, Timelike, Utc};
use lemusic_audio::{decode_audio_bytes, AudioEngine, DecodedAudio};
use lemusic_domain::{
    AnalysisStatus, AppCommand, AppSettings, AudioDeviceInfo, AuthState, BiliFavFolder,
    BiliSearchCandidate, CacheStats, CoreEvent, DomainError, DomainResult, EventSink, ImportJob,
    ImportJobItem, ImportMatchStatus, ImportPreference, MediaKeyAction, PlatformAdapters,
    PlayEvent, PlayEventType, PlaybackStatus, PlayerSnapshot, Playlist, PlaylistDetail,
    QrLoginPollResult, QrLoginSession, QualityTier, RecommendationItem, RepeatMode,
    TasteProfileSummary, Track,
};
use lemusic_importer::{match_track_on_bilibili, parse_external_input};
use lemusic_provider::{extract_bvid, extract_fav_media_id, fetch_public_lyrics, BiliProvider};
use lemusic_recognizer::{active_lyric_line, clean_bili_title, MusicRecognizer};
use lemusic_recommender::LocalRecommender;
use lemusic_storage::Storage;
use parking_lot::{Mutex, RwLock};
use rand::Rng;
use tokio::sync::broadcast;
use uuid::Uuid;

struct CorePlaybackState {
    status: PlaybackStatus,
    queue: Vec<Track>,
    current_index: Option<usize>,
    active_quality: Option<QualityTier>,
    available_qualities: Vec<QualityTier>,
    quality_override: Option<QualityTier>,
    volume: f32,
    speed: f32,
    repeat_mode: RepeatMode,
    waveform_peaks: Vec<f32>,
    current_decoded: Option<Arc<DecodedAudio>>,
    last_recognition_segments: Vec<lemusic_domain::MusicSegment>,
    is_private_fm: bool,
    play_started_at_ms: u64,
}

impl Default for CorePlaybackState {
    fn default() -> Self {
        Self {
            status: PlaybackStatus::Stopped,
            queue: Vec::new(),
            current_index: None,
            active_quality: None,
            available_qualities: Vec::new(),
            quality_override: None,
            volume: 0.85,
            speed: 1.0,
            repeat_mode: RepeatMode::ListLoop,
            waveform_peaks: Vec::new(),
            current_decoded: None,
            last_recognition_segments: Vec::new(),
            is_private_fm: false,
            play_started_at_ms: 0,
        }
    }
}

/// 100% OS-agnostic, UI-agnostic pure Rust Core Engine Facade
pub struct LeMusicCore {
    adapters: PlatformAdapters,
    storage: Arc<Storage>,
    provider: Arc<BiliProvider>,
    audio: Arc<AudioEngine>,
    recognizer: Arc<MusicRecognizer>,
    settings: RwLock<AppSettings>,
    auth_state: RwLock<AuthState>,
    playback: Mutex<CorePlaybackState>,
    event_tx: broadcast::Sender<CoreEvent>,
    extra_sinks: Mutex<Vec<Arc<dyn EventSink>>>,
    import_pause_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl LeMusicCore {
    pub fn new(adapters: PlatformAdapters) -> DomainResult<Arc<Self>> {
        let storage = Arc::new(Storage::open(
            &adapters.paths.db_path(),
            &adapters.paths.cache_dir(),
            adapters.paths.is_portable(),
        )?);
        let settings = storage.load_settings().unwrap_or_default();
        let provider = Arc::new(BiliProvider::new()?);
        let audio = Arc::new(AudioEngine::new(Arc::clone(&adapters.audio_output)));
        audio.set_loudness_norm(settings.loudness_norm_enabled);
        audio.set_crossfade_ms(settings.crossfade_ms);
        audio.set_eq(settings.eq.clone());
        audio.set_output_config(settings.output_mode, settings.output_device.clone());

        let (event_tx, _) = broadcast::channel(256);

        let core = Arc::new(Self {
            adapters,
            storage,
            provider,
            audio,
            recognizer: Arc::new(MusicRecognizer::default()),
            settings: RwLock::new(settings),
            auth_state: RwLock::new(AuthState::LoggedOut),
            playback: Mutex::new(CorePlaybackState::default()),
            event_tx,
            extra_sinks: Mutex::new(Vec::new()),
            import_pause_flags: Mutex::new(HashMap::new()),
        });

        Ok(core)
    }

    /// Start background loops using the current Tokio runtime handle
    pub fn start_background_tasks(self: &Arc<Self>) {
        self.start_background_tasks_with_handle(tokio::runtime::Handle::current());
    }

    /// Start background loops safely from any OS/UI thread by passing an explicit Tokio Handle
    pub fn start_background_tasks_with_handle(self: &Arc<Self>, handle: tokio::runtime::Handle) {
        // 1. Wire OS SystemMediaBridge hardware/taskbar media keys -> Core (safe on Windows COM thread!)
        let core_for_keys = Arc::clone(self);
        let key_handle = handle.clone();
        self.adapters
            .media_bridge
            .on_media_command(Arc::new(move |action| {
                let c = Arc::clone(&core_for_keys);
                key_handle.spawn(async move {
                    let cmd = match action {
                        MediaKeyAction::Play => AppCommand::Resume,
                        MediaKeyAction::Pause => AppCommand::Pause,
                        MediaKeyAction::TogglePlayPause => AppCommand::TogglePlayPause,
                        MediaKeyAction::Next => AppCommand::NextTrack,
                        MediaKeyAction::Previous => AppCommand::PrevTrack,
                        MediaKeyAction::Stop => AppCommand::Stop,
                    };
                    let _ = c.execute(cmd).await;
                });
            }));

        // 2. Restore Bilibili credentials from OS SecretStore (Windows Credential Manager)
        let core_auth = Arc::clone(self);
        handle.spawn(async move {
            if let Ok(Some(creds)) = core_auth.adapters.secret_store.load_bili_credentials().await {
                core_auth.provider.set_credentials(Some(creds));
                match core_auth.provider.fetch_current_user().await {
                    Ok(Some(user)) => {
                        let auth = AuthState::LoggedIn { user };
                        *core_auth.auth_state.write() = auth.clone();
                        core_auth.emit(CoreEvent::AuthStateChanged { auth });
                        // Check cookie health silently
                        if let Ok(true) = core_auth.provider.check_cookie_needs_refresh().await {
                            core_auth.toast("info", "检测到 B 站登录会话即将到期，建议重新扫码以保持 Hi-Res 音质");
                        }
                    }
                    Ok(None) => {
                        let _ = core_auth.adapters.secret_store.clear_bili_credentials().await;
                        core_auth.provider.set_credentials(None);
                    }
                    Err(e) => {
                        tracing::warn!("恢复 B 站登录态时网络异常: {e}");
                    }
                }
            }
        });

        // 3. Playback progress, lyric sync, spectrum & auto-next ticker (150ms)
        let core_tick = Arc::clone(self);
        handle.spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_millis(150));
            let mut tick_count: u64 = 0;
            loop {
                interval.tick().await;
                tick_count = tick_count.wrapping_add(1);

                let (is_playing, current_track) = {
                    let pb = core_tick.playback.lock();
                    (
                        pb.status == PlaybackStatus::Playing,
                        pb.current_index.and_then(|i| pb.queue.get(i).cloned()),
                    )
                };

                if is_playing {
                    let pos_ms = core_tick.audio.position_ms();
                    let dur_ms = core_tick.audio.duration_ms();
                    let lyric_line = current_track.as_ref().and_then(|t| {
                        t.lyric_content.as_deref().and_then(|lrc| {
                            active_lyric_line(lrc, pos_ms, t.trim_start_ms, t.lyric_offset_ms)
                        })
                    });

                    core_tick.emit(CoreEvent::ProgressTick {
                        position_ms: pos_ms,
                        duration_ms: dur_ms,
                        lyric_line,
                    });

                    let bins = core_tick.audio.latest_spectrum(28);
                    core_tick.emit(CoreEvent::SpectrumFrame { bins });

                    if tick_count % 7 == 0 {
                        core_tick.adapters.media_bridge.update_playback(
                            PlaybackStatus::Playing,
                            pos_ms,
                            dur_ms,
                        );
                    }

                    if core_tick.audio.take_ended_flag() {
                        if let Some(t) = &current_track {
                            core_tick.record_event(t, dur_ms, 1.0, PlayEventType::Complete);
                        }
                        let _ = core_tick.advance_on_track_end().await;
                    }
                }
            }
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.event_tx.subscribe()
    }

    pub fn register_sink(&self, sink: Arc<dyn EventSink>) {
        self.extra_sinks.lock().push(sink);
    }

    fn emit(&self, event: CoreEvent) {
        let _ = self.event_tx.send(event.clone());
        for sink in self.extra_sinks.lock().iter() {
            sink.emit(event.clone());
        }
    }

    fn toast(&self, level: &str, message: impl Into<String>) {
        self.emit(CoreEvent::Toast {
            level: level.to_string(),
            message: message.into(),
        });
    }

    // ---- Command Execution Entry Point ----

    pub async fn execute(self: &Arc<Self>, cmd: AppCommand) -> DomainResult<()> {
        match cmd {
            AppCommand::PlayTrack {
                track,
                replace_queue,
            } => {
                self.play_track_internal(track, replace_queue, false).await?;
            }
            AppCommand::PlayQueueIndex { index } => {
                self.play_queue_index(index).await?;
            }
            AppCommand::TogglePlayPause => {
                let st = self.playback.lock().status;
                match st {
                    PlaybackStatus::Playing => self.pause_internal(),
                    PlaybackStatus::Paused => self.resume_internal(),
                    PlaybackStatus::Stopped => {
                        let idx = self.playback.lock().current_index.unwrap_or(0);
                        if !self.playback.lock().queue.is_empty() {
                            self.play_queue_index(idx).await?;
                        }
                    }
                    PlaybackStatus::Loading => {}
                }
            }
            AppCommand::Pause => self.pause_internal(),
            AppCommand::Resume => self.resume_internal(),
            AppCommand::Stop => {
                self.audio.stop();
                {
                    let mut pb = self.playback.lock();
                    pb.status = PlaybackStatus::Stopped;
                }
                self.adapters
                    .media_bridge
                    .update_playback(PlaybackStatus::Stopped, 0, 0);
                self.emit_snapshot();
            }
            AppCommand::NextTrack => {
                self.record_skip_if_early();
                self.advance_next(true).await?;
            }
            AppCommand::PrevTrack => {
                self.advance_prev().await?;
            }
            AppCommand::Seek { position_ms } => {
                self.audio.seek_ms(position_ms);
                self.emit_snapshot();
            }
            AppCommand::SetVolume { volume } => {
                self.audio.set_volume(volume);
                self.playback.lock().volume = volume.clamp(0.0, 1.0);
                self.emit_snapshot();
            }
            AppCommand::SetSpeed { speed } => {
                self.audio.set_speed(speed);
                self.playback.lock().speed = speed.clamp(0.5, 2.0);
                self.emit_snapshot();
            }
            AppCommand::SetRepeatMode { mode } => {
                self.playback.lock().repeat_mode = mode;
                self.emit_snapshot();
            }
            AppCommand::SetQualityOverride { quality } => {
                let current_idx = {
                    let mut pb = self.playback.lock();
                    pb.quality_override = Some(quality);
                    pb.current_index
                };
                if let Some(idx) = current_idx {
                    self.play_queue_index(idx).await?;
                }
            }
            AppCommand::SetEq { eq } => {
                self.audio.set_eq(eq.clone());
                {
                    let mut s = self.settings.write();
                    s.eq = eq;
                    let _ = self.storage.save_settings(&s);
                }
                self.emit_snapshot();
            }
            AppCommand::EnqueueNext { track } => {
                let _ = self.storage.upsert_track(&track);
                {
                    let mut pb = self.playback.lock();
                    let insert_at = pb
                        .current_index
                        .map(|i| (i + 1).min(pb.queue.len()))
                        .unwrap_or(pb.queue.len());
                    pb.queue.insert(insert_at, track);
                }
                self.toast("success", "已添加到下一首播放");
                self.emit_snapshot();
            }
            AppCommand::RemoveFromQueue { index } => {
                let mut pb = self.playback.lock();
                if index < pb.queue.len() {
                    pb.queue.remove(index);
                    if let Some(cur) = pb.current_index {
                        if index < cur {
                            pb.current_index = Some(cur - 1);
                        } else if index == cur {
                            if pb.queue.is_empty() {
                                pb.current_index = None;
                            } else {
                                pb.current_index = Some(cur.min(pb.queue.len() - 1));
                            }
                        }
                    }
                }
                drop(pb);
                self.emit_snapshot();
            }
            AppCommand::ClearQueue => {
                self.audio.stop();
                {
                    let mut pb = self.playback.lock();
                    pb.queue.clear();
                    pb.current_index = None;
                    pb.status = PlaybackStatus::Stopped;
                    pb.is_private_fm = false;
                }
                self.emit_snapshot();
            }
            AppCommand::TriggerRecognition { track_id, force } => {
                self.spawn_recognition_for_track(track_id, force);
            }
            AppCommand::UpdateTrackTrim {
                track_id,
                trim_start_ms,
                trim_end_ms,
            } => {
                if let Some(updated) = self
                    .storage
                    .update_track_trim(&track_id, trim_start_ms, trim_end_ms)?
                {
                    let auto_trim = self.settings.read().auto_trim_enabled;
                    let is_current = {
                        let mut pb = self.playback.lock();
                        let cur_idx = pb.current_index;
                        let mut cur_match = false;
                        for (i, q) in pb.queue.iter_mut().enumerate() {
                            if q.id == track_id {
                                *q = updated.clone();
                                if cur_idx == Some(i) {
                                    cur_match = true;
                                }
                            }
                        }
                        cur_match
                    };
                    if is_current {
                        self.audio
                            .update_trim_bounds(trim_start_ms, trim_end_ms, auto_trim);
                    }
                    self.toast("success", "已保存自定义音乐区间");
                    self.emit_snapshot();
                    self.emit(CoreEvent::LibraryChanged);
                }
            }
            AppCommand::UpdateTrackMetadata {
                track_id,
                title,
                artist,
                album,
                lyric_offset_ms,
            } => {
                if let Some(updated) = self.storage.update_track_metadata(
                    &track_id,
                    &title,
                    &artist,
                    album.as_deref(),
                    lyric_offset_ms,
                )? {
                    let mut pb = self.playback.lock();
                    for q in &mut pb.queue {
                        if q.id == track_id {
                            *q = updated.clone();
                        }
                    }
                    drop(pb);
                    self.toast("success", "曲目信息已更新");
                    self.emit_snapshot();
                    self.emit(CoreEvent::LibraryChanged);
                }
            }
            AppCommand::SplitTrackIntoPlaylist {
                source_track_id,
                playlist_name,
            } => {
                let segments = self.playback.lock().last_recognition_segments.clone();
                let base_track = self
                    .storage
                    .get_track(&source_track_id)?
                    .ok_or_else(|| DomainError::NotFound("原曲目不存在".into()))?;
                if segments.len() < 2 {
                    return Err(DomainError::InvalidInput(
                        "当前视频仅检测到 1 段音乐，无需拆分为歌单".into(),
                    ));
                }
                let pl = self.storage.create_playlist(
                    &playlist_name,
                    &format!("由视频《{}》自动识别拆分", base_track.origin_title),
                    "local",
                    base_track.bvid.as_deref(),
                )?;
                for (i, seg) in segments.iter().enumerate() {
                    let mut vt = base_track.clone();
                    vt.id = format!("{}:seg{}", base_track.source_id, i + 1);
                    vt.title = seg
                        .suggested_title
                        .clone()
                        .unwrap_or_else(|| format!("{} - 片段 {}", base_track.title, i + 1));
                    vt.trim_start_ms = seg.start_ms;
                    vt.trim_end_ms = seg.end_ms;
                    vt.analysis_status = AnalysisStatus::Done;
                    vt.analysis_method = Some(seg.method);
                    self.storage.add_track_to_playlist(&pl.id, &vt)?;
                }
                self.toast(
                    "success",
                    format!("已成功拆分为 {} 首虚拟单曲并存入歌单《{}》", segments.len(), pl.name),
                );
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::ToggleLike { track } => {
                let liked = self.storage.toggle_like(&track)?;
                if liked {
                    self.record_event(&track, 0, 1.0, PlayEventType::Like);
                }
                {
                    let mut pb = self.playback.lock();
                    for q in &mut pb.queue {
                        if q.id == track.id {
                            q.is_liked = liked;
                        }
                    }
                }
                self.emit_snapshot();
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::CreatePlaylist { name, description } => {
                self.storage
                    .create_playlist(name.trim(), description.trim(), "local", None)?;
                self.toast("success", format!("已创建歌单《{}》", name.trim()));
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::DeletePlaylist { playlist_id } => {
                self.storage.delete_playlist(&playlist_id)?;
                self.toast("info", "歌单已删除");
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::AddTrackToPlaylist { playlist_id, track } => {
                self.storage.add_track_to_playlist(&playlist_id, &track)?;
                self.toast("success", "已添加到歌单");
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::RemoveTrackFromPlaylist {
                playlist_id,
                track_id,
            } => {
                self.storage
                    .remove_track_from_playlist(&playlist_id, &track_id)?;
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::ImportBiliFav { media_id, title } => {
                let (folder_name, medias) = self.provider.get_fav_folder_medias(media_id).await?;
                let pl_name = title.unwrap_or(folder_name);
                let pl = self.storage.create_playlist(
                    &pl_name,
                    &format!("同步自 B 站收藏夹 (ml{media_id})"),
                    "bili_fav",
                    Some(&media_id.to_string()),
                )?;
                let now = Utc::now().timestamp();
                for m in medias {
                    let (ct, ca) = clean_bili_title(&m.title, &m.uploader);
                    let track = candidate_to_track(&m, ct, ca, now);
                    let _ = self.storage.add_track_to_playlist(&pl.id, &track);
                }
                self.toast("success", format!("已导入 B 站收藏夹《{pl_name}》"));
                self.emit(CoreEvent::LibraryChanged);
            }
            AppCommand::DislikeTrack { track_id } => {
                if let Some(t) = self.storage.get_track(&track_id)? {
                    self.record_event(&t, 0, 0.0, PlayEventType::Dislike);
                }
                self.toast("info", "已减少相似内容推荐");
                let is_cur = {
                    let pb = self.playback.lock();
                    pb.current_index
                        .and_then(|i| pb.queue.get(i))
                        .map(|t| t.id == track_id)
                        .unwrap_or(false)
                };
                if is_cur {
                    let _ = self.advance_next(true).await;
                }
            }
            AppCommand::StartPrivateFm => {
                let recs = LocalRecommender::generate_recommendations(
                    &self.storage,
                    &self.provider,
                    20,
                    None,
                )
                .await?;
                let tracks: Vec<Track> = recs.into_iter().map(|r| r.track).collect();
                if let Some(first) = tracks.first().cloned() {
                    self.play_track_internal(first, Some(tracks), true).await?;
                    self.toast("success", "私人漫游 FM 已开启");
                } else {
                    return Err(DomainError::NotFound("暂未拉取到可用推荐歌曲，请检查网络".into()));
                }
            }
            AppCommand::StartExternalImport {
                source_input,
                playlist_name,
                preference,
            } => {
                self.start_external_import(source_input, playlist_name, preference)
                    .await?;
            }
            AppCommand::PauseImportJob { job_id } => {
                if let Some(flag) = self.import_pause_flags.lock().get(&job_id) {
                    flag.store(true, Ordering::SeqCst);
                }
            }
            AppCommand::ResumeImportJob { job_id } => {
                self.spawn_import_worker(job_id, ImportPreference::default());
            }
            AppCommand::SelectImportCandidate { item_id, bvid } => {
                self.select_import_candidate(item_id, &bvid).await?;
            }
            AppCommand::LogoutBili => {
                self.adapters.secret_store.clear_bili_credentials().await?;
                self.provider.set_credentials(None);
                *self.auth_state.write() = AuthState::LoggedOut;
                self.emit(CoreEvent::AuthStateChanged {
                    auth: AuthState::LoggedOut,
                });
                self.toast("info", "已退出 B 站账号并清除系统安全凭据");
            }
            AppCommand::LikeBiliVideo { bvid } => {
                self.provider.like_video(&bvid).await?;
                self.toast("success", "已为该 B 站原视频点赞支持 UP 主！");
            }
            AppCommand::UpdateSettings { settings } => {
                self.audio.set_loudness_norm(settings.loudness_norm_enabled);
                self.audio.set_crossfade_ms(settings.crossfade_ms);
                self.audio.set_eq(settings.eq.clone());
                self.audio
                    .set_output_config(settings.output_mode, settings.output_device.clone());
                self.storage.save_settings(&settings)?;
                *self.settings.write() = settings;
                self.toast("success", "设置已保存");
                self.emit_snapshot();
            }
            AppCommand::ClearAudioCache => {
                self.storage.clear_audio_cache()?;
                self.toast("success", "本地音频缓存已清空");
            }
        }
        Ok(())
    }

    // ---- Queries (Read-only UI pulls) ----

    pub fn get_snapshot(&self) -> PlayerSnapshot {
        let pb = self.playback.lock();
        let settings = self.settings.read();
        let current_track = pb.current_index.and_then(|i| pb.queue.get(i).cloned());
        let pos_ms = self.audio.position_ms();
        let dur_ms = self
            .audio
            .duration_ms()
            .max(current_track.as_ref().map(|t| t.total_dur_ms).unwrap_or(0));
        let lyric_line = current_track.as_ref().and_then(|t| {
            t.lyric_content.as_deref().and_then(|lrc| {
                active_lyric_line(lrc, pos_ms, t.trim_start_ms, t.lyric_offset_ms)
            })
        });

        PlayerSnapshot {
            status: pb.status,
            current_track,
            queue: pb.queue.clone(),
            current_index: pb.current_index,
            position_ms: pos_ms,
            duration_ms: dur_ms,
            volume: pb.volume,
            speed: pb.speed,
            repeat_mode: pb.repeat_mode,
            active_quality: pb.active_quality,
            available_qualities: pb.available_qualities.clone(),
            loudness_norm_enabled: settings.loudness_norm_enabled,
            auto_trim_enabled: settings.auto_trim_enabled,
            crossfade_ms: settings.crossfade_ms,
            eq: settings.eq.clone(),
            waveform_peaks: pb.waveform_peaks.clone(),
            current_lyric_line: lyric_line,
        }
    }

    pub fn get_auth_state(&self) -> AuthState {
        self.auth_state.read().clone()
    }

    pub async fn start_qr_login(&self) -> DomainResult<QrLoginSession> {
        self.provider.generate_qr_login().await
    }

    pub async fn poll_qr_login(&self, qrcode_key: &str) -> DomainResult<QrLoginPollResult> {
        let (res, creds_opt) = self.provider.poll_qr_login(qrcode_key).await?;
        if let (QrLoginPollResult::Success { ref user }, Some(creds)) = (&res, creds_opt) {
            self.adapters
                .secret_store
                .save_bili_credentials(&creds)
                .await?;
            let auth = AuthState::LoggedIn { user: user.clone() };
            *self.auth_state.write() = auth.clone();
            self.emit(CoreEvent::AuthStateChanged { auth });
            let tip = if user.vip_status == 1 {
                format!("欢迎回来，{}！已解锁 Hi-Res 无损 & 192K 音质", user.uname)
            } else {
                format!("欢迎回来，{}！已解锁 192K 高品质音质", user.uname)
            };
            self.toast("success", tip);
        }
        Ok(res)
    }

    pub async fn list_bili_favs(&self) -> DomainResult<Vec<BiliFavFolder>> {
        let mid = match self.auth_state.read().clone() {
            AuthState::LoggedIn { user } => user.mid,
            AuthState::LoggedOut => return Ok(vec![]),
        };
        self.provider.list_user_fav_folders(mid).await
    }

    pub async fn search_or_parse_input(
        &self,
        input: &str,
        music_only: bool,
        order: &str,
        page: u32,
    ) -> DomainResult<Vec<Track>> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(vec![]);
        }

        // Direct Bilibili fav link detection
        if trimmed.contains("favlist") || trimmed.contains("fid=") {
            if let Some(fid) = extract_fav_media_id(trimmed) {
                let (_, medias) = self.provider.get_fav_folder_medias(fid).await?;
                let now = Utc::now().timestamp();
                return Ok(medias
                    .into_iter()
                    .map(|m| {
                        let (ct, ca) = clean_bili_title(&m.title, &m.uploader);
                        candidate_to_track(&m, ct, ca, now)
                    })
                    .collect());
            }
        }

        // Direct BV / b23.tv link detection -> expands multi-P automatically!
        if extract_bvid(trimmed).is_some() || trimmed.contains("b23.tv") {
            let bvid = self.provider.resolve_short_link(trimmed).await?;
            return self.expand_bili_video_tracks(&bvid).await;
        }

        // Keyword search on Bilibili
        let cands = self
            .provider
            .search_videos(trimmed, music_only, order, page)
            .await?;
        let now = Utc::now().timestamp();
        Ok(cands
            .into_iter()
            .map(|c| {
                let (ct, ca) = clean_bili_title(&c.title, &c.uploader);
                candidate_to_track(&c, ct, ca, now)
            })
            .collect())
    }

    pub async fn expand_bili_video_tracks(&self, bvid: &str) -> DomainResult<Vec<Track>> {
        let info = self.provider.get_video_info(bvid).await?;
        let now = Utc::now().timestamp();
        let mut tracks = Vec::new();
        let multi_p = info.pages.len() > 1;

        if info.pages.is_empty() {
            let (ct, ca) = clean_bili_title(&info.title, &info.uploader);
            tracks.push(Track {
                id: format!("bili:{}:p1", info.bvid),
                source_id: format!("bili:{}", info.bvid),
                bvid: Some(info.bvid.clone()),
                cid: None,
                part_index: 1,
                title: ct,
                origin_title: info.title.clone(),
                artist: ca,
                album: Some(info.uploader.clone()),
                cover_url: info.cover_url.clone(),
                total_dur_ms: info.duration_ms,
                trim_start_ms: 0,
                trim_end_ms: info.duration_ms,
                loudness_lufs: None,
                chromaprint: None,
                audio_embedding: None,
                lyric_content: None,
                lyric_offset_ms: 0,
                analysis_status: AnalysisStatus::Pending,
                analysis_method: None,
                quality_tier: None,
                is_user_edited: false,
                is_liked: false,
                is_invalid: false,
                created_at: now,
            });
        } else {
            for p in &info.pages {
                let raw_t = if multi_p && !p.part_title.is_empty() {
                    p.part_title.as_str()
                } else {
                    info.title.as_str()
                };
                let (ct, ca) = clean_bili_title(raw_t, &info.uploader);
                tracks.push(Track {
                    id: format!("bili:{}:p{}", info.bvid, p.page),
                    source_id: format!("bili:{}:{}", info.bvid, p.cid),
                    bvid: Some(info.bvid.clone()),
                    cid: Some(p.cid),
                    part_index: p.page,
                    title: ct,
                    origin_title: raw_t.to_string(),
                    artist: ca,
                    album: Some(if multi_p {
                        info.title.clone()
                    } else {
                        info.uploader.clone()
                    }),
                    cover_url: info.cover_url.clone(),
                    total_dur_ms: p.duration_ms,
                    trim_start_ms: 0,
                    trim_end_ms: p.duration_ms,
                    loudness_lufs: None,
                    chromaprint: None,
                    audio_embedding: None,
                    lyric_content: None,
                    lyric_offset_ms: 0,
                    analysis_status: AnalysisStatus::Pending,
                    analysis_method: None,
                    quality_tier: None,
                    is_user_edited: false,
                    is_liked: false,
                    is_invalid: false,
                    created_at: now,
                });
            }
        }
        Ok(tracks)
    }

    pub async fn get_daily_recommendations(
        &self,
        count: usize,
        seed_bvid: Option<&str>,
    ) -> DomainResult<Vec<RecommendationItem>> {
        LocalRecommender::generate_recommendations(&self.storage, &self.provider, count, seed_bvid)
            .await
    }

    pub async fn get_music_ranking(&self, rid: u32) -> DomainResult<Vec<Track>> {
        let list = self.provider.get_music_ranking(rid).await?;
        let now = Utc::now().timestamp();
        Ok(list
            .into_iter()
            .map(|c| {
                let (ct, ca) = clean_bili_title(&c.title, &c.uploader);
                candidate_to_track(&c, ct, ca, now)
            })
            .collect())
    }

    pub fn get_playlists(&self) -> DomainResult<Vec<Playlist>> {
        self.storage.list_playlists()
    }

    pub fn get_playlist_detail(&self, playlist_id: &str) -> DomainResult<PlaylistDetail> {
        self.storage.get_playlist_detail(playlist_id)
    }

    pub fn get_recent_tracks(&self, limit: usize) -> DomainResult<Vec<Track>> {
        self.storage.list_recent_tracks(limit)
    }

    pub fn get_taste_summary(&self) -> DomainResult<TasteProfileSummary> {
        LocalRecommender::build_taste_summary(&self.storage)
    }

    pub fn list_import_jobs(&self) -> DomainResult<Vec<ImportJob>> {
        self.storage.list_import_jobs()
    }

    pub fn list_import_job_items(&self, job_id: &str) -> DomainResult<Vec<ImportJobItem>> {
        self.storage.list_import_job_items(job_id)
    }

    pub fn list_audio_devices(&self) -> DomainResult<Vec<AudioDeviceInfo>> {
        self.adapters.audio_output.list_devices()
    }

    pub fn get_settings(&self) -> AppSettings {
        self.settings.read().clone()
    }

    pub fn get_cache_stats(&self) -> DomainResult<CacheStats> {
        let max_mb = self.settings.read().max_cache_mb;
        self.storage.cache_stats(max_mb)
    }

    pub fn export_backup_json(&self) -> DomainResult<String> {
        self.storage.export_backup_json()
    }

    // ---- Internal Playback & Background Workers ----

    async fn play_track_internal(
        self: &Arc<Self>,
        mut track: Track,
        replace_queue: Option<Vec<Track>>,
        is_fm: bool,
    ) -> DomainResult<()> {
        // Hydrate from DB if already analyzed / customized previously
        if let Ok(Some(saved)) = self.storage.get_track(&track.id) {
            track = saved;
        } else {
            let _ = self.storage.upsert_track(&track);
        }

        let target_idx = {
            let mut pb = self.playback.lock();
            pb.is_private_fm = is_fm;
            if let Some(new_q) = replace_queue {
                let pos = new_q.iter().position(|t| t.id == track.id).unwrap_or(0);
                pb.queue = new_q;
                if pb.queue.is_empty() {
                    pb.queue.push(track.clone());
                } else {
                    pb.queue[pos] = track.clone();
                }
                pb.current_index = Some(pos);
                pos
            } else if let Some(pos) = pb.queue.iter().position(|t| t.id == track.id) {
                pb.queue[pos] = track.clone();
                pb.current_index = Some(pos);
                pos
            } else {
                pb.queue.push(track.clone());
                let pos = pb.queue.len() - 1;
                pb.current_index = Some(pos);
                pos
            }
        };

        self.play_queue_index(target_idx).await
    }

    async fn play_queue_index(self: &Arc<Self>, index: usize) -> DomainResult<()> {
        let mut track = {
            let mut pb = self.playback.lock();
            let Some(t) = pb.queue.get(index).cloned() else {
                return Err(DomainError::NotFound("队列索引越界".into()));
            };
            pb.current_index = Some(index);
            pb.status = PlaybackStatus::Loading;
            t
        };
        self.emit_snapshot();

        // Hydrate saved trim/lyrics from DB
        if let Ok(Some(saved)) = self.storage.get_track(&track.id) {
            track = saved;
        }

        let bvid = track
            .bvid
            .clone()
            .ok_or_else(|| DomainError::InvalidInput("当前曲目缺少 B 站 BV 号".into()))?;

        // Resolve CID if not yet present
        let cid = if let Some(c) = track.cid {
            c
        } else {
            let info = self.provider.get_video_info(&bvid).await?;
            let part = info
                .pages
                .iter()
                .find(|p| p.page == track.part_index)
                .or_else(|| info.pages.first());
            let resolved_cid = part.map(|p| p.cid).unwrap_or(0);
            if resolved_cid == 0 {
                return Err(DomainError::NotFound("无法获取视频 CID".into()));
            }
            track.cid = Some(resolved_cid);
            if track.total_dur_ms == 0 {
                track.total_dur_ms = part.map(|p| p.duration_ms).unwrap_or(info.duration_ms);
                if track.trim_end_ms == 0 {
                    track.trim_end_ms = track.total_dur_ms;
                }
            }
            let _ = self.storage.upsert_track(&track);
            resolved_cid
        };

        let settings = self.settings.read().clone();
        let override_q = self.playback.lock().quality_override;
        let stream = self
            .provider
            .resolve_audio_stream(&bvid, cid, settings.quality_preference, override_q)
            .await?;

        let cache_key = format!("{bvid}:{cid}:{}", stream.quality.bili_id());
        let audio_bytes = if let Some(path) = self.storage.get_cached_audio(&cache_key)? {
            std::fs::read(&path).map_err(|e| DomainError::Storage(e.to_string()))?
        } else {
            let bytes = self.provider.download_audio_bytes(&stream).await?;
            let _ = self.storage.put_cached_audio(
                &cache_key,
                stream.quality.bili_id(),
                &bytes,
                settings.max_cache_mb,
            );
            bytes
        };

        let hint_ext = if stream.quality == QualityTier::HiRes {
            Some("flac")
        } else {
            Some("m4a")
        };

        let decoded = tokio::task::spawn_blocking(move || decode_audio_bytes(audio_bytes, hint_ext))
            .await
            .map_err(|e| DomainError::Audio(e.to_string()))??;
        let decoded = Arc::new(decoded);

        if track.total_dur_ms == 0 {
            track.total_dur_ms = decoded.duration_ms;
        }
        if track.trim_end_ms == 0 {
            track.trim_end_ms = decoded.duration_ms;
        }
        track.quality_tier = Some(stream.quality);
        track.loudness_lufs = Some(decoded.loudness_lufs);
        let _ = self.storage.upsert_track(&track);

        self.audio.load_and_play(
            Arc::clone(&decoded),
            track.trim_start_ms,
            track.trim_end_ms,
            settings.auto_trim_enabled,
        )?;

        {
            let mut pb = self.playback.lock();
            if let Some(slot) = pb.queue.get_mut(index) {
                *slot = track.clone();
            }
            pb.status = PlaybackStatus::Playing;
            pb.active_quality = Some(stream.quality);
            pb.available_qualities = stream.available_qualities;
            pb.waveform_peaks = decoded.waveform_peaks.clone();
            pb.current_decoded = Some(Arc::clone(&decoded));
            pb.play_started_at_ms = track.trim_start_ms;
        }

        self.adapters.media_bridge.update_metadata(
            &track.title,
            &track.artist,
            track.album.as_deref(),
            Some(&track.cover_url),
        );
        self.adapters.media_bridge.update_playback(
            PlaybackStatus::Playing,
            track.trim_start_ms,
            decoded.duration_ms,
        );

        self.emit_snapshot();

        // Trigger non-blocking client-side auto music recognition in background if not yet analyzed!
        if settings.auto_recognize_on_play && track.analysis_status != AnalysisStatus::Done {
            self.spawn_recognition_for_track(track.id.clone(), false);
        }

        Ok(())
    }

    fn pause_internal(&self) {
        self.audio.pause();
        {
            let mut pb = self.playback.lock();
            if pb.status == PlaybackStatus::Playing {
                pb.status = PlaybackStatus::Paused;
            }
        }
        self.adapters.media_bridge.update_playback(
            PlaybackStatus::Paused,
            self.audio.position_ms(),
            self.audio.duration_ms(),
        );
        self.emit_snapshot();
    }

    fn resume_internal(&self) {
        self.audio.resume();
        {
            let mut pb = self.playback.lock();
            if pb.status == PlaybackStatus::Paused {
                pb.status = PlaybackStatus::Playing;
            }
        }
        self.adapters.media_bridge.update_playback(
            PlaybackStatus::Playing,
            self.audio.position_ms(),
            self.audio.duration_ms(),
        );
        self.emit_snapshot();
    }

    async fn advance_on_track_end(self: &Arc<Self>) -> DomainResult<()> {
        let mode = self.playback.lock().repeat_mode;
        if mode == RepeatMode::SingleLoop {
            let idx = self.playback.lock().current_index;
            if let Some(i) = idx {
                if let Some(t) = self.playback.lock().queue.get(i).cloned() {
                    self.record_event(&t, t.total_dur_ms, 1.0, PlayEventType::Repeat);
                }
                return self.play_queue_index(i).await;
            }
        }
        self.advance_next(false).await
    }

    async fn advance_next(self: &Arc<Self>, manual: bool) -> DomainResult<()> {
        let (next_idx, is_fm, last_bvid) = {
            let pb = self.playback.lock();
            if pb.queue.is_empty() {
                return Ok(());
            }
            let cur = pb.current_index.unwrap_or(0);
            let len = pb.queue.len();
            let last_bv = pb.queue.get(cur).and_then(|t| t.bvid.clone());
            let next = match pb.repeat_mode {
                RepeatMode::Shuffle if len > 1 => {
                    let mut rng = rand::thread_rng();
                    let mut cand = rng.gen_range(0..len);
                    if cand == cur {
                        cand = (cur + 1) % len;
                    }
                    Some(cand)
                }
                RepeatMode::Sequential if !manual && cur + 1 >= len => None,
                _ => {
                    if pb.is_private_fm && cur + 1 >= len {
                        None
                    } else {
                        Some((cur + 1) % len)
                    }
                }
            };
            (next, pb.is_private_fm, last_bv)
        };

        if let Some(idx) = next_idx {
            self.play_queue_index(idx).await
        } else if is_fm {
            // Seamlessly extend Private FM queue
            if let Ok(recs) = LocalRecommender::generate_recommendations(
                &self.storage,
                &self.provider,
                10,
                last_bvid.as_deref(),
            )
            .await
            {
                let start_idx = {
                    let mut pb = self.playback.lock();
                    let idx = pb.queue.len();
                    for r in recs {
                        pb.queue.push(r.track);
                    }
                    idx
                };
                if start_idx < self.playback.lock().queue.len() {
                    return self.play_queue_index(start_idx).await;
                }
            }
            Ok(())
        } else {
            self.audio.stop();
            self.playback.lock().status = PlaybackStatus::Stopped;
            self.emit_snapshot();
            Ok(())
        }
    }

    async fn advance_prev(self: &Arc<Self>) -> DomainResult<()> {
        let prev_idx = {
            let pb = self.playback.lock();
            if pb.queue.is_empty() {
                return Ok(());
            }
            let cur = pb.current_index.unwrap_or(0);
            if cur == 0 {
                pb.queue.len() - 1
            } else {
                cur - 1
            }
        };
        self.play_queue_index(prev_idx).await
    }

    fn record_skip_if_early(&self) {
        let cur = {
            let pb = self.playback.lock();
            pb.current_index.and_then(|i| pb.queue.get(i).cloned())
        };
        if let Some(t) = cur {
            let pos = self.audio.position_ms();
            let eff = t.effective_duration_ms().max(1);
            let listened = pos.saturating_sub(t.trim_start_ms);
            let rate = (listened as f32 / eff as f32).clamp(0.0, 1.0);
            if rate < 0.22 && listened > 1_500 {
                self.record_event(&t, listened, rate, PlayEventType::Skip);
            } else if rate >= 0.75 {
                self.record_event(&t, listened, rate, PlayEventType::Complete);
            }
        }
    }

    fn record_event(&self, track: &Track, listen_ms: u64, rate: f32, event_type: PlayEventType) {
        let ev = PlayEvent {
            track_id: track.id.clone(),
            played_at: Utc::now().timestamp(),
            hour_of_day: Local::now().hour() as u8,
            listen_ms,
            completion_rate: rate,
            event_type,
        };
        let _ = self.storage.record_play_event(&ev);
    }

    fn emit_snapshot(&self) {
        self.emit(CoreEvent::PlayerSnapshot(self.get_snapshot()));
    }

    // ---- Background Auto Music Recognition Worker ----

    fn spawn_recognition_for_track(self: &Arc<Self>, track_id: String, force: bool) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(Some(track)) = core.storage.get_track(&track_id) else {
                return;
            };
            if !force && track.analysis_status == AnalysisStatus::Done {
                return;
            }

            let mut desc = String::new();
            let mut chapters = Vec::new();
            let mut comments = Vec::new();
            let mut uploader = track.artist.clone();

            if let Some(bvid) = &track.bvid {
                if let Ok(info) = core.provider.get_video_info(bvid).await {
                    desc = info.desc;
                    uploader = info.uploader;
                    let cid = track
                        .cid
                        .or_else(|| info.pages.first().map(|p| p.cid))
                        .unwrap_or(0);
                    if cid > 0 {
                        chapters = core
                            .provider
                            .get_video_chapters(bvid, cid)
                            .await
                            .unwrap_or_default();
                    }
                    comments = core
                        .provider
                        .get_top_comments(info.aid)
                        .await
                        .unwrap_or_default();
                }
            }

            let decoded = {
                let pb = core.playback.lock();
                let is_cur = pb
                    .current_index
                    .and_then(|i| pb.queue.get(i))
                    .map(|t| t.id == track_id)
                    .unwrap_or(false);
                if is_cur {
                    pb.current_decoded.clone()
                } else {
                    None
                }
            };

            let recognizer = Arc::clone(&core.recognizer);
            let source_id = track.source_id.clone();
            let origin_title = track.origin_title.clone();
            let total_dur = track.total_dur_ms;

            let mut result = match tokio::task::spawn_blocking(move || {
                recognizer.recognize(
                    &source_id,
                    &origin_title,
                    &uploader,
                    &desc,
                    chapters,
                    &comments,
                    decoded.as_deref(),
                    total_dur,
                )
            })
            .await
            {
                Ok(r) => r,
                Err(_) => return,
            };

            // Fetch synced lyrics via isolated PublicClient (zero Bilibili cookies)
            let eff_dur = result
                .segments
                .first()
                .map(|s| s.end_ms.saturating_sub(s.start_ms))
                .unwrap_or(total_dur);
            if let Ok(Some(lrc)) = fetch_public_lyrics(
                core.provider.public_client(),
                &result.cleaned_title,
                &result.cleaned_artist,
                eff_dur,
            )
            .await
            {
                result.lyric_content = Some(lrc);
            }

            if let Ok(Some(updated_track)) = core.storage.apply_recognition(&track_id, &result) {
                let auto_trim = core.settings.read().auto_trim_enabled;
                let is_current = {
                    let mut pb = core.playback.lock();
                    pb.last_recognition_segments = result.segments.clone();
                    let cur_idx = pb.current_index;
                    let mut cur_match = false;
                    for (i, q) in pb.queue.iter_mut().enumerate() {
                        if q.id == track_id {
                            *q = updated_track.clone();
                            if cur_idx == Some(i) {
                                cur_match = true;
                            }
                        }
                    }
                    cur_match
                };

                if is_current && auto_trim {
                    core.audio.update_trim_bounds(
                        updated_track.trim_start_ms,
                        updated_track.trim_end_ms,
                        true,
                    );
                }

                core.emit(CoreEvent::RecognitionCompleted {
                    track_id: track_id.clone(),
                    result: result.clone(),
                });
                core.emit_snapshot();
                core.emit(CoreEvent::LibraryChanged);

                if result.segments.len() >= 2 {
                    core.toast(
                        "info",
                        format!(
                            "AI 识别到 {} 段独立音乐，可在右侧识别面板一键拆分为歌单",
                            result.segments.len()
                        ),
                    );
                }
            }
        });
    }

    // ---- Cross-platform Playlist Import Worker ----

    async fn start_external_import(
        self: &Arc<Self>,
        source_input: String,
        playlist_name: Option<String>,
        preference: ImportPreference,
    ) -> DomainResult<()> {
        let parsed = parse_external_input(self.provider.public_client(), &source_input).await?;
        let target_name = playlist_name
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(parsed.suggested_name);
        let pl = self.storage.create_playlist(
            &target_name,
            &format!("从 {} 导入并自动匹配 B 站音源", parsed.platform),
            "imported",
            Some(&parsed.platform),
        )?;

        let job_id = Uuid::new_v4().to_string();
        let job = ImportJob {
            id: job_id.clone(),
            platform: parsed.platform,
            target_playlist_id: pl.id,
            target_playlist_name: target_name,
            total_count: parsed.items.len(),
            processed_count: 0,
            auto_ok_count: 0,
            review_count: 0,
            failed_count: 0,
            status: "running".to_string(),
            created_at: Utc::now().timestamp(),
        };

        let raw_rows: Vec<(String, String, Option<u64>)> = parsed
            .items
            .iter()
            .map(|i| (i.raw_title.clone(), i.raw_artist.clone(), i.raw_duration_ms))
            .collect();
        self.storage.create_import_job(&job, &raw_rows)?;
        self.emit(CoreEvent::ImportJobUpdated { job });
        self.emit(CoreEvent::LibraryChanged);
        self.toast(
            "success",
            format!("已解析 {} 首歌曲，后台开始智能匹配 B 站音源", raw_rows.len()),
        );

        self.spawn_import_worker(job_id, preference);
        Ok(())
    }

    fn spawn_import_worker(self: &Arc<Self>, job_id: String, preference: ImportPreference) {
        let pause_flag = Arc::new(AtomicBool::new(false));
        self.import_pause_flags
            .lock()
            .insert(job_id.clone(), Arc::clone(&pause_flag));

        let core = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(jobs) = core.storage.list_import_jobs() else {
                return;
            };
            let Some(mut job) = jobs.into_iter().find(|j| j.id == job_id) else {
                return;
            };
            job.status = "running".to_string();
            let _ = core.storage.update_import_job(&job);
            core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });

            let Ok(items) = core.storage.list_import_job_items(&job_id) else {
                return;
            };

            for item in items {
                if item.match_status != ImportMatchStatus::Pending {
                    continue;
                }
                if pause_flag.load(Ordering::SeqCst) {
                    job.status = "paused".to_string();
                    let _ = core.storage.update_import_job(&job);
                    core.emit(CoreEvent::ImportJobUpdated { job });
                    return;
                }

                let input = lemusic_domain::ImportTrackInput {
                    raw_title: item.raw_title.clone(),
                    raw_artist: item.raw_artist.clone(),
                    raw_album: None,
                    raw_duration_ms: item.raw_duration_ms,
                };
                let (status, score, candidates) =
                    match_track_on_bilibili(&core.provider, &input, &preference).await;
                let best_bvid = candidates.first().map(|c| c.bvid.clone());

                let _ = core.storage.update_import_item(
                    item.id,
                    status,
                    score,
                    best_bvid.as_deref(),
                    &candidates,
                );

                job.processed_count += 1;
                match status {
                    ImportMatchStatus::AutoOk => {
                        job.auto_ok_count += 1;
                        if let Some(best) = candidates.first() {
                            let track = candidate_to_track(
                                best,
                                item.raw_title.clone(),
                                if item.raw_artist.is_empty() {
                                    best.uploader.clone()
                                } else {
                                    item.raw_artist.clone()
                                },
                                Utc::now().timestamp(),
                            );
                            let _ = core
                                .storage
                                .add_track_to_playlist(&job.target_playlist_id, &track);
                        }
                    }
                    ImportMatchStatus::Review => job.review_count += 1,
                    ImportMatchStatus::Failed => job.failed_count += 1,
                    ImportMatchStatus::Pending => {}
                }

                let _ = core.storage.update_import_job(&job);
                core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });

                // Gentle jittered pacing (650~1050ms) to avoid Bilibili -412 rate limit
                let sleep_ms = 650 + rand::thread_rng().gen_range(0..400);
                tokio::time::sleep(Duration::from_millis(sleep_ms)).await;
            }

            job.status = "completed".to_string();
            let _ = core.storage.update_import_job(&job);
            core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });
            core.emit(CoreEvent::LibraryChanged);
            core.toast(
                "success",
                format!(
                    "歌单《{}》匹配完成：自动入库 {} 首，待确认 {} 首",
                    job.target_playlist_name, job.auto_ok_count, job.review_count
                ),
            );
        });
    }

    async fn select_import_candidate(&self, item_id: i64, bvid: &str) -> DomainResult<()> {
        let jobs = self.storage.list_import_jobs()?;
        for job in jobs {
            let items = self.storage.list_import_job_items(&job.id)?;
            if let Some(item) = items.into_iter().find(|it| it.id == item_id) {
                let cand = item
                    .candidates
                    .iter()
                    .find(|c| c.bvid == bvid)
                    .cloned();
                let track = if let Some(c) = cand {
                    candidate_to_track(
                        &c,
                        item.raw_title.clone(),
                        if item.raw_artist.is_empty() {
                            c.uploader.clone()
                        } else {
                            item.raw_artist.clone()
                        },
                        Utc::now().timestamp(),
                    )
                } else {
                    let tracks = self.expand_bili_video_tracks(bvid).await?;
                    tracks
                        .into_iter()
                        .next()
                        .ok_or_else(|| DomainError::NotFound("候选视频不存在".into()))?
                };
                self.storage
                    .add_track_to_playlist(&job.target_playlist_id, &track)?;
                self.storage.update_import_item(
                    item_id,
                    ImportMatchStatus::AutoOk,
                    100.0,
                    Some(bvid),
                    &item.candidates,
                )?;
                self.toast("success", format!("已选用音源并加入《{}》", job.target_playlist_name));
                self.emit(CoreEvent::LibraryChanged);
                return Ok(());
            }
        }
        Err(DomainError::NotFound("未找到对应的导入条目".into()))
    }
}

fn candidate_to_track(
    c: &BiliSearchCandidate,
    title: String,
    artist: String,
    now: i64,
) -> Track {
    Track {
        id: format!("bili:{}:p1", c.bvid),
        source_id: format!("bili:{}", c.bvid),
        bvid: Some(c.bvid.clone()),
        cid: c.cid,
        part_index: 1,
        title,
        origin_title: c.title.clone(),
        artist,
        album: Some("B站音乐".to_string()),
        cover_url: c.cover_url.clone(),
        total_dur_ms: c.duration_ms,
        trim_start_ms: 0,
        trim_end_ms: c.duration_ms,
        loudness_lufs: None,
        chromaprint: None,
        audio_embedding: None,
        lyric_content: None,
        lyric_offset_ms: 0,
        analysis_status: AnalysisStatus::Pending,
        analysis_method: None,
        quality_tier: None,
        is_user_edited: false,
        is_liked: false,
        is_invalid: false,
        created_at: now,
    }
}
