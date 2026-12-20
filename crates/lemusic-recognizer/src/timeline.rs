use lemusic_domain::{AnalysisMethod, MusicSegment};
use regex::Regex;

const NON_MUSIC_CHAPTER_KEYWORDS: &[&str] = &[
    "片头", "开场", "前言", "闲聊", "杂谈", "唠嗑", "聊天", "说话", "片尾", "三连", "结语",
    "尾声", "致谢", "鸣谢", "广告", "赞助", "恰饭", "预告", "花絮", "简介", "说明", "intro",
    "outro", "talk", "chat", "mc", "ending",
];

/// Filter official Bilibili chapters to keep only music sections
pub fn filter_music_chapters(chapters: Vec<MusicSegment>) -> Vec<MusicSegment> {
    let filtered: Vec<MusicSegment> = chapters
        .into_iter()
        .filter(|seg| {
            let title_lower = seg
                .suggested_title
                .as_deref()
                .unwrap_or("")
                .to_lowercase();
            !NON_MUSIC_CHAPTER_KEYWORDS
                .iter()
                .any(|kw| title_lower.contains(kw))
        })
        .collect();
    filtered
}

/// Parse timestamps from video description or top comments (e.g. "01:23 晴天", "空降 00:35")
pub fn parse_timeline_text(
    text: &str,
    total_dur_ms: u64,
    method: AnalysisMethod,
) -> Vec<MusicSegment> {
    if text.trim().is_empty() || total_dur_ms < 20_000 {
        return vec![];
    }

    // Special case: single "空降/正片/开口 00:32" jump marker in comments
    let jump_re =
        Regex::new(r"(?i)(?:空降|正片|开口|前奏|歌曲开始|直接听|指路)\D{0,6}(\d{1,2}:\d{2}(?::\d{2})?)")
            .unwrap();

    // Multi-track timestamp lines: "00:15 晴天" or "1:02:10 - 稻香"
    let line_re =
        Regex::new(r"(?m)^\s*(?:\d+[\.\)、]\s*)?[\[\(【]?(\d{1,2}:\d{2}(?::\d{2})?)[\]\)】]?\s*[-–—:：\s]*(.*)$")
            .unwrap();

    let mut entries: Vec<(u64, String)> = Vec::new();
    for cap in line_re.captures_iter(text) {
        if let Some(ts_ms) = parse_timestamp_ms(&cap[1]) {
            if ts_ms < total_dur_ms.saturating_sub(10_000) {
                let label = cap[2].trim().trim_matches(['-', '—', '·', '《', '》']).trim().to_string();
                entries.push((ts_ms, label));
            }
        }
    }

    entries.sort_by_key(|(ts, _)| *ts);
    entries.dedup_by_key(|(ts, _)| *ts);

    // If multiple timeline items found (like a song compilation / 歌回), convert to segments
    if entries.len() >= 2 {
        let mut segments = Vec::new();
        for i in 0..entries.len() {
            let (start_ms, ref label) = entries[i];
            let end_ms = if i + 1 < entries.len() {
                entries[i + 1].0
            } else {
                total_dur_ms
            };
            let label_lower = label.to_lowercase();
            let is_non_music = NON_MUSIC_CHAPTER_KEYWORDS
                .iter()
                .any(|kw| label_lower.contains(kw));
            if !is_non_music && end_ms > start_ms + 18_000 {
                segments.push(MusicSegment {
                    start_ms,
                    end_ms,
                    confidence: 0.90,
                    suggested_title: if label.is_empty() {
                        None
                    } else {
                        Some(label.clone())
                    },
                    method,
                });
            }
        }
        if !segments.is_empty() {
            return segments;
        }
    }

    // Fallback: single jump-to-music marker ("空降 00:28")
    if let Some(cap) = jump_re.captures(text) {
        if let Some(start_ms) = parse_timestamp_ms(&cap[1]) {
            if start_ms >= 3_000 && start_ms < total_dur_ms.saturating_sub(20_000) {
                return vec![MusicSegment {
                    start_ms,
                    end_ms: total_dur_ms,
                    confidence: 0.85,
                    suggested_title: None,
                    method,
                }];
            }
        }
    }

    vec![]
}

fn parse_timestamp_ms(ts: &str) -> Option<u64> {
    let parts: Vec<u64> = ts.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [m, s] if *s < 60 => Some((m * 60 + s) * 1000),
        [h, m, s] if *m < 60 && *s < 60 => Some((h * 3600 + m * 60 + s) * 1000),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_song_compilation_timeline() {
        let desc = "歌单时间轴：\n00:00 片头闲聊\n00:25 晴天 - 周杰伦\n04:55 稻香 - 周杰伦\n08:40 片尾求三连";
        let segs = parse_timeline_text(desc, 9 * 60 * 1000, AnalysisMethod::Description);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].start_ms, 25_000);
        assert_eq!(segs[0].end_ms, 295_000);
        assert_eq!(segs[0].suggested_title.as_deref(), Some("晴天 - 周杰伦"));
        assert_eq!(segs[1].start_ms, 295_000);
        assert_eq!(segs[1].end_ms, 520_000);
    }

    #[test]
    fn test_parse_single_jump_comment() {
        let comment = "兄弟们空降 00:34 直接听副歌！";
        let segs = parse_timeline_text(comment, 240_000, AnalysisMethod::Comment);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].start_ms, 34_000);
    }
}
