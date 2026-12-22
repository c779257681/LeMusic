use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QualityTier {
    HiRes,      // 30251 FLAC (大会员)
    Dolby,      // 30250 Dolby Atmos (大会员)
    High192k,   // 30280 192K AAC (普通登录)
    Medium132k, // 30232 132K AAC (游客/登录)
    Low64k,     // 30216 64K AAC (保底)
    Local,      // 本地音频文件
}

impl QualityTier {
    pub fn bili_id(self) -> u32 {
        match self {
            Self::HiRes => 30251,
            Self::Dolby => 30250,
            Self::High192k => 30280,
            Self::Medium132k => 30232,
            Self::Low64k => 30216,
            Self::Local => 0,
        }
    }

    pub fn from_bili_id(id: u32) -> Self {
        match id {
            30251 => Self::HiRes,
            30250 => Self::Dolby,
            30280 => Self::High192k,
            30232 => Self::Medium132k,
            _ => Self::Low64k,
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::HiRes => "Hi-Res",
            Self::Dolby => "Dolby",
            Self::High192k => "HQ",
            Self::Medium132k => "标准",
            Self::Low64k => "流畅",
            Self::Local => "本地",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum QualityPreference {
    #[default]
    AutoHighest,
    HiResFirst,
    Balanced192k,
    DataSaver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisStatus {
    #[default]
    Pending,
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisMethod {
    Chapter,
    Description,
    Comment,
    AcousticAi,
    OnnxAi,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaSource {
    pub id: String,
    pub source_type: String, // "bilibili" | "local"
    pub bvid: Option<String>,
    pub cid: Option<u64>,
    pub part_index: u32,
    pub origin_title: String,
    pub uploader: String,
    pub uploader_mid: Option<u64>,
    pub bili_tid: Option<u32>,
    pub tags: Vec<String>,
    pub cover_url: String,
    pub total_dur_ms: u64,
    pub analysis_status: AnalysisStatus,
    pub analysis_method: Option<AnalysisMethod>,
    pub is_invalid: bool,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: String,
    pub source_id: String,
    pub bvid: Option<String>,
    pub cid: Option<u64>,
    pub part_index: u32,
    pub title: String,
    pub origin_title: String,
    pub artist: String,
    pub album: Option<String>,
    pub cover_url: String,
    pub total_dur_ms: u64,
    pub trim_start_ms: u64,
    pub trim_end_ms: u64,
    pub loudness_lufs: Option<f64>,
    pub chromaprint: Option<String>,
    pub audio_embedding: Option<Vec<f32>>,
    pub lyric_content: Option<String>,
    pub lyric_offset_ms: i64,
    pub analysis_status: AnalysisStatus,
    pub analysis_method: Option<AnalysisMethod>,
    pub quality_tier: Option<QualityTier>,
    pub is_user_edited: bool,
    pub is_liked: bool,
    pub is_invalid: bool,
    pub created_at: i64,
}

impl Track {
    pub fn effective_duration_ms(&self) -> u64 {
        self.trim_end_ms.saturating_sub(self.trim_start_ms).max(1)
    }

    pub fn is_trimmed(&self) -> bool {
        self.trim_start_ms > 1500
            || (self.total_dur_ms > 0 && self.total_dur_ms.saturating_sub(self.trim_end_ms) > 1500)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MusicSegment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub confidence: f32,
    pub suggested_title: Option<String>,
    pub method: AnalysisMethod,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecognitionResult {
    pub source_id: String,
    pub method: AnalysisMethod,
    pub segments: Vec<MusicSegment>,
    pub cleaned_title: String,
    pub cleaned_artist: String,
    pub album: Option<String>,
    pub chromaprint: Option<String>,
    pub audio_embedding: Option<Vec<f32>>,
    pub loudness_lufs: Option<f64>,
    pub lyric_content: Option<String>,
    pub waveform_peaks: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    pub description: String,
    pub cover_url: String,
    pub origin_type: String, // "local" | "bili_fav" | "bili_season" | "imported" | "liked"
    pub origin_ref: Option<String>,
    pub track_count: usize,
    pub sort_order: i32,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayEventType {
    Complete,
    Skip,
    Like,
    Dislike,
    SearchPlay,
    Repeat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayEvent {
    pub track_id: String,
    pub played_at: i64,
    pub hour_of_day: u8,
    pub listen_ms: u64,
    pub completion_rate: f32,
    pub event_type: PlayEventType,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendationItem {
    pub track: Track,
    pub score: f32,
    pub reason: String,
    pub source_tag: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RecommendationFeedbackEntry {
    pub track_id: String,
    pub action: String,
    pub title: String,
    pub artist: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TasteProfileSummary {
    pub total_plays: usize,
    pub total_listen_minutes: u64,
    pub top_artists: Vec<(String, f32)>,
    pub top_tags: Vec<(String, f32)>,
    pub peak_hour: u8,
    pub liked_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliUserInfo {
    pub mid: u64,
    pub uname: String,
    pub face: String,
    pub vip_status: u8, // 0: 无, 1: 有效大会员
    pub vip_label: String,
    pub level: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AuthState {
    LoggedOut,
    LoggedIn { user: BiliUserInfo },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliCredentials {
    pub sessdata: String,
    pub bili_jct: String,
    pub dede_user_id: String,
    pub refresh_token: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QrLoginSession {
    pub qrcode_key: String,
    pub url: String,
    pub qr_svg: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum QrLoginPollResult {
    Waiting,
    Scanned,
    Expired,
    Success { user: BiliUserInfo },
    Error { message: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliVideoPart {
    pub cid: u64,
    pub page: u32,
    pub part_title: String,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliVideoInfo {
    pub bvid: String,
    pub aid: u64,
    pub title: String,
    pub desc: String,
    pub cover_url: String,
    pub uploader: String,
    pub uploader_mid: u64,
    pub tid: u32,
    pub duration_ms: u64,
    pub play_count: u64,
    pub like_count: u64,
    pub fav_count: u64,
    pub tags: Vec<String>,
    pub pages: Vec<BiliVideoPart>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliSearchCandidate {
    pub bvid: String,
    pub cid: Option<u64>,
    pub title: String,
    pub uploader: String,
    pub uploader_mid: u64,
    pub cover_url: String,
    pub duration_ms: u64,
    pub play_count: u64,
    pub tid: u32,
    pub match_score: f32,
    pub score_reason: String,
}

impl BiliSearchCandidate {
    pub fn is_preferred_label(&self) -> bool {
        let name = self.uploader.trim();
        // Prefer stable IDs when available. Never infer the uploader from the video title.
        const LABELS: &[(u64, &str)] = &[
            (486906719, "索尼音乐中国"),
            (1745584728, "杰威尔音乐"),
            (1736485735, "相信音乐"),
        ];
        LABELS.iter().any(|&(mid, label)| {
            self.uploader_mid == mid || (self.uploader_mid == 0 && name == label)
        }) || matches!(name, "环球音乐中国" | "华纳音乐国际" | "华研国际音乐" | "滚石唱片")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BiliFavFolder {
    pub id: u64,
    pub title: String,
    pub media_count: u32,
    pub cover_url: String,
    pub is_private: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedAudioStream {
    pub url: String,
    pub backup_urls: Vec<String>,
    pub quality: QualityTier,
    pub bandwidth: u64,
    pub codecs: String,
    pub mime_type: String,
    pub available_qualities: Vec<QualityTier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportMatchStatus {
    Pending,
    AutoOk,
    Review,
    Failed,
    SearchError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportPreference {
    pub allow_covers: bool,
    pub prefer_official: bool,
    pub auto_accept_score: f32,
}

impl Default for ImportPreference {
    fn default() -> Self {
        Self {
            allow_covers: false,
            prefer_official: true,
            auto_accept_score: 75.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportTrackInput {
    pub raw_title: String,
    pub raw_artist: String,
    pub raw_album: Option<String>,
    pub raw_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportJob {
    pub id: String,
    pub platform: String,
    pub target_playlist_id: String,
    pub target_playlist_name: String,
    pub total_count: usize,
    pub processed_count: usize,
    pub auto_ok_count: usize,
    pub review_count: usize,
    pub failed_count: usize,
    pub status: String, // "running" | "paused" | "completed"
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportJobItem {
    pub id: i64,
    pub job_id: String,
    pub raw_title: String,
    pub raw_artist: String,
    pub raw_duration_ms: Option<u64>,
    pub match_status: ImportMatchStatus,
    pub match_score: f32,
    pub selected_bvid: Option<String>,
    pub candidates: Vec<BiliSearchCandidate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RepeatMode {
    #[default]
    ListLoop,
    SingleLoop,
    Shuffle,
    Sequential,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackStatus {
    #[default]
    Stopped,
    Loading,
    Playing,
    Paused,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AudioOutputMode {
    #[default]
    Shared,
    Exclusive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EqSettings {
    pub enabled: bool,
    pub preset_name: String,
    /// 10 bands: 31, 62, 125, 250, 500, 1k, 2k, 4k, 8k, 16k Hz (-12.0 ~ +12.0 dB)
    pub gains_db: [f32; 10],
}

impl Default for EqSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            preset_name: "默认平坦".to_string(),
            gains_db: [0.0; 10],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerSnapshot {
    pub status: PlaybackStatus,
    pub current_track: Option<Track>,
    pub queue: Vec<Track>,
    pub current_index: Option<usize>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub speed: f32,
    pub repeat_mode: RepeatMode,
    pub active_quality: Option<QualityTier>,
    pub available_qualities: Vec<QualityTier>,
    pub loudness_norm_enabled: bool,
    pub auto_trim_enabled: bool,
    pub crossfade_ms: u32,
    pub eq: EqSettings,
    pub waveform_peaks: Vec<f32>,
    pub current_lyric_line: Option<String>,
}

fn default_catalog_search() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub quality_preference: QualityPreference,
    pub loudness_norm_enabled: bool,
    pub auto_trim_enabled: bool,
    pub auto_recognize_on_play: bool,
    pub crossfade_ms: u32,
    pub max_cache_mb: u64,
    pub output_mode: AudioOutputMode,
    pub output_device: Option<String>,
    pub theme_mode: String, // "light" | "dark" | "system"
    pub accent_color: String,
    pub eq: EqSettings,
    pub byok_audd_token: Option<String>,
    #[serde(default = "default_catalog_search")]
    pub use_catalog_search: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            quality_preference: QualityPreference::AutoHighest,
            loudness_norm_enabled: true,
            auto_trim_enabled: true,
            auto_recognize_on_play: true,
            crossfade_ms: 800,
            max_cache_mb: 4096,
            output_mode: AudioOutputMode::Shared,
            output_device: None,
            theme_mode: "light".to_string(),
            accent_color: "#1ECE9A".to_string(),
            eq: EqSettings::default(),
            byok_audd_token: None,
            use_catalog_search: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheStats {
    pub entry_count: usize,
    pub total_bytes: u64,
    pub max_bytes: u64,
    pub cache_dir: String,
    pub is_portable: bool,
}

/// Prepared audio stream descriptor for Web / remote clients (HTTP 206 Range playback)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreparedAudioTrack {
    pub track: Track,
    pub cache_key: String,
    pub stream_url: String,
    pub mime_type: String,
    pub quality: QualityTier,
    pub available_qualities: Vec<QualityTier>,
    pub total_bytes: u64,
    pub waveform_peaks: Vec<f32>,
}

/// Playback telemetry reported by independent Web / mobile players back to Core SQLite
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaybackReport {
    pub track: Track,
    pub listen_ms: u64,
    pub completion_rate: f32,
    pub event_type: PlayEventType,
}

/// User account role in multi-user server deployments
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserRole {
    Admin,
    Member,
}

/// Public profile for a LeMusic Web Server account (never includes password hashes)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfile {
    pub id: String,
    pub username: String,
    pub display_name: String,
    pub role: UserRole,
    pub created_at: i64,
    pub last_login_at: Option<i64>,
    pub disabled: bool,
}

/// Invite code metadata managed by server administrators
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InviteCodeInfo {
    pub code: String,
    pub note: String,
    pub created_by: String,
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub max_uses: u32,
    pub used_count: u32,
    pub revoked: bool,
}

/// Gateway health and capability discovery response
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerHealth {
    pub ok: bool,
    pub version: String,
    pub mode: String, // "server" | "desktop-host"
    pub remote_control_enabled: bool,
    pub auth_required: bool,
    pub authenticated: bool,
    #[serde(default)]
    pub auth_mode: String, // "accounts" | "password" | "none"
    #[serde(default)]
    pub needs_setup: bool,
    #[serde(default)]
    pub setup_requires_password: bool,
    #[serde(default)]
    pub registration_mode: String, // "invite_only" | "open" | "closed"
    #[serde(default)]
    pub current_user: Option<UserProfile>,
    #[serde(default)]
    pub ai_enabled: bool,
    #[serde(default)]
    pub site_notice: Option<String>,
}

/// Status of optional Desktop-embedded LAN Web Companion server
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LanServerStatus {
    pub running: bool,
    pub bind_addr: String,
    pub urls: Vec<String>,
    pub auth_required: bool,
}

/// Desktop client connection status to a shared LeMusic Web Server account
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudConnectionStatus {
    pub connected: bool,
    pub server_url: Option<String>,
    pub user: Option<UserProfile>,
    pub health: Option<ServerHealth>,
}
