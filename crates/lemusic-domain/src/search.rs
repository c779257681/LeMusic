use serde::{Deserialize, Serialize};

use crate::models::Track;

/// Single source of truth for certified record label accounts on Bilibili.
/// Entries with `mid == 0` are unverified placeholders and MUST NEVER match by MID.
pub const VERIFIED_LABELS: &[(&str, u64)] = &[
    ("索尼音乐中国", 486906719),
    ("杰威尔音乐", 1745584728),
    ("相信音乐", 1736485735),
    ("环球音乐中国", 0),
    ("华纳音乐国际", 0),
    ("华研国际音乐", 0),
    ("滚石唱片", 0),
];

/// Strictly matches a verified label MID. Zero never matches.
pub fn verified_label_by_mid(mid: u64) -> Option<&'static str> {
    if mid == 0 {
        return None;
    }
    VERIFIED_LABELS
        .iter()
        .find(|&&(_, id)| id != 0 && id == mid)
        .map(|&(name, _)| name)
}

/// Returns true if a name belongs to a known record label or typical music aggregator/repost account
/// and therefore MUST NOT be presented as a performing artist name.
pub fn is_label_or_aggregator_name(raw: &str) -> bool {
    let name = raw.trim();
    if name.is_empty() {
        return true;
    }
    if VERIFIED_LABELS.iter().any(|&(label, _)| label == name) {
        return true;
    }
    let lower = name.to_lowercase();
    const AGGREGATOR_CLUES: &[&str] = &[
        "音乐台",
        "音乐馆",
        "音乐铺",
        "音乐小铺",
        "音乐搬运",
        "音乐分享",
        "无损音乐",
        "高音质音乐",
        "发烧音频",
        "发烧音乐",
        "怀旧金曲",
        "经典金曲",
        "经典老歌",
        "华语金曲",
        "歌词分享",
        "mv合集",
        "音乐合集",
        "音乐电台",
        "音乐驿站",
        "音乐仓库",
        "音乐收藏",
        "听歌频道",
        "唱片公司",
        "官方唱片",
        "滚石移动",
        "华纳音乐",
        "环球音乐",
        "索尼音乐",
        "英皇娱乐",
        "福茂唱片",
        "太合音乐",
        "摩登天空",
        "海蝶音乐",
        "亚神音乐",
        "种子音乐",
        "相信音乐",
        "杰威尔",
        "华研国际",
        "avex",
        "sony music",
        "universal music",
        "warner music",
        "vevo",
    ];
    AGGREGATOR_CLUES.iter().any(|k| lower.contains(k))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchMode {
    #[default]
    MusicCatalog,
    BiliDirect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    #[default]
    All,
    MusicZone,
    AllZones,
    Local,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchSort {
    #[default]
    Smart,
    PlayCount,
    Latest,
    Favorites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SearchVersionFilter {
    #[default]
    All,
    OriginalOnly,
    Live,
    Cover,
    Instrumental,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchIntent {
    Keyword,
    BiliVideo,
    BiliFav,
    BiliSpace,
    ExternalPlaylistHint,
    LocalLibrary,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QueryKind {
    ArtistQuery,
    ArtistAndSong,
    SongOrGeneral,
    UgcExplicit,
    DirectResource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleConfidence {
    CatalogVerified,
    ParsedHigh,
    ParsedLow,
    RawFallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceBindStatus {
    Ready,
    LazyPending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionTag {
    OfficialMv,
    Live,
    Cover,
    AiCover,
    Instrumental,
    Remix,
    Compilation,
    MultiPart,
}

impl VersionTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::OfficialMv => "官方MV",
            Self::Live => "现场",
            Self::Cover => "翻唱",
            Self::AiCover => "AI翻唱",
            Self::Instrumental => "伴奏/纯音乐",
            Self::Remix => "Remix",
            Self::Compilation => "合集",
            Self::MultiPart => "多P",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtistCard {
    pub name: String,
    pub aliases: Vec<String>,
    pub avatar_url: Option<String>,
    pub local_track_count: usize,
    pub catalog_track_count: Option<usize>,
}

fn default_page() -> u32 {
    1
}

fn default_page_size() -> u32 {
    20
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchRequest {
    pub query: String,
    #[serde(default)]
    pub mode: Option<SearchMode>,
    #[serde(default)]
    pub scope: SearchScope,
    #[serde(default)]
    pub tid: Option<u32>,
    #[serde(default)]
    pub sort: SearchSort,
    #[serde(default)]
    pub version: SearchVersionFilter,
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_page_size")]
    pub page_size: u32,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            mode: None,
            scope: SearchScope::All,
            tid: None,
            sort: SearchSort::Smart,
            version: SearchVersionFilter::All,
            page: 1,
            page_size: 20,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResultItem {
    pub track: Track,
    pub work_key: Option<String>,
    pub source_status: SourceBindStatus,
    pub title_confidence: TitleConfidence,
    pub artist_reliable: bool,
    pub uploader: String,
    pub uploader_mid: u64,
    pub is_verified_label: bool,
    pub play_count: u64,
    pub tid: u32,
    pub part_count: Option<u32>,
    pub version_tags: Vec<VersionTag>,
    pub in_library: bool,
    pub rank_score: f32,
    pub badges: Vec<String>,
    #[serde(default)]
    pub alternatives: Vec<SearchResultItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchDegradeInfo {
    pub reason: String,
    pub message: String,
    pub retry_after_sec: Option<u64>,
    pub fallback_to_local: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub query: String,
    pub normalized_query: String,
    pub mode: SearchMode,
    pub intent: SearchIntent,
    pub query_kind: QueryKind,
    pub scope: SearchScope,
    pub sort: SearchSort,
    pub page: u32,
    pub page_size: u32,
    pub total_estimate: Option<u64>,
    pub has_more: bool,
    pub artist_card: Option<ArtistCard>,
    pub local_matches: Vec<SearchResultItem>,
    pub items: Vec<SearchResultItem>,
    pub highlight_part: Option<u32>,
    pub collection_title: Option<String>,
    pub collection_ref: Option<String>,
    pub external_platform: Option<String>,
    pub suggest_expand_all_zones: bool,
    pub degrade: Option<SearchDegradeInfo>,
    #[serde(default)]
    pub ai_rewrite: Option<crate::ai::AiQueryRewriteInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveSourceRequest {
    pub work_key: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub reference_duration_ms: Option<u64>,
    #[serde(default)]
    pub allow_covers: bool,
    #[serde(default)]
    pub force_refresh: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolveSourceResponse {
    pub work_key: String,
    pub confidence: String, // "high" | "medium" | "none"
    pub selected: Option<Track>,
    pub candidates: Vec<SearchResultItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PinSourceRequest {
    pub work_key: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    pub track: Track,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSuggestion {
    pub kind: String, // "artist" | "local_track" | "keyword" | "intent_link"
    pub text: String,
    pub subtext: Option<String>,
    pub track: Option<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkSourceMapping {
    pub work_key: String,
    pub bvid: String,
    pub cid: Option<u64>,
    pub part_index: u32,
    pub title: String,
    pub artist: String,
    pub score: f32,
    pub user_pinned: bool,
    pub updated_at: i64,
}
