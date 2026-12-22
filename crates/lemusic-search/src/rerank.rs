use std::collections::{HashMap, HashSet};

use lemusic_domain::{
    verified_label_by_mid, BiliSearchCandidate, QueryKind, SearchResultItem, SearchVersionFilter,
    VersionTag,
};

use crate::intent::QueryAnalysis;
use crate::normalize::{
    canonical_work_key, normalize_key, primary_artist, resolve_canonical_artist,
    to_halfwidth_and_simp, tokenize,
};
use crate::title_parser::{NoiseFlag, ParsedTitle};

pub fn is_music_tid(tid: u32) -> bool {
    matches!(
        tid,
        3 | 28 | 29 | 30 | 31 | 59 | 130 | 193 | 194 | 243 | 244 | 266 | 267
    )
}

pub struct RerankContext<'a> {
    pub query: &'a QueryAnalysis,
    pub verified_mids: &'a HashSet<u64>,
    pub library_bvids: &'a HashSet<String>,
    pub disliked_ids: &'a HashSet<String>,
}

/// 100-point music-oriented reranker for Bilibili direct search (`sort = Smart`).
/// Returns `(score, badges)` with deterministic clamping to `[0.0, 100.0]`.
pub fn score_bili_candidate(
    cand: &BiliSearchCandidate,
    parsed: &ParsedTitle,
    ctx: &RerankContext<'_>,
) -> (f32, Vec<String>) {
    let mut score = 0.0f32;
    let mut badges: Vec<String> = Vec::new();
    let mut push_badge = |b: &str| {
        if !badges.iter().any(|x| x == b) {
            badges.push(b.to_string());
        }
    };

    let q = ctx.query;
    let title_norm = normalize_key(&parsed.title);
    let artist_norm = normalize_key(&primary_artist(&parsed.artist));
    let origin_norm = normalize_key(&cand.title);
    let uploader_norm = normalize_key(&cand.uploader);
    let combined_norm = format!("{title_norm} {artist_norm} {origin_norm} {uploader_norm}");

    // 1. Text & Entity Relevance (0 ~ 38 pts) + hard gate for official boost
    let mut relevance = 0.0f32;
    let mut token_coverage = 0.0f32;

    match q.kind {
        QueryKind::ArtistQuery => {
            let target = q.target_artist.as_deref().unwrap_or(&q.raw_query);
            let target_canon = resolve_canonical_artist(target).unwrap_or(target);
            let target_norm = normalize_key(target_canon);
            let parsed_canon = resolve_canonical_artist(&parsed.artist).unwrap_or(&parsed.artist);
            let parsed_canon_norm = normalize_key(parsed_canon);

            if !target_norm.is_empty() && parsed.artist_reliable && parsed_canon_norm == target_norm {
                relevance = 34.0;
                token_coverage = 1.0;
            } else if !target_norm.is_empty()
                && (artist_norm.contains(&target_norm) || origin_norm.contains(&target_norm))
            {
                // Mentioned in title (could be a tribute / "sounds like" / guest mention)
                let simp_origin = to_halfwidth_and_simp(&cand.title).to_lowercase();
                let is_tribute_mention = simp_origin.contains("风格")
                    || simp_origin.contains("像")
                    || simp_origin.contains("致敬")
                    || simp_origin.contains("写给");
                relevance = if is_tribute_mention { 10.0 } else { 24.0 };
                token_coverage = if is_tribute_mention { 0.45 } else { 0.85 };
            } else if !target_norm.is_empty() && uploader_norm.contains(&target_norm) {
                relevance = 22.0;
                token_coverage = 0.8;
            }
        }
        QueryKind::ArtistAndSong => {
            let ta = q.target_artist.as_deref().unwrap_or("");
            let ts = q.target_song.as_deref().unwrap_or("");
            let ta_norm = normalize_key(resolve_canonical_artist(ta).unwrap_or(ta));
            let ts_norm = normalize_key(ts);

            let song_exact = !ts_norm.is_empty() && title_norm == ts_norm;
            let song_hit = song_exact || (!ts_norm.is_empty() && origin_norm.contains(&ts_norm));
            let parsed_art_canon =
                normalize_key(resolve_canonical_artist(&parsed.artist).unwrap_or(&parsed.artist));
            let artist_hit = !ta_norm.is_empty()
                && (parsed_art_canon == ta_norm
                    || artist_norm.contains(&ta_norm)
                    || origin_norm.contains(&ta_norm));

            if song_exact && artist_hit {
                relevance = 38.0;
                token_coverage = 1.0;
            } else if song_hit && artist_hit {
                relevance = 34.0;
                token_coverage = 1.0;
            } else if song_hit {
                relevance = 22.0;
                token_coverage = 0.65;
            } else if artist_hit {
                relevance = 14.0;
                token_coverage = 0.45;
            }
        }
        _ => {
            let q_norm = &q.normalized_query;
            if !q_norm.is_empty() {
                if title_norm == *q_norm {
                    relevance = 38.0;
                    token_coverage = 1.0;
                } else if title_norm.contains(q_norm) || origin_norm.contains(q_norm) {
                    relevance = 32.0;
                    token_coverage = 1.0;
                } else {
                    let tokens = tokenize(&q.raw_query);
                    if !tokens.is_empty() {
                        let hit = tokens
                            .iter()
                            .filter(|t| combined_norm.contains(&normalize_key(t)))
                            .count();
                        token_coverage = hit as f32 / tokens.len() as f32;
                        relevance = if hit == tokens.len() {
                            28.0
                        } else {
                            token_coverage * 24.0
                        };
                    }
                }
            }
        }
    }
    score += relevance;

    // 2. Verified record label & music zone authority (0 ~ 22 pts)
    let is_verified_label = is_strictly_verified_label(cand.uploader_mid, ctx.verified_mids);
    let has_hard_noise = parsed.noise_flags.iter().any(|f| match f {
        NoiseFlag::AiCover => !q.exempt_ai,
        NoiseFlag::Tutorial | NoiseFlag::Commentary => !q.exempt_noise,
        NoiseFlag::Trailer => true,
        NoiseFlag::Mashup => !q.exempt_compilation,
    });

    if is_verified_label {
        push_badge("官方厂牌");
        let valid_song_dur = (75_000..=660_000).contains(&cand.duration_ms) || cand.duration_ms == 0;
        if token_coverage >= 0.5 && relevance >= 24.0 && !has_hard_noise && valid_song_dur {
            score += 15.0;
        }
    }

    if is_music_tid(cand.tid) {
        score += 7.0;
        if matches!(cand.tid, 193 | 28) {
            score += 2.0;
        }
    }

    // 3. Version & Musicality Matching (-40 ~ +18 pts)
    if parsed.has_quality_clue && !has_hard_noise {
        score += 8.0;
    }

    let has_mv = parsed.version_tags.contains(&VersionTag::OfficialMv);
    let has_live = parsed.version_tags.contains(&VersionTag::Live);
    let has_cover = parsed.version_tags.contains(&VersionTag::Cover);
    let has_ai = parsed.version_tags.contains(&VersionTag::AiCover);
    let has_inst = parsed.version_tags.contains(&VersionTag::Instrumental);
    let has_remix = parsed.version_tags.contains(&VersionTag::Remix);
    let has_comp = parsed.version_tags.contains(&VersionTag::Compilation);

    if has_mv {
        push_badge("官方MV");
        score += 8.0;
    } else if !has_live && !has_cover && !has_ai && !has_inst && !has_remix && !has_comp && !has_hard_noise {
        score += 6.0;
    }

    if has_live {
        push_badge("现场");
        score += if q.exempt_live { 10.0 } else { -2.0 };
    }
    if has_cover {
        push_badge("翻唱");
        score += if q.exempt_cover { 10.0 } else { -12.0 };
    }
    if has_ai {
        push_badge("AI翻唱");
        score += if q.exempt_ai { 10.0 } else { -40.0 };
    }
    if has_inst {
        push_badge("伴奏/纯音乐");
        score += if q.exempt_instrumental { 10.0 } else { -24.0 };
    }
    if has_remix {
        push_badge("Remix");
        score += if q.exempt_noise { 6.0 } else { -14.0 };
    }
    if has_comp {
        push_badge("合集");
        if !q.exempt_compilation {
            score -= 36.0;
        }
    }

    // Additional non-music noise penalties (tutorials, trailers, commentary, reactions)
    if !has_ai {
        for flag in &parsed.noise_flags {
            match flag {
                NoiseFlag::Trailer => {
                    score -= 40.0;
                    break;
                }
                NoiseFlag::Tutorial | NoiseFlag::Commentary if !q.exempt_noise => {
                    score -= 40.0;
                    break;
                }
                NoiseFlag::Mashup if !q.exempt_compilation && !has_comp => {
                    score -= 36.0;
                    break;
                }
                _ => {}
            }
        }
    }

    // 4. Duration Fitness (-18 ~ +12 pts)
    if cand.duration_ms > 0 {
        let max_good = if q.exempt_live { 1_200_000 } else { 450_000 };
        if cand.duration_ms >= 90_000 && cand.duration_ms <= max_good {
            score += 12.0;
        } else if cand.duration_ms >= 60_000 && cand.duration_ms <= 660_000 {
            score += 6.0;
        } else if cand.duration_ms < 35_000 {
            score -= 18.0;
        } else if cand.duration_ms > 1_200_000 && !q.exempt_compilation && !q.exempt_live {
            score -= 14.0;
        }
    }

    // 5. Log-smoothed popularity (0 ~ 6 pts)
    score += ((cand.play_count as f32 + 1.0).log10() * 0.85).clamp(0.0, 6.0);

    // 6. Library & explicit dislike signals (never hides on active search)
    if ctx.library_bvids.contains(&cand.bvid) {
        score += 4.0;
        push_badge("在曲库中");
    }
    let track_id = format!("bili:{}:p1", cand.bvid);
    if ctx.disliked_ids.contains(&track_id) {
        score -= 6.0;
    }

    (score.clamp(0.0, 100.0), badges)
}

/// Strictly verifies a label MID against built-in certified MIDs and storage-verified MIDs.
/// Zero NEVER matches.
pub fn is_strictly_verified_label(mid: u64, extra_verified_mids: &HashSet<u64>) -> bool {
    if mid == 0 {
        return false;
    }
    verified_label_by_mid(mid).is_some() || extra_verified_mids.contains(&mid)
}

/// Version filter check for UI version chips.
pub fn matches_version_filter(item: &SearchResultItem, filter: SearchVersionFilter) -> bool {
    match filter {
        SearchVersionFilter::All => true,
        SearchVersionFilter::OriginalOnly => {
            !item.version_tags.contains(&VersionTag::Cover)
                && !item.version_tags.contains(&VersionTag::AiCover)
                && !item.version_tags.contains(&VersionTag::Instrumental)
                && !item.version_tags.contains(&VersionTag::Remix)
                && !item.version_tags.contains(&VersionTag::Compilation)
        }
        SearchVersionFilter::Live => item.version_tags.contains(&VersionTag::Live),
        SearchVersionFilter::Cover => {
            item.version_tags.contains(&VersionTag::Cover)
                || item.version_tags.contains(&VersionTag::AiCover)
        }
        SearchVersionFilter::Instrumental => item.version_tags.contains(&VersionTag::Instrumental),
    }
}

/// Deduplicate by `bvid` and fold duplicate reposts of the same song (`canonical_work_key`)
/// into `alternatives`. Especially crucial when searching for an artist so the top 20 results
/// showcase 20 distinct songs instead of 6 reposts of the same hit!
pub fn dedup_and_fold_results(
    items: Vec<SearchResultItem>,
    fold_same_work: bool,
) -> Vec<SearchResultItem> {
    let mut seen_bvid: HashSet<String> = HashSet::new();
    let mut out: Vec<SearchResultItem> = Vec::with_capacity(items.len());
    let mut work_index: HashMap<String, usize> = HashMap::new();

    for item in items {
        let dedup_key = item
            .track
            .bvid
            .as_ref()
            .map(|b| format!("{b}:p{}", item.track.part_index))
            .unwrap_or_else(|| item.track.id.clone());
        if !seen_bvid.insert(dedup_key) {
            continue;
        }

        if fold_same_work {
            let wk = item.work_key.clone().unwrap_or_else(|| {
                if item.artist_reliable && !item.track.artist.is_empty() {
                    canonical_work_key(&item.track.artist, &item.track.title)
                } else {
                    String::new()
                }
            });
            let valid_wk = !wk.is_empty() && !wk.starts_with("::") && !wk.ends_with("::");
            if valid_wk {
                if let Some(&primary_idx) = work_index.get(&wk) {
                    let primary_dur = out[primary_idx].track.total_dur_ms;
                    let this_dur = item.track.total_dur_ms;
                    let dur_close = primary_dur == 0
                        || this_dur == 0
                        || primary_dur.abs_diff(this_dur) <= 25_000;
                    let same_live = out[primary_idx].version_tags.contains(&VersionTag::Live)
                        == item.version_tags.contains(&VersionTag::Live);
                    if dur_close && same_live && out[primary_idx].alternatives.len() < 4 {
                        out[primary_idx].alternatives.push(item);
                        continue;
                    }
                } else {
                    work_index.insert(wk, out.len());
                }
            }
        }

        out.push(item);
    }

    out
}

/// 100-point precision source matcher used by lazy source binding (`resolve_search_source`)
/// when binding a canonical song (`title`, `artist`, `reference_duration_ms`) to the best Bilibili video.
pub fn score_source_match_for_work(
    cand: &BiliSearchCandidate,
    parsed: &ParsedTitle,
    target_title: &str,
    target_artist: &str,
    reference_duration_ms: Option<u64>,
    allow_covers: bool,
    verified_mids: &HashSet<u64>,
) -> f32 {
    let target_title_n = normalize_key(target_title);
    let target_artist_canon = resolve_canonical_artist(target_artist).unwrap_or(target_artist);
    let target_artist_n = normalize_key(target_artist_canon);

    let parsed_title_n = normalize_key(&parsed.title);
    let origin_n = normalize_key(&cand.title);
    let parsed_artist_n =
        normalize_key(resolve_canonical_artist(&parsed.artist).unwrap_or(&parsed.artist));
    let uploader_n = normalize_key(&cand.uploader);

    let mut score = 0.0f32;

    // 1. Title match (32 pts)
    if !target_title_n.is_empty() {
        if parsed_title_n == target_title_n {
            score += 32.0;
        } else if origin_n.contains(&target_title_n) {
            score += 28.0;
        } else {
            let t_chars: Vec<char> = target_title_n.chars().collect();
            let matched = t_chars.iter().filter(|&&c| origin_n.contains(c)).count();
            score += (matched as f32 / t_chars.len().max(1) as f32) * 20.0;
        }
    }

    // 2. Artist match (20 pts)
    if !target_artist_n.is_empty() {
        if parsed_artist_n == target_artist_n
            || origin_n.contains(&target_artist_n)
            || uploader_n.contains(&target_artist_n)
        {
            score += 20.0;
        }
    } else {
        score += 10.0;
    }

    // 3. Reference duration accuracy (26 pts — kills tutorials, teasers & mashups!)
    if let Some(ref_dur) = reference_duration_ms.filter(|&d| d > 15_000) {
        if cand.duration_ms > 0 {
            let diff_sec = cand.duration_ms.abs_diff(ref_dur) / 1000;
            if diff_sec <= 8 {
                score += 26.0;
            } else if diff_sec <= 25 {
                score += 19.0;
            } else if diff_sec <= 50 {
                score += 9.0;
            } else if diff_sec > 90 {
                score -= 26.0;
            }
        }
    } else if (90_000..=450_000).contains(&cand.duration_ms) {
        score += 16.0;
    } else if cand.duration_ms < 45_000 || cand.duration_ms > 900_000 {
        score -= 18.0;
    }

    // 4. Music zone & verified label (16 pts)
    if is_music_tid(cand.tid) {
        score += 10.0;
    }
    let has_noise = !parsed.noise_flags.is_empty();
    if is_strictly_verified_label(cand.uploader_mid, verified_mids) && !has_noise {
        score += 10.0;
    } else if parsed.has_quality_clue && !has_noise {
        score += 6.0;
    }

    // 5. Log popularity (4 pts)
    score += ((cand.play_count as f32 + 1.0).log10() * 0.65).clamp(0.0, 4.0);

    // 6. Strict penalties for AI cover / cover / instrumental / non-music noise
    if parsed.version_tags.contains(&VersionTag::AiCover) {
        score -= 45.0;
    }
    if parsed.version_tags.contains(&VersionTag::Cover) && !allow_covers {
        score -= 20.0;
    }
    if parsed.version_tags.contains(&VersionTag::Instrumental)
        && !target_title.contains("伴奏")
        && !target_title.contains("纯音乐")
    {
        score -= 28.0;
    }
    if parsed.version_tags.contains(&VersionTag::Remix)
        && !target_title.to_lowercase().contains("remix")
    {
        score -= 18.0;
    }
    if parsed
        .noise_flags
        .iter()
        .any(|f| matches!(f, NoiseFlag::Tutorial | NoiseFlag::Commentary | NoiseFlag::Trailer | NoiseFlag::Mashup))
    {
        score -= 40.0;
    }

    score.clamp(0.0, 100.0)
}
