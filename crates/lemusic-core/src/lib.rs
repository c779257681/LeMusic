mod lyrics;
mod search;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{Local, Timelike, Utc};
use lemusic_ai::{AiMatchRerankInput, AiService, AiTagExtractInput, MatchRerankCandidate};
use lemusic_audio::{decode_audio_bytes, AudioEngine, DecodedAudio};
use lemusic_domain::{
    AnalysisStatus, AppCommand, AppSettings, AudioDeviceInfo, AuthState, BiliCredentials,
    BiliFavFolder, BiliSearchCandidate, CacheStats, CoreEvent, DomainError, DomainResult,
    EventSink, ImportJob, ImportJobItem, ImportMatchStatus, ImportPreference, MediaKeyAction,
    PlatformAdapters, PlayEvent, PlayEventType, PlaybackReport, PlaybackStatus, PlayerSnapshot,
    Playlist, PlaylistDetail, PreparedAudioTrack, QrLoginPollResult, QrLoginSession,
    QualityPreference, QualityTier, RecommendationFeedbackEntry, RecommendationItem, RepeatMode,
    ResolveSourceRequest, SearchMode, SearchRequest, SearchScope, SearchSort, TasteProfileSummary,
    Track,
};
use lemusic_importer::{match_track_on_bilibili, parse_external_input};
use lemusic_provider::BiliProvider;
use lemusic_recognizer::{active_lyric_line, clean_bili_title, MusicRecognizer};
use lemusic_recommender::LocalRecommender;
use lemusic_storage::Storage;
use parking_lot::{Mutex, RwLock};
use rand::Rng;
use search::SearchCaches;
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
    current_from_search: bool,
    play_started_at_ms: u64,
    accumulated_listen_ms: u64,
    last_listen_instant: Option<Instant>,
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
            current_from_search: false,
            play_started_at_ms: 0,
            accumulated_listen_ms: 0,
            last_listen_instant: None,
        }
    }
}

impl CorePlaybackState {
    fn flush_listen_elapsed(&mut self, now: Instant) {
        if self.status == PlaybackStatus::Playing {
            if let Some(prev) = self.last_listen_instant.replace(now) {
                let raw_ms = now.saturating_duration_since(prev).as_millis() as u64;
                // Cap per-flush delta to ignore OS sleep/hibernation spikes.
                let capped = raw_ms.min(2_000);
                let scaled = (capped as f64 * self.speed.clamp(0.5, 2.0) as f64).round() as u64;
                self.accumulated_listen_ms = self.accumulated_listen_ms.saturating_add(scaled);
            }
        } else {
            self.last_listen_instant = None;
        }
    }

    fn reset_listen_tracking(&mut self, now: Option<Instant>) {
        self.accumulated_listen_ms = 0;
        self.last_listen_instant = now;
    }

    fn take_listen_summary(&mut self, now: Instant, effective_dur_ms: u64) -> (u64, f32) {
        self.flush_listen_elapsed(now);
        let eff = effective_dur_ms.max(1);
        let listened = self.accumulated_listen_ms.min(eff);
        let rate = (listened as f32 / eff as f32).clamp(0.0, 1.0);
        (listened, rate)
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
    play_event_hook: Mutex<Option<Arc<dyn Fn(PlaybackReport) + Send + Sync>>>,
    import_pause_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    search_caches: SearchCaches,
    ai: RwLock<Option<Arc<AiService>>>,
    is_admin_user: AtomicBool,
}

impl LeMusicCore {
    pub fn new(adapters: PlatformAdapters) -> DomainResult<Arc<Self>> {
        let local_ai = AiService::open_in_dir(&adapters.paths.data_dir(), None).ok();
        Self::new_with_ai(adapters, local_ai, true)
    }

    pub fn new_with_ai(
        adapters: PlatformAdapters,
        ai: Option<Arc<AiService>>,
        is_admin_user: bool,
    ) -> DomainResult<Arc<Self>> {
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
            play_event_hook: Mutex::new(None),
            import_pause_flags: Mutex::new(HashMap::new()),
            search_caches: SearchCaches::default(),
            ai: RwLock::new(ai),
            is_admin_user: AtomicBool::new(is_admin_user),
        });

        Ok(core)
    }

    pub fn ai_service(&self) -> Option<Arc<AiService>> {
        self.ai.read().clone()
    }

    pub fn set_ai_service(&self, ai: Option<Arc<AiService>>) {
        *self.ai.write() = ai;
    }

    pub fn set_is_admin_user(&self, is_admin: bool) {
        self.is_admin_user.store(is_admin, Ordering::Relaxed);
    }

    /// Returns the shared AI service only if global AI is enabled and permitted for this user.
    pub(crate) fn active_ai(&self) -> Option<Arc<AiService>> {
        let ai = self.ai.read().clone()?;
        let cfg = ai.get_global_config().ok()?;
        if !cfg.enabled {
            return None;
        }
        if !self.is_admin_user.load(Ordering::Relaxed) && !cfg.allow_member_ai_assist {
            return None;
        }
        Some(ai)
    }

    /// Start background loops using the current Tokio runtime handle
    pub fn start_background_tasks(self: &Arc<Self>) {
        self.start_background_tasks_with_handle(tokio::runtime::Handle::current());
    }

    /// Lightweight background tasks for headless multi-user server cores:
    /// restores encrypted Bilibili credentials once and runs a Weak-referenced catalog sync loop
    /// without spawning a 150ms local-audio polling ticker or holding strong Arc cycles.
    pub fn start_headless_tasks(self: &Arc<Self>) {
        self.start_headless_tasks_with_handle(tokio::runtime::Handle::current());
    }

    pub fn start_headless_tasks_with_handle(self: &Arc<Self>, handle: tokio::runtime::Handle) {
        let catalog_core = Arc::downgrade(self);
        handle.spawn(async move {
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                {
                    let Some(core) = catalog_core.upgrade() else { break };
                    for history in [false, true] {
                        if let Err(e) =
                            lemusic_recommender::sync(&core.storage, &core.provider, history).await
                        {
                            tracing::warn!("曲库更新失败: {e}");
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(600)).await;
            }
        });

        let core_auth = Arc::downgrade(self);
        handle.spawn(async move {
            let Some(core) = core_auth.upgrade() else { return };
            if let Ok(Some(creds)) = core.adapters.secret_store.load_bili_credentials().await {
                core.provider.set_credentials(Some(creds));
                match core.provider.fetch_current_user().await {
                    Ok(Some(user)) => {
                        let auth = AuthState::LoggedIn { user };
                        *core.auth_state.write() = auth.clone();
                        core.emit(CoreEvent::AuthStateChanged { auth });
                        if let Ok(true) = core.provider.check_cookie_needs_refresh().await {
                            core.toast(
                                "info",
                                "检测到登录会话即将到期，建议重新扫码以保持高音质",
                            );
                        }
                    }
                    Ok(None) => {
                        let _ = core.adapters.secret_store.clear_bili_credentials().await;
                        core.provider.set_credentials(None);
                    }
                    Err(e) => {
                        tracing::warn!("恢复音源登录态时网络异常: {e}");
                    }
                }
            }
        });
    }

    /// Start background loops safely from any OS/UI thread by passing an explicit Tokio Handle
    pub fn start_background_tasks_with_handle(self: &Arc<Self>, handle: tokio::runtime::Handle) {
        let catalog_core = Arc::downgrade(self);
        handle.spawn(async move {
            // Allow interactive cold start first, then progressively backfill old posts.
            tokio::time::sleep(Duration::from_secs(20)).await;
            loop {
                {
                    let Some(core) = catalog_core.upgrade() else { break };
                    for history in [false, true] {
                        if let Err(e) = lemusic_recommender::sync(&core.storage, &core.provider, history).await {
                            tracing::warn!("曲库更新失败: {e}");
                        }
                    }
                }
                tokio::time::sleep(Duration::from_secs(600)).await;
            }
        });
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
                    let mut pb = core_tick.playback.lock();
                    pb.flush_listen_elapsed(Instant::now());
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
                        let (repeat_mode, listen_summary, was_search) = {
                            let mut pb = core_tick.playback.lock();
                            let summary = current_track.as_ref().map(|t| {
                                pb.take_listen_summary(Instant::now(), t.effective_duration_ms())
                            });
                            let from_search = pb.current_from_search;
                            pb.current_from_search = false;
                            pb.reset_listen_tracking(None);
                            (pb.repeat_mode, summary, from_search)
                        };
                        if let (Some(t), Some((listened, rate))) = (&current_track, listen_summary) {
                            if rate >= 0.5 && repeat_mode != RepeatMode::SingleLoop {
                                core_tick.record_event(t, listened, rate, PlayEventType::Complete);
                                if was_search && listened >= 30_000 {
                                    core_tick.record_event(t, listened, rate, PlayEventType::SearchPlay);
                                }
                            }
                        }
                        let _ = core_tick.advance_on_track_end(listen_summary).await;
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
                    pb.reset_listen_tracking(None);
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
                self.playback.lock().flush_listen_elapsed(Instant::now());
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
                {
                    let mut pb = self.playback.lock();
                    pb.flush_listen_elapsed(Instant::now());
                    pb.speed = speed.clamp(0.5, 2.0);
                }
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
            AppCommand::EnqueueNext { mut track } => {
                if track.bvid.is_none() && track.source_id.starts_with("work:") {
                    if let Ok(resolved) = self
                        .resolve_search_source(ResolveSourceRequest {
                            work_key: track.source_id.trim_start_matches("work:").to_string(),
                            title: track.title.clone(),
                            artist: track.artist.clone(),
                            album: track.album.clone(),
                            reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                            allow_covers: false,
                            force_refresh: false,
                        })
                        .await
                    {
                        if let Some(bound) = resolved.selected {
                            track = bound;
                        }
                    }
                }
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
                    pb.reset_listen_tracking(None);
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
                    self.spawn_lyrics(updated, false);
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
                    vt.lyric_content = None;
                    vt.lyric_offset_ms = 0;
                    if vt.title.contains(" - ") || vt.title.contains('《') {
                        (vt.title, vt.artist) = clean_bili_title(&vt.title, "");
                    }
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
            AppCommand::ToggleLike { mut track } => {
                if track.bvid.is_none() && track.source_id.starts_with("work:") {
                    if let Ok(resolved) = self
                        .resolve_search_source(ResolveSourceRequest {
                            work_key: track.source_id.trim_start_matches("work:").to_string(),
                            title: track.title.clone(),
                            artist: track.artist.clone(),
                            album: track.album.clone(),
                            reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                            allow_covers: false,
                            force_refresh: false,
                        })
                        .await
                    {
                        if let Some(bound) = resolved.selected {
                            track = bound;
                        }
                    }
                }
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
            AppCommand::AddTrackToPlaylist { playlist_id, mut track } => {
                if track.bvid.is_none() && track.source_id.starts_with("work:") {
                    if let Ok(resolved) = self
                        .resolve_search_source(ResolveSourceRequest {
                            work_key: track.source_id.trim_start_matches("work:").to_string(),
                            title: track.title.clone(),
                            artist: track.artist.clone(),
                            album: track.album.clone(),
                            reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                            allow_covers: false,
                            force_refresh: false,
                        })
                        .await
                    {
                        if let Some(bound) = resolved.selected {
                            track = bound;
                        }
                    }
                }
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
                LocalRecommender::feedback(&self.storage, &track_id, "dislike")?;
                self.toast("info", "已从推荐中屏蔽这首歌");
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
            AppCommand::PlaySearchResult { track, replace_queue } => {
                // Do NOT write SearchPlay immediately at 0ms; settle ONLY after >= 30s & >= 50% coverage!
                self.play_track_internal(track, Some(replace_queue), false).await?;
                self.playback.lock().current_from_search = true;
            }
            AppCommand::RecommendationFeedback { track_id, action } => {
                LocalRecommender::feedback(&self.storage, &track_id, &action)?;
                if action != "refresh" {
                    self.toast("info", if action == "undo" { "已撤销反馈" } else { "已更新推荐偏好" });
                }
            }
            AppCommand::StartPrivateFm => {
                let recs = LocalRecommender::generate(
                    &self.storage, &self.provider, 5, None, true, &[],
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
                self.spawn_import_worker(job_id, ImportPreference::default(), false)?;
            }
            AppCommand::RetryFailedImports { job_id, preference } => {
                self.spawn_import_worker(job_id, preference, true)?;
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
                *self.settings.write() = settings.clone();
                self.toast("success", "设置已保存");
                self.emit(CoreEvent::SettingsChanged { settings });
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

    pub fn set_play_event_hook(&self, hook: Option<Arc<dyn Fn(PlaybackReport) + Send + Sync>>) {
        *self.play_event_hook.lock() = hook;
    }

    pub async fn save_secret_value(&self, key: &str, value: &str) -> DomainResult<()> {
        self.adapters.secret_store.save_secret(key, value).await
    }

    pub async fn load_secret_value(&self, key: &str) -> DomainResult<Option<String>> {
        self.adapters.secret_store.load_secret(key).await
    }

    pub async fn export_bili_credentials(&self) -> DomainResult<Option<BiliCredentials>> {
        self.adapters.secret_store.load_bili_credentials().await
    }

    pub async fn import_bili_credentials(
        &self,
        creds: Option<BiliCredentials>,
    ) -> DomainResult<AuthState> {
        match creds {
            Some(c) => {
                self.adapters.secret_store.save_bili_credentials(&c).await?;
                self.provider.set_credentials(Some(c));
                match self.provider.fetch_current_user().await {
                    Ok(Some(user)) => {
                        let auth = AuthState::LoggedIn { user };
                        *self.auth_state.write() = auth.clone();
                        self.emit(CoreEvent::AuthStateChanged { auth: auth.clone() });
                        Ok(auth)
                    }
                    Ok(None) => {
                        let _ = self.adapters.secret_store.clear_bili_credentials().await;
                        self.provider.set_credentials(None);
                        *self.auth_state.write() = AuthState::LoggedOut;
                        self.emit(CoreEvent::AuthStateChanged {
                            auth: AuthState::LoggedOut,
                        });
                        Ok(AuthState::LoggedOut)
                    }
                    Err(e) => {
                        tracing::warn!("同步音源凭据后拉取用户信息失败: {e}");
                        Ok(self.auth_state.read().clone())
                    }
                }
            }
            None => {
                self.adapters.secret_store.clear_bili_credentials().await?;
                self.provider.set_credentials(None);
                *self.auth_state.write() = AuthState::LoggedOut;
                self.emit(CoreEvent::AuthStateChanged {
                    auth: AuthState::LoggedOut,
                });
                Ok(AuthState::LoggedOut)
            }
        }
    }

    /// Merge shared account settings from cloud onto local audio engine & DB while preserving
    /// device-specific desktop WASAPI output settings and local disk cache limit.
    pub fn apply_synced_settings_local(&self, cloud: &AppSettings) -> DomainResult<AppSettings> {
        let current = self.settings.read().clone();
        let merged = AppSettings {
            quality_preference: cloud.quality_preference,
            loudness_norm_enabled: cloud.loudness_norm_enabled,
            auto_trim_enabled: cloud.auto_trim_enabled,
            auto_recognize_on_play: cloud.auto_recognize_on_play,
            crossfade_ms: cloud.crossfade_ms,
            max_cache_mb: current.max_cache_mb,
            output_mode: current.output_mode,
            output_device: current.output_device,
            theme_mode: cloud.theme_mode.clone(),
            accent_color: cloud.accent_color.clone(),
            eq: cloud.eq.clone(),
            byok_audd_token: cloud.byok_audd_token.clone(),
            use_catalog_search: cloud.use_catalog_search,
        };
        self.audio.set_loudness_norm(merged.loudness_norm_enabled);
        self.audio.set_crossfade_ms(merged.crossfade_ms);
        self.audio.set_eq(merged.eq.clone());
        self.storage.save_settings(&merged)?;
        *self.settings.write() = merged.clone();
        self.emit_snapshot();
        Ok(merged)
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
        let sort = match order {
            "click" => SearchSort::PlayCount,
            "pubdate" => SearchSort::Latest,
            "stow" => SearchSort::Favorites,
            _ => SearchSort::Smart,
        };
        let resp = self
            .search(SearchRequest {
                query: input.to_string(),
                mode: Some(SearchMode::BiliDirect),
                scope: if music_only {
                    SearchScope::MusicZone
                } else {
                    SearchScope::AllZones
                },
                tid: None,
                sort,
                version: Default::default(),
                page,
                page_size: 20,
            })
            .await?;
        Ok(resp.items.into_iter().map(|i| i.track).collect())
    }

    pub async fn expand_bili_video_tracks(&self, bvid: &str) -> DomainResult<Vec<Track>> {
        self.expand_bili_video_tracks_hydrated(bvid).await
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

    pub fn list_recommendation_feedback(&self) -> DomainResult<Vec<RecommendationFeedbackEntry>> {
        LocalRecommender::list_feedback(&self.storage)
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

    pub fn get_track(&self, track_id: &str) -> DomainResult<Option<Track>> {
        self.storage.get_track(track_id)
    }

    pub fn get_cached_audio_path(&self, cache_key: &str) -> DomainResult<Option<std::path::PathBuf>> {
        self.storage.get_cached_audio(cache_key)
    }

    pub fn cache_audio_bytes(
        &self,
        cache_key: &str,
        quality_id: u32,
        bytes: &[u8],
    ) -> DomainResult<std::path::PathBuf> {
        let max_mb = self.settings.read().max_cache_mb;
        self.storage
            .put_cached_audio(cache_key, quality_id, bytes, max_mb)
    }

    pub async fn proxy_bili_image(&self, raw_url: &str) -> DomainResult<(Vec<u8>, String)> {
        self.provider.fetch_bili_image(raw_url).await
    }

    /// Record a playback behavior event reported by an independent Web / Mobile browser player
    pub fn record_external_playback_event(&self, report: PlaybackReport) -> DomainResult<()> {
        if self.storage.get_track(&report.track.id)?.is_none() {
            let _ = self.storage.upsert_track(&report.track);
        }
        self.record_event(
            &report.track,
            report.listen_ms,
            report.completion_rate.clamp(0.0, 1.0),
            report.event_type,
        );
        self.emit(CoreEvent::LibraryChanged);
        Ok(())
    }

    /// Stateless Private FM next-batch generator for independent multi-device Web / Mobile FM sessions
    pub async fn next_fm_tracks(
        &self,
        count: usize,
        seed_bvid: Option<&str>,
        exclude_ids: &[String],
    ) -> DomainResult<Vec<RecommendationItem>> {
        let mut excluded: Vec<Track> = Vec::with_capacity(exclude_ids.len());
        let now = Utc::now().timestamp();
        for id in exclude_ids {
            if let Ok(Some(t)) = self.storage.get_track(id) {
                excluded.push(t);
            } else {
                excluded.push(Track {
                    id: id.clone(),
                    source_id: id.clone(),
                    bvid: None,
                    cid: None,
                    part_index: 1,
                    title: String::new(),
                    origin_title: String::new(),
                    artist: String::new(),
                    album: None,
                    cover_url: String::new(),
                    total_dur_ms: 0,
                    trim_start_ms: 0,
                    trim_end_ms: 0,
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
        LocalRecommender::generate(
            &self.storage,
            &self.provider,
            count.clamp(1, 20),
            seed_bvid,
            true,
            &excluded,
        )
        .await
    }

    /// Shared Web / Multi-frontend media preparation:
    /// resolves CID & DASH stream (respecting browser FLAC capability), caches on disk for HTTP 206 Range streaming,
    /// triggers background AI recognition & lyrics, and returns track metadata + stream URL.
    pub async fn prepare_track_audio(
        self: &Arc<Self>,
        mut track: Track,
        quality_override: Option<QualityTier>,
        allow_flac: bool,
    ) -> DomainResult<PreparedAudioTrack> {
        // Auto-resolve LazyPending catalog track (`work:...`) on the fly if bvid is not yet bound
        if track.bvid.is_none() && track.source_id.starts_with("work:") {
            let wk = track.source_id.trim_start_matches("work:").to_string();
            let resolved = self
                .resolve_search_source(ResolveSourceRequest {
                    work_key: wk,
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                    allow_covers: false,
                    force_refresh: false,
                })
                .await?;
            if let Some(bound) = resolved.selected {
                track = bound;
            } else {
                return Err(DomainError::NotFound(format!(
                    "暂未找到《{}》的可播原版音源，可尝试在搜索页切换音源",
                    track.title
                )));
            }
        }

        if let Ok(Some(saved)) = self.storage.get_track(&track.id) {
            track = saved;
        } else {
            let _ = self.storage.upsert_track(&track);
        }

        let bvid = track
            .bvid
            .clone()
            .ok_or_else(|| DomainError::InvalidInput("当前曲目缺少 B 站 BV 号".into()))?;

        let cid = if let Some(c) = track.cid {
            c
        } else {
            let info = self.provider.get_video_info(&bvid).await?;
            let _ = lemusic_recommender::enrich(&self.storage, &info);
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
        let effective_pref = if !allow_flac
            && matches!(
                settings.quality_preference,
                QualityPreference::AutoHighest | QualityPreference::HiResFirst
            ) {
            QualityPreference::Balanced192k
        } else {
            settings.quality_preference
        };
        let effective_override = match quality_override {
            Some(QualityTier::HiRes) if !allow_flac => Some(QualityTier::High192k),
            other => other,
        };

        let stream = self
            .provider
            .resolve_audio_stream(&bvid, cid, effective_pref, effective_override)
            .await?;

        let cache_key = format!("{bvid}:{cid}:{}", stream.quality.bili_id());
        let cache_path = if let Some(path) = self.storage.get_cached_audio(&cache_key)? {
            path
        } else {
            let bytes = self.provider.download_audio_bytes(&stream).await?;
            self.storage.put_cached_audio(
                &cache_key,
                stream.quality.bili_id(),
                &bytes,
                settings.max_cache_mb,
            )?
        };

        let total_bytes = std::fs::metadata(&cache_path).map(|m| m.len()).unwrap_or(0);
        let mime_type = if stream.quality == QualityTier::HiRes {
            "audio/flac".to_string()
        } else {
            "audio/mp4".to_string()
        };

        track.quality_tier = Some(stream.quality);
        let _ = self.storage.upsert_track(&track);

        if settings.auto_recognize_on_play && track.analysis_status != AnalysisStatus::Done {
            self.spawn_recognition_for_track_with_cache(
                track.id.clone(),
                Some((cache_path, stream.quality == QualityTier::HiRes)),
                false,
            );
        } else if settings.auto_recognize_on_play && track.lyric_content.is_none() {
            self.spawn_lyrics(track.clone(), false);
        }

        let stream_url = format!("/api/v1/stream/{cache_key}");
        Ok(PreparedAudioTrack {
            track,
            cache_key,
            stream_url,
            mime_type,
            quality: stream.quality,
            available_qualities: stream.available_qualities,
            total_bytes,
            waveform_peaks: vec![],
        })
    }

    // ---- Internal Playback & Background Workers ----

    async fn play_track_internal(
        self: &Arc<Self>,
        mut track: Track,
        replace_queue: Option<Vec<Track>>,
        is_fm: bool,
    ) -> DomainResult<()> {
        // Hydrate from DB if already analyzed / customized previously
        // Auto-resolve LazyPending catalog track (`work:...`) on the fly if bvid is not yet bound
        if track.bvid.is_none() && track.source_id.starts_with("work:") {
            let wk = track.source_id.trim_start_matches("work:").to_string();
            let resolved = self
                .resolve_search_source(ResolveSourceRequest {
                    work_key: wk,
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                    allow_covers: false,
                    force_refresh: false,
                })
                .await?;
            if let Some(bound) = resolved.selected {
                track = bound;
            } else {
                return Err(DomainError::NotFound(format!(
                    "暂未找到《{}》的可播原版音源，可尝试在搜索页切换音源",
                    track.title
                )));
            }
        }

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
            pb.reset_listen_tracking(None);
            t
        };
        self.emit_snapshot();

        // Auto-resolve LazyPending catalog track (`work:...`) seamlessly on desktop playback!
        if track.bvid.is_none() && track.source_id.starts_with("work:") {
            let wk = track.source_id.trim_start_matches("work:").to_string();
            let resolved = self
                .resolve_search_source(ResolveSourceRequest {
                    work_key: wk,
                    title: track.title.clone(),
                    artist: track.artist.clone(),
                    album: track.album.clone(),
                    reference_duration_ms: (track.total_dur_ms > 0).then_some(track.total_dur_ms),
                    allow_covers: false,
                    force_refresh: false,
                })
                .await?;
            if let Some(bound) = resolved.selected {
                if resolved.confidence == "medium" {
                    self.toast("info", format!("已为《{}》匹配可用音源，可在更多菜单切换版本", bound.title));
                }
                track = bound;
                if let Some(slot) = self.playback.lock().queue.get_mut(index) {
                    *slot = track.clone();
                }
            } else {
                self.playback.lock().status = PlaybackStatus::Stopped;
                self.emit_snapshot();
                return Err(DomainError::NotFound(format!(
                    "暂未找到《{}》的匹配原版音源，可切换到 B 站直搜或允许翻唱",
                    track.title
                )));
            }
        }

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
            let _ = lemusic_recommender::enrich(&self.storage, &info);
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
            pb.reset_listen_tracking(Some(Instant::now()));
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
        } else if settings.auto_recognize_on_play {
            self.spawn_lyrics(track, false);
        }

        Ok(())
    }

    fn pause_internal(&self) {
        self.audio.pause();
        {
            let mut pb = self.playback.lock();
            pb.flush_listen_elapsed(Instant::now());
            if pb.status == PlaybackStatus::Playing {
                pb.status = PlaybackStatus::Paused;
            }
            pb.last_listen_instant = None;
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
                pb.last_listen_instant = Some(Instant::now());
            }
        }
        self.adapters.media_bridge.update_playback(
            PlaybackStatus::Playing,
            self.audio.position_ms(),
            self.audio.duration_ms(),
        );
        self.emit_snapshot();
    }

    async fn advance_on_track_end(
        self: &Arc<Self>,
        listen_summary: Option<(u64, f32)>,
    ) -> DomainResult<()> {
        let mode = self.playback.lock().repeat_mode;
        if mode == RepeatMode::SingleLoop {
            let idx = self.playback.lock().current_index;
            if let Some(i) = idx {
                if let Some(t) = self.playback.lock().queue.get(i).cloned() {
                    let (listened, rate) = listen_summary.unwrap_or((t.effective_duration_ms(), 1.0));
                    if rate >= 0.5 {
                        self.record_event(&t, listened, rate, PlayEventType::Repeat);
                    }
                }
                return self.play_queue_index(i).await;
            }
        }
        self.advance_next(false).await
    }

    async fn advance_next(self: &Arc<Self>, manual: bool) -> DomainResult<()> {
        let fm = {
            let pb = self.playback.lock();
            if pb.queue.is_empty() { return Ok(()); }
            let cur = pb.current_index.unwrap_or(0);
            if pb.is_private_fm {
                pb.queue.get(cur).cloned().map(|t| (cur, t, pb.queue.len() - cur - 1))
            } else { None }
        };
        if let Some((cur, current, remaining)) = fm {
            // Re-rank the upcoming tail on manual skip. Never seed with a rejected track.
            if manual || remaining <= 2 {
                let seed = if manual { None } else { current.bvid.as_deref() };
                let recs = LocalRecommender::generate(
                    &self.storage, &self.provider, 5, seed, true, std::slice::from_ref(&current),
                ).await?;
                let mut pb = self.playback.lock();
                if !pb.is_private_fm || pb.current_index != Some(cur)
                    || pb.queue.get(cur).map(|t| &t.id) != Some(&current.id) {
                    return Ok(());
                }
                pb.queue.truncate(cur + 1);
                pb.queue.extend(recs.into_iter().map(|r| r.track));
            }
            if cur + 1 < self.playback.lock().queue.len() {
                return self.play_queue_index(cur + 1).await;
            }
            self.audio.stop();
            self.playback.lock().status = PlaybackStatus::Stopped;
            self.emit_snapshot();
            self.toast("info", "暂时没有更多符合偏好的曲目");
            return Ok(());
        }
        let next_idx = {
            let pb = self.playback.lock();
            let cur = pb.current_index.unwrap_or(0);
            let len = pb.queue.len();
            match pb.repeat_mode {
                _ if len == 0 => None,
                RepeatMode::Shuffle if len > 1 => {
                    let cand = rand::thread_rng().gen_range(0..len);
                    Some(if cand == cur { (cur + 1) % len } else { cand })
                }
                RepeatMode::Sequential if !manual && cur + 1 >= len => None,
                _ => Some((cur + 1) % len),
            }
        };
        if let Some(idx) = next_idx {
            self.play_queue_index(idx).await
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
        let summary = {
            let mut pb = self.playback.lock();
            if matches!(pb.status, PlaybackStatus::Stopped | PlaybackStatus::Loading) {
                None
            } else if let Some(t) = pb.current_index.and_then(|i| pb.queue.get(i).cloned()) {
                let (listened, rate) = pb.take_listen_summary(Instant::now(), t.effective_duration_ms());
                let from_search = pb.current_from_search;
                pb.current_from_search = false;
                pb.reset_listen_tracking(None);
                Some((t, listened, rate, from_search))
            } else {
                None
            }
        };
        if let Some((t, listened, rate, from_search)) = summary {
            if rate < 0.5 {
                self.record_event(&t, listened, rate, PlayEventType::Skip);
            } else {
                self.record_event(&t, listened, rate, PlayEventType::Complete);
                if from_search && listened >= 30_000 {
                    self.record_event(&t, listened, rate, PlayEventType::SearchPlay);
                }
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
        if let Some(hook) = self.play_event_hook.lock().clone() {
            hook(PlaybackReport {
                track: track.clone(),
                listen_ms,
                completion_rate: rate,
                event_type,
            });
        }
    }

    fn emit_snapshot(&self) {
        self.emit(CoreEvent::PlayerSnapshot(self.get_snapshot()));
    }

    // ---- Background Auto Music Recognition Worker ----

    fn spawn_recognition_for_track(self: &Arc<Self>, track_id: String, force: bool) {
        self.spawn_recognition_for_track_with_cache(track_id, None, force);
    }

    fn spawn_recognition_for_track_with_cache(
        self: &Arc<Self>,
        track_id: String,
        cache_hint: Option<(std::path::PathBuf, bool)>,
        force: bool,
    ) {
        let core = Arc::clone(self);
        tokio::spawn(async move {
            let Ok(Some(track)) = core.storage.get_track(&track_id) else {
                return;
            };
            if track.id.contains(":seg") || (!force && track.analysis_status == AnalysisStatus::Done) {
                core.spawn_lyrics(track, force);
                return;
            }

            let mut desc = String::new();
            let mut chapters = Vec::new();
            let mut comments = Vec::new();
            let mut uploader = track.artist.clone();

            if let Some(bvid) = &track.bvid {
                if let Ok(info) = core.provider.get_video_info(bvid).await {
                    let _ = lemusic_recommender::enrich(&core.storage, &info);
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

            let mut decoded = {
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

            if decoded.is_none() {
                let cached_target = cache_hint.or_else(|| {
                    let bvid = track.bvid.as_deref()?;
                    let cid = track.cid?;
                    for (qid, is_flac) in [(30251, true), (30280, false), (30232, false), (30216, false)] {
                        let key = format!("{bvid}:{cid}:{qid}");
                        if let Ok(Some(p)) = core.storage.get_cached_audio(&key) {
                            return Some((p, is_flac));
                        }
                    }
                    None
                });
                if let Some((path, is_flac)) = cached_target {
                    if let Ok(bytes) = std::fs::read(&path) {
                        let hint_ext = if is_flac { Some("flac") } else { Some("m4a") };
                        if let Ok(Ok(dec)) =
                            tokio::task::spawn_blocking(move || decode_audio_bytes(bytes, hint_ext))
                                .await
                        {
                            decoded = Some(Arc::new(dec));
                        }
                    }
                }
            }

            let recognizer = Arc::clone(&core.recognizer);
            let source_id = track.source_id.clone();
            let origin_title = track.origin_title.clone();
            let origin_title_ai = origin_title.clone();
            let uploader_ai = uploader.clone();
            let desc_ai = desc.clone();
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

            // AI Task 1 (title_parse): Rules first, AI fallback when title/artist confidence is low
            if !track.is_user_edited {
                if let Some(ai) = core.active_ai() {
                    let known_artists = core.storage.list_known_artists().unwrap_or_default();
                    let rule_parsed = lemusic_search::parse_bili_title(
                        &origin_title_ai,
                        &uploader_ai,
                        &lemusic_search::TitleParseContext {
                            target_artist: None,
                            target_song: None,
                            known_artists: Some(&known_artists),
                        },
                    );
                    let mut rule_conf: f32 = match rule_parsed.confidence {
                        lemusic_domain::TitleConfidence::CatalogVerified => 0.98,
                        lemusic_domain::TitleConfidence::ParsedHigh => 0.90,
                        lemusic_domain::TitleConfidence::ParsedLow => 0.55,
                        lemusic_domain::TitleConfidence::RawFallback => 0.25,
                    };
                    if !rule_parsed.artist_reliable || result.cleaned_artist == "未知歌手" {
                        rule_conf = rule_conf.min(0.45);
                    }
                    if let Some(ai_meta) = ai
                        .parse_title(&origin_title_ai, &uploader_ai, &desc_ai, rule_conf, false)
                        .await
                    {
                        if !ai_meta.title.is_empty() {
                            result.cleaned_title = ai_meta.title;
                        }
                        if !ai_meta.artist.is_empty() {
                            result.cleaned_artist = ai_meta.artist;
                        }
                        if result.album.is_none() && ai_meta.album.is_some() {
                            result.album = ai_meta.album;
                        }
                    }
                }
            }

            if let Ok(Some(updated_track)) = core.storage.apply_recognition(&track_id, &result) {
                // AI Task 5 (tag_extract): Enrich recommender semantic tags when rule tags are sparse
                if let Some(ai) = core.active_ai() {
                    let rule_tag_cnt = lemusic_recommender::count_rule_tags(
                        &origin_title_ai,
                        &desc_ai,
                        updated_track.lyric_content.as_deref(),
                    );
                    let tag_input = AiTagExtractInput {
                        title: updated_track.title.clone(),
                        artist: updated_track.artist.clone(),
                        origin_title: origin_title_ai.clone(),
                        description_snippet: desc_ai.chars().take(300).collect(),
                        lyric_snippet: updated_track
                            .lyric_content
                            .as_deref()
                            .unwrap_or("")
                            .chars()
                            .take(400)
                            .collect(),
                        allowed_tags: lemusic_recommender::canonical_tag_names(),
                    };
                    if let Some(ai_tags) = ai.extract_tags(&tag_input, rule_tag_cnt, false).await {
                        let pairs: Vec<(String, f32)> =
                            ai_tags.tags.into_iter().map(|t| (t.tag, t.weight)).collect();
                        let _ = lemusic_recommender::save_ai_tags(&core.storage, &track_id, &pairs);
                    }
                }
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

                core.spawn_lyrics(updated_track, force);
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

        self.spawn_import_worker(job_id, preference, false)?;
        Ok(())
    }

    fn spawn_import_worker(
        self: &Arc<Self>, job_id: String, preference: ImportPreference, retry: bool,
    ) -> DomainResult<()> {
        let pause_flag = Arc::new(AtomicBool::new(false));
        let mut flags = self.import_pause_flags.lock();
        if flags.contains_key(&job_id) {
            return Ok(());
        }
        if retry {
            self.storage.reset_failed_imports(&job_id)?;
        }
        let mut job = self.storage.list_import_jobs()?.into_iter()
            .find(|j| j.id == job_id)
            .ok_or_else(|| DomainError::NotFound("导入任务不存在".into()))?;
        let items = self.storage.list_import_job_items(&job_id)?;
        flags.insert(job_id.clone(), Arc::clone(&pause_flag));
        drop(flags);

        let core = Arc::clone(self);
        tokio::spawn(async move {
            job.status = "running".to_string();
            let _ = core.storage.update_import_job(&job);
            core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });

            let mut errors = 0;
            for item in items {
                if item.match_status != ImportMatchStatus::Pending {
                    continue;
                }
                if pause_flag.load(Ordering::SeqCst) {
                    break;
                }
                let input = lemusic_domain::ImportTrackInput {
                    raw_title: item.raw_title.clone(),
                    raw_artist: item.raw_artist.clone(),
                    raw_album: None,
                    raw_duration_ms: item.raw_duration_ms,
                };
                let result = match_track_on_bilibili(&core.provider, &input, &preference);
                tokio::pin!(result);
                let result = loop {
                    tokio::select! {
                        value = &mut result => break Some(value),
                        _ = tokio::time::sleep(Duration::from_millis(250)) => {
                            if pause_flag.load(Ordering::SeqCst) { break None; }
                        }
                    }
                };
                let Some(result) = result else { break };
                let (mut status, mut score, mut candidates) = match result {
                    Ok(found) => {
                        errors = 0;
                        found
                    }
                    Err(e) => {
                        errors += 1;
                        core.toast("warning", format!("《{}》搜索异常：{}", item.raw_title, e));
                        if errors >= 2 || matches!(e, DomainError::RateLimited { .. }) {
                            pause_flag.store(true, Ordering::SeqCst);
                        }
                        (ImportMatchStatus::SearchError, 0.0, vec![])
                    }
                };

                // AI Task 2 (match_rerank): Rerank Top-5 candidates when rule confidence is low or Top1/Top2 are close
                if candidates.len() >= 2 && status != ImportMatchStatus::SearchError {
                    if let Some(ai) = core.active_ai() {
                        let score_gap =
                            (candidates[0].match_score - candidates[1].match_score).max(0.0);
                        let rerank_in = AiMatchRerankInput {
                            target_title: item.raw_title.clone(),
                            target_artist: item.raw_artist.clone(),
                            target_album: None,
                            target_duration_ms: item.raw_duration_ms,
                            allow_covers: preference.allow_covers,
                            prefer_official: preference.prefer_official,
                            candidates: candidates
                                .iter()
                                .map(|c| MatchRerankCandidate {
                                    bvid: c.bvid.clone(),
                                    title: c.title.clone(),
                                    uploader: c.uploader.clone(),
                                    duration_ms: c.duration_ms,
                                    play_count: c.play_count,
                                    rule_score: c.match_score,
                                    is_music_zone: lemusic_provider::is_bili_music_tid(c.tid),
                                })
                                .collect(),
                        };
                        if let Some(rr) = ai
                            .rerank_match(&rerank_in, score, score_gap, false)
                            .await
                        {
                            if !rr.ordered_bvids.is_empty() {
                                let mut reordered = Vec::with_capacity(candidates.len());
                                for bv in &rr.ordered_bvids {
                                    if let Some(pos) = candidates.iter().position(|c| &c.bvid == bv) {
                                        reordered.push(candidates.remove(pos));
                                    }
                                }
                                reordered.extend(candidates);
                                candidates = reordered;
                            }
                            if let Some(top) = candidates.first_mut() {
                                if !rr.reason.is_empty() {
                                    if top.score_reason.is_empty() {
                                        top.score_reason = format!("AI复核: {}", rr.reason);
                                    } else {
                                        top.score_reason =
                                            format!("{} · AI复核: {}", top.score_reason, rr.reason);
                                    }
                                }
                                if rr.is_confident_match && rr.confidence >= 0.82 {
                                    score = top.match_score.max(preference.auto_accept_score);
                                    top.match_score = score;
                                    status = ImportMatchStatus::AutoOk;
                                } else if !rr.is_confident_match
                                    && rr.confidence < 0.45
                                    && status == ImportMatchStatus::AutoOk
                                {
                                    status = ImportMatchStatus::Review;
                                } else {
                                    score = top.match_score;
                                }
                            }
                        }
                    }
                }
                let best_bvid = candidates.first().map(|c| c.bvid.clone());

                if let Err(e) = core.storage.update_import_item(
                    item.id,
                    status,
                    score,
                    best_bvid.as_deref(),
                    &candidates,
                ) {
                    core.toast("error", e.to_string());
                    break;
                }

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
                    ImportMatchStatus::Failed | ImportMatchStatus::SearchError => job.failed_count += 1,
                    ImportMatchStatus::Pending => {}
                }

                let _ = core.storage.update_import_job(&job);
                core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });

            }

            let paused = job.processed_count < job.total_count;
            job.status = if paused { "paused" } else { "completed" }.into();
            let _ = core.storage.update_import_job(&job);
            core.import_pause_flags.lock().remove(&job_id);
            core.emit(CoreEvent::ImportJobUpdated { job: job.clone() });
            core.emit(CoreEvent::LibraryChanged);
            if paused {
                core.toast("warning", "导入已暂停，可稍后继续匹配");
                return;
            }
            core.toast(
                if job.failed_count > 0 { "warning" } else { "success" },
                format!(
                    "歌单《{}》匹配完成：自动入库 {} 首，待确认 {} 首，可重试 {} 首",
                    job.target_playlist_name, job.auto_ok_count, job.review_count, job.failed_count
                ),
            );
        });
        Ok(())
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

#[cfg(test)]
mod playback_tracking_tests {
    use super::*;

    #[test]
    fn cumulative_listen_tracking_ignores_pause_and_caps_sleep_spikes() {
        let mut pb = CorePlaybackState::default();
        let t0 = Instant::now();
        pb.status = PlaybackStatus::Playing;
        pb.speed = 1.0;
        pb.reset_listen_tracking(Some(t0));

        // 1.2s of active playback accumulates 1200ms.
        let t1 = t0 + Duration::from_millis(1_200);
        pb.flush_listen_elapsed(t1);
        assert_eq!(pb.accumulated_listen_ms, 1_200);

        // Pausing for 10s accumulates 0ms.
        pb.status = PlaybackStatus::Paused;
        pb.last_listen_instant = None;
        let t2 = t1 + Duration::from_secs(10);
        pb.flush_listen_elapsed(t2);
        assert_eq!(pb.accumulated_listen_ms, 1_200);

        // Resuming at 1.5x speed for 1s accumulates 1500ms.
        pb.status = PlaybackStatus::Playing;
        pb.speed = 1.5;
        pb.last_listen_instant = Some(t2);
        let t3 = t2 + Duration::from_secs(1);
        pb.flush_listen_elapsed(t3);
        assert_eq!(pb.accumulated_listen_ms, 2_700);

        // A 30s OS sleep jump is capped to 2s raw delta (= 3s at 1.5x).
        let t4 = t3 + Duration::from_secs(30);
        let (listened, rate) = pb.take_listen_summary(t4, 200_000);
        assert_eq!(listened, 5_700);
        assert!((rate - 0.0285).abs() < 0.001);
    }
}
