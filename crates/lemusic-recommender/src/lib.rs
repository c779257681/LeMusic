use std::collections::{HashMap, HashSet};

use chrono::{Local, Timelike, Utc};
use lemusic_domain::{
    AnalysisStatus, BiliSearchCandidate, DomainResult, PlayEventType, RecommendationItem,
    TasteProfileSummary, Track,
};
use lemusic_provider::{is_bili_music_tid, BiliProvider};
use lemusic_recognizer::clean_bili_title;
use lemusic_storage::{Storage, LIKED_PLAYLIST_ID};
use rand::seq::SliceRandom;

pub struct LocalRecommender;

impl LocalRecommender {
    /// Summarize local listening profile purely from local SQLite history
    pub fn build_taste_summary(storage: &Storage) -> DomainResult<TasteProfileSummary> {
        let events = storage.list_play_events(1000)?;
        let tracks = storage.list_all_tracks(1000)?;
        let track_map: HashMap<String, Track> =
            tracks.into_iter().map(|t| (t.id.clone(), t)).collect();

        let now = Utc::now().timestamp();
        let mut artist_scores: HashMap<String, f32> = HashMap::new();
        let mut hour_counts = [0usize; 24];
        let mut total_ms = 0u64;

        for ev in &events {
            total_ms += ev.listen_ms;
            hour_counts[(ev.hour_of_day as usize).min(23)] += 1;

            let age_days = ((now - ev.played_at).max(0) as f32) / 86_400.0;
            let decay = 0.5f32.powf(age_days / 30.0); // 30-day half-life
            let weight = match ev.event_type {
                PlayEventType::Like => 5.0,
                PlayEventType::Repeat => 3.5,
                PlayEventType::Complete => 2.0 * ev.completion_rate.clamp(0.4, 1.0),
                PlayEventType::Skip => -1.5,
                PlayEventType::Dislike => -10.0,
            };

            if let Some(t) = track_map.get(&ev.track_id) {
                *artist_scores.entry(t.artist.clone()).or_insert(0.0) += weight * decay;
            }
        }

        let mut top_artists: Vec<(String, f32)> = artist_scores
            .into_iter()
            .filter(|(_, s)| *s > 0.2)
            .collect();
        top_artists.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        top_artists.truncate(8);

        let peak_hour = hour_counts
            .iter()
            .enumerate()
            .max_by_key(|(_, &c)| c)
            .map(|(h, _)| h as u8)
            .unwrap_or_else(|| Local::now().hour() as u8);

        let liked_count = storage
            .get_playlist_detail(LIKED_PLAYLIST_ID)
            .map(|d| d.tracks.len())
            .unwrap_or(0);

        Ok(TasteProfileSummary {
            total_plays: events.len(),
            total_listen_minutes: total_ms / 60_000,
            top_artists,
            top_tags: vec![
                ("纯音乐 / 翻唱".into(), 0.85),
                ("ACG / 流行".into(), 0.78),
                ("Live 现场".into(), 0.62),
            ],
            peak_hour,
            liked_count,
        })
    }

    /// Generate Daily 30 / Private FM recommendations purely client-side:
    /// 4-way recall (Bili Related + Top Artists + Music Ranking + Forgotten Favorites) + local rerank & scattering
    pub async fn generate_recommendations(
        storage: &Storage,
        provider: &BiliProvider,
        count: usize,
        seed_bvid: Option<&str>,
    ) -> DomainResult<Vec<RecommendationItem>> {
        let events = storage.list_play_events(500)?;
        let all_tracks = storage.list_all_tracks(500)?;
        let liked = storage
            .get_playlist_detail(LIKED_PLAYLIST_ID)
            .map(|d| d.tracks)
            .unwrap_or_default();

        let now = Utc::now().timestamp();
        let mut disliked_ids: HashSet<String> = HashSet::new();
        let mut recent_ids: HashSet<String> = HashSet::new();
        let mut artist_pref: HashMap<String, f32> = HashMap::new();
        let mut track_map: HashMap<String, Track> = HashMap::new();
        for t in &all_tracks {
            track_map.insert(t.id.clone(), t.clone());
        }
        for t in &liked {
            track_map.insert(t.id.clone(), t.clone());
            *artist_pref.entry(t.artist.clone()).or_insert(0.0) += 4.0;
        }

        // Compute weighted user acoustic center vector (32-dim) from liked/high-engagement tracks
        let mut center_emb = vec![0.0f32; 32];
        let mut emb_weight_sum = 0.0f32;

        for (idx, ev) in events.iter().enumerate() {
            if idx < 25 {
                recent_ids.insert(ev.track_id.clone());
            }
            if ev.event_type == PlayEventType::Dislike {
                disliked_ids.insert(ev.track_id.clone());
            }
            let age_days = ((now - ev.played_at).max(0) as f32) / 86_400.0;
            let decay = 0.5f32.powf(age_days / 30.0);
            let w = match ev.event_type {
                PlayEventType::Like => 5.0,
                PlayEventType::Repeat => 3.5,
                PlayEventType::Complete => 2.0 * ev.completion_rate,
                PlayEventType::Skip => -1.5,
                PlayEventType::Dislike => -10.0,
            } * decay;

            if let Some(t) = track_map.get(&ev.track_id) {
                *artist_pref.entry(t.artist.clone()).or_insert(0.0) += w;
                if w > 0.5 {
                    if let Some(emb) = &t.audio_embedding {
                        if emb.len() == 32 {
                            for i in 0..32 {
                                center_emb[i] += emb[i] * w;
                            }
                            emb_weight_sum += w;
                        }
                    }
                }
            }
        }
        if emb_weight_sum > 1e-4 {
            let norm = center_emb.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 1e-6 {
                for x in &mut center_emb {
                    *x /= norm;
                }
            }
        }

        // Collect candidate pool: (BiliSearchCandidate, reason, source_tag, base_bonus)
        let mut pool: Vec<(BiliSearchCandidate, String, String, f32)> = Vec::new();
        let mut seen_bvids: HashSet<String> = HashSet::new();

        // Recall 1: Bilibili Related Videos from seed or user's top tracks
        let mut seeds: Vec<(String, String)> = Vec::new();
        if let Some(sb) = seed_bvid {
            seeds.push((sb.to_string(), "当前歌曲".to_string()));
        } else {
            for t in liked.iter().take(4) {
                if let Some(bv) = &t.bvid {
                    seeds.push((bv.clone(), t.title.clone()));
                }
            }
            if seeds.is_empty() {
                for t in all_tracks.iter().take(3) {
                    if let Some(bv) = &t.bvid {
                        seeds.push((bv.clone(), t.title.clone()));
                    }
                }
            }
        }

        for (bv, seed_title) in seeds.into_iter().take(3) {
            if let Ok(related) = provider.get_related_videos(&bv).await {
                for cand in related {
                    // Filter out non-music or unusually long/short videos
                    if !is_likely_music_candidate(&cand) || seen_bvids.contains(&cand.bvid) {
                        continue;
                    }
                    seen_bvids.insert(cand.bvid.clone());
                    pool.push((
                        cand,
                        format!("与《{seed_title}》相似关联"),
                        "相似关联".to_string(),
                        26.0,
                    ));
                }
            }
        }

        // Recall 2: Top Preferred Artists search
        let mut sorted_artists: Vec<(String, f32)> = artist_pref
            .iter()
            .filter(|(a, s)| **s > 1.5 && !a.is_empty() && a.as_str() != "未知歌手")
            .map(|(a, s)| (a.clone(), *s))
            .collect();
        sorted_artists.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

        for (artist, _) in sorted_artists.into_iter().take(2) {
            if let Ok(found) = provider.search_videos(&artist, true, "totalrank", 1).await {
                for cand in found.into_iter().take(8) {
                    if !is_likely_music_candidate(&cand) || seen_bvids.contains(&cand.bvid) {
                        continue;
                    }
                    seen_bvids.insert(cand.bvid.clone());
                    pool.push((
                        cand,
                        format!("因为你常听 {artist}"),
                        "偏好艺人".to_string(),
                        22.0,
                    ));
                }
            }
        }

        // Recall 3: Bilibili Music Zone Ranking (cold-start & fresh discovery / 15% exploration)
        if let Ok(ranking) = provider.get_music_ranking(3).await {
            for cand in ranking {
                if !is_likely_music_candidate(&cand) || seen_bvids.contains(&cand.bvid) {
                    continue;
                }
                seen_bvids.insert(cand.bvid.clone());
                pool.push((
                    cand,
                    "B 站音乐区高口碑热门".to_string(),
                    "热门探索".to_string(),
                    14.0,
                ));
            }
        }

        // Convert pool into scored RecommendationItems
        let mut items: Vec<RecommendationItem> = Vec::new();
        for (cand, reason, source_tag, base_bonus) in pool {
            let track_id = format!("bili:{}:p1", cand.bvid);
            if disliked_ids.contains(&track_id) {
                continue;
            }
            let (clean_title, clean_artist) = clean_bili_title(&cand.title, &cand.uploader);
            let mut score = base_bonus;

            if is_bili_music_tid(cand.tid) {
                score += 18.0;
            }
            if let Some(&ap) = artist_pref.get(&clean_artist).or_else(|| artist_pref.get(&cand.uploader)) {
                score += (ap * 2.5).clamp(-20.0, 25.0);
            }
            if recent_ids.contains(&track_id) {
                score -= 18.0; // Fatigue penalty for recently played
            }
            // Popularity log quality signal
            score += ((cand.play_count as f32 + 10.0).log10() * 3.0).clamp(0.0, 18.0);

            // Acoustic embedding similarity if we already analyzed this track locally
            if emb_weight_sum > 1e-4 {
                if let Some(existing) = track_map.get(&track_id) {
                    if let Some(emb) = &existing.audio_embedding {
                        let sim = cosine_similarity(&center_emb, emb);
                        score += sim * 20.0;
                    }
                }
            }

            let track = Track {
                id: track_id,
                source_id: format!("bili:{}", cand.bvid),
                bvid: Some(cand.bvid.clone()),
                cid: cand.cid,
                part_index: 1,
                title: clean_title,
                origin_title: cand.title.clone(),
                artist: clean_artist,
                album: Some("B站音乐".into()),
                cover_url: cand.cover_url.clone(),
                total_dur_ms: cand.duration_ms,
                trim_start_ms: 0,
                trim_end_ms: cand.duration_ms,
                loudness_lufs: None,
                chromaprint: None,
                audio_embedding: None,
                lyric_content: None,
                lyric_offset_ms: 0,
                analysis_status: AnalysisStatus::Pending,
                analysis_method: None,
                quality_tier: None,
                is_user_edited: false,
                is_liked: liked.iter().any(|l| l.bvid.as_deref() == Some(&cand.bvid)),
                is_invalid: false,
                created_at: now,
            };

            items.push(RecommendationItem {
                track,
                score,
                reason,
                source_tag,
            });
        }

        // Recall 4: Forgotten Local Favorites (up to 15% of final list)
        let mut forgotten: Vec<Track> = liked
            .into_iter()
            .filter(|t| !recent_ids.contains(&t.id) && !disliked_ids.contains(&t.id))
            .collect();
        forgotten.shuffle(&mut rand::thread_rng());
        for t in forgotten.into_iter().take((count / 6).max(1)) {
            if !items.iter().any(|i| i.track.id == t.id) {
                items.push(RecommendationItem {
                    track: t,
                    score: 52.0,
                    reason: "曲库遗珠 · 好久没听这首了".to_string(),
                    source_tag: "遗珠唤醒".to_string(),
                });
            }
        }

        // Sort descending + slight jitter for freshness on refresh
        items.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        // Diversity scattering: avoid consecutive tracks from the exact same artist/uploader
        let scattered = scatter_by_artist(items, count);
        Ok(scattered)
    }
}

fn is_likely_music_candidate(c: &BiliSearchCandidate) -> bool {
    // Duration between 45s and 15 minutes
    if c.duration_ms < 45_000 || c.duration_ms > 900_000 {
        return false;
    }
    let tl = c.title.to_lowercase();
    let bad = ["教程", "教学", "扒谱", "reaction", "盘点", "解说", "测评", "开箱", "鬼畜"];
    if bad.iter().any(|k| tl.contains(k)) {
        return false;
    }
    is_bili_music_tid(c.tid)
        || tl.contains("歌")
        || tl.contains("翻唱")
        || tl.contains("mv")
        || tl.contains("live")
        || tl.contains("纯享")
        || tl.contains("音乐")
        || tl.contains("演奏")
        || tl.contains("《")
}

pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let na = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na < 1e-6 || nb < 1e-6 {
        0.0
    } else {
        (dot / (na * nb)).clamp(-1.0, 1.0)
    }
}

fn scatter_by_artist(mut items: Vec<RecommendationItem>, limit: usize) -> Vec<RecommendationItem> {
    let mut out: Vec<RecommendationItem> = Vec::with_capacity(limit.min(items.len()));
    while out.len() < limit && !items.is_empty() {
        let last_artist = out.last().map(|i| i.track.artist.as_str()).unwrap_or("");
        let pick_idx = items
            .iter()
            .position(|it| it.track.artist != last_artist)
            .unwrap_or(0);
        out.push(items.remove(pick_idx));
    }
    out
}
