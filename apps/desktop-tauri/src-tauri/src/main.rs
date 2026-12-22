#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cloud;

use std::net::UdpSocket;
use std::path::PathBuf;
use std::sync::Arc;

use cloud::{CloudBridge, CloudHttpResponse};
use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AdminSystemConfig, AdminSystemConfigPatch, AiAdminOverview, AiCallLogEntry, AiGlobalConfig,
    AiPlaygroundRequest, AiPlaygroundResponse, AiProviderConfig, AiProviderTestRequest,
    AiProviderUpsert, AiTaskKind, AiTaskRouteConfig, AiTaskRoutePatch, AiTestResult, AppCommand,
    AppSettings, AudioDeviceInfo, AuthState, BiliFavFolder, CacheStats, CloudConnectionStatus,
    CoreEvent, EventSink, ImportJob, ImportJobItem, LanServerStatus, PinSourceRequest,
    PlaybackReport, PlayerSnapshot, Playlist, PlaylistDetail, PreparedAudioTrack,
    QrLoginPollResult, QrLoginSession, QualityTier, RecommendationFeedbackEntry,
    RecommendationItem, ResolveSourceRequest, ResolveSourceResponse, SearchRequest, SearchResponse,
    SearchSuggestion, ServerHealth, TasteProfileSummary, Track,
};
use lemusic_http::{start_server, HttpServerConfig, HttpServerHandle};
use lemusic_platform_win::create_windows_adapters;
use parking_lot::Mutex;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

/// Thin EventSink forwarding lemusic-core events to all Tauri windows
struct TauriEventSink {
    app: AppHandle,
}

impl EventSink for TauriEventSink {
    fn emit(&self, event: CoreEvent) {
        let _ = self.app.emit("lemusic:core-event", &event);
    }
}

struct LanServerState {
    handle: Option<HttpServerHandle>,
    bind_addr: String,
    urls: Vec<String>,
    auth_required: bool,
}

struct AppState {
    core: Arc<LeMusicCore>,
    lan: Mutex<LanServerState>,
    cloud: Arc<CloudBridge>,
}

type CmdResult<T> = Result<T, String>;

fn map_err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn detect_lan_ipv4() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    Some(sock.local_addr().ok()?.ip().to_string())
}

fn resolve_web_dist_dir() -> Option<PathBuf> {
    if let Some(env_dir) = std::env::var_os("LEMUSIC_WEB_DIST").map(PathBuf::from) {
        if env_dir.join("index.html").exists() {
            return Some(env_dir);
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["web-app/dist", "web-app", "dist"] {
                let p = dir.join(rel);
                if p.join("index.html").exists() {
                    return Some(p);
                }
            }
        }
    }
    for rel in ["apps/web-app/dist", "../web-app/dist", "../../web-app/dist"] {
        let p = PathBuf::from(rel);
        if p.join("index.html").exists() {
            return Some(p);
        }
    }
    None
}

// ---- Thin IPC Command Forwarding (ZERO business logic in shell) ----

#[tauri::command]
async fn dispatch_command(state: State<'_, AppState>, cmd: AppCommand) -> CmdResult<()> {
    state.core.execute(cmd).await.map_err(map_err)
}

#[tauri::command]
fn get_snapshot(state: State<'_, AppState>) -> PlayerSnapshot {
    state.core.get_snapshot()
}

#[tauri::command]
fn get_auth_state(state: State<'_, AppState>) -> AuthState {
    state.core.get_auth_state()
}

#[tauri::command]
async fn start_qr_login(state: State<'_, AppState>) -> CmdResult<QrLoginSession> {
    state.core.start_qr_login().await.map_err(map_err)
}

#[tauri::command]
async fn poll_qr_login(
    state: State<'_, AppState>,
    qrcode_key: String,
) -> CmdResult<QrLoginPollResult> {
    state.core.poll_qr_login(&qrcode_key).await.map_err(map_err)
}

#[tauri::command]
async fn list_bili_favs(state: State<'_, AppState>) -> CmdResult<Vec<BiliFavFolder>> {
    state.core.list_bili_favs().await.map_err(map_err)
}

#[tauri::command]
async fn search_or_parse(
    state: State<'_, AppState>,
    input: String,
    music_only: bool,
    order: String,
    page: u32,
) -> CmdResult<Vec<Track>> {
    state
        .core
        .search_or_parse_input(&input, music_only, &order, page)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn search_music(state: State<'_, AppState>, req: SearchRequest) -> CmdResult<SearchResponse> {
    state.core.search(req).await.map_err(map_err)
}

#[tauri::command]
async fn search_suggest(
    state: State<'_, AppState>,
    q: String,
) -> CmdResult<Vec<SearchSuggestion>> {
    state.core.search_suggest(&q).await.map_err(map_err)
}

#[tauri::command]
async fn resolve_search_source(
    state: State<'_, AppState>,
    req: ResolveSourceRequest,
) -> CmdResult<ResolveSourceResponse> {
    state.core.resolve_search_source(req).await.map_err(map_err)
}

#[tauri::command]
fn pin_search_source(state: State<'_, AppState>, req: PinSourceRequest) -> CmdResult<Track> {
    state.core.pin_search_source(req).map_err(map_err)
}

#[tauri::command]
async fn expand_video_tracks(state: State<'_, AppState>, bvid: String) -> CmdResult<Vec<Track>> {
    state
        .core
        .expand_bili_video_tracks_hydrated(&bvid)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn get_daily_recommendations(
    state: State<'_, AppState>,
    count: usize,
    seed_bvid: Option<String>,
) -> CmdResult<Vec<RecommendationItem>> {
    state
        .core
        .get_daily_recommendations(count, seed_bvid.as_deref())
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn next_fm_tracks(
    state: State<'_, AppState>,
    count: usize,
    seed_bvid: Option<String>,
    exclude_ids: Vec<String>,
) -> CmdResult<Vec<RecommendationItem>> {
    state
        .core
        .next_fm_tracks(count, seed_bvid.as_deref(), &exclude_ids)
        .await
        .map_err(map_err)
}

#[tauri::command]
async fn get_music_ranking(state: State<'_, AppState>, rid: u32) -> CmdResult<Vec<Track>> {
    state.core.get_music_ranking(rid).await.map_err(map_err)
}

#[tauri::command]
fn get_playlists(state: State<'_, AppState>) -> CmdResult<Vec<Playlist>> {
    state.core.get_playlists().map_err(map_err)
}

#[tauri::command]
fn get_playlist_detail(
    state: State<'_, AppState>,
    playlist_id: String,
) -> CmdResult<PlaylistDetail> {
    state
        .core
        .get_playlist_detail(&playlist_id)
        .map_err(map_err)
}

#[tauri::command]
fn get_track(state: State<'_, AppState>, track_id: String) -> CmdResult<Option<Track>> {
    state.core.get_track(&track_id).map_err(map_err)
}

#[tauri::command]
fn get_recent_tracks(state: State<'_, AppState>, limit: usize) -> CmdResult<Vec<Track>> {
    state.core.get_recent_tracks(limit).map_err(map_err)
}

#[tauri::command]
fn get_taste_summary(state: State<'_, AppState>) -> CmdResult<TasteProfileSummary> {
    state.core.get_taste_summary().map_err(map_err)
}

#[tauri::command]
fn list_recommendation_feedback(
    state: State<'_, AppState>,
) -> CmdResult<Vec<RecommendationFeedbackEntry>> {
    state.core.list_recommendation_feedback().map_err(map_err)
}

#[tauri::command]
fn list_import_jobs(state: State<'_, AppState>) -> CmdResult<Vec<ImportJob>> {
    state.core.list_import_jobs().map_err(map_err)
}

#[tauri::command]
fn list_import_job_items(
    state: State<'_, AppState>,
    job_id: String,
) -> CmdResult<Vec<ImportJobItem>> {
    state.core.list_import_job_items(&job_id).map_err(map_err)
}

#[tauri::command]
fn list_audio_devices(state: State<'_, AppState>) -> CmdResult<Vec<AudioDeviceInfo>> {
    state.core.list_audio_devices().map_err(map_err)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> AppSettings {
    state.core.get_settings()
}

#[tauri::command]
fn get_cache_stats(state: State<'_, AppState>) -> CmdResult<CacheStats> {
    state.core.get_cache_stats().map_err(map_err)
}

#[tauri::command]
fn export_backup_json(state: State<'_, AppState>) -> CmdResult<String> {
    state.core.export_backup_json().map_err(map_err)
}

#[tauri::command]
async fn prepare_track_audio(
    state: State<'_, AppState>,
    track: Track,
    quality_override: Option<QualityTier>,
    allow_flac: bool,
) -> CmdResult<PreparedAudioTrack> {
    state
        .core
        .prepare_track_audio(track, quality_override, allow_flac)
        .await
        .map_err(map_err)
}

#[tauri::command]
fn report_playback_event(state: State<'_, AppState>, report: PlaybackReport) -> CmdResult<()> {
    state
        .core
        .record_external_playback_event(report)
        .map_err(map_err)
}

// ---- Optional Desktop-Embedded LAN Web Companion (Topology B) ----

#[tauri::command]
fn get_lan_server_status(state: State<'_, AppState>) -> LanServerStatus {
    let lan = state.lan.lock();
    LanServerStatus {
        running: lan.handle.is_some(),
        bind_addr: lan.bind_addr.clone(),
        urls: lan.urls.clone(),
        auth_required: lan.auth_required,
    }
}

#[tauri::command]
async fn start_lan_server(
    state: State<'_, AppState>,
    port: Option<u16>,
    password: Option<String>,
) -> CmdResult<LanServerStatus> {
    {
        let mut lan = state.lan.lock();
        if let Some(mut old) = lan.handle.take() {
            old.shutdown();
        }
    }

    let listen_port = port.unwrap_or(19730);
    let bind_addr = format!("0.0.0.0:{listen_port}");
    let clean_pw = password.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let auth_required = clean_pw.is_some();

    let handle = start_server(
        Arc::clone(&state.core),
        HttpServerConfig {
            bind_addr: bind_addr.clone(),
            dist_dir: resolve_web_dist_dir(),
            access_password: clean_pw,
            mode: "desktop-host".to_string(),
            remote_control_enabled: true,
        },
    )
    .await
    .map_err(map_err)?;

    let mut urls = vec![format!("http://127.0.0.1:{listen_port}")];
    if let Some(ip) = detect_lan_ipv4() {
        urls.insert(0, format!("http://{ip}:{listen_port}"));
    }

    let status = LanServerStatus {
        running: true,
        bind_addr: bind_addr.clone(),
        urls: urls.clone(),
        auth_required,
    };

    let mut lan = state.lan.lock();
    lan.handle = Some(handle);
    lan.bind_addr = bind_addr;
    lan.urls = urls;
    lan.auth_required = auth_required;
    Ok(status)
}

#[tauri::command]
fn stop_lan_server(state: State<'_, AppState>) -> LanServerStatus {
    let mut lan = state.lan.lock();
    if let Some(mut h) = lan.handle.take() {
        h.shutdown();
    }
    lan.urls.clear();
    lan.auth_required = false;
    LanServerStatus {
        running: false,
        bind_addr: lan.bind_addr.clone(),
        urls: vec![],
        auth_required: false,
    }
}

// ---- Windows Desktop Lyrics & Window Shell Helpers ----

#[tauri::command]
fn toggle_desktop_lyric(app: AppHandle) -> CmdResult<bool> {
    let win = app
        .get_webview_window("desktop-lyric")
        .ok_or_else(|| "桌面歌词窗口未初始化".to_string())?;
    let visible = win.is_visible().unwrap_or(false);
    if visible {
        win.hide().map_err(map_err)?;
        Ok(false)
    } else {
        win.show().map_err(map_err)?;
        Ok(true)
    }
}

#[tauri::command]
fn set_lyric_click_through(app: AppHandle, locked: bool) -> CmdResult<()> {
    if let Some(win) = app.get_webview_window("desktop-lyric") {
        win.set_ignore_cursor_events(locked).map_err(map_err)?;
    }
    Ok(())
}

#[tauri::command]
fn open_external_url(url: String) -> CmdResult<()> {
    if url.starts_with("https://") || url.starts_with("http://") {
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", &url])
                .spawn();
        }
    }
    Ok(())
}

// ---- Shared Cloud Account Sync Bridge (Desktop <-> Web Server) ----

#[tauri::command]
async fn cloud_get_status(state: State<'_, AppState>) -> CmdResult<CloudConnectionStatus> {
    Ok(state.cloud.restore_or_check_status(&state.core).await)
}

#[tauri::command]
async fn cloud_probe_server(
    state: State<'_, AppState>,
    server_url: String,
) -> CmdResult<(String, ServerHealth)> {
    state.cloud.probe_server(&server_url).await
}

#[tauri::command]
async fn cloud_login(
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    password: String,
) -> CmdResult<CloudConnectionStatus> {
    state
        .cloud
        .authenticate_and_connect(
            &state.core,
            &server_url,
            "/api/v1/accounts/login",
            serde_json::json!({ "username": username, "password": password }),
        )
        .await
}

#[tauri::command]
async fn cloud_setup_admin(
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    display_name: Option<String>,
    password: String,
    setup_password: Option<String>,
) -> CmdResult<CloudConnectionStatus> {
    state
        .cloud
        .authenticate_and_connect(
            &state.core,
            &server_url,
            "/api/v1/accounts/setup",
            serde_json::json!({
                "username": username,
                "display_name": display_name,
                "password": password,
                "setup_password": setup_password
            }),
        )
        .await
}

#[tauri::command]
async fn cloud_register(
    state: State<'_, AppState>,
    server_url: String,
    username: String,
    display_name: Option<String>,
    password: String,
    invite_code: Option<String>,
) -> CmdResult<CloudConnectionStatus> {
    state
        .cloud
        .authenticate_and_connect(
            &state.core,
            &server_url,
            "/api/v1/accounts/register",
            serde_json::json!({
                "username": username,
                "display_name": display_name,
                "password": password,
                "invite_code": invite_code
            }),
        )
        .await
}

#[tauri::command]
async fn cloud_disconnect(state: State<'_, AppState>) -> CmdResult<CloudConnectionStatus> {
    Ok(state.cloud.disconnect(&state.core).await)
}

#[tauri::command]
async fn cloud_request(
    state: State<'_, AppState>,
    method: String,
    path: String,
    body: Option<String>,
) -> CmdResult<CloudHttpResponse> {
    state.cloud.request(&state.core, &method, &path, body).await
}

#[tauri::command]
fn cloud_get_ws_url(state: State<'_, AppState>) -> Option<String> {
    state.cloud.get_ws_url()
}

#[tauri::command]
async fn cloud_sync_bili_credentials(state: State<'_, AppState>) -> CmdResult<AuthState> {
    state
        .cloud
        .sync_bili_credentials_bidirectional(&state.core)
        .await
}

#[tauri::command]
async fn cloud_push_bili_credentials(state: State<'_, AppState>) -> CmdResult<AuthState> {
    state
        .cloud
        .push_bili_credentials_from_local(&state.core)
        .await
}

#[tauri::command]
async fn cloud_pull_bili_credentials(state: State<'_, AppState>) -> CmdResult<AuthState> {
    state
        .cloud
        .pull_bili_credentials_to_local(&state.core)
        .await
}

#[tauri::command]
fn apply_synced_settings_local(
    state: State<'_, AppState>,
    settings: AppSettings,
) -> CmdResult<AppSettings> {
    state
        .core
        .apply_synced_settings_local(&settings)
        .map_err(map_err)
}

// ---- Local Desktop Admin & AI Config IPC Commands ----

#[tauri::command]
fn admin_ai_overview(state: State<'_, AppState>) -> CmdResult<AiAdminOverview> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.get_overview().map_err(map_err)
}

#[tauri::command]
fn admin_ai_update_config(
    state: State<'_, AppState>,
    config: AiGlobalConfig,
) -> CmdResult<AiGlobalConfig> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.update_global_config(config).map_err(map_err)
}

#[tauri::command]
fn admin_ai_upsert_provider(
    state: State<'_, AppState>,
    provider: AiProviderUpsert,
) -> CmdResult<AiProviderConfig> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.upsert_provider(provider).map_err(map_err)
}

#[tauri::command]
fn admin_ai_delete_provider(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.delete_provider(&id).map_err(map_err)
}

#[tauri::command]
async fn admin_ai_test_provider(
    state: State<'_, AppState>,
    req: AiProviderTestRequest,
) -> CmdResult<AiTestResult> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    Ok(ai.test_provider(req).await)
}

#[tauri::command]
fn admin_ai_update_route(
    state: State<'_, AppState>,
    task: AiTaskKind,
    patch: AiTaskRoutePatch,
) -> CmdResult<AiTaskRouteConfig> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.update_task_route(task, patch).map_err(map_err)
}

#[tauri::command]
fn admin_ai_list_logs(
    state: State<'_, AppState>,
    task: Option<AiTaskKind>,
    limit: Option<usize>,
) -> CmdResult<Vec<AiCallLogEntry>> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.list_call_logs(task, limit.unwrap_or(50))
        .map_err(map_err)
}

#[tauri::command]
fn admin_ai_clear_cache(
    state: State<'_, AppState>,
    task: Option<AiTaskKind>,
) -> CmdResult<u64> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.clear_cache(task).map_err(map_err)
}

#[tauri::command]
fn admin_ai_reset_circuit_breaker(state: State<'_, AppState>) -> CmdResult<()> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    ai.reset_circuit_breaker();
    Ok(())
}

#[tauri::command]
async fn admin_ai_playground(
    state: State<'_, AppState>,
    req: AiPlaygroundRequest,
) -> CmdResult<AiPlaygroundResponse> {
    let ai = state
        .core
        .ai_service()
        .ok_or_else(|| "本地 AI 服务未初始化".to_string())?;
    Ok(ai.playground_run(req).await)
}

#[tauri::command]
fn admin_get_system_config(state: State<'_, AppState>) -> CmdResult<AdminSystemConfig> {
    let ai_cfg = state
        .core
        .ai_service()
        .and_then(|a| a.get_global_config().ok())
        .unwrap_or_default();
    Ok(AdminSystemConfig {
        registration_mode: "closed".into(),
        site_notice: String::new(),
        ai_enabled: ai_cfg.enabled,
        allow_member_ai_assist: ai_cfg.allow_member_ai_assist,
        server_version: env!("CARGO_PKG_VERSION").to_string(),
        auth_mode: "none".into(),
        user_count: 1,
    })
}

#[tauri::command]
fn admin_update_system_config(
    state: State<'_, AppState>,
    patch: AdminSystemConfigPatch,
) -> CmdResult<AdminSystemConfig> {
    if let Some(ai) = state.core.ai_service() {
        if patch.ai_enabled.is_some() || patch.allow_member_ai_assist.is_some() {
            let mut cfg = ai.get_global_config().map_err(map_err)?;
            if let Some(en) = patch.ai_enabled {
                cfg.enabled = en;
            }
            if let Some(allow) = patch.allow_member_ai_assist {
                cfg.allow_member_ai_assist = allow;
            }
            ai.update_global_config(cfg).map_err(map_err)?;
        }
    }
    admin_get_system_config(state)
}

fn main() {
    tracing_subscriber::fmt::init();

    std::panic::set_hook(Box::new(|info| {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let _ = std::fs::write(dir.join("lemusic_crash.log"), format!("{info}\n"));
            }
        }
        eprintln!("{info}");
    }));

    let (adapters, win_media) = create_windows_adapters();
    let core = LeMusicCore::new(adapters).expect("无法初始化 LeMusicCore");
    let cloud = Arc::new(CloudBridge::new());

    // Automatically forward desktop local playback telemetry to cloud when connected
    let cloud_for_hook = Arc::clone(&cloud);
    core.set_play_event_hook(Some(Arc::new(move |report| {
        cloud_for_hook.spawn_forward_playback_report(report);
    })));

    let core_setup = Arc::clone(&core);

    tauri::Builder::default()
        .manage(AppState {
            core: Arc::clone(&core),
            lan: Mutex::new(LanServerState {
                handle: None,
                bind_addr: "0.0.0.0:19730".into(),
                urls: vec![],
                auth_required: false,
            }),
            cloud,
        })
        .setup(move |app| {
            core_setup.register_sink(Arc::new(TauriEventSink {
                app: app.handle().clone(),
            }));
            let core_bg = Arc::clone(&core_setup);
            tauri::async_runtime::spawn(async move {
                core_bg.start_background_tasks();
            });

            if let Some(main_win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                if let Ok(hwnd) = main_win.hwnd() {
                    win_media.attach_hwnd(hwnd.0 as *mut std::ffi::c_void);
                }

                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }

            let show_item =
                MenuItem::with_id(app, "show", "显示 LeMusic 主界面", true, None::<&str>)?;
            let toggle_play =
                MenuItem::with_id(app, "toggle_play", "播放 / 暂停", true, None::<&str>)?;
            let next_item = MenuItem::with_id(app, "next", "下一首", true, None::<&str>)?;
            let lyric_item =
                MenuItem::with_id(app, "lyric", "显示 / 隐藏桌面歌词", true, None::<&str>)?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 LeMusic", true, None::<&str>)?;
            let menu = Menu::with_items(
                app,
                &[&show_item, &toggle_play, &next_item, &lyric_item, &quit_item],
            )?;

            let core_tray = Arc::clone(&core_setup);
            let mut tray_builder = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("LeMusic - B站高音质智能音乐播放器");
            if let Some(icon) = app.default_window_icon() {
                tray_builder = tray_builder.icon(icon.clone());
            }

            tray_builder
                .on_menu_event(move |app, ev| match ev.id.as_ref() {
                    "show" => {
                        if let Some(w) = app.get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                    "toggle_play" => {
                        let c = Arc::clone(&core_tray);
                        tauri::async_runtime::spawn(async move {
                            let _ = c.execute(AppCommand::TogglePlayPause).await;
                        });
                    }
                    "next" => {
                        let c = Arc::clone(&core_tray);
                        tauri::async_runtime::spawn(async move {
                            let _ = c.execute(AppCommand::NextTrack).await;
                        });
                    }
                    "lyric" => {
                        let _ = toggle_desktop_lyric(app.clone());
                    }
                    "quit" => {
                        app.exit(0);
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = event
                    {
                        if let Some(w) = tray.app_handle().get_webview_window("main") {
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    }
                })
                .build(app)?;

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            dispatch_command,
            get_snapshot,
            get_auth_state,
            start_qr_login,
            poll_qr_login,
            list_bili_favs,
            search_or_parse,
            search_music,
            search_suggest,
            resolve_search_source,
            pin_search_source,
            expand_video_tracks,
            get_daily_recommendations,
            next_fm_tracks,
            get_music_ranking,
            get_playlists,
            get_playlist_detail,
            get_track,
            get_recent_tracks,
            get_taste_summary,
            list_recommendation_feedback,
            list_import_jobs,
            list_import_job_items,
            list_audio_devices,
            get_settings,
            get_cache_stats,
            export_backup_json,
            prepare_track_audio,
            report_playback_event,
            get_lan_server_status,
            start_lan_server,
            stop_lan_server,
            toggle_desktop_lyric,
            set_lyric_click_through,
            open_external_url,
            cloud_get_status,
            cloud_probe_server,
            cloud_login,
            cloud_setup_admin,
            cloud_register,
            cloud_disconnect,
            cloud_request,
            cloud_get_ws_url,
            cloud_sync_bili_credentials,
            cloud_push_bili_credentials,
            cloud_pull_bili_credentials,
            apply_synced_settings_local,
            admin_ai_overview,
            admin_ai_update_config,
            admin_ai_upsert_provider,
            admin_ai_delete_provider,
            admin_ai_test_provider,
            admin_ai_update_route,
            admin_ai_list_logs,
            admin_ai_clear_cache,
            admin_ai_reset_circuit_breaker,
            admin_ai_playground,
            admin_get_system_config,
            admin_update_system_config,
        ])
        .run(tauri::generate_context!())
        .expect("启动 LeMusic 桌面端失败");
}
