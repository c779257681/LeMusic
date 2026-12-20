use std::ffi::c_void;
use std::sync::Arc;
use std::time::Duration;

use lemusic_domain::{MediaKeyAction, PlaybackStatus, SystemMediaBridge};
use parking_lot::Mutex;
use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};

/// Windows SMTC (System Media Transport Controls) bridge for media keys, lock screen & volume overlay
pub struct WindowsMediaBridge {
    controls: Mutex<Option<MediaControls>>,
    handler: Arc<Mutex<Option<Arc<dyn Fn(MediaKeyAction) + Send + Sync>>>>,
}

// SAFETY: Access to MediaControls is strictly serialized behind Mutex
unsafe impl Send for WindowsMediaBridge {}
unsafe impl Sync for WindowsMediaBridge {}

impl Default for WindowsMediaBridge {
    fn default() -> Self {
        Self {
            controls: Mutex::new(None),
            handler: Arc::new(Mutex::new(None)),
        }
    }
}

impl WindowsMediaBridge {
    /// Attach main window HWND once Tauri creates the window so Windows SMTC activates natively
    pub fn attach_hwnd(&self, hwnd: *mut c_void) {
        let config = PlatformConfig {
            dbus_name: "lemusic",
            display_name: "LeMusic",
            hwnd: Some(hwnd),
        };
        match MediaControls::new(config) {
            Ok(mut mc) => {
                let handler_slot = Arc::clone(&self.handler);
                let _ = mc.attach(move |ev: MediaControlEvent| {
                    let action = match ev {
                        MediaControlEvent::Play => Some(MediaKeyAction::Play),
                        MediaControlEvent::Pause => Some(MediaKeyAction::Pause),
                        MediaControlEvent::Toggle => Some(MediaKeyAction::TogglePlayPause),
                        MediaControlEvent::Next => Some(MediaKeyAction::Next),
                        MediaControlEvent::Previous => Some(MediaKeyAction::Previous),
                        MediaControlEvent::Stop => Some(MediaKeyAction::Stop),
                        _ => None,
                    };
                    let cb = handler_slot.lock().clone();
                    if let (Some(act), Some(cb)) = (action, cb) {
                        cb(act);
                    }
                });
                *self.controls.lock() = Some(mc);
            }
            Err(e) => {
                tracing::warn!("初始化 Windows SMTC 失败（不影响核心播放）: {e:?}");
            }
        }
    }
}

impl SystemMediaBridge for WindowsMediaBridge {
    fn update_metadata(
        &self,
        title: &str,
        artist: &str,
        album: Option<&str>,
        cover_url: Option<&str>,
    ) {
        if let Some(mc) = self.controls.lock().as_mut() {
            let _ = mc.set_metadata(MediaMetadata {
                title: Some(title),
                artist: Some(artist),
                album,
                cover_url,
                duration: None,
            });
        }
    }

    fn update_playback(&self, status: PlaybackStatus, position_ms: u64, _duration_ms: u64) {
        if let Some(mc) = self.controls.lock().as_mut() {
            let progress = Some(MediaPosition(Duration::from_millis(position_ms)));
            let pb = match status {
                PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                PlaybackStatus::Paused => MediaPlayback::Paused { progress },
                PlaybackStatus::Stopped | PlaybackStatus::Loading => MediaPlayback::Stopped,
            };
            let _ = mc.set_playback(pb);
        }
    }

    fn on_media_command(&self, handler: Arc<dyn Fn(MediaKeyAction) + Send + Sync>) {
        *self.handler.lock() = Some(handler);
    }
}
