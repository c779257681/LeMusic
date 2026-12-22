use serde::{Deserialize, Serialize};

/// Supported AI-assisted decision tasks (all follow "rules first, AI fallback" policy).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiTaskKind {
    /// Clean ambiguous Bilibili video titles into `{ title, artist, album, version_tags }`.
    TitleParse,
    /// Rerank top-5 Bilibili candidates when rule scores are low or close.
    MatchRerank,
    /// Verify and select the best candidate lyrics when rule matching is uncertain.
    LyricsVerify,
    /// Interpret natural-language search queries (mood / scene / vague memory) into keywords & tags.
    QueryRewrite,
    /// Extract semantic mood/genre/scene tags aligned with the recommender's canonical taxonomy.
    TagExtract,
}

impl AiTaskKind {
    pub const ALL: [AiTaskKind; 5] = [
        AiTaskKind::TitleParse,
        AiTaskKind::MatchRerank,
        AiTaskKind::LyricsVerify,
        AiTaskKind::QueryRewrite,
        AiTaskKind::TagExtract,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::TitleParse => "title_parse",
            Self::MatchRerank => "match_rerank",
            Self::LyricsVerify => "lyrics_verify",
            Self::QueryRewrite => "query_rewrite",
            Self::TagExtract => "tag_extract",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "title_parse" => Some(Self::TitleParse),
            "match_rerank" => Some(Self::MatchRerank),
            "lyrics_verify" => Some(Self::LyricsVerify),
            "query_rewrite" => Some(Self::QueryRewrite),
            "tag_extract" => Some(Self::TagExtract),
            _ => None,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::TitleParse => "B 站标题智能解析",
            Self::MatchRerank => "歌单与音源 Top5 重排",
            Self::LyricsVerify => "歌词候选核验纠偏",
            Self::QueryRewrite => "自然语言搜索改写",
            Self::TagExtract => "语义情绪与风格打标",
        }
    }
}

/// Public view of an AI model provider (NEVER includes plaintext API key).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderConfig {
    pub id: String,
    pub name: String,
    /// Preset identifier: "deepseek" | "openai" | "qwen" | "moonshot" | "zhipu" | "ollama" | "custom"
    pub preset: String,
    pub base_url: String,
    pub default_model: String,
    pub timeout_secs: u64,
    pub enabled: bool,
    /// Masked API key for UI display (e.g. "sk-****abcd"), empty when unset.
    pub api_key_masked: String,
    /// Whether any usable API key is available (from env or encrypted DB).
    pub has_api_key: bool,
    /// Where the active key comes from: "env" | "db" | "none"
    pub api_key_source: String,
    /// Optional environment variable name that overrides DB-stored API key (e.g. "LEMUSIC_DEEPSEEK_KEY").
    pub env_var_name: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// Admin create / update payload for a provider.
/// When updating an existing provider, leaving `api_key` as `None` or empty string preserves the stored encrypted key.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderUpsert {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default = "default_preset")]
    pub preset: String,
    pub base_url: String,
    #[serde(default)]
    pub api_key: Option<String>,
    /// Explicitly clear the DB-stored API key when set to true.
    #[serde(default)]
    pub clear_api_key: bool,
    pub default_model: String,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub env_var_name: Option<String>,
}

fn default_preset() -> String {
    "custom".to_string()
}

fn default_timeout_secs() -> u64 {
    20
}

fn default_true() -> bool {
    true
}

/// Ad-hoc provider test request (can test either a saved `provider_id` or unsaved form values).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiProviderTestRequest {
    #[serde(default)]
    pub provider_id: Option<String>,
    #[serde(default)]
    pub base_url: Option<String>,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    #[serde(default)]
    pub env_var_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTestResult {
    pub ok: bool,
    pub latency_ms: u64,
    pub model: String,
    pub reply_preview: String,
    pub error: Option<String>,
}

/// Per-task model routing, triggering thresholds, and optional custom system prompt.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTaskRouteConfig {
    pub task: AiTaskKind,
    pub enabled: bool,
    pub provider_id: Option<String>,
    pub model_override: Option<String>,
    pub temperature: f32,
    pub timeout_secs: Option<u64>,
    /// Rule confidence below this threshold (0.0..=1.0) triggers AI fallback.
    pub confidence_threshold: f32,
    /// Top1-Top2 score gap below this threshold triggers AI rerank / verification.
    pub score_gap_threshold: f32,
    /// Optional admin custom system prompt overriding the built-in prompt.
    pub custom_prompt: Option<String>,
    /// Read-only built-in default prompt (for reference / one-click reset in UI).
    #[serde(default)]
    pub default_prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTaskRoutePatch {
    pub enabled: bool,
    pub provider_id: Option<String>,
    pub model_override: Option<String>,
    pub temperature: f32,
    pub timeout_secs: Option<u64>,
    pub confidence_threshold: f32,
    pub score_gap_threshold: f32,
    pub custom_prompt: Option<String>,
}

/// Global AI governance: master kill switch, daily quota, concurrency, circuit breaker & cache TTL.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiGlobalConfig {
    /// Master switch. Disabled by default until admin configures a key and turns it on.
    pub enabled: bool,
    /// Max non-cached LLM calls per local calendar day.
    pub daily_limit: u32,
    /// Max in-flight LLM requests at any time.
    pub max_concurrency: u32,
    /// Consecutive failures before opening circuit breaker.
    pub circuit_breaker_threshold: u32,
    /// Cooldown seconds while circuit breaker is open.
    pub circuit_breaker_cooldown_secs: u64,
    /// Cache TTL in hours.
    pub cache_ttl_hours: u64,
    /// Whether regular members (non-admin) may trigger server-side AI assistance.
    #[serde(default = "default_true")]
    pub allow_member_ai_assist: bool,
}

impl Default for AiGlobalConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            daily_limit: 500,
            max_concurrency: 3,
            circuit_breaker_threshold: 5,
            circuit_breaker_cooldown_secs: 300,
            cache_ttl_hours: 720,
            allow_member_ai_assist: true,
        }
    }
}

/// Live AI usage & health telemetry for the Admin Console.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiUsageStats {
    pub today_calls: u32,
    pub today_success: u32,
    pub today_failed: u32,
    pub today_cache_hits: u32,
    pub today_prompt_tokens: u64,
    pub today_completion_tokens: u64,
    pub total_cache_entries: u64,
    pub cache_hit_rate: f32,
    pub circuit_open: bool,
    pub circuit_open_until: Option<i64>,
    pub consecutive_failures: u32,
    pub daily_limit: u32,
}

/// Individual AI invocation audit record (for debugging & prompt tuning).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiCallLogEntry {
    pub id: i64,
    pub task: AiTaskKind,
    pub provider_name: String,
    pub model: String,
    /// "ok" | "cache_hit" | "error" | "fallback" | "rate_limited" | "circuit_open"
    pub status: String,
    pub latency_ms: u64,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub input_preview: String,
    pub output_preview: String,
    pub error_message: Option<String>,
    pub created_at: i64,
}

/// Bundled Admin AI dashboard payload returned by `GET /api/v1/admin/ai/overview`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiAdminOverview {
    pub config: AiGlobalConfig,
    pub providers: Vec<AiProviderConfig>,
    pub routes: Vec<AiTaskRouteConfig>,
    pub stats: AiUsageStats,
}

/// Admin playground dry-run request & response (test any task directly from the Admin UI).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiPlaygroundRequest {
    pub task: AiTaskKind,
    pub input: String,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub extra: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiPlaygroundResponse {
    pub ok: bool,
    pub latency_ms: u64,
    pub cached: bool,
    pub result_json: serde_json::Value,
    pub error: Option<String>,
}

/// Search response metadata when natural-language query rewrite assisted a search.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiQueryRewriteInfo {
    pub original_query: String,
    pub effective_query: String,
    pub artist_hint: Option<String>,
    pub song_hint: Option<String>,
    pub tags: Vec<String>,
    pub reason: String,
}

/// Editable global server system configuration managed in the Admin Console.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminSystemConfig {
    /// "invite_only" | "open" | "closed"
    pub registration_mode: String,
    /// Optional site-wide banner/notice text shown to users.
    #[serde(default)]
    pub site_notice: String,
    /// Whether AI assistant master switch is currently enabled.
    #[serde(default)]
    pub ai_enabled: bool,
    /// Whether non-admin members can trigger AI assistance.
    #[serde(default = "default_true")]
    pub allow_member_ai_assist: bool,
    /// Read-only runtime metadata for admin diagnostics.
    #[serde(default)]
    pub server_version: String,
    #[serde(default)]
    pub auth_mode: String,
    #[serde(default)]
    pub user_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminSystemConfigPatch {
    #[serde(default)]
    pub registration_mode: Option<String>,
    #[serde(default)]
    pub site_notice: Option<String>,
    #[serde(default)]
    pub ai_enabled: Option<bool>,
    #[serde(default)]
    pub allow_member_ai_assist: Option<bool>,
}
