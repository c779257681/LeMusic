use std::collections::HashSet;
use std::sync::OnceLock;

use lemusic_domain::{is_label_or_aggregator_name, TitleConfidence, VersionTag};
use regex::Regex;

use crate::normalize::{
    build_artist_lookup, is_cjk, normalize_key, primary_artist, resolve_canonical_artist,
    strip_html_entities, to_halfwidth_and_simp, ARTIST_ALIASES,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoiseFlag {
    AiCover,
    Tutorial,
    Commentary,
    Trailer,
    Mashup,
}

#[derive(Debug, Clone, Default)]
pub struct TitleParseContext<'a> {
    pub target_artist: Option<&'a str>,
    pub target_song: Option<&'a str>,
    pub known_artists: Option<&'a HashSet<String>>,
}

#[derive(Debug, Clone)]
pub struct ParsedTitle {
    pub title: String,
    pub artist: String,
    pub artist_reliable: bool,
    pub album_hint: Option<String>,
    pub version_tags: Vec<VersionTag>,
    pub noise_flags: Vec<NoiseFlag>,
    pub has_quality_clue: bool,
    pub confidence: TitleConfidence,
}

const PROTECTED_HYPHEN_TERMS: &[&str] = &[
    "hi-res",
    "lo-fi",
    "k-pop",
    "j-pop",
    "c-pop",
    "a-lin",
    "a-mei",
    "g-dragon",
    "t-ara",
    "ac-dc",
    "x-japan",
    "so-vits",
    "diff-svc",
    "24-bit",
    "32-bit",
    "one-ok-rock",
    "jay-z",
    "ne-yo",
    "b-box",
    "hip-hop",
    "r-b",
];

const BRACKET_NOISE_TOKENS: &[&str] = &[
    "4k",
    "8k",
    "2k",
    "1080p",
    "720p",
    "60fps",
    "60帧",
    "120帧",
    "hdr",
    "hd",
    "hq",
    "hi-res",
    "hires",
    "flac",
    "alac",
    "wav",
    "ape",
    "dsd",
    "无损",
    "无损音质",
    "超高音质",
    "高音质",
    "臻品母带",
    "母带",
    "杜比",
    "杜比全景声",
    "全景声",
    "纯享",
    "纯享版",
    "纯净版",
    "完整版",
    "官方",
    "官方mv",
    "官方音源",
    "官方音频",
    "官方完整版",
    "official",
    "mv",
    "pv",
    "audio",
    "video",
    "lyric",
    "lyrics",
    "music",
    "翻唱",
    "cover",
    "现场",
    "live",
    "自制",
    "字幕",
    "双语",
    "中文字幕",
    "中日双语",
    "中英双语",
    "歌词",
    "歌词版",
    "动态歌词",
    "滚动歌词",
    "弹唱",
    "演奏",
    "原声",
    "单曲循环",
    "戴耳机",
    "建议戴耳机",
    "耳机党",
    "高能",
    "绝美",
    "听哭",
    "封神",
    "循环",
    "收藏",
    "合集",
    "音频",
    "修复",
    "4k修复",
    "画质修复",
    "高清",
    "超清",
    "蓝光",
    "原画",
    "华纳official",
    "高画质",
    "高画质hd",
    "高画质hd官方完整版mv",
    "官方高画质",
];

const CONTEXT_PREFIX_WORDS: &[&str] = &[
    "专辑",
    "收录于",
    "出自",
    "电影",
    "影视",
    "影视剧",
    "电视剧",
    "网剧",
    "动画",
    "番剧",
    "动漫",
    "剧场版",
    "游戏",
    "综艺",
    "节目",
    "演唱会",
    "巡演",
    "音乐节",
];

const SONG_PREFIX_WORDS: &[&str] = &[
    "同名主题曲",
    "电影主题曲",
    "影视主题曲",
    "动画主题曲",
    "主题曲",
    "片头曲",
    "片尾曲",
    "插曲",
    "推广曲",
    "宣传曲",
    "印象曲",
    "主打歌",
    "单曲",
    "新歌",
    "同名",
    "op",
    "ed",
    "ost",
];

fn hash_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"#[^\s#]+").unwrap())
}

fn ws_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\s+").unwrap())
}

fn leading_quote_before_book_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"^[“"『「][^”"』」]{4,40}[”"』」]\s*[-—–|~·,，!！。]?\s*"#).unwrap())
}

fn label_bracket_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([^【\[\(（]{1,42}?)\s*[【\[]([^】\]]{1,60})[】\]](.*)$").unwrap())
}

fn bracket_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[【\[（\(]([^】\]）\)]+)[】\]）\)]").unwrap())
}

fn book_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[《「『]([^》」』]+)[》」』]").unwrap())
}

fn trailing_noise_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:[\s\-—–|/·,，]*(?:official\s+music\s+video|official\s+lyric\s+video|official\s+audio|official\s+video|official\s+mv|music\s+video|lyric\s+video|official|mv|pv|hd|hq|hdr|4k\s*60帧?|4k|8k|60帧|120帧|1080p|hi-?res|flac|alac|wav|无损音质|超高音质|高音质|无损|纯享版|纯享|完整版|官方完整版|官方mv|官方音源|官方音频|官方音乐录像带|官方版|官方|动态歌词|滚动歌词|歌词版|中文字幕|双语字幕|现场版|live版|翻唱版|翻唱|伴奏版|纯音乐版|高清修复|4k修复|画质修复|高清|超清|蓝光|原画|单曲循环|戴耳机|建议戴耳机|高能|封神|听哭|绝美|华纳\s*official|高画质))+$",
        )
        .unwrap()
    })
}

fn standalone_noise_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:official\s+music\s+video|official\s+lyric\s+video|official\s+audio|official\s+video|official\s+mv|music\s+video|lyric\s+video|4k\s*60帧|4k修复|hi-?res\s*无损|hi-?res|flac|无损音质|超高音质|高音质|无损|纯享版|纯享|完整版|官方mv|官方音源|动态歌词|滚动歌词|歌词版|现场版|live版|翻唱版|20\d{2}年?(?:专辑|单曲|经典)?|19\d{2}年?(?:专辑|单曲|经典)?|\b4k\b|\b8k\b|\b60帧\b|\b1080p\b|\bhd\b|\bhq\b|\bmv\b|\bpv\b)",
        )
        .unwrap()
    })
}

fn has_ascii_word(lower: &str, word: &str) -> bool {
    lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == word)
}

fn extract_tags_and_noise(raw: &str, simp_lower: &str) -> (Vec<VersionTag>, Vec<NoiseFlag>, bool) {
    let mut tags = Vec::new();
    let mut noise = Vec::new();
    let mut push_tag = |t: VersionTag| {
        if !tags.contains(&t) {
            tags.push(t);
        }
    };
    let mut push_noise = |n: NoiseFlag| {
        if !noise.contains(&n) {
            noise.push(n);
        }
    };

    // AI Cover detection (major pain point when searching artists on Bilibili!)
    let is_ai_cover = simp_lower.contains("ai翻唱")
        || simp_lower.contains("ai翻")
        || simp_lower.contains("ai演唱")
        || simp_lower.contains("ai歌手")
        || simp_lower.contains("ai版")
        || simp_lower.contains("克隆音色")
        || simp_lower.contains("so-vits")
        || simp_lower.contains("diff-svc")
        || has_ascii_word(simp_lower, "rvc")
        || has_ascii_word(simp_lower, "svc")
        || is_ai_prefixed_artist(simp_lower);
    if is_ai_cover {
        push_tag(VersionTag::AiCover);
        push_noise(NoiseFlag::AiCover);
    }

    // Official MV / Official audio
    if simp_lower.contains("official music video")
        || simp_lower.contains("official mv")
        || simp_lower.contains("官方mv")
        || simp_lower.contains("官方音乐录像带")
        || simp_lower.contains("官方音源")
        || simp_lower.contains("official audio")
        || simp_lower.contains("official video")
    {
        push_tag(VersionTag::OfficialMv);
    }

    // Live
    if simp_lower.contains("现场")
        || has_ascii_word(simp_lower, "live")
        || simp_lower.contains("演唱会")
        || simp_lower.contains("音乐节")
        || simp_lower.contains("歌回")
        || simp_lower.contains("音乐现场")
        || simp_lower.contains("不插电")
        || has_ascii_word(simp_lower, "unplugged")
    {
        push_tag(VersionTag::Live);
    }

    // Cover
    if !is_ai_cover
        && (simp_lower.contains("翻唱")
            || has_ascii_word(simp_lower, "cover")
            || simp_lower.contains("弹唱")
            || simp_lower.contains("吉他弹唱")
            || simp_lower.contains("模仿秀")
            || simp_lower.contains("声线模仿"))
    {
        push_tag(VersionTag::Cover);
    }

    // Instrumental / Karaoke / Piano / Guitar
    if simp_lower.contains("伴奏")
        || simp_lower.contains("消音")
        || simp_lower.contains("纯伴奏")
        || simp_lower.contains("纯音乐")
        || simp_lower.contains("钢琴版")
        || simp_lower.contains("钢琴演奏")
        || simp_lower.contains("吉他演奏")
        || simp_lower.contains("指弹")
        || has_ascii_word(simp_lower, "instrumental")
        || has_ascii_word(simp_lower, "karaoke")
        || has_ascii_word(simp_lower, "off vocal")
    {
        push_tag(VersionTag::Instrumental);
    }

    // Remix / DJ / Speed-up
    if has_ascii_word(simp_lower, "remix")
        || has_ascii_word(simp_lower, "dj")
        || simp_lower.contains("混音")
        || simp_lower.contains("变速")
        || simp_lower.contains("0.8x")
        || simp_lower.contains("1.2x")
        || simp_lower.contains("nightcore")
        || simp_lower.contains("sped up")
        || simp_lower.contains("slowed")
    {
        push_tag(VersionTag::Remix);
    }

    // Compilation / Mashup / Long loop
    let is_compilation = simp_lower.contains("合集")
        || simp_lower.contains("全集")
        || simp_lower.contains("串烧")
        || simp_lower.contains("连播")
        || simp_lower.contains("歌单")
        || simp_lower.contains("金曲榜")
        || simp_lower.contains("1小时")
        || simp_lower.contains("一小时")
        || simp_lower.contains("2小时")
        || simp_lower.contains("两小时")
        || simp_lower.contains("循环播放")
        || simp_lower.contains("完整专辑")
        || simp_lower.contains("全专");
    if is_compilation {
        push_tag(VersionTag::Compilation);
        push_noise(NoiseFlag::Mashup);
    }

    // Tutorials / Sheets / Lessons
    if [
        "教学",
        "教程",
        "扒谱",
        "吉他谱",
        "钢琴谱",
        "简谱",
        "和弦谱",
        "零基础",
        "指法",
        "唱法教学",
        "声乐教学",
        "怎么唱",
        "教你唱",
    ]
    .iter()
    .any(|k| simp_lower.contains(k))
    {
        push_noise(NoiseFlag::Tutorial);
    }

    // Commentary / Reaction / Gossip / Parody / Dance
    if [
        "解说",
        "乐评",
        "深度解析",
        "盘点",
        "十大",
        "top10",
        "top20",
        "人物志",
        "鬼畜",
        "混剪",
        "调音",
        "翻跳",
        "宅舞",
        "舞蹈教学",
        "手书",
        "测评",
        "开箱",
        "抢票",
        "vlog",
        "饭拍花絮",
        "模仿",
        "听起来像",
        "声线像",
        "为什么",
        "居然",
    ]
    .iter()
    .any(|k| simp_lower.contains(k))
        || has_ascii_word(simp_lower, "reaction")
        || has_ascii_word(simp_lower, "mad")
        || has_ascii_word(simp_lower, "amv")
    {
        push_noise(NoiseFlag::Commentary);
    }

    // Trailers / Teasers / Interviews / Promos (critical to stop label teasers from floating to #1!)
    if [
        "预告",
        "花絮",
        "采访",
        "访谈",
        "专访",
        "幕后",
        "片花",
        "片段",
        "试听片段",
        "抢先看",
        "抢先听",
        "巡演公告",
        "官宣",
        "倒计时",
        "预售",
        "开票",
        "纪录片",
        "打招呼",
        "祝福",
        "广告",
        "铃声",
    ]
    .iter()
    .any(|k| simp_lower.contains(k))
        || has_ascii_word(simp_lower, "teaser")
        || has_ascii_word(simp_lower, "trailer")
        || simp_lower.contains("making of")
        || has_ascii_word(simp_lower, "shorts")
    {
        push_noise(NoiseFlag::Trailer);
    }

    let has_quality_clue = [
        "hi-res",
        "hires",
        "无损",
        "flac",
        "纯享",
        "高音质",
        "超高音质",
        "官方mv",
        "official mv",
        "official music video",
        "official audio",
        "官方音源",
        "完整版",
        "母带",
    ]
    .iter()
    .any(|k| simp_lower.contains(k))
        || raw.contains("Hi-Res");

    (tags, noise, has_quality_clue)
}

fn is_ai_prefixed_artist(simp_lower: &str) -> bool {
    static AI_CJK_RE: OnceLock<Regex> = OnceLock::new();
    let re = AI_CJK_RE.get_or_init(|| {
        Regex::new(r"(?:^|[\s【\[\(（|/\-])ai[\s·\-]?[\u{4e00}-\u{9fff}]{2,4}").unwrap()
    });
    re.is_match(simp_lower)
}

fn is_pure_noise_token(token: &str) -> bool {
    let trimmed = token.trim().trim_matches(['-', '—', '–', '|', '/', '·', ':', '：', '!', '！', '·', '.']);
    if trimmed.is_empty() {
        return true;
    }
    let simp = to_halfwidth_and_simp(trimmed).to_lowercase();
    if BRACKET_NOISE_TOKENS.iter().any(|&n| simp == n) {
        return true;
    }
    // Check common composite patterns like "4k60帧", "hi-res无损", "高音质无损", "官方完整版mv"
    let stripped = standalone_noise_re().replace_all(&simp, "");
    let leftover: String = stripped
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    leftover.is_empty()
}

/// Word-level denoising inside a bracket: strips ONLY noise tokens, keeping real song/artist words!
fn denoise_bracket_inner(inner: &str) -> String {
    let simp_full = to_halfwidth_and_simp(inner).to_lowercase();
    if is_pure_noise_token(&simp_full) {
        return String::new();
    }
    // Strip phrases first (like "official music video", "hi-res无损") then token by token
    let pre = standalone_noise_re().replace_all(inner, " ");
    let kept: Vec<&str> = pre
        .split(|c: char| c.is_whitespace() || matches!(c, '|' | '｜' | ',' | '，' | '、' | '/'))
        .map(str::trim)
        .filter(|tok| !tok.is_empty() && !is_pure_noise_token(tok))
        .collect();
    kept.join(" ")
}

fn strip_trailing_noise(s: &str) -> String {
    let mut cur = s.trim().to_string();
    for _ in 0..4 {
        let next = trailing_noise_re()
            .replace(&cur, "")
            .trim()
            .trim_matches(['-', '—', '–', '|', '｜', '/', '·', ':', '：', ',', '，'])
            .trim()
            .to_string();
        if next == cur || next.is_empty() {
            break;
        }
        cur = next;
    }
    cur
}

fn strip_bilingual_translation(raw_title: &str, artist_was_bilingual: bool) -> String {
    let t = raw_title.trim();
    if !artist_was_bilingual {
        return t.to_string();
    }
    // For label official MV titles like "晴天 Sunny Day" or "倔强 Stubborn":
    // if head contains CJK and tail is pure ASCII English words, keep the crisp CJK title.
    if let Some((head, tail)) = t.split_once(' ') {
        let h = head.trim();
        let tl = tail.trim();
        if !h.is_empty()
            && !tl.is_empty()
            && h.chars().any(is_cjk)
            && !tl.chars().any(is_cjk)
            && tl
                .chars()
                .all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '\'' | '-' | '.' | '&' | '!' | '?'))
        {
            return h.to_string();
        }
    }
    t.to_string()
}

fn is_bilingual_artist_text(s: &str) -> bool {
    let trimmed = s.trim();
    if let Some((head, tail)) = trimmed.split_once(' ') {
        let h = head.trim();
        let t = tail.trim();
        return !h.is_empty()
            && !t.is_empty()
            && h.chars().any(is_cjk)
            && t.chars().all(|c| c.is_ascii_alphabetic() || matches!(c, ' ' | '.' | '\'' | '-'));
    }
    false
}

fn clean_artist_candidate(raw: &str) -> String {
    let stripped = standalone_noise_re().replace_all(raw, " ");
    let mut s = ws_re()
        .replace_all(&stripped, " ")
        .trim()
        .trim_matches(['-', '—', '–', '|', '｜', '/', '·', ':', '：', ' ', ',', '，'])
        .to_string();
    // Strip known label prefixes like "杰威尔音乐 - 周杰伦"
    for &(label, _) in lemusic_domain::VERIFIED_LABELS {
        if let Some(rest) = s.strip_prefix(label) {
            s = rest
                .trim_matches(['-', '—', '–', '|', '｜', '/', '·', ':', '：', ' '])
                .to_string();
        }
    }
    // Remove stray context words like "专辑", "电影", "主题曲"
    for w in CONTEXT_PREFIX_WORDS.iter().chain(SONG_PREFIX_WORDS.iter()) {
        if s.ends_with(w) && s.len() > w.len() {
            s = s[..s.len() - w.len()]
                .trim()
                .trim_matches(['-', '—', '–', '|', '｜', '/', '·', ':', '：', ' '])
                .to_string();
        }
        if s.starts_with(w) && s.len() > w.len() {
            s = s[w.len()..]
                .trim()
                .trim_matches(['-', '—', '–', '|', '｜', '/', '·', ':', '：', ' '])
                .to_string();
        }
    }
    if let Some(canon) = resolve_canonical_artist(&s) {
        return canon.to_string();
    }
    s
}

fn is_valid_artist(candidate: &str) -> bool {
    let c = candidate.trim();
    if c.is_empty() || c.chars().count() > 28 {
        return false;
    }
    if is_label_or_aggregator_name(c) {
        return false;
    }
    if is_pure_noise_token(c) {
        return false;
    }
    true
}

fn try_split_safe_delimiter(s: &str) -> Option<(&str, &str)> {
    // 1. Spaced delimiters (highest confidence)
    for sep in [" - ", " — ", " – ", " | ", " ｜ ", " / "] {
        if let Some((l, r)) = s.split_once(sep) {
            let lt = l.trim();
            let rt = r.trim();
            if !lt.is_empty() && !rt.is_empty() {
                return Some((lt, rt));
            }
        }
    }
    // 2. Fullwidth vertical bar without spaces
    if let Some((l, r)) = s.split_once('｜') {
        let lt = l.trim();
        let rt = r.trim();
        if !lt.is_empty() && !rt.is_empty() {
            return Some((lt, rt));
        }
    }
    // 3. Safe no-space hyphen/em-dash (protects Hi-Res, A-Lin, K-Pop, G-Dragon, etc.)
    for sep_char in ['—', '–', '-'] {
        for (idx, _) in s.match_indices(sep_char) {
            let left = s[..idx].trim();
            let right = s[idx + sep_char.len_utf8()..].trim();
            if left.is_empty() || right.is_empty() {
                continue;
            }
            if sep_char == '-' {
                // Check if this hyphen belongs to a protected term (UTF-8 char-boundary safe!)
                let window_start = s[..idx]
                    .char_indices()
                    .rev()
                    .find(|&(_, c)| !c.is_ascii_alphanumeric() && c != '-')
                    .map(|(p, c)| p + c.len_utf8())
                    .unwrap_or(0);
                let window_end = s[idx + 1..]
                    .char_indices()
                    .find(|&(_, c)| !c.is_ascii_alphanumeric() && c != '-')
                    .map(|(p, _)| idx + 1 + p)
                    .unwrap_or(s.len());
                let token_around = s[window_start..window_end].to_lowercase();
                if PROTECTED_HYPHEN_TERMS
                    .iter()
                    .any(|&p| token_around == p || token_around.contains(p))
                {
                    continue;
                }
                // If both adjacent chars are ASCII letters (e.g. "Step-Up"), require left or right to be a known artist
                let prev_ch = left.chars().last();
                let next_ch = right.chars().next();
                if prev_ch.is_some_and(|c| c.is_ascii_alphabetic())
                    && next_ch.is_some_and(|c| c.is_ascii_alphabetic())
                    && resolve_canonical_artist(left).is_none()
                    && resolve_canonical_artist(right).is_none()
                {
                    continue;
                }
            }
            return Some((left, right));
        }
    }
    None
}

/// Four-layer `A - B` disambiguation: returns `(title, artist, artist_reliable, confidence)`.
fn disambiguate_pair(
    left_raw: &str,
    right_raw: &str,
    uploader: &str,
    ctx: &TitleParseContext<'_>,
    artist_lookup: &HashSet<String>,
) -> (String, String, bool, TitleConfidence) {
    let left = strip_trailing_noise(left_raw);
    let right = strip_trailing_noise(right_raw);
    let lk = normalize_key(&left);
    let rk = normalize_key(&right);
    let left_clean_art = clean_artist_candidate(&left);
    let right_clean_art = clean_artist_candidate(&right);

    // Layer 1: Query context anchor (user searched an artist or song)
    if let Some(qa) = ctx.target_artist {
        let qak = normalize_key(qa);
        if !qak.is_empty() {
            let l_hit = lk == qak || normalize_key(&left_clean_art) == qak || lk.contains(&qak);
            let r_hit = rk == qak || normalize_key(&right_clean_art) == qak || rk.contains(&qak);
            if l_hit && !r_hit {
                let art = if is_valid_artist(&left_clean_art) {
                    left_clean_art
                } else {
                    qa.to_string()
                };
                return (right, art, true, TitleConfidence::ParsedHigh);
            }
            if r_hit && !l_hit {
                let art = if is_valid_artist(&right_clean_art) {
                    right_clean_art
                } else {
                    qa.to_string()
                };
                return (left, art, true, TitleConfidence::ParsedHigh);
            }
        }
    }
    if let Some(qs) = ctx.target_song {
        let qsk = normalize_key(qs);
        if qsk.len() >= 2 {
            let l_hit = lk == qsk;
            let r_hit = rk == qsk;
            if l_hit && !r_hit && is_valid_artist(&right_clean_art) {
                return (left, right_clean_art, true, TitleConfidence::ParsedHigh);
            }
            if r_hit && !l_hit && is_valid_artist(&left_clean_art) {
                return (right, left_clean_art, true, TitleConfidence::ParsedHigh);
            }
        }
    }

    // Layer 2: Built-in canonical artist & local library known_artists lookup
    let l_known = resolve_canonical_artist(&left).is_some()
        || (!lk.is_empty() && artist_lookup.contains(&lk))
        || artist_lookup.contains(&normalize_key(&primary_artist(&left)));
    let r_known = resolve_canonical_artist(&right).is_some()
        || (!rk.is_empty() && artist_lookup.contains(&rk))
        || artist_lookup.contains(&normalize_key(&primary_artist(&right)));

    if l_known && !r_known {
        return (right, left_clean_art, true, TitleConfidence::ParsedHigh);
    }
    if r_known && !l_known {
        return (left, right_clean_art, true, TitleConfidence::ParsedHigh);
    }

    // Layer 3: Structural & bilingual clues (e.g., "周杰伦 Jay Chou" or "feat." is artist; version words are title)
    let l_bilingual = is_bilingual_artist_text(&left);
    let r_bilingual = is_bilingual_artist_text(&right);
    if l_bilingual && !r_bilingual && is_valid_artist(&left_clean_art) {
        let title = strip_bilingual_translation(&right, true);
        return (title, left_clean_art, true, TitleConfidence::ParsedHigh);
    }
    if r_bilingual && !l_bilingual && is_valid_artist(&right_clean_art) {
        let title = strip_bilingual_translation(&left, true);
        return (title, right_clean_art, true, TitleConfidence::ParsedHigh);
    }

    let l_has_feat = left.to_lowercase().contains("feat.") || left.to_lowercase().contains(" ft.");
    let r_has_feat = right.to_lowercase().contains("feat.") || right.to_lowercase().contains(" ft.");
    if l_has_feat && !r_has_feat && is_valid_artist(&left_clean_art) {
        return (right, left_clean_art, true, TitleConfidence::ParsedHigh);
    }
    if r_has_feat && !l_has_feat && is_valid_artist(&right_clean_art) {
        return (left, right_clean_art, true, TitleConfidence::ParsedHigh);
    }

    // Layer 4: Uploader clue (ONLY when uploader is NOT a label or aggregator account!)
    let up_clean = uploader.trim();
    if !up_clean.is_empty() && !is_label_or_aggregator_name(up_clean) {
        let uk = normalize_key(up_clean);
        if !uk.is_empty() {
            let l_up = lk == uk || uk.contains(&lk) && lk.len() >= 2;
            let r_up = rk == uk || uk.contains(&rk) && rk.len() >= 2;
            if l_up && !r_up {
                return (right, left_clean_art, true, TitleConfidence::ParsedHigh);
            }
            if r_up && !l_up {
                return (left, right_clean_art, true, TitleConfidence::ParsedHigh);
            }
        }
    }

    // Fallback: conventional "Artist - Title", marked ParsedLow unless left looks clean
    if is_valid_artist(&left_clean_art) && left_clean_art.chars().count() <= 16 {
        (right, left_clean_art, true, TitleConfidence::ParsedLow)
    } else if is_valid_artist(&right_clean_art) && right_clean_art.chars().count() <= 16 {
        (left, right_clean_art, true, TitleConfidence::ParsedLow)
    } else {
        (
            if right.is_empty() { left } else { right },
            String::new(),
            false,
            TitleConfidence::ParsedLow,
        )
    }
}

/// Try splitting a space-free or space-separated string like "周杰伦 晴天" or "周杰伦晴天" using known artists.
fn try_extract_known_artist_from_plain(
    text: &str,
    ctx: &TitleParseContext<'_>,
    extra_artists: Option<&HashSet<String>>,
) -> Option<(String, String)> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Check query target_artist first
    let mut candidates: Vec<(String, String)> = Vec::new();
    if let Some(qa) = ctx.target_artist {
        let canon = resolve_canonical_artist(qa).unwrap_or(qa);
        candidates.push((canon.to_string(), to_halfwidth_and_simp(qa)));
        if canon != qa {
            candidates.push((canon.to_string(), to_halfwidth_and_simp(canon)));
        }
    }
    for &(canon, aliases) in ARTIST_ALIASES {
        candidates.push((canon.to_string(), to_halfwidth_and_simp(canon)));
        for &a in aliases {
            if a.chars().count() >= 2 {
                candidates.push((canon.to_string(), to_halfwidth_and_simp(a)));
            }
        }
    }
    if let Some(extras) = extra_artists {
        for a in extras {
            if a.chars().count() >= 2 && !is_label_or_aggregator_name(a) {
                candidates.push((a.clone(), to_halfwidth_and_simp(a)));
            }
        }
    }

    let simp = to_halfwidth_and_simp(trimmed);
    let simp_lower = simp.to_lowercase();
    let mut best: Option<(usize, String, String)> = None;

    for (canon, needle) in &candidates {
        let nl = needle.to_lowercase();
        if nl.chars().count() < 2 || nl.len() >= simp_lower.len() {
            continue;
        }
        if simp_lower.starts_with(&nl) && simp.is_char_boundary(needle.len()) {
            // Require whitespace or CJK boundary for ASCII artist names (avoid matching "iu" inside "music")
            let rest = &simp[needle.len()..];
            let ascii_needle = needle.chars().all(|c| c.is_ascii());
            if ascii_needle
                && rest
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            let title = strip_trailing_noise(rest);
            if !title.is_empty() && !is_pure_noise_token(&title) {
                let take = best.as_ref().map(|(l, _, _)| needle.len() > *l).unwrap_or(true);
                if take {
                    best = Some((needle.len(), canon.clone(), title));
                }
            }
        } else if simp_lower.ends_with(&nl) && simp.is_char_boundary(simp.len() - needle.len()) {
            let head = &simp[..simp.len() - needle.len()];
            let ascii_needle = needle.chars().all(|c| c.is_ascii());
            if ascii_needle
                && head
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
            {
                continue;
            }
            let title = strip_trailing_noise(head);
            if !title.is_empty() && !is_pure_noise_token(&title) {
                let take = best.as_ref().map(|(l, _, _)| needle.len() > *l).unwrap_or(true);
                if take {
                    best = Some((needle.len(), canon.clone(), title));
                }
            }
        }
    }

    best.map(|(_, artist, title)| (title, artist))
}

/// TitleParser v2: 6-step deterministic title/artist/version parser designed specifically
/// for real-world Bilibili music titles.
pub fn parse_bili_title(
    origin_title: &str,
    uploader: &str,
    ctx: &TitleParseContext<'_>,
) -> ParsedTitle {
    // Step 1: HTML cleanup & hashtag stripping
    let clean_raw = strip_html_entities(origin_title);
    let simp_lower = to_halfwidth_and_simp(&clean_raw).to_lowercase();

    // Step 2: Extract version tags & noise flags BEFORE stripping decorations
    let (version_tags, noise_flags, has_quality_clue) =
        extract_tags_and_noise(&clean_raw, &simp_lower);

    let empty_set = HashSet::new();
    let artist_lookup = build_artist_lookup(ctx.known_artists.unwrap_or(&empty_set));

    let mut s = hash_re().replace_all(&clean_raw, " ").trim().to_string();

    // Strip leading marketing lyric quote if a clear book title follows: e.g. “故事的小黄花...”《晴天》周杰伦
    if s.contains('《') || s.contains('「') {
        s = leading_quote_before_book_re().replace(&s, "").trim().to_string();
    }

    // Step 3A: Official record label bracket template: `周杰伦 Jay Chou【晴天 Sunny Day】Official MV`
    if let Some(caps) = label_bracket_re().captures(&s) {
        let raw_prefix = caps[1].trim();
        let raw_inner = caps[2].trim();
        let raw_tail = caps[3].trim();
        let prefix_is_artist_like = !raw_prefix.is_empty()
            && !is_pure_noise_token(raw_prefix)
            && !CONTEXT_PREFIX_WORDS.iter().any(|w| raw_prefix.ends_with(w))
            && !raw_prefix.contains('《')
            && (resolve_canonical_artist(raw_prefix).is_some()
                || is_bilingual_artist_text(raw_prefix)
                || raw_tail.to_lowercase().contains("official")
                || raw_tail.to_lowercase().contains("mv")
                || raw_prefix.chars().count() <= 18);

        let inner_is_song_like = !raw_inner.is_empty() && !is_pure_noise_token(raw_inner);

        if prefix_is_artist_like && inner_is_song_like {
            let bilingual = is_bilingual_artist_text(raw_prefix);
            let cleaned_artist = clean_artist_candidate(raw_prefix);
            let cleaned_title = strip_trailing_noise(&strip_bilingual_translation(
                &denoise_bracket_inner(raw_inner),
                bilingual,
            ));
            if !cleaned_title.is_empty() && is_valid_artist(&cleaned_artist) {
                return ParsedTitle {
                    title: cleaned_title,
                    artist: cleaned_artist,
                    artist_reliable: true,
                    album_hint: None,
                    version_tags,
                    noise_flags,
                    has_quality_clue,
                    confidence: TitleConfidence::ParsedHigh,
                };
            }
        }
    }

    // Step 3B: Word-level bracket denoising (NEVER nukes real song/artist words inside brackets!)
    let mut s_denoised = bracket_re()
        .replace_all(&s, |caps: &regex::Captures<'_>| {
            let kept = denoise_bracket_inner(&caps[1]);
            if kept.is_empty() {
                " ".to_string()
            } else {
                format!(" {kept} ")
            }
        })
        .to_string();

    s_denoised = ws_re().replace_all(&s_denoised, " ").trim().to_string();

    // Step 4: Guillemet extraction (`《》`, `「」`, `『』`) with dual-guillemet disambiguation
    let book_matches: Vec<(usize, usize, String)> = book_re()
        .captures_iter(&s_denoised)
        .filter_map(|c| {
            let full = c.get(0)?;
            let inner = c.get(1)?.as_str().trim().to_string();
            if inner.is_empty() {
                None
            } else {
                Some((full.start(), full.end(), inner))
            }
        })
        .collect();

    if !book_matches.is_empty() {
        let mut chosen_idx = 0usize;
        let mut album_hint: Option<String> = None;

        if book_matches.len() >= 2 {
            let mut best_score = i32::MIN;
            for (i, (start, _, inner)) in book_matches.iter().enumerate() {
                let before = s_denoised[..*start].trim();
                let before_simp = to_halfwidth_and_simp(before).to_lowercase();
                let mut sc = 0i32;

                if SONG_PREFIX_WORDS.iter().any(|w| before_simp.ends_with(w)) {
                    sc += 50;
                }
                if CONTEXT_PREFIX_WORDS.iter().any(|w| before_simp.ends_with(w)) {
                    sc -= 40;
                    if before_simp.ends_with("专辑") {
                        album_hint = Some(inner.clone());
                    }
                }
                if let Some(qs) = ctx.target_song {
                    if normalize_key(inner) == normalize_key(qs) {
                        sc += 60;
                    }
                }
                if i == 0 {
                    sc += 5;
                }
                if sc > best_score {
                    best_score = sc;
                    chosen_idx = i;
                }
            }
            if album_hint.is_none() {
                for (i, (start, _, inner)) in book_matches.iter().enumerate() {
                    if i != chosen_idx {
                        let before_simp = to_halfwidth_and_simp(s_denoised[..*start].trim()).to_lowercase();
                        if before_simp.ends_with("专辑") {
                            album_hint = Some(inner.clone());
                        }
                    }
                }
            }
        }

        let (_, _, raw_book_title) = &book_matches[chosen_idx];
        let final_title = strip_trailing_noise(raw_book_title);

        // Extract artist from remainder outside ALL guillemets + context prefixes
        let mut remainder = String::new();
        let mut cursor = 0usize;
        for (start, end, _) in &book_matches {
            if *start > cursor {
                remainder.push_str(&s_denoised[cursor..*start]);
                remainder.push(' ');
            }
            cursor = *end;
        }
        if cursor < s_denoised.len() {
            remainder.push_str(&s_denoised[cursor..]);
        }

        // Remove known context/song prefix words and dates from remainder
        for w in CONTEXT_PREFIX_WORDS.iter().chain(SONG_PREFIX_WORDS.iter()) {
            remainder = remainder.replace(w, " ");
        }
        let cleaned_rem = clean_artist_candidate(&remainder);

        // Prefer a verified/known artist hit when remainder has extra chatter words (e.g. "同名 周杰伦" or "2024 周杰伦")
        let extracted_artist = if resolve_canonical_artist(&cleaned_rem).is_some() {
            Some(cleaned_rem)
        } else if let Some(known) = find_known_artist_in_text(&remainder, ctx, ctx.known_artists) {
            Some(known)
        } else if is_valid_artist(&cleaned_rem) && cleaned_rem.chars().count() <= 18 {
            Some(cleaned_rem)
        } else {
            None
        };

        if let Some(artist) = extracted_artist {
            return ParsedTitle {
                title: if final_title.is_empty() {
                    raw_book_title.clone()
                } else {
                    final_title
                },
                artist,
                artist_reliable: true,
                album_hint,
                version_tags,
                noise_flags,
                has_quality_clue,
                confidence: TitleConfidence::ParsedHigh,
            };
        }

        // Fallback to uploader ONLY if uploader is not a record label / aggregator
        let up = uploader.trim();
        let reliable = !up.is_empty() && !is_label_or_aggregator_name(up);
        return ParsedTitle {
            title: if final_title.is_empty() {
                raw_book_title.clone()
            } else {
                final_title
            },
            artist: if reliable { up.to_string() } else { String::new() },
            artist_reliable: reliable,
            album_hint,
            version_tags,
            noise_flags,
            has_quality_clue,
            confidence: if reliable {
                TitleConfidence::ParsedHigh
            } else {
                TitleConfidence::ParsedLow
            },
        };
    }

    // Step 5: Delimiter splitting + 4-layer disambiguation (before stripping global trailing noise)
    let trimmed_for_split = strip_trailing_noise(&s_denoised);
    if let Some((left, right)) = try_split_safe_delimiter(&trimmed_for_split) {
        let (title, artist, reliable, confidence) =
            disambiguate_pair(left, right, uploader, ctx, &artist_lookup);
        if !title.is_empty() {
            return ParsedTitle {
                title,
                artist,
                artist_reliable: reliable,
                album_hint: None,
                version_tags,
                noise_flags,
                has_quality_clue,
                confidence,
            };
        }
    }

    // Step 5B: Plain text without delimiters (e.g., "周杰伦 晴天" from denoised "【周杰伦 晴天 无损】纯享版")
    let plain_clean = strip_trailing_noise(&s_denoised);
    if let Some((title, artist)) =
        try_extract_known_artist_from_plain(&plain_clean, ctx, ctx.known_artists)
    {
        return ParsedTitle {
            title,
            artist,
            artist_reliable: true,
            album_hint: None,
            version_tags,
            noise_flags,
            has_quality_clue,
            confidence: TitleConfidence::ParsedHigh,
        };
    }

    // Step 6: RawFallback (honest display, never invents fake artist from label/aggregator)
    let fallback_title = if plain_clean.is_empty() {
        clean_raw
    } else {
        plain_clean
    };
    let up = uploader.trim();
    let reliable = !up.is_empty() && !is_label_or_aggregator_name(up);
    ParsedTitle {
        title: fallback_title,
        artist: if reliable { up.to_string() } else { String::new() },
        artist_reliable: reliable,
        album_hint: None,
        version_tags,
        noise_flags,
        has_quality_clue,
        confidence: TitleConfidence::RawFallback,
    }
}

fn find_known_artist_in_text(
    text: &str,
    ctx: &TitleParseContext<'_>,
    extra_artists: Option<&HashSet<String>>,
) -> Option<String> {
    let simp_lower = to_halfwidth_and_simp(text).to_lowercase();
    if let Some(qa) = ctx.target_artist {
        let ql = to_halfwidth_and_simp(qa).to_lowercase();
        if ql.chars().count() >= 2 && simp_lower.contains(&ql) {
            return Some(resolve_canonical_artist(qa).unwrap_or(qa).to_string());
        }
    }
    for &(canon, aliases) in ARTIST_ALIASES {
        let cl = to_halfwidth_and_simp(canon).to_lowercase();
        if cl.chars().count() >= 2 && simp_lower.contains(&cl) {
            return Some(canon.to_string());
        }
        for &a in aliases {
            let al = to_halfwidth_and_simp(a).to_lowercase();
            if al.chars().count() >= 3 && simp_lower.contains(&al) {
                return Some(canon.to_string());
            }
        }
    }
    if let Some(extras) = extra_artists {
        for a in extras {
            let al = to_halfwidth_and_simp(a).to_lowercase();
            if al.chars().count() >= 2 && !is_label_or_aggregator_name(a) && simp_lower.contains(&al) {
                return Some(a.clone());
            }
        }
    }
    None
}
