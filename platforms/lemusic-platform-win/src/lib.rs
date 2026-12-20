pub mod audio;
pub mod media;
pub mod paths;
pub mod secret;

use std::sync::Arc;

use lemusic_domain::PlatformAdapters;

pub use audio::WindowsWasapiBackend;
pub use media::WindowsMediaBridge;
pub use paths::WindowsPathProvider;
pub use secret::WindowsCredentialStore;

/// Build complete Windows PlatformAdapters + return WindowsMediaBridge handle for HWND attachment
pub fn create_windows_adapters() -> (PlatformAdapters, Arc<WindowsMediaBridge>) {
    let media_bridge = Arc::new(WindowsMediaBridge::default());
    let adapters = PlatformAdapters {
        audio_output: Arc::new(WindowsWasapiBackend),
        secret_store: Arc::new(WindowsCredentialStore),
        media_bridge: Arc::clone(&media_bridge) as Arc<dyn lemusic_domain::SystemMediaBridge>,
        paths: Arc::new(WindowsPathProvider::default()),
    };
    (adapters, media_bridge)
}
