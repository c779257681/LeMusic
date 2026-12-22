use std::collections::HashSet;
use std::sync::OnceLock;

use lemusic_domain::QueryKind;
use regex::Regex;

use crate::normalize::{
    build_artist_lookup, normalize_key, resolve_canonical_artist, to_halfwidth_and_simp,
    ARTIST_ALIASES,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedInputIntent {
    BiliVideo {
        bvid: String,
        highlight_part: Option<u32>,
    },
    BiliAid {
        aid: u64,
        highlight_part: Option<u32>,
    },
    BiliShortLink {
        url: String,
    },
    BiliFav {
        media_id: u64,
    },
    BiliSpace {
        mid: u64,
    },
    ExternalPlaylistHint {
        platform: String,
        raw_url: String,
    },
    LocalOnly {
        query: String,
    },
    Keyword {
        query: String,
    },
}

#[derive(Debug, Clone)]
pub struct QueryAnalysis {
    pub raw_query: String,
    pub normalized_query: String,
    pub kind: QueryKind,
    pub target_artist: Option<String>,
    pub target_song: Option<String>,
    pub exempt_cover: bool,
    pub exempt_live: bool,
    pub exempt_instrumental: bool,
    pub exempt_ai: bool,
    pub exempt_noise: bool,
    pub exempt_compilation: bool,
}

/// Extract canonical BV id (`BV` prefix normalized to uppercase, 10 Base58 chars preserved verbatim).
pub fn extract_bvid_canonical(text: &str) -> Option<String> {
    static BV_RE: OnceLock<Regex> = OnceLock::new();
    let re = BV_RE.get_or_init(|| Regex::new(r"(?i)(?:^|[^0-9A-Za-z])(bv)([0-9A-Za-z]{10})(?:$|[^0-9A-Za-z])").unwrap());
    re.captures(text).map(|c| format!("BV{}", &c[2]))
}

/// Extract a clean `https://b23.tv/...` URL even when embedded inside Chinese mobile share copy.
pub fn extract_b23_url(text: &str) -> Option<String> {
    static B23_RE: OnceLock<Regex> = OnceLock::new();
    let re = B23_RE.get_or_init(|| Regex::new(r"(?i)(https?://b23\.tv/[0-9A-Za-z_-]+)").unwrap());
    re.captures(text).map(|c| {
        let raw = &c[1];
        if raw.to_ascii_lowercase().starts_with("http://") {
            format!("https://{}", &raw[7..])
        } else {
            raw.to_string()
        }
    })
}

fn extract_part_number(text: &str) -> Option<u32> {
    static P_RE: OnceLock<Regex> = OnceLock::new();
    let re = P_RE.get_or_init(|| Regex::new(r"(?i)[?&]p=(\d{1,4})\b").unwrap());
    re.captures(text)
        .and_then(|c| c[1].parse::<u32>().ok())
        .filter(|&n| n >= 1)
}

fn extract_aid(text: &str) -> Option<u64> {
    static AV_RE: OnceLock<Regex> = OnceLock::new();
    let re = AV_RE.get_or_init(|| Regex::new(r"(?i)(?:^|[^0-9A-Za-z])av(\d{4,12})(?:$|[^0-9A-Za-z])").unwrap());
    re.captures(text).and_then(|c| c[1].parse::<u64>().ok())
}

fn extract_fav_id(text: &str) -> Option<u64> {
    static FAV_URL_RE: OnceLock<Regex> = OnceLock::new();
    static ML_RE: OnceLock<Regex> = OnceLock::new();
    let fav_re = FAV_URL_RE.get_or_init(|| Regex::new(r"(?i)(?:fid=|media_id=)(\d{5,15})").unwrap());
    if let Some(id) = fav_re.captures(text).and_then(|c| c[1].parse::<u64>().ok()) {
        return Some(id);
    }
    let ml_re = ML_RE.get_or_init(|| Regex::new(r"(?i)(?:^|[^0-9A-Za-z])ml(\d{5,15})(?:$|[^0-9A-Za-z])").unwrap());
    ml_re.captures(text).and_then(|c| c[1].parse::<u64>().ok())
}

fn extract_space_mid(text: &str) -> Option<u64> {
    static SPACE_RE: OnceLock<Regex> = OnceLock::new();
    let re = SPACE_RE.get_or_init(|| Regex::new(r"(?i)space\.bilibili\.com/(\d{2,15})").unwrap());
    re.captures(text).and_then(|c| c[1].parse::<u64>().ok())
}

fn detect_external_playlist(text: &str) -> Option<(&'static str, String)> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let url_re = URL_RE.get_or_init(|| Regex::new(r"https?://[^\s]+").unwrap());
    let lower = text.to_lowercase();
    let platform = if lower.contains("music.163.com") {
        Some("网易云音乐")
    } else if lower.contains("y.qq.com") || lower.contains("qqmusic") {
        Some("QQ 音乐")
    } else if lower.contains("open.spotify.com/playlist") {
        Some("Spotify")
    } else if lower.contains("kugou.com") && (lower.contains("playlist") || lower.contains("special")) {
        Some("酷狗音乐")
    } else {
        None
    }?;
    let raw_url = url_re
        .find(text)
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| text.trim().to_string());
    Some((platform, raw_url))
}

/// Deterministic Smart Intent Router: classifies user input without ever issuing arbitrary-URL requests.
pub fn parse_input_intent(raw: &str) -> ParsedInputIntent {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ParsedInputIntent::Keyword {
            query: String::new(),
        };
    }

    // 1. Explicit local-only shortcut prefix (`local:xxx` / `本地:xxx`)
    if let Some(rest) = trimmed
        .strip_prefix("local:")
        .or_else(|| trimmed.strip_prefix("LOCAL:"))
        .or_else(|| trimmed.strip_prefix("本地:"))
        .or_else(|| trimmed.strip_prefix("本地："))
    {
        return ParsedInputIntent::LocalOnly {
            query: rest.trim().chars().take(120).collect(),
        };
    }

    // 2. External music platform playlist URL hint (never fetch arbitrarily here; guide to Import Workbench)
    if let Some((platform, raw_url)) = detect_external_playlist(trimmed) {
        return ParsedInputIntent::ExternalPlaylistHint {
            platform: platform.to_string(),
            raw_url,
        };
    }

    // 3. Bilibili shortlink (works even when wrapped in mobile share copy!)
    if let Some(url) = extract_b23_url(trimmed) {
        return ParsedInputIntent::BiliShortLink { url };
    }

    // 4. Bilibili favorite folder (`favlist`, `fid=`, or standalone `ml123456`)
    if let Some(media_id) = extract_fav_id(trimmed) {
        return ParsedInputIntent::BiliFav { media_id };
    }

    // 5. Bilibili BV id / video URL (with optional `?p=N`)
    if let Some(bvid) = extract_bvid_canonical(trimmed) {
        return ParsedInputIntent::BiliVideo {
            bvid,
            highlight_part: extract_part_number(trimmed),
        };
    }

    // 6. Bilibili AV id (`av12345`)
    if let Some(aid) = extract_aid(trimmed) {
        return ParsedInputIntent::BiliAid {
            aid,
            highlight_part: extract_part_number(trimmed),
        };
    }

    // 7. Bilibili uploader space link (`space.bilibili.com/{mid}`)
    if let Some(mid) = extract_space_mid(trimmed) {
        return ParsedInputIntent::BiliSpace { mid };
    }

    // 8. General keyword search (capped to 120 chars)
    let clamped: String = trimmed.chars().take(120).collect();
    ParsedInputIntent::Keyword { query: clamped }
}

/// Classify keyword sub-intent (`ArtistQuery` / `ArtistAndSong` / `UgcExplicit` / `SongOrGeneral`)
/// and extract adaptive exemptions so explicit searches for Live/Cover/Tutorial/AI are never penalized.
pub fn classify_query(query: &str, extra_known_artists: &HashSet<String>) -> QueryAnalysis {
    let trimmed = query.trim();
    let simp_lower = to_halfwidth_and_simp(trimmed).to_lowercase();
    let norm = normalize_key(trimmed);

    let exempt_cover = simp_lower.contains("翻唱")
        || has_ascii_word(&simp_lower, "cover")
        || simp_lower.contains("弹唱");
    let exempt_live = simp_lower.contains("现场")
        || has_ascii_word(&simp_lower, "live")
        || simp_lower.contains("演唱会")
        || simp_lower.contains("歌回")
        || simp_lower.contains("音乐节");
    let exempt_instrumental = simp_lower.contains("伴奏")
        || simp_lower.contains("纯音乐")
        || simp_lower.contains("钢琴")
        || simp_lower.contains("吉他")
        || simp_lower.contains("演奏")
        || simp_lower.contains("消音")
        || has_ascii_word(&simp_lower, "instrumental")
        || has_ascii_word(&simp_lower, "ost");
    let exempt_ai = simp_lower.contains("ai翻唱")
        || simp_lower.contains("ai演唱")
        || simp_lower.starts_with("ai")
        || has_ascii_word(&simp_lower, "ai")
        || has_ascii_word(&simp_lower, "rvc")
        || has_ascii_word(&simp_lower, "svc");
    let exempt_noise = simp_lower.contains("教学")
        || simp_lower.contains("教程")
        || simp_lower.contains("扒谱")
        || simp_lower.contains("吉他谱")
        || simp_lower.contains("钢琴谱")
        || simp_lower.contains("简谱")
        || simp_lower.contains("鬼畜")
        || has_ascii_word(&simp_lower, "reaction")
        || simp_lower.contains("解说")
        || simp_lower.contains("乐评")
        || simp_lower.contains("remix")
        || has_ascii_word(&simp_lower, "dj");
    let exempt_compilation = simp_lower.contains("合集")
        || simp_lower.contains("串烧")
        || simp_lower.contains("全集")
        || simp_lower.contains("歌单")
        || simp_lower.contains("歌回")
        || simp_lower.contains("1小时")
        || simp_lower.contains("一小时")
        || simp_lower.contains("循环")
        || simp_lower.contains("盘点");

    let ugc_explicit = exempt_cover
        || exempt_ai
        || exempt_noise
        || exempt_compilation
        || simp_lower.contains("歌回")
        || simp_lower.contains("vocaloid")
        || simp_lower.contains("洛天依")
        || simp_lower.contains("初音")
        || simp_lower.contains("弹唱")
        || simp_lower.contains("up主");

    let artist_lookup = build_artist_lookup(extra_known_artists);

    // 1. Exact artist match (canonical or alias or local library artist)
    if let Some(canon) = resolve_canonical_artist(trimmed) {
        return QueryAnalysis {
            raw_query: trimmed.to_string(),
            normalized_query: norm,
            kind: QueryKind::ArtistQuery,
            target_artist: Some(canon.to_string()),
            target_song: None,
            exempt_cover,
            exempt_live,
            exempt_instrumental,
            exempt_ai,
            exempt_noise,
            exempt_compilation,
        };
    }
    if norm.len() >= 2 && artist_lookup.contains(&norm) && !ugc_explicit {
        // Recover original casing from extra_known_artists if available
        let display = extra_known_artists
            .iter()
            .find(|a| normalize_key(a) == norm)
            .cloned()
            .unwrap_or_else(|| trimmed.to_string());
        return QueryAnalysis {
            raw_query: trimmed.to_string(),
            normalized_query: norm,
            kind: QueryKind::ArtistQuery,
            target_artist: Some(display),
            target_song: None,
            exempt_cover,
            exempt_live,
            exempt_instrumental,
            exempt_ai,
            exempt_noise,
            exempt_compilation,
        };
    }

    // 2. Check Artist + Song split (whitespace-separated OR concatenated like "周杰伦晴天")
    let (target_artist, target_song) = split_artist_and_song(trimmed, extra_known_artists, &artist_lookup);

    if ugc_explicit {
        return QueryAnalysis {
            raw_query: trimmed.to_string(),
            normalized_query: norm,
            kind: QueryKind::UgcExplicit,
            target_artist,
            target_song,
            exempt_cover,
            exempt_live,
            exempt_instrumental,
            exempt_ai,
            exempt_noise,
            exempt_compilation,
        };
    }

    if target_artist.is_some() && target_song.is_some() {
        return QueryAnalysis {
            raw_query: trimmed.to_string(),
            normalized_query: norm,
            kind: QueryKind::ArtistAndSong,
            target_artist,
            target_song,
            exempt_cover,
            exempt_live,
            exempt_instrumental,
            exempt_ai,
            exempt_noise,
            exempt_compilation,
        };
    }

    QueryAnalysis {
        raw_query: trimmed.to_string(),
        normalized_query: norm,
        kind: QueryKind::SongOrGeneral,
        target_artist,
        target_song: Some(trimmed.to_string()),
        exempt_cover,
        exempt_live,
        exempt_instrumental,
        exempt_ai,
        exempt_noise,
        exempt_compilation,
    }
}

fn has_ascii_word(haystack_lower: &str, word: &str) -> bool {
    haystack_lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|w| w == word)
}

fn split_artist_and_song(
    trimmed: &str,
    extra_known_artists: &HashSet<String>,
    artist_lookup: &HashSet<String>,
) -> (Option<String>, Option<String>) {
    // A. Whitespace / hyphen separated tokens: e.g. "周杰伦 晴天", "晴天 周杰伦", "Taylor Swift Cruel Summer"
    let parts: Vec<&str> = trimmed
        .split(|c: char| c.is_whitespace() || matches!(c, '-' | '—' | '–' | '/' | '·'))
        .filter(|s| !s.is_empty())
        .collect();

    if parts.len() >= 2 {
        // Try first 1..=2 tokens as artist
        for take_n in (1..=parts.len().min(3) - 1).rev() {
            let head = parts[..take_n].join(" ");
            let tail = parts[take_n..].join(" ");
            if let Some(canon) = resolve_canonical_artist(&head) {
                return (Some(canon.to_string()), Some(tail));
            }
            let hk = normalize_key(&head);
            if hk.len() >= 2 && artist_lookup.contains(&hk) {
                return (Some(head), Some(tail));
            }
        }
        // Try last 1..=2 tokens as artist: e.g. "晴天 周杰伦"
        for take_n in (1..=parts.len().min(3) - 1).rev() {
            let split_at = parts.len() - take_n;
            let head = parts[..split_at].join(" ");
            let tail = parts[split_at..].join(" ");
            if let Some(canon) = resolve_canonical_artist(&tail) {
                return (Some(canon.to_string()), Some(head));
            }
            let tk = normalize_key(&tail);
            if tk.len() >= 2 && artist_lookup.contains(&tk) {
                return (Some(tail), Some(head));
            }
        }
    }

    // B. No-space CJK concatenation: e.g. "周杰伦晴天" or "晴天周杰伦"
    let simp = to_halfwidth_and_simp(trimmed);
    let mut best_prefix: Option<(usize, String, String)> = None;
    let mut candidates: Vec<(&str, String)> = Vec::new();
    for &(canon, aliases) in ARTIST_ALIASES {
        candidates.push((canon, to_halfwidth_and_simp(canon)));
        for &a in aliases {
            if a.chars().count() >= 2 {
                candidates.push((canon, to_halfwidth_and_simp(a)));
            }
        }
    }
    for extra in extra_known_artists {
        if extra.chars().count() >= 2 {
            candidates.push((extra.as_str(), to_halfwidth_and_simp(extra)));
        }
    }

    let simp_lower = simp.to_lowercase();
    for (canon, needle) in &candidates {
        let nl = needle.to_lowercase();
        if nl.chars().count() < 2 || nl.len() >= simp_lower.len() {
            continue;
        }
        if simp_lower.starts_with(&nl) && simp.is_char_boundary(needle.len()) {
            let rest = simp[needle.len()..].trim();
            if !rest.is_empty() {
                let replace = best_prefix
                    .as_ref()
                    .map(|(len, _, _)| needle.len() > *len)
                    .unwrap_or(true);
                if replace {
                    best_prefix = Some((needle.len(), (*canon).to_string(), rest.to_string()));
                }
            }
        } else if simp_lower.ends_with(&nl) && simp.is_char_boundary(simp.len() - needle.len()) {
            let rest = simp[..simp.len() - needle.len()].trim();
            if !rest.is_empty() {
                let replace = best_prefix
                    .as_ref()
                    .map(|(len, _, _)| needle.len() > *len)
                    .unwrap_or(true);
                if replace {
                    best_prefix = Some((needle.len(), (*canon).to_string(), rest.to_string()));
                }
            }
        }
    }

    if let Some((_, artist, song)) = best_prefix {
        return (Some(artist), Some(song));
    }

    (None, None)
}
