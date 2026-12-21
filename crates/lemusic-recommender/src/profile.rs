use super::*;

pub fn time_slot(hour: u8) -> usize {
    match hour % 24 {
        6..=9 => 0,
        10..=17 => 1,
        18..=21 => 2,
        _ => 3,
    }
}

pub fn time_slot_label(slot: usize) -> &'static str {
    match slot {
        0 => "清晨",
        1 => "白天",
        2 => "傍晚",
        _ => "深夜",
    }
}

#[derive(Default)]
pub struct Profile {
    pub artists: Tags,
    pub long: Tags,
    pub week: Tags,
    pub session: Tags,
    pub slot_tags: [Tags; 4],
    pub slot_plays: [usize; 4],
    pub recent: Vec<String>,
    pub blocked: HashSet<String>,
    pub liked: HashSet<String>,
    pub audio: Vec<f32>,
    pub artist_audio: HashMap<String, Vec<f32>>,
    pub tracks: HashMap<String, Track>,
    pub hours: [usize; 24],
    pub total: u64,
    pub plays: usize,
    pub evidence: f32,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Feedback {
    pub id: String,
    pub action: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub updated_at: i64,
}

fn add(dst: &mut Tags, src: &Tags, w: f32) {
    for (k, v) in src {
        *dst.entry(k.clone()).or_default() += v * w;
    }
}
pub fn top(scores: Tags) -> Vec<(String, f32)> {
    let mut items: Vec<_> = scores.into_iter().filter(|(_, s)| *s > 0.4).collect();
    items.sort_by(|a, b| b.1.total_cmp(&a.1));
    items.truncate(8);
    items
}
impl Profile {
    pub fn load(db: &Storage) -> DomainResult<Self> {
        let mut p = Self::default();
        let events = db.list_play_events(1500)?;
        let liked = db.get_playlist_detail(LIKED_PLAYLIST_ID)?.tracks;
        let saved = db.playlist_seeds()?;
        let saved_count = saved.len();
        p.liked = liked.iter().map(|t| t.id.clone()).collect();
        p.tracks = db
            .list_all_tracks(2000)?
            .into_iter()
            .chain(liked)
            .map(|t| (t.id.clone(), t))
            .collect();
        let mut weights: HashMap<String, [f32; 3]> = HashMap::new();
        let mut slot_weights: HashMap<String, [f32; 4]> = HashMap::new();
        for id in &p.liked {
            weights.entry(id.clone()).or_default()[0] += 8.;
        }
        for id in saved {
            weights.entry(id).or_default()[0] += 6.;
        }
        let now = Utc::now().timestamp();
        let mut recent = HashSet::new();
        for ev in events {
            let w = match ev.event_type {
                PlayEventType::Like | PlayEventType::Dislike => continue,
                PlayEventType::Skip if ev.listen_ms < 10000 => -5.,
                PlayEventType::Skip if ev.listen_ms < 30000 => -3.,
                PlayEventType::Skip => -1.,
                PlayEventType::SearchPlay => {
                    weights.entry(ev.track_id).or_default()[0] +=
                        5. * 0.5f32.powf((now - ev.played_at).max(0) as f32 / 2592000.);
                    continue;
                }
                PlayEventType::Repeat => 4.,
                PlayEventType::Complete if ev.completion_rate >= 0.9 => 3.,
                PlayEventType::Complete => 1.,
            };
            p.total += ev.listen_ms;
            p.hours[(ev.hour_of_day as usize).min(23)] += 1;
            let age = (now - ev.played_at).max(0) as f32 / 86400.;
            let decayed = w * 0.5f32.powf(age / 30.);
            let v = weights.entry(ev.track_id.clone()).or_default();
            v[0] += decayed;
            if age <= 7. {
                v[1] += w * 0.5f32.powf(age / 3.);
            }
            if p.plays < 8 && age < 0.125 {
                v[2] += w * 0.78f32.powi(p.plays as i32);
            }
            let slot = time_slot(ev.hour_of_day);
            p.slot_plays[slot] += 1;
            slot_weights.entry(ev.track_id.clone()).or_default()[slot] += decayed;
            p.plays += 1;
            if recent.len() < 100 && recent.insert(ev.track_id.clone()) {
                p.recent.push(ev.track_id);
            }
        }
        let mut bans: HashSet<_> = db.disliked_tracks()?.into_iter().collect();
        let mut artist_penalty = HashSet::new();
        let mut explicit_feedback_count = 0usize;
        for f in db.rec_list::<Feedback>("feedback")? {
            bans.remove(&f.id);
            if f.action != "undo" {
                explicit_feedback_count += 1;
            }
            match f.action.as_str() {
                "dislike" => {
                    bans.insert(f.id);
                }
                "less_artist" => {
                    artist_penalty.insert(f.id);
                }
                "more" => weights.entry(f.id).or_default()[0] += 12.,
                "less" => weights.entry(f.id).or_default()[0] -= 12.,
                _ => {}
            }
        }
        p.evidence = p.plays as f32
            + (p.liked.len() as f32) * 2.0
            + saved_count as f32
            + (explicit_feedback_count as f32) * 3.0;
        p.blocked = bans.clone();
        for id in bans.into_iter().chain(artist_penalty.iter().cloned()) {
            weights.entry(id).or_default();
        }
        // Build artist-level acoustic centroids from all analyzed tracks in local library.
        for t in p.tracks.values() {
            if let Some(emb) = &t.audio_embedding {
                if emb.len() == 32 && catalog::known(&t.artist) {
                    let centroid = p
                        .artist_audio
                        .entry(catalog::primary_artist(&t.artist).to_owned())
                        .or_insert_with(|| vec![0.0; 32]);
                    for (x, y) in centroid.iter_mut().zip(emb) {
                        *x += y;
                    }
                }
            }
        }
        for (id, [w, week, session]) in weights {
            let s = db.rec_get::<Song>("songs", &id)?;
            if !p.tracks.contains_key(&id) {
                if let Some(t) = match &s {
                    Some(song) => Some(song.track.clone()),
                    None => db.get_track(&id)?,
                } {
                    p.tracks.insert(id.clone(), t);
                }
            }
            let Some(t) = p.tracks.get(&id) else { continue };
            if p.blocked.contains(&id) {
                p.blocked.insert(key(t));
                continue;
            }
            let mut tags = tags::from_track(t);
            if let Some(s) = s {
                tags.extend(s.tags);
            }
            if let Some(raw) = db.rec_get::<Tags>("video_tags", &id)? {
                tags.extend(raw);
            }
            if catalog::known(&t.artist) {
                let primary = catalog::primary_artist(&t.artist).to_owned();
                let score = p.artists.entry(primary).or_default();
                *score += w.clamp(-12., 15.) + week * 0.5 + session;
                if artist_penalty.contains(&id) {
                    *score -= 50.;
                }
            }
            add(&mut p.long, &tags, w.clamp(-12., 15.));
            add(&mut p.week, &tags, week);
            add(&mut p.session, &tags, session);
            if let Some(sw) = slot_weights.get(&id) {
                for (slot_idx, &weight) in sw.iter().enumerate() {
                    if weight.abs() > 1e-4 {
                        add(&mut p.slot_tags[slot_idx], &tags, weight.clamp(-12., 15.));
                    }
                }
            }
            if let Some(a) = &t.audio_embedding {
                if w > 0. && a.len() == 32 {
                    p.audio.resize(32, 0.);
                    for (x, y) in p.audio.iter_mut().zip(a) {
                        *x += y * w.min(10.);
                    }
                }
            }
        }
        Ok(p)
    }
}
