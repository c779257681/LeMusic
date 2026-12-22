use serde::{Deserialize, Serialize};

use crate::models::{
    AppSettings, AuthState, EqSettings, ImportJob, ImportPreference, PlaybackStatus,
    PlayerSnapshot, QualityTier, RecognitionResult, RepeatMode, Track,
};

/// Upbound UI -> Core command protocol (serializable across Tauri IPC / UniFFI / WebSocket / CLI)
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload", rename_all = "snake_case")]
pub enum AppCommand {
    // Playback controls
    PlayTrack {
        track: Track,
        replace_queue: Option<Vec<Track>>,
    },
    PlayQueueIndex {
        index: usize,
    },
    TogglePlayPause,
    Pause,
    Resume,
    Stop,
    NextTrack,
    PrevTrack,
    Seek {
        position_ms: u64,
    },
    SetVolume {
        volume: f32,
    },
    SetSpeed {
        speed: f32,
    },
    SetRepeatMode {
        mode: RepeatMode,
    },
    SetQualityOverride {
        quality: QualityTier,
    },
    SetEq {
        eq: EqSettings,
    },
    EnqueueNext {
        track: Track,
    },
    RemoveFromQueue {
        index: usize,
    },
    ClearQueue,

    // Auto Music Recognition & Track Editing
    TriggerRecognition {
        track_id: String,
        force: bool,
    },
    UpdateTrackTrim {
        track_id: String,
        trim_start_ms: u64,
        trim_end_ms: u64,
    },
    UpdateTrackMetadata {
        track_id: String,
        title: String,
        artist: String,
        album: Option<String>,
        lyric_offset_ms: i64,
    },
    SplitTrackIntoPlaylist {
        source_track_id: String,
        playlist_name: String,
    },

    // Library & Playlists
    ToggleLike {
        track: Track,
    },
    CreatePlaylist {
        name: String,
        description: String,
    },
    DeletePlaylist {
        playlist_id: String,
    },
    AddTrackToPlaylist {
        playlist_id: String,
        track: Track,
    },
    RemoveTrackFromPlaylist {
        playlist_id: String,
        track_id: String,
    },
    ImportBiliFav {
        media_id: u64,
        title: Option<String>,
    },

    // Recommender & Feedback
    DislikeTrack {
        track_id: String,
    },
    RecommendationFeedback { track_id: String, action: String },
    PlaySearchResult { track: Track, replace_queue: Vec<Track> },
    StartPrivateFm,

    // Cross-platform Playlist Import
    StartExternalImport {
        source_input: String,
        playlist_name: Option<String>,
        preference: ImportPreference,
    },
    PauseImportJob {
        job_id: String,
    },
    ResumeImportJob {
        job_id: String,
    },
    RetryFailedImports {
        job_id: String,
        preference: ImportPreference,
    },
    SelectImportCandidate {
        item_id: i64,
        bvid: String,
    },

    // Bilibili Account & Interaction
    LogoutBili,
    LikeBiliVideo {
        bvid: String,
    },

    // Settings & Cache
    UpdateSettings {
        settings: AppSettings,
    },
    ClearAudioCache,
}

/// Downbound Core -> UI single-direction event stream
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum CoreEvent {
    PlayerSnapshot(PlayerSnapshot),
    PlaybackStatusChanged {
        status: PlaybackStatus,
    },
    ProgressTick {
        position_ms: u64,
        duration_ms: u64,
        lyric_line: Option<String>,
    },
    SpectrumFrame {
        bins: Vec<f32>,
    },
    RecognitionCompleted {
        track_id: String,
        result: RecognitionResult,
    },
    ImportJobUpdated {
        job: ImportJob,
    },
    AuthStateChanged {
        auth: AuthState,
    },
    SettingsChanged {
        settings: AppSettings,
    },
    LibraryChanged,
    Toast {
        level: String, // "info" | "success" | "warning" | "error"
        message: String,
    },
}
