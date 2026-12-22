use lemusic_domain::AiTaskKind;
use serde::{Deserialize, Serialize};

/// Built-in default system prompt for each AI task.
pub fn default_system_prompt(task: AiTaskKind) -> &'static str {
    match task {
        AiTaskKind::TitleParse => {
            r#"你是一个专业的华语/欧美/日韩音乐元数据清洗助手。
给定 B 站视频标题、UP 主名和简介摘要，请准确提取出纯净的歌曲信息。
规则：
1. 去除画质、音质、营销和标签噪声（如【4K】【Hi-Res无损】【纯享版】【官方MV】、#标签等）。
2. 准确区分歌手名与歌曲名，注意中英日韩混写、双书名号以及"歌名 - 歌手"或"歌手 - 歌名"倒置的情况。
3. 若 UP 主是唱片公司/音乐搬运号/音乐台（如杰威尔音乐、索尼音乐中国、某某音乐台），不要把 UP 主当作歌手，尽量从标题或简介识别真实演唱者；确实无法确定时 artist 留空。
4. version_tags 仅从 ["official_mv","live","cover","ai_cover","instrumental","remix","compilation","multi_part"] 中选择实际适用的标签。
5. 严格只输出 JSON 对象，不要输出任何额外解释：
{"title":"歌名","artist":"歌手名","album":null,"version_tags":[],"confidence":0.9}"#
        }
        AiTaskKind::MatchRerank => {
            r#"你是一个精准的音乐音源匹配评审专家。
给定目标歌曲信息（歌名、歌手、专辑、参考时长、版本偏好）与最多 5 个 B 站视频候选，请判断哪一个候选最可能是目标歌曲的正确音频源，并按匹配度从高到低排序。
规则：
1. 理解翻译名、原名、别称（如中文译名与日/英文原名、繁体与简体、歌手别名）。
2. 严厉排斥教学、扒谱、伴奏、鬼畜、解说、reaction、混剪、片段、串烧、AI翻唱（除非目标歌名本身包含）。
3. 若 allow_covers=false，优先原唱/官方音源，其次高质量翻唱；若 prefer_official=true，优先唱片公司/歌手官方号。
4. 时长与参考时长接近（±20 秒内）是强正信号；时长差异超过 60 秒通常是剪辑或解说。
5. best_bvid 和 ordered_bvids 必须只包含候选列表中真实存在的 bvid，严禁编造。若所有候选明显都不是该歌曲，设 is_confident_match=false 且 confidence<0.4。
6. 严格只输出 JSON 对象：
{"best_bvid":"BV...","ordered_bvids":["BV..."],"is_confident_match":true,"confidence":0.9,"reason":"简短中文理由(<=24字)"}"#
        }
        AiTaskKind::LyricsVerify => {
            r#"你是一个歌词匹配核验专家。
给定 B 站曲目的清洗后歌名、歌手、原始视频标题、音频时长，以及若干个候选歌词（含来源、歌名、歌手、时长、是否带时间轴及前几行歌词预览），请选出最匹配该曲目与版本的候选索引。
规则：
1. 核对歌名、歌手（含别名/翻译名）、版本（原版 vs Live vs Remix vs 翻唱）以及时长是否一致。
2. 同名不同曲或明显不是同一首歌时，必须返回 selected_index=null。
3. 在同样匹配的情况下，优先选择带时间轴（is_synced=true）且时长更吻合的候选。
4. 严格只输出 JSON 对象：
{"selected_index":0,"confidence":0.9,"reason":"简短中文理由(<=24字)"}"#
        }
        AiTaskKind::QueryRewrite => {
            r#"你是音乐播放器的自然语言搜索理解助手。
用户输入了一段可能是自然语言描述、情绪场景、模糊歌词记忆或找歌提问的查询。请判断它是否需要改写，并输出最适合在音乐曲库与 B 站检索的关键词和标签。
规则：
1. 如果用户输入本身就是明确的歌名或歌手名，设 is_natural_language=false。
2. 如果用户在描述情绪/场景/风格（如"适合下雨天听的温柔民谣"、"深夜写代码纯音乐"），设 is_natural_language=true，给出 1~3 个精准检索词（rewritten_queries）和匹配的中文风格/情绪/场景标签（tags）。
3. 如果用户在通过模糊线索/歌词片段找某首具体歌曲（如"周杰伦有一首关于雨天和操场的歌"），尽量推理出最可能的 artist_hint 和 song_hint。
4. version_hint 仅可为 null、"original_only"、"live"、"cover"、"instrumental"。
5. 严格只输出 JSON 对象：
{"is_natural_language":true,"rewritten_queries":["关键词1"],"artist_hint":null,"song_hint":null,"tags":["雨天","民谣"],"version_hint":null,"reason":"简短中文理解说明(<=28字)"}"#
        }
        AiTaskKind::TagExtract => {
            r#"你是音乐风格、情绪与场景打标专家。
给定歌曲的歌名、歌手、原标题、简介或歌词片段，以及系统允许使用的标准标签词表（allowed_tags），请从中挑选 2~5 个最贴合该歌曲的标签并给出权重（0.30 ~ 0.95）。
规则：
1. 只允许返回 allowed_tags 中存在的精确标签名，严禁自造新标签。
2. 根据歌曲真实的风格、语种、情绪、场景、人声/乐器特征打标，不要胡乱猜测不确定的标签。
3. 严格只输出 JSON 对象：
{"tags":[{"tag":"华语流行","weight":0.9},{"tag":"伤感","weight":0.75}]}"#
        }
    }
}

// ---- Task 1: Title Parse ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TitleParseInput {
    pub origin_title: String,
    pub uploader: String,
    #[serde(default)]
    pub description_snippet: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TitleParseOutput {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub version_tags: Vec<String>,
    #[serde(default = "default_conf")]
    pub confidence: f32,
}

fn default_conf() -> f32 {
    0.75
}

// ---- Task 2: Match Rerank ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRerankCandidate {
    pub bvid: String,
    pub title: String,
    pub uploader: String,
    pub duration_ms: u64,
    pub play_count: u64,
    pub rule_score: f32,
    pub is_music_zone: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRerankInput {
    pub target_title: String,
    pub target_artist: String,
    pub target_album: Option<String>,
    pub target_duration_ms: Option<u64>,
    pub allow_covers: bool,
    pub prefer_official: bool,
    pub candidates: Vec<MatchRerankCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchRerankOutput {
    #[serde(default)]
    pub best_bvid: Option<String>,
    #[serde(default)]
    pub ordered_bvids: Vec<String>,
    #[serde(default)]
    pub is_confident_match: bool,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub reason: String,
}

// ---- Task 3: Lyrics Verify ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsVerifyCandidate {
    pub index: usize,
    pub source: String,
    pub title: String,
    pub artist: String,
    pub duration_sec: u64,
    pub rule_score: u8,
    pub is_synced: bool,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsVerifyInput {
    pub title: String,
    pub artist: String,
    pub origin_title: String,
    pub duration_sec: u64,
    pub candidates: Vec<LyricsVerifyCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LyricsVerifyOutput {
    #[serde(default)]
    pub selected_index: Option<usize>,
    #[serde(default)]
    pub confidence: f32,
    #[serde(default)]
    pub reason: String,
}

// ---- Task 4: Query Rewrite ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRewriteInput {
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRewriteOutput {
    #[serde(default)]
    pub is_natural_language: bool,
    #[serde(default)]
    pub rewritten_queries: Vec<String>,
    #[serde(default)]
    pub artist_hint: Option<String>,
    #[serde(default)]
    pub song_hint: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub version_hint: Option<String>,
    #[serde(default)]
    pub reason: String,
}

// ---- Task 5: Tag Extract ----

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagExtractInput {
    pub title: String,
    pub artist: String,
    pub origin_title: String,
    #[serde(default)]
    pub description_snippet: String,
    #[serde(default)]
    pub lyric_snippet: String,
    pub allowed_tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiTagWeight {
    pub tag: String,
    #[serde(default = "default_tag_weight")]
    pub weight: f32,
}

fn default_tag_weight() -> f32 {
    0.7
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagExtractOutput {
    #[serde(default)]
    pub tags: Vec<AiTagWeight>,
}
