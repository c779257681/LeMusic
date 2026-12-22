mod catalog;
mod profile;
mod tags;
use catalog::Song;
pub use catalog::{enrich, sync};
pub use tags::canonical_tag_names;

/// Count rule-extracted tags from a track's title, description and lyrics.
pub fn count_rule_tags(origin_title: &str, desc: &str, lyrics: Option<&str>) -> usize {
    let mut t = Tags::new();
    tags::extract(origin_title, 0.85, &mut t);
    tags::extract(&desc.chars().take(400).collect::<String>(), 0.45, &mut t);
    if let Some(lrc) = lyrics {
        tags::extract(&lrc.chars().take(1500).collect::<String>(), 0.25, &mut t);
    }
    t.len()
}

/// Persist AI-extracted semantic tags into the recommender's tag store (`video_tags` & `songs`),
/// merging with any existing higher-confidence tags.
pub fn save_ai_tags(db: &Storage, track_id: &str, ai_tags: &[(String, f32)]) -> DomainResult<()> {
    if ai_tags.is_empty() {
        return Ok(());
    }
    let mut merged = db.rec_get::<Tags>("video_tags", track_id)?.unwrap_or_default();
    for (tag, weight) in ai_tags {
        let entry = merged.entry(tag.clone()).or_default();
        *entry = entry.max(weight.clamp(0.25, 0.95));
    }
    db.rec_put("video_tags", track_id, &merged)?;
    if let Some(mut s) = db.rec_get::<Song>("songs", track_id)? {
        for (tag, weight) in &merged {
            let entry = s.tags.entry(tag.clone()).or_default();
            *entry = entry.max(*weight);
        }
        db.rec_put("songs", track_id, &s)?;
    }
    Ok(())
}

/// Recall offline catalog tracks that match any of the requested semantic tags (used by AI query rewrite).
pub fn recall_songs_by_tags(db: &Storage, wanted_tags: &[String], limit: usize) -> Vec<(Track, f32)> {
    if wanted_tags.is_empty() || limit == 0 {
        return vec![];
    }
    let Ok(songs) = db.rec_list::<Song>("songs") else {
        return vec![];
    };
    let mut scored: Vec<(Track, f32)> = songs
        .into_iter()
        .filter_map(|s| {
            let mut sum = 0.0f32;
            let mut hits = 0usize;
            for wt in wanted_tags {
                if let Some(&w) = s.tags.get(wt) {
                    sum += w;
                    hits += 1;
                }
            }
            if hits == 0 {
                return None;
            }
            let score = (hits as f32 * 25.0 + sum * 20.0).min(95.0);
            Some((s.track, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    scored.truncate(limit);
    scored
}
use chrono::{Local, Timelike, Utc};
use lemusic_domain::{
    AnalysisStatus, DomainError, DomainResult, PlayEventType, RecommendationFeedbackEntry,
    RecommendationItem, TasteProfileSummary, Track,
};
use lemusic_provider::BiliProvider;
use lemusic_storage::{Storage, LIKED_PLAYLIST_ID};
use profile::{top, Feedback, Profile};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use tags::Tags;

pub struct LocalRecommender;
fn key(t: &Track) -> String {
    let mut title = t.title.to_lowercase();
    for noise in [
        "(live)",
        "（live）",
        "现场版",
        "官方mv",
        "歌词版",
        "音源版",
        "(remix)",
        "official audio",
        "official music video",
    ] {
        title = title.replace(noise, "");
    }
    let norm = |s: &str| {
        s.to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    format!("{}:{}", norm(catalog::primary_artist(&t.artist)), norm(&title))
}
fn smooth_pos(v: f32, confidence: f32) -> f32 {
    if v > 0.0 {
        v * confidence
    } else {
        v
    }
}
fn resolve_track_label(db: &Storage, id: &str) -> DomainResult<(String, String)> {
    if let Some(song) = db.rec_get::<Song>("songs", id)? {
        return Ok((song.track.title, song.track.artist));
    }
    if let Some(track) = db.get_track(id)? {
        return Ok((track.title, track.artist));
    }
    if let Some(prev) = db.rec_get::<Feedback>("feedback", id)? {
        if !prev.title.is_empty() {
            return Ok((prev.title, prev.artist));
        }
    }
    Ok((String::new(), String::new()))
}
#[derive(Default, Serialize, Deserialize)]
struct Daily {
    day: String,
    ids: Vec<String>,
    seen: HashMap<String, i64>,
    generation: u64,
    #[serde(default)]
    catalog_size: usize,
    #[serde(default)]
    refresh_pending: bool,
}
struct Ranked {
    item: RecommendationItem,
    group: usize,
    key: String,
}
fn choose(
    mut ranked: Vec<Ranked>,
    count: usize,
    fm: bool,
    last: Option<&str>,
    previous: &HashSet<String>,
) -> Vec<RecommendationItem> {
    ranked.sort_by(|a, b| b.item.score.total_cmp(&a.item.score));
    let mut used = HashSet::new();
    ranked.retain(|r| used.insert(r.key.clone()));
    // With only one or two batches, spread artists across both lists so the
    // next refresh can still respect the three-song cap without repeats.
    let balance = !fm && ranked.len() <= count.saturating_mul(2);
    // Exhaust alternatives before relaxing the previous-batch exclusion.
    let (mut ranked, mut repeats): (Vec<_>, Vec<_>) =
        ranked.into_iter().partition(|r| !previous.contains(&r.key));
    let mut out = vec![];
    let mut artists = HashMap::new();
    let mut prev = last.map(catalog::primary_artist).unwrap_or_default().to_owned();
    let mut quota = [12, 6, 5, 3, 2, 2];
    while out.len() < count {
        let mut choice = None;
        for pass in 0..if balance { 12 } else { 4 } {
            let artist_cap = if balance { 1 + pass / 4 } else { 3 };
            choice = ranked.iter().position(|r| {
                let a = catalog::primary_artist(&r.item.track.artist);
                let known = catalog::known(a);
                (!known
                    || (pass % 4 >= 2 || a != prev)
                        && (fm || artists.get(a).copied().unwrap_or(0) < artist_cap))
                    && (fm || pass % 2 == 1 || quota[r.group] > 0)
            });
            if choice.is_some() {
                break;
            }
        }
        let Some(i) = choice else {
            if repeats.is_empty() {
                break;
            }
            ranked = std::mem::take(&mut repeats);
            continue;
        };
        let r = ranked.remove(i);
        quota[r.group] -= 1;
        prev = catalog::primary_artist(&r.item.track.artist).to_owned();
        *artists.entry(prev.clone()).or_insert(0) += 1;
        out.push(r.item);
    }
    out
}
impl LocalRecommender {
    pub fn build_taste_summary(db: &Storage) -> DomainResult<TasteProfileSummary> {
        let p = Profile::load(db)?;
        let peak_hour = if p.plays == 0 {
            Local::now().hour() as u8
        } else {
            p.hours
                .iter()
                .enumerate()
                .max_by_key(|(_, n)| **n)
                .unwrap()
                .0 as u8
        };
        Ok(TasteProfileSummary {
            total_plays: p.plays,
            total_listen_minutes: p.total / 60000,
            top_artists: top(p.artists),
            top_tags: top(p.long),
            peak_hour,
            liked_count: p.liked.len(),
        })
    }
    pub fn list_feedback(db: &Storage) -> DomainResult<Vec<RecommendationFeedbackEntry>> {
        let rows = db.rec_list::<Feedback>("feedback")?;
        let mut seen_ids = HashSet::new();
        let mut out = Vec::new();
        for f in rows {
            seen_ids.insert(f.id.clone());
            if f.action == "undo" {
                continue;
            }
            let (title, artist) = if f.title.is_empty() {
                let (t, a) = resolve_track_label(db, &f.id)?;
                (if t.is_empty() { f.id.clone() } else { t }, a)
            } else {
                (f.title, f.artist)
            };
            out.push(RecommendationFeedbackEntry {
                track_id: f.id,
                action: f.action,
                title,
                artist,
                updated_at: f.updated_at,
            });
        }
        // Also surface legacy play_events dislikes that haven't been overridden or undone.
        for track_id in db.disliked_tracks()? {
            if seen_ids.contains(&track_id) {
                continue;
            }
            let (t, a) = resolve_track_label(db, &track_id)?;
            out.push(RecommendationFeedbackEntry {
                title: if t.is_empty() { track_id.clone() } else { t },
                artist: a,
                track_id,
                action: "dislike".into(),
                updated_at: 0,
            });
        }
        out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.track_id.cmp(&b.track_id)));
        Ok(out)
    }
    pub fn feedback(db: &Storage, id: &str, action: &str) -> DomainResult<()> {
        if !matches!(
            action,
            "more" | "less" | "less_artist" | "dislike" | "undo" | "refresh"
        ) {
            return Err(DomainError::InvalidInput("未知推荐反馈".into()));
        }
        if action != "refresh" {
            let (title, artist) = resolve_track_label(db, id)?;
            db.rec_put(
                "feedback",
                id,
                &Feedback {
                    id: id.into(),
                    action: action.into(),
                    title,
                    artist,
                    updated_at: Utc::now().timestamp(),
                },
            )?;
        }
        let mut d = db.rec_get::<Daily>("daily", "state")?.unwrap_or_default();
        d.refresh_pending = action == "refresh";
        if d.refresh_pending {
            d.generation += 1;
        } else {
            for k in &d.ids {
                if let Some(s) = db.rec_get::<Song>("songs", k)? {
                    d.seen.remove(&key(&s.track));
                }
            }
            d.ids.clear();
        }
        db.rec_put("daily", "state", &d)
    }
    pub async fn generate_recommendations(
        db: &Storage,
        p: &BiliProvider,
        count: usize,
        seed: Option<&str>,
    ) -> DomainResult<Vec<RecommendationItem>> {
        Self::generate(db, p, count, seed, false, &[]).await
    }
    pub async fn generate(
        db: &Storage,
        p: &BiliProvider,
        count: usize,
        seed: Option<&str>,
        fm: bool,
        exclude: &[Track],
    ) -> DomainResult<Vec<RecommendationItem>> {
        let mut songs = db.rec_list::<Song>("songs")?;
        if songs.is_empty() {
            let _ =
                tokio::time::timeout(std::time::Duration::from_secs(15), sync(db, p, false)).await;
            songs = db.rec_list("songs")?;
        }
        if songs.is_empty() {
            return Err(DomainError::NotFound(
                "音乐账号曲库暂时为空，请稍后刷新或登录 B 站重试".into(),
            ));
        }
        Self::rank(db, songs, count, seed, fm, exclude)
    }
    fn rank(
        db: &Storage,
        songs: Vec<Song>,
        count: usize,
        seed: Option<&str>,
        fm: bool,
        exclude: &[Track],
    ) -> DomainResult<Vec<RecommendationItem>> {
        Self::rank_at_hour(db, songs, count, seed, fm, exclude, Local::now().hour() as u8)
    }
    fn rank_at_hour(
        db: &Storage,
        songs: Vec<Song>,
        count: usize,
        seed: Option<&str>,
        fm: bool,
        exclude: &[Track],
        hour: u8,
    ) -> DomainResult<Vec<RecommendationItem>> {
        let p = Profile::load(db)?;
        let allowed = catalog::allowed(db)?;
        let now = Utc::now().timestamp();
        let day = Local::now().date_naive().to_string();
        let mut daily = db.rec_get::<Daily>("daily", "state")?.unwrap_or_default();
        if daily.day != day && !daily.refresh_pending {
            daily.ids.clear();
            daily.generation = 0;
        }
        daily.day = day;
        daily.seen.retain(|_, ts| now - *ts < 7 * 86400);
        let idf = tags::idf_weights(songs.iter().map(|s| &s.tags));
        // Weak-profile smoothing: damp sparse positive implicit history while preserving
        // immediate negative skip/feedback responsiveness.
        let confidence = (0.35 + 0.65 * (p.evidence / 5.0).min(1.0)).clamp(0.35, 1.0);
        let slot = profile::time_slot(hour);
        let slot_conf = (p.slot_plays[slot] as f32 / 5.0).min(1.0);
        let anchor = songs
            .iter()
            .find(|s| seed.is_some() && s.track.bvid.as_deref() == seed);
        let last = exclude.last().map(|t| t.artist.as_str());
        let blocked: HashSet<_> = exclude.iter().map(key).collect();
        let recent: HashMap<_, _> = p
            .recent
            .iter()
            .enumerate()
            .filter_map(|(i, id)| p.tracks.get(id).map(|t| (key(t), i)))
            .collect();
        let mut ranked = vec![];
        let mut cache = HashMap::new();
        for s in &songs {
            let t = &s.track;
            let k = key(t);
            if !allowed.contains_key(&s.mid)
                || p.blocked.contains(&t.id)
                || p.blocked.contains(&k)
                || blocked.contains(&k)
                || p.tracks.get(&t.id).is_some_and(|t| t.is_invalid)
            {
                continue;
            }
            let mut track = t.clone();
            track.is_liked = p.liked.contains(&t.id);
            let primary_artist = catalog::primary_artist(&t.artist);
            let artist_raw = p.artists.get(primary_artist).copied().unwrap_or_default();
            let artist = smooth_pos((artist_raw / 12.0).tanh(), confidence);
            let long = smooth_pos(tags::weighted_affinity(&s.tags, &p.long, &idf), confidence);
            let week = smooth_pos(tags::weighted_affinity(&s.tags, &p.week, &idf), confidence);
            let session = tags::weighted_affinity(&s.tags, &p.session, &idf);
            let similar = anchor.map_or(0.0, |a| tags::weighted_affinity(&s.tags, &a.tags, &idf));
            let timeslot = smooth_pos(
                slot_conf * tags::weighted_affinity(&s.tags, &p.slot_tags[slot], &idf),
                confidence,
            );
            // Resolve acoustic similarity: direct track embedding -> artist acoustic centroid -> None.
            let audio_opt: Option<f32> = if p.audio.is_empty() {
                None
            } else if let Some(emb) = p
                .tracks
                .get(&t.id)
                .and_then(|tr| tr.audio_embedding.as_deref())
            {
                Some(cosine_similarity(emb, &p.audio))
            } else if catalog::known(primary_artist) {
                p.artist_audio
                    .get(primary_artist)
                    .map(|emb| cosine_similarity(emb, &p.audio) * 0.75)
            } else {
                None
            };
            let fresh = s.posted > 0 && now - s.posted < 30 * 86400;
            let group = if track.is_liked {
                4
            } else if fresh {
                3
            } else if artist > 0.2 {
                1
            } else if long > 0.35 || week > 0.35 || timeslot > 0.35 {
                0
            } else if long > 0.0 || week > 0.0 || timeslot > 0.0 {
                2
            } else {
                5
            };
            // Renormalize non-audio preference weights when audio_embedding is unavailable
            // so unplayed/unanalyzed new tracks are never structurally penalized.
            let renorm = if audio_opt.is_some() { 1.0 } else { 100.0 / 90.0 };
            let audio_val = audio_opt.unwrap_or(0.0);
            let (mut score, artist_c, tag_c, timeslot_c, seed_c, audio_c) = if fm {
                let seed_c = 30.0 * similar * renorm;
                let session_c = 25.0 * session * renorm;
                let long_c = 15.0 * long * renorm;
                let week_c = 10.0 * week * renorm;
                let artist_c = 10.0 * artist * renorm;
                let audio_c = 10.0 * audio_val;
                let total = seed_c + session_c + long_c + week_c + artist_c + audio_c;
                let tag_c = session_c.max(0.0) + long_c.max(0.0) + week_c.max(0.0);
                (total, artist_c, tag_c, 0.0, seed_c, audio_c)
            } else {
                let long_c = 35.0 * long * renorm;
                let week_c = 20.0 * week * renorm;
                let artist_c = 25.0 * artist * renorm;
                let timeslot_c = 10.0 * timeslot * renorm;
                let seed_c = 10.0 * similar;
                let audio_c = 10.0 * audio_val;
                let total = long_c + week_c + artist_c + timeslot_c + seed_c + audio_c;
                let tag_c = long_c.max(0.0) + week_c.max(0.0);
                (total, artist_c, tag_c, timeslot_c, seed_c, audio_c)
            };
            let salt = if fm {
                now as u64 / 30
            } else {
                daily.generation
            };
            let jitter = daily
                .day
                .bytes()
                .chain(t.id.bytes())
                .fold(salt, |hash, b| hash.wrapping_mul(16777619) ^ b as u64);
            score += (jitter % 997) as f32 / 200.0 + (s.plays as f32 + 1.0).log10().min(7.0);
            if fresh {
                score += 3.0;
            }
            if let Some(i) = recent.get(&k) {
                score -= if fm {
                    300.0 - *i as f32
                } else {
                    55.0 - *i as f32 * 0.4
                };
            }
            if !fm && daily.seen.contains_key(&k) {
                score -= 200.0;
            }
            if ["现场", "混音"].iter().any(|tag| {
                s.tags.contains_key(*tag) && p.long.get(*tag).copied().unwrap_or_default() <= 0.0
            }) {
                score -= 20.0;
            }
            // Dynamically attribute recommendation reason to the highest positive contributor.
            let matched_tag = tags::dominant_tag(&s.tags, &p.long, &idf)
                .or_else(|| tags::dominant_tag(&s.tags, &p.week, &idf))
                .or_else(|| tags::dominant_tag(&s.tags, &p.session, &idf));
            let mut best_reason: Option<(f32, String)> = None;
            let mut consider = |contrib: f32, msg: String| {
                if best_reason.as_ref().is_none_or(|(best, _)| contrib > *best) {
                    best_reason = Some((contrib, msg));
                }
            };
            if catalog::known(primary_artist) && artist_c > 3.0 {
                consider(artist_c, format!("你喜欢的歌手 · {}", t.artist));
            }
            if let Some((tag, _)) = matched_tag {
                if tag_c > 2.0 {
                    consider(tag_c, format!("符合你的「{tag}」偏好"));
                }
            }
            if !fm && timeslot_c > 2.5 {
                consider(
                    timeslot_c,
                    format!("适合{}时段的氛围偏好", profile::time_slot_label(slot)),
                );
            }
            if seed_c > 4.0 {
                consider(seed_c, "与当前播放曲目风格相近".into());
            }
            if audio_c > 2.5 {
                consider(audio_c, "听感与你常听曲目相似".into());
            }
            if fresh {
                consider(3.0, "近期投稿".into());
            }
            if track.is_liked {
                consider(2.5, "收藏回顾".into());
            }
            let reason = best_reason
                .map(|(_, msg)| msg)
                .unwrap_or_else(|| "探索音乐厂牌曲库".into());
            let item = RecommendationItem {
                track,
                score,
                reason,
                source_tag: allowed[&s.mid].into(),
            };
            if !fm && daily.ids.contains(&t.id) {
                cache.insert(t.id.clone(), item.clone());
            }
            ranked.push(Ranked {
                item,
                group,
                key: k,
            });
        }
        if !fm
            && seed.is_none()
            && !daily.refresh_pending
            && cache.len() == daily.ids.len()
            && (cache.len() >= count || daily.catalog_size == songs.len())
            && !cache.is_empty()
        {
            return Ok(daily
                .ids
                .iter()
                .take(count)
                .filter_map(|id| cache.remove(id))
                .collect());
        }
        let mut previous = HashSet::new();
        if !fm && seed.is_none() && daily.refresh_pending {
            previous.extend(cache.values().map(|r| key(&r.track)));
        }
        let mut list = choose(
            ranked,
            if fm { count } else { 30.max(count) },
            fm,
            last,
            &previous,
        );
        if !fm && seed.is_none() {
            if daily.refresh_pending
                && list.len() > 1
                && daily.ids.first() == Some(&list[0].track.id)
                && list.iter().all(|r| previous.contains(&key(&r.track)))
            {
                list.rotate_left(1);
            }
            daily.refresh_pending = false;
            daily.catalog_size = songs.len();
            daily.ids = list.iter().map(|r| r.track.id.clone()).collect();
            for r in &list {
                daily.seen.insert(key(&r.track), now);
            }
            db.rec_put("daily", "state", &daily)?;
        }
        Ok(list.into_iter().take(count).collect())
    }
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

#[cfg(test)]
mod tests;
