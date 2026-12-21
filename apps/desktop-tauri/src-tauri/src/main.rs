#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AppCommand, AppSettings, AudioDeviceInfo, AuthState, BiliFavFolder, CacheStats, CoreEvent,
    EventSink, ImportJob, ImportJobItem, PlayerSnapshot, Playlist, PlaylistDetail,
    QrLoginPollResult, QrLoginSession, RecommendationFeedbackEntry, RecommendationItem,
    TasteProfileSummary, Track,
};
use lemusic_platform_win::create_windows_adapters;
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

struct AppState {
    core: Arc<LeMusicCore>,
}

type CmdResult<T> = Result<T, String>;

fn map_err(e: impl std::fmt::Display) -> String {
    e.to_string()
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

fn main() {
    tracing_subscriber::fmt::init();

    // Write unexpected release panics to local crash.log for easy diagnosis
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

    let core_setup = Arc::clone(&core);

    tauri::Builder::default()
        .manage(AppState {
            core: Arc::clone(&core),
        })
        .setup(move |app| {
            // 1. Register Tauri event sink & start core background tasks INSIDE Tauri's Tokio runtime
            core_setup.register_sink(Arc::new(TauriEventSink {
                app: app.handle().clone(),
            }));
            let core_bg = Arc::clone(&core_setup);
            tauri::async_runtime::spawn(async move {
                core_bg.start_background_tasks();
            });

            // 2. Attach main window HWND to Windows SMTC
            if let Some(main_win) = app.get_webview_window("main") {
                #[cfg(target_os = "windows")]
                if let Ok(hwnd) = main_win.hwnd() {
                    win_media.attach_hwnd(hwnd.0 as *mut std::ffi::c_void);
                }

                // Minimize to tray instead of quitting when user clicks X
                let win_clone = main_win.clone();
                main_win.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = win_clone.hide();
                    }
                });
            }

            // 3. System Tray Menu (QQ Music desktop style)
            let show_item = MenuItem::with_id(app, "show", "显示 LeMusic 主界面", true, None::<&str>)?;
            let toggle_play = MenuItem::with_id(app, "toggle_play", "播放 / 暂停", true, None::<&str>)?;
            let next_item = MenuItem::with_id(app, "next", "下一首", true, None::<&str>)?;
            let lyric_item = MenuItem::with_id(app, "lyric", "显示 / 隐藏桌面歌词", true, None::<&str>)?;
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
            get_daily_recommendations,
            get_music_ranking,
            get_playlists,
            get_playlist_detail,
            get_recent_tracks,
            get_taste_summary,
            list_recommendation_feedback,
            list_import_jobs,
            list_import_job_items,
            list_audio_devices,
            get_settings,
            get_cache_stats,
            export_backup_json,
            toggle_desktop_lyric,
            set_lyric_click_through,
            open_external_url,
        ])
        .run(tauri::generate_context!())
        .expect("启动 LeMusic 桌面端失败");
}
