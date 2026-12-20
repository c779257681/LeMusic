use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;

use crate::error::DomainResult;
use crate::models::{AudioDeviceInfo, AudioOutputMode, BiliCredentials, PlaybackStatus};
use crate::protocol::CoreEvent;

/// Platform Port 1: OS-specific audio output stream (Windows WASAPI / macOS CoreAudio / Android Oboe)
pub trait AudioOutputBackend: Send + Sync {
    fn list_devices(&self) -> DomainResult<Vec<AudioDeviceInfo>>;

    fn start_stream(
        &self,
        sample_rate: u32,
        channels: u16,
        mode: AudioOutputMode,
        device_name: Option<&str>,
        producer: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> DomainResult<Box<dyn AudioStreamHandle>>;
}

pub trait AudioStreamHandle: Send {
    fn play(&self) -> DomainResult<()>;
    fn pause(&self) -> DomainResult<()>;
}

/// Platform Port 2: OS-native encrypted secret store (Windows Credential Manager / Keychain / Keystore)
#[async_trait]
pub trait SecretStore: Send + Sync {
    async fn save_bili_credentials(&self, creds: &BiliCredentials) -> DomainResult<()>;
    async fn load_bili_credentials(&self) -> DomainResult<Option<BiliCredentials>>;
    async fn clear_bili_credentials(&self) -> DomainResult<()>;
    async fn save_secret(&self, key: &str, value: &str) -> DomainResult<()>;
    async fn load_secret(&self, key: &str) -> DomainResult<Option<String>>;
}

/// Platform Port 3: System media controls bridge (Windows SMTC / macOS NowPlaying / MPRIS / MediaSession)
pub trait SystemMediaBridge: Send + Sync {
    fn update_metadata(&self, title: &str, artist: &str, album: Option<&str>, cover_url: Option<&str>);
    fn update_playback(&self, status: PlaybackStatus, position_ms: u64, duration_ms: u64);
    fn on_media_command(&self, handler: Arc<dyn Fn(MediaKeyAction) + Send + Sync>);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKeyAction {
    Play,
    Pause,
    TogglePlayPause,
    Next,
    Previous,
    Stop,
}

/// Platform Port 4: Application data, cache & portable directory resolution
pub trait PathProvider: Send + Sync {
    fn data_dir(&self) -> PathBuf;
    fn cache_dir(&self) -> PathBuf;
    fn db_path(&self) -> PathBuf;
    fn is_portable(&self) -> bool;
}

/// Outbound Core -> UI event sink (decoupled from Tauri/Flutter/CLI)
pub trait EventSink: Send + Sync {
    fn emit(&self, event: CoreEvent);
}

/// Bundle of all platform adapters injected into lemusic-core at startup
pub struct PlatformAdapters {
    pub audio_output: Arc<dyn AudioOutputBackend>,
    pub secret_store: Arc<dyn SecretStore>,
    pub media_bridge: Arc<dyn SystemMediaBridge>,
    pub paths: Arc<dyn PathProvider>,
}
