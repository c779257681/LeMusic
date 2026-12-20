use std::path::PathBuf;

use lemusic_domain::PathProvider;

/// Single-exe portable-aware Windows path provider:
/// If a `portable` file or `LeMusic_Data` directory exists next to LeMusic.exe, runs fully portable;
/// otherwise stores cleanly under `%LOCALAPPDATA%\LeMusic` with zero registry pollution.
pub struct WindowsPathProvider {
    data_dir: PathBuf,
    portable: bool,
}

impl Default for WindowsPathProvider {
    fn default() -> Self {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let marker = dir.join("portable");
                let portable_dir = dir.join("LeMusic_Data");
                if marker.exists() || portable_dir.exists() {
                    return Self {
                        data_dir: portable_dir,
                        portable: true,
                    };
                }
            }
        }
        let base = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LeMusic");
        Self {
            data_dir: base,
            portable: false,
        }
    }
}

impl PathProvider for WindowsPathProvider {
    fn data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }

    fn cache_dir(&self) -> PathBuf {
        self.data_dir.join("audio_cache")
    }

    fn db_path(&self) -> PathBuf {
        self.data_dir.join("lemusic.db")
    }

    fn is_portable(&self) -> bool {
        self.portable
    }
}
