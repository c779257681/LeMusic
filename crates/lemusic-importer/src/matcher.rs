use lemusic_domain::{BiliSearchCandidate, ImportMatchStatus, ImportPreference, ImportTrackInput};
use lemusic_provider::{is_bili_music_tid, BiliProvider};

const NOISE_BLACKLIST: &[&str] = &[
    "教学", "教程", "扒谱", "伴奏", "消音", "纯伴奏", "吉他谱", "钢琴谱", "简谱", "reaction",
    "解说", "盘点", "鬼畜", "混剪", "调音", "翻跳", "舞蹈", "宅舞", "手书", "mad", "amv",
    "测评", "开箱", "试听片段", "铃声", "bgm合集",
];

const QUALITY_CLUES: &[&str] = &["hi-res", "无损", "纯享", "官方", "mv", "完整版", "高音质", "flac"];

/// Match one external song against Bilibili search candidates using the 100-point weighted scoring model
pub async fn match_track_on_bilibili(
    provider: &BiliProvider,
    item: &ImportTrackInput,
    pref: &ImportPreference,
) -> (ImportMatchStatus, f32, Vec<BiliSearchCandidate>) {
    let primary_artist = item
        .raw_artist
        .split(['/', '、', ','])
        .next()
        .unwrap_or("")
        .trim();

    let query = if primary_artist.is_empty() {
        item.raw_title.clone()
    } else {
        format!("{} {}", item.raw_title, primary_artist)
    };

    let mut raw_candidates = provider
        .search_videos(&query, false, "totalrank", 1)
        .await
        .unwrap_or_default();

    // Fallback search with title only if combined query yielded nothing
    if raw_candidates.is_empty() && !primary_artist.is_empty() {
        raw_candidates = provider
            .search_videos(&item.raw_title, true, "totalrank", 1)
            .await
            .unwrap_or_default();
    }

    if raw_candidates.is_empty() {
        return (ImportMatchStatus::Failed, 0.0, vec![]);
    }

    let mut scored: Vec<BiliSearchCandidate> = raw_candidates
        .into_iter()
        .map(|mut c| {
            let (score, reason) = score_candidate(&c, item, primary_artist, pref);
            c.match_score = score;
            c.score_reason = reason;
            c
        })
        .collect();

    scored.sort_by(|a, b| {
        b.match_score
            .partial_cmp(&a.match_score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scored.truncate(5);

    let best_score = scored.first().map(|c| c.match_score).unwrap_or(0.0);
    let status = if best_score >= pref.auto_accept_score {
        ImportMatchStatus::AutoOk
    } else if best_score >= 48.0 {
        ImportMatchStatus::Review
    } else {
        ImportMatchStatus::Failed
    };

    (status, best_score, scored)
}

/// 100-point Multi-Dimensional Weighted Matching Formula:
/// - Title text similarity: 30 pts
/// - Artist/performer match: 20 pts
/// - Duration fitness (crucial anti-commentary filter): 25 pts
/// - Music zone authority: 15 pts
/// - Quality clues & popularity: 10 pts
/// - Noise blacklist penalty: -35 pts
pub fn score_candidate(
    cand: &BiliSearchCandidate,
    item: &ImportTrackInput,
    primary_artist: &str,
    pref: &ImportPreference,
) -> (f32, String) {
    let cand_title_l = normalize_text(&cand.title);
    let cand_up_l = normalize_text(&cand.uploader);
    let target_title_l = normalize_text(&item.raw_title);
    let target_artist_l = normalize_text(primary_artist);

    let mut score = 0.0f32;
    let mut notes = Vec::new();

    // 1. Title similarity (30 pts)
    if !target_title_l.is_empty() {
        if cand_title_l.contains(&target_title_l) {
            score += 30.0;
            notes.push("标题精确命中");
        } else {
            let overlap = token_overlap_ratio(&target_title_l, &cand_title_l);
            score += overlap * 26.0;
        }
    }

    // 2. Artist match (20 pts)
    if !target_artist_l.is_empty() {
        if cand_title_l.contains(&target_artist_l) || cand_up_l.contains(&target_artist_l) {
            score += 20.0;
            notes.push("歌手匹配");
        }
    } else {
        score += 10.0;
    }

    // Cover preference handling
    let is_cover = cand_title_l.contains("翻唱") || cand_title_l.contains("cover");
    if is_cover && !pref.allow_covers && !target_title_l.contains("翻唱") {
        score -= 14.0;
        notes.push("翻唱降权");
    }

    // 3. Duration fitness (25 pts)
    if let Some(target_dur) = item.raw_duration_ms {
        if target_dur > 15_000 && cand.duration_ms > 0 {
            let diff_sec = (cand.duration_ms as i64 - target_dur as i64).abs() / 1000;
            if diff_sec <= 10 {
                score += 25.0;
                notes.push("时长高度吻合");
            } else if diff_sec <= 30 {
                score += 18.0;
                notes.push("时长吻合(含片头尾)");
            } else if diff_sec <= 60 {
                score += 8.0;
            } else if diff_sec > 90 {
                score -= 22.0;
                notes.push("时长偏差过大");
            }
        }
    } else {
        // Without reference duration, reward typical song duration (1.5m ~ 7.5m)
        if cand.duration_ms >= 90_000 && cand.duration_ms <= 450_000 {
            score += 16.0;
        } else if cand.duration_ms < 45_000 || cand.duration_ms > 900_000 {
            score -= 15.0;
        }
    }

    // 4. Zone authority (15 pts)
    if is_bili_music_tid(cand.tid) {
        score += 15.0;
        notes.push("音乐分区");
    }

    // 5. Quality & popularity clues (10 pts)
    if QUALITY_CLUES.iter().any(|k| cand_title_l.contains(k)) {
        score += if pref.prefer_official { 6.0 } else { 4.0 };
        notes.push("高音质/官方标识");
    }
    score += ((cand.play_count as f32 + 1.0).log10() * 0.8).clamp(0.0, 4.0);

    // 6. Blacklist filter (-35 pts)
    let raw_lower = item.raw_title.to_lowercase();
    for &bad in NOISE_BLACKLIST {
        if cand_title_l.contains(bad) && !raw_lower.contains(bad) {
            score -= 35.0;
            notes.push("疑似非原曲(教学/解说/鬼畜)");
            break;
        }
    }

    (score.clamp(0.0, 100.0), notes.join(" · "))
}

fn normalize_text(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric() || ('\u{4e00}'..='\u{9fff}').contains(c))
        .collect()
}

fn token_overlap_ratio(needle: &str, haystack: &str) -> f32 {
    let needle_chars: Vec<char> = needle.chars().collect();
    if needle_chars.is_empty() {
        return 0.0;
    }
    let matched = needle_chars
        .iter()
        .filter(|&&c| haystack.contains(c))
        .count();
    matched as f32 / needle_chars.len() as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_matcher_prefers_exact_song_over_guitar_tutorial() {
        let item = ImportTrackInput {
            raw_title: "晴天".into(),
            raw_artist: "周杰伦".into(),
            raw_album: None,
            raw_duration_ms: Some(269_000),
        };
        let good = BiliSearchCandidate {
            bvid: "BV1good000001".into(),
            cid: None,
            title: "【Hi-Res无损】周杰伦《晴天》官方MV纯享版".into(),
            uploader: "周杰伦官方".into(),
            uploader_mid: 1,
            cover_url: String::new(),
            duration_ms: 271_000,
            play_count: 5_000_000,
            tid: 3,
            match_score: 0.0,
            score_reason: String::new(),
        };
        let tutorial = BiliSearchCandidate {
            bvid: "BV1bad0000002".into(),
            cid: None,
            title: "周杰伦晴天吉他教学 零基础扒谱教程".into(),
            uploader: "吉他老师".into(),
            uploader_mid: 2,
            cover_url: String::new(),
            duration_ms: 680_000,
            play_count: 200_000,
            tid: 59,
            match_score: 0.0,
            score_reason: String::new(),
        };
        let pref = ImportPreference::default();
        let (s_good, _) = score_candidate(&good, &item, "周杰伦", &pref);
        let (s_bad, _) = score_candidate(&tutorial, &item, "周杰伦", &pref);
        assert!(s_good >= 85.0, "expected >=85, got {s_good}");
        assert!(s_bad < 40.0, "expected <40, got {s_bad}");
    }
}
