use super::*;
use lemusic_domain::{BiliSearchCandidate, PlayEvent};
use lemusic_provider::LabelUpload;

fn db() -> Storage {
    Storage::open(
        std::path::Path::new(":memory:"),
        &std::env::temp_dir(),
        false,
    )
    .unwrap()
}
fn upload(i: u64, title: &str) -> LabelUpload {
    LabelUpload {
        video: BiliSearchCandidate {
            bvid: format!("BV{i}"),
            cid: None,
            title: title.into(),
            uploader: "杰威尔音乐".into(),
            uploader_mid: 1745584728,
            cover_url: String::new(),
            duration_ms: 180000,
            play_count: 12000,
            tid: 28,
            match_score: 0.,
            score_reason: String::new(),
        },
        description: "".into(),
        posted: 0,
    }
}
fn fixture(db: &Storage, n: u64) -> Vec<Song> {
    (0..n)
        .map(|i| {
            let mut s =
                catalog::song(upload(i, &format!("歌手{}《歌曲{i}》官方MV", i % 15))).unwrap();
            tags::extract(if i % 2 == 0 { "摇滚" } else { "民谣" }, 1., &mut s.tags);
            db.rec_put("songs", &s.track.id, &s).unwrap();
            s
        })
        .collect()
}
fn rank(db: &Storage, songs: &[Song], fm: bool) -> Vec<String> {
    LocalRecommender::rank(db, songs.to_vec(), if fm { 5 } else { 30 }, None, fm, &[])
        .unwrap()
        .into_iter()
        .map(|r| r.track.id)
        .collect()
}
#[test]
fn filters_and_aliases() {
    for title in [
        "周杰伦《晴天》预告",
        "周杰伦《晴天》花絮",
        "周杰伦专访",
        "周杰伦《晴天》合集",
    ] {
        assert!(catalog::song(upload(0, title)).is_none());
    }
    let mut t = Tags::new();
    tags::extract("Pop / POPULAR / 吉他", 0.4, &mut t);
    tags::extract("流行", 1., &mut t);
    assert_eq!(t.len(), 2);
    assert_eq!(t["流行"], 1.);
    assert!(!catalog::known("杰威尔音乐"));
}
#[test]
fn strict_sources_and_versions() {
    let db = db();
    let mut s = fixture(&db, 3);
    s[0].mid = 999;
    s[1].track.title = s[2].track.title.clone() + "（Live）";
    s[1].track.artist = s[2].track.artist.clone();
    for fm in [true, false] {
        let ids = rank(&db, &s, fm);
        assert_eq!(ids.len(), 1);
        assert_ne!(ids[0], s[0].track.id);
    }
}
#[test]
fn stable_daily_refresh_and_artist_limit() {
    let db = db();
    let mut s = fixture(&db, 90);
    let first = rank(&db, &s, false);
    assert_eq!(first.len(), 30);
    s.reverse();
    assert_eq!(first, rank(&db, &s, false));
    for song in &s {
        assert!(
            s.iter()
                .filter(|other| other.track.artist == song.track.artist
                    && first.contains(&other.track.id))
                .count()
                <= 3
        );
    }
    LocalRecommender::feedback(&db, "", "refresh").unwrap();
    let next = rank(&db, &s, false);
    assert!(first.iter().all(|id| !next.contains(id)));
}
#[test]
fn refresh_after_every_song_has_been_seen() {
    let db = db();
    let mut songs = fixture(&db, 60);
    // Isolate popularity from the three-per-artist limit.
    for (i, song) in songs.iter_mut().enumerate() {
        song.track.artist = format!("artist{}", i % 30);
    }
    for s in &mut songs[..30] {
        s.plays = 10_000_000;
    }
    let mut previous = rank(&db, &songs, false);
    for _ in 0..5 {
        LocalRecommender::feedback(&db, "", "refresh").unwrap();
        let next = rank(&db, &songs, false);
        assert_eq!(next.len(), 30);
        assert!(next.iter().all(|id| !previous.contains(id)));
        assert_eq!(next, rank(&db, &songs, false));
        previous = next;
    }
}

#[test]
fn refresh_respects_artist_limit_when_pool_is_skewed() {
    let db = db();
    let songs = fixture(&db, 60);
    let mut previous = rank(&db, &songs, false);
    for _ in 0..5 {
        let mut available = HashMap::new();
        for song in songs.iter().filter(|s| !previous.contains(&s.track.id)) {
            *available.entry(&song.track.artist).or_insert(0usize) += 1;
        }
        let possible: usize = available.values().map(|n| (*n).min(3)).sum();
        LocalRecommender::feedback(&db, "", "refresh").unwrap();
        let next = rank(&db, &songs, false);
        assert_eq!(next.len(), 30);
        assert_eq!(
            next.iter().filter(|id| !previous.contains(id)).count(),
            possible
        );
        previous = next;
    }
}

#[test]
fn small_pool_shows_all_alternatives_first() {
    let db = db();
    let songs = fixture(&db, 34);
    let mut previous = rank(&db, &songs, false);
    for _ in 0..4 {
        LocalRecommender::feedback(&db, "", "refresh").unwrap();
        let next = rank(&db, &songs, false);
        assert_eq!(next.len(), 30);
        assert!(next[..4].iter().all(|id| !previous.contains(id)));
        previous = next;
    }
}

#[test]
fn fm_does_not_consume_refresh_and_tiny_pool_changes_order() {
    let db = db();
    let songs = fixture(&db, 4);
    let first = rank(&db, &songs, false);
    LocalRecommender::feedback(&db, "", "refresh").unwrap();
    let _ = rank(&db, &songs, true);
    assert!(
        db.rec_get::<Daily>("daily", "state")
            .unwrap()
            .unwrap()
            .refresh_pending
    );
    let next = rank(&db, &songs, false);
    assert_eq!(first.len(), next.len());
    assert_ne!(first[0], next[0]);
    assert_eq!(next, rank(&db, &songs, false));
}

#[test]
fn unplayed_feedback_and_undo() {
    let db = db();
    let s = fixture(&db, 5);
    let id = &s[0].track.id;
    assert!(LocalRecommender::build_taste_summary(&db)
        .unwrap()
        .top_tags
        .is_empty());
    LocalRecommender::feedback(&db, id, "dislike").unwrap();
    for fm in [true, false] {
        assert!(!rank(&db, &s, fm).contains(id));
    }
    LocalRecommender::feedback(&db, id, "undo").unwrap();
    assert!(rank(&db, &s, true).contains(id));
    LocalRecommender::feedback(&db, id, "more").unwrap();
    assert_eq!(
        LocalRecommender::build_taste_summary(&db).unwrap().top_tags[0].0,
        "摇滚"
    );
}
#[test]
fn skips_change_fm_and_exclude_seed() {
    let db = db();
    let s = fixture(&db, 18);
    db.record_play_event(&PlayEvent {
        track_id: s[0].track.id.clone(),
        played_at: Utc::now().timestamp(),
        hour_of_day: 12,
        listen_ms: 3500,
        completion_rate: 0.02,
        event_type: PlayEventType::Skip,
    })
    .unwrap();
    let ids = rank(&db, &s, true);
    assert!(ids.iter().all(|id| s
        .iter()
        .any(|x| x.track.id == *id && x.tags.contains_key("民谣"))));
    assert!(
        LocalRecommender::rank(&db, s.clone(), 5, None, true, &[s[1].track.clone()])
            .unwrap()
            .iter()
            .all(|r| r.track.id != s[1].track.id)
    );
}

#[test]
fn core_feedback_list_persists_titles_undo_and_backup() {
    let db = db();
    let s = fixture(&db, 4);
    // Simulate a legacy play_events dislike plus explicit feedback actions.
    db.record_play_event(&PlayEvent {
        track_id: s[0].track.id.clone(),
        played_at: Utc::now().timestamp(),
        hour_of_day: 20,
        listen_ms: 0,
        completion_rate: 0.0,
        event_type: PlayEventType::Dislike,
    })
    .unwrap();
    LocalRecommender::feedback(&db, &s[1].track.id, "more").unwrap();
    LocalRecommender::feedback(&db, &s[2].track.id, "less_artist").unwrap();

    let entries = LocalRecommender::list_feedback(&db).unwrap();
    assert_eq!(entries.len(), 3);
    let e1 = entries.iter().find(|e| e.track_id == s[1].track.id).unwrap();
    assert_eq!(e1.action, "more");
    assert_eq!(e1.title, s[1].track.title);
    assert_eq!(e1.artist, s[1].track.artist);
    assert!(entries.iter().any(|e| e.track_id == s[0].track.id && e.action == "dislike"));

    // Undoing the legacy dislike removes it from active feedback list.
    LocalRecommender::feedback(&db, &s[0].track.id, "undo").unwrap();
    let after_undo = LocalRecommender::list_feedback(&db).unwrap();
    assert!(!after_undo.iter().any(|e| e.track_id == s[0].track.id));
    assert_eq!(after_undo.len(), 2);

    // Exported backup JSON includes Core recommendation_feedback entries.
    let backup = db.export_backup_json().unwrap();
    assert!(backup.contains("\"recommendation_feedback\""));
    assert!(backup.contains(&s[1].track.id));
    assert!(backup.contains(&s[1].track.title));
}

#[test]
fn idf_weights_prioritize_niche_genre_over_ubiquitous_tag() {
    let db = db();
    let mut songs = Vec::new();
    for i in 0..24u64 {
        let mut s = catalog::song(upload(i, &format!("艺人{i}《曲目{i}》官方MV"))).unwrap();
        tags::extract("流行", 1.0, &mut s.tags);
        if i < 2 {
            tags::extract("城市流行", 1.0, &mut s.tags);
        }
        db.rec_put("songs", &s.track.id, &s).unwrap();
        songs.push(s);
    }
    // User likes song 0 which has both ubiquitous "流行" and niche "城市流行".
    db.toggle_like(&songs[0].track).unwrap();
    for _ in 0..5 {
        db.record_play_event(&PlayEvent {
            track_id: songs[0].track.id.clone(),
            played_at: Utc::now().timestamp() - 86400 * 10,
            hour_of_day: 20,
            listen_ms: 175_000,
            completion_rate: 0.98,
            event_type: PlayEventType::Complete,
        })
        .unwrap();
    }
    let recs = LocalRecommender::rank_at_hour(&db, songs.clone(), 5, None, false, &[], 12).unwrap();
    // Song 1 (the other "城市流行" track) should rank #1 and attribute reason to "城市流行".
    assert_eq!(recs[0].track.id, songs[1].track.id);
    assert!(
        recs[0].reason.contains("城市流行"),
        "expected niche tag attribution, got: {}",
        recs[0].reason
    );
}

#[test]
fn timeslot_preference_adapts_between_day_and_late_night() {
    let db = db();
    let mut songs = Vec::new();
    for i in 0..16u64 {
        let mut s = catalog::song(upload(i, &format!("音乐人{i}《作品{i}》官方MV"))).unwrap();
        tags::extract(if i % 2 == 0 { "纯音乐" } else { "摇滚" }, 1.0, &mut s.tags);
        db.rec_put("songs", &s.track.id, &s).unwrap();
        songs.push(s);
    }
    let old_ts = Utc::now().timestamp() - 86400 * 10;
    // Equal long-term weight for both genres, but strictly separated by time of day.
    for k in 0..6 {
        db.record_play_event(&PlayEvent {
            track_id: songs[0].track.id.clone(),
            played_at: old_ts - k * 60,
            hour_of_day: 23,
            listen_ms: 180_000,
            completion_rate: 1.0,
            event_type: PlayEventType::Complete,
        })
        .unwrap();
        db.record_play_event(&PlayEvent {
            track_id: songs[1].track.id.clone(),
            played_at: old_ts - k * 60,
            hour_of_day: 14,
            listen_ms: 180_000,
            completion_rate: 1.0,
            event_type: PlayEventType::Complete,
        })
        .unwrap();
    }
    let night_recs = LocalRecommender::rank_at_hour(&db, songs.clone(), 6, None, false, &[], 23).unwrap();
    let night_inst = night_recs
        .iter()
        .take(4)
        .filter(|r| songs.iter().find(|s| s.track.id == r.track.id).unwrap().tags.contains_key("纯音乐"))
        .count();
    // Clear cached daily snapshot before testing daytime slot.
    LocalRecommender::feedback(&db, "", "refresh").unwrap();
    let day_recs = LocalRecommender::rank_at_hour(&db, songs.clone(), 6, None, false, &[], 14).unwrap();
    let day_rock = day_recs
        .iter()
        .take(4)
        .filter(|r| songs.iter().find(|s| s.track.id == r.track.id).unwrap().tags.contains_key("摇滚"))
        .count();
    assert!(night_inst >= 3, "expected late-night instrumental preference, got {night_inst}/4");
    assert!(day_rock >= 3, "expected daytime rock preference, got {day_rock}/4");
}

#[test]
fn audio_renormalization_and_artist_centroid_avoid_old_track_premium() {
    let db = db();
    let pos_emb = vec![1.0f32; 32];
    let neg_emb = vec![-1.0f32; 32];

    // Seed user acoustic profile via a liked analyzed track by "声学种子".
    let mut seed = catalog::song(upload(100, "声学种子《序曲》官方MV")).unwrap();
    seed.track.audio_embedding = Some(pos_emb.clone());
    db.upsert_track(&seed.track).unwrap();
    db.toggle_like(&seed.track).unwrap();

    // Analyzed track for artist "温暖艺人" teaches an artist acoustic centroid matching user taste.
    let mut warm_ref = catalog::song(upload(101, "温暖艺人《旧歌》官方MV")).unwrap();
    warm_ref.track.audio_embedding = Some(pos_emb.clone());
    db.upsert_track(&warm_ref.track).unwrap();

    // Analyzed track for artist "刺耳艺人" teaches an opposing acoustic centroid.
    let mut harsh_ref = catalog::song(upload(102, "刺耳艺人《噪音》官方MV")).unwrap();
    harsh_ref.track.audio_embedding = Some(neg_emb.clone());
    db.upsert_track(&harsh_ref.track).unwrap();

    // Unplayed candidates with no tags: warm_new inherits positive centroid, harsh_new inherits negative centroid.
    let warm_new = catalog::song(upload(201, "温暖艺人《新歌》官方MV")).unwrap();
    let harsh_new = catalog::song(upload(202, "刺耳艺人《新歌》官方MV")).unwrap();
    let recs = LocalRecommender::rank_at_hour(
        &db,
        vec![harsh_new.clone(), warm_new.clone()],
        2,
        None,
        false,
        &[],
        12,
    )
    .unwrap();
    assert_eq!(recs[0].track.id, warm_new.track.id);
    assert_eq!(recs[0].reason, "听感与你常听曲目相似");

    // Verify missing audio_embedding renormalization: an unplayed track with matching tags
    // should not fall behind an already-analyzed track with equal tag match and only mediocre audio match.
    let mut tagged_seed = catalog::song(upload(103, "风格种子《基准》官方MV")).unwrap();
    tags::extract("爵士", 1.0, &mut tagged_seed.tags);
    db.rec_put("songs", &tagged_seed.track.id, &tagged_seed).unwrap();
    db.toggle_like(&tagged_seed.track).unwrap();

    let mut analyzed_mediocre = catalog::song(upload(203, "甲歌手《旧作》官方MV")).unwrap();
    tags::extract("爵士", 1.0, &mut analyzed_mediocre.tags);
    let mut orth_emb = vec![0.0f32; 32];
    orth_emb[0] = 1.0;
    orth_emb[1] = -1.0; // cosine with all-1s vector == 0.0
    analyzed_mediocre.track.audio_embedding = Some(orth_emb);
    db.upsert_track(&analyzed_mediocre.track).unwrap();

    let mut unanalyzed_fresh = catalog::song(upload(204, "乙歌手《新作》官方MV")).unwrap();
    tags::extract("爵士", 1.0, &mut unanalyzed_fresh.tags);

    let pair = LocalRecommender::rank_at_hour(
        &db,
        vec![analyzed_mediocre.clone(), unanalyzed_fresh.clone()],
        2,
        None,
        false,
        &[],
        12,
    )
    .unwrap();
    let s_old = pair.iter().find(|r| r.track.id == analyzed_mediocre.track.id).unwrap().score;
    let s_new = pair.iter().find(|r| r.track.id == unanalyzed_fresh.track.id).unwrap().score;
    assert!(
        s_new + 5.0 >= s_old,
        "unanalyzed track ({s_new}) should not suffer old-track penalty vs orthogonal analyzed ({s_old})"
    );
}

#[test]
fn artist_extraction_handles_label_prefix_japanese_brackets_and_collab() {
    let s1 = catalog::song(upload(1, "杰威尔音乐 | 周杰伦《晴天》官方MV")).unwrap();
    assert_eq!(s1.track.artist, "周杰伦");
    assert_eq!(s1.track.title, "晴天");

    let s2 = catalog::song(upload(2, "YOASOBI「夜に駆ける」Official Music Video")).unwrap();
    assert_eq!(s2.track.artist, "YOASOBI");
    assert_eq!(s2.track.title, "夜に駆ける");

    assert_eq!(catalog::primary_artist("周杰伦 feat. 费玉清"), "周杰伦");
    assert_eq!(catalog::primary_artist("Aimer × 幾田りら"), "Aimer");
}
