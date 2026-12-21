use super::*;
use lemusic_provider::{is_bili_music_tid, LabelUpload};
use lemusic_recognizer::clean_bili_title;
use tokio::time::{timeout, Duration};
pub const LABELS: [(&str, u64); 7] = [
    ("索尼音乐中国", 486906719),
    ("杰威尔音乐", 1745584728),
    ("相信音乐", 1736485735),
    ("环球音乐中国", 0),
    ("华纳音乐国际", 0),
    ("华研国际音乐", 0),
    ("滚石唱片", 0),
];
static SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
#[derive(Serialize, Deserialize, Clone)]
pub struct Song {
    pub track: Track,
    pub mid: u64,
    pub plays: u64,
    pub posted: i64,
    pub tags: Tags,
}
pub fn known(a: &str) -> bool {
    let p = primary_artist(a);
    !p.is_empty() && p != "未知歌手" && !LABELS.iter().any(|(name, _)| p == *name)
}

/// Extract the primary artist name for preference/cap grouping (strips collaboration suffixes).
pub fn primary_artist(a: &str) -> &str {
    let trimmed = a.trim();
    let lower = trimmed.to_lowercase();
    for sep in [
        " feat.",
        " feat ",
        " ft.",
        " ft ",
        " featuring ",
        " × ",
        " x ",
        " & ",
    ] {
        if let Some(pos) = lower.find(sep) {
            if trimmed.is_char_boundary(pos) {
                let head = trimmed[..pos].trim();
                if !head.is_empty() {
                    return head;
                }
            }
        }
    }
    trimmed
}

fn strip_label_prefix(raw: &str) -> &str {
    let mut s = raw.trim_matches([' ', '-', '—', '–', '：', ':', '|', '｜']);
    for (label, _) in LABELS {
        if let Some(rest) = s.strip_prefix(label) {
            s = rest.trim_matches([' ', '-', '—', '–', '：', ':', '|', '｜']);
        }
    }
    s
}
pub(super) fn song(upload: LabelUpload) -> Option<Song> {
    let cand = upload.video;
    let t = cand.title.to_lowercase();
    if !(75_000..=660_000).contains(&cand.duration_ms)
        || [
            "预告",
            "預告",
            "花絮",
            "采访",
            "訪談",
            "访谈",
            "专访",
            "幕后",
            "幕後",
            "合集",
            "串烧",
            "盘点",
            "广告",
            "教学",
            "片段",
            "片花",
            "巡演公告",
            "reaction",
            "teaser",
            "trailer",
            "making of",
            "challenge",
            "舞蹈教学",
            "vlog",
            "祝福",
            "倒计时",
            "倒數",
            "演唱会全程",
            "混剪",
            "伴奏",
            "翻唱",
            "路透",
            "预售",
            "开票",
            "纪录片",
            "紀錄片",
            "打招呼",
            "抢先看",
            "抢先听",
            "新歌速递合集",
            "shorts",
        ]
        .iter()
        .any(|k| t.contains(k))
        || !(is_bili_music_tid(cand.tid)
            || [
                "mv",
                "music video",
                "audio",
                "歌词",
                "歌詞",
                "lyric",
                "单曲",
                "主题曲",
            ]
            .iter()
            .any(|k| t.contains(k)))
    {
        return None;
    }
    let (mut clean_title, mut clean_artist) = clean_bili_title(&cand.title, "");
    for suffix in [
        "official music video",
        "official video",
        "official audio",
        "official mv",
        "lyric video",
        "官方音乐录像带",
        "官方音源",
        "官方mv",
        "歌词版",
        "歌詞版",
        "完整版",
        "mv",
    ] {
        if clean_title.to_lowercase().ends_with(suffix) {
            let n = clean_title.len() - suffix.len();
            if clean_title.is_char_boundary(n) {
                clean_title = clean_title[..n].trim().to_string();
            }
        }
    }
    // Labels commonly append version credits after the closing title bracket.
    if let Some((prefix, _)) = cand.title.split_once('《') {
        let prefix = strip_label_prefix(prefix.rsplit(['】', ']']).next().unwrap_or_default());
        if !prefix.is_empty() && prefix.chars().count() <= 25 {
            clean_artist = prefix.to_owned();
        }
    } else if !known(&clean_artist) {
        if let Some((prefix, rest)) = cand.title.split_once('「') {
            if let Some((inner, _)) = rest.split_once('」') {
                let prefix =
                    strip_label_prefix(prefix.rsplit(['】', ']']).next().unwrap_or_default());
                if !prefix.is_empty() && prefix.chars().count() <= 25 && known(prefix) {
                    clean_artist = prefix.to_owned();
                    let inner = inner.trim();
                    if !inner.is_empty() {
                        clean_title = inner.to_owned();
                    }
                }
            }
        }
    }
    if !known(&clean_artist) {
        clean_artist = "未知歌手".into();
    }
    if clean_title.is_empty()
        || (!known(&clean_artist)
            && !t.contains('《')
            && !t.contains("mv")
            && !t.contains("audio")
            && !t.contains("lyric"))
    {
        return None;
    }
    let track_id = format!("bili:{}:p1", cand.bvid);
    let now = Utc::now().timestamp();
    let track = Track {
        id: track_id,
        source_id: format!("bili:{}", cand.bvid),
        bvid: Some(cand.bvid.clone()),
        cid: cand.cid,
        part_index: 1,
        title: clean_title,
        origin_title: cand.title.clone(),
        artist: clean_artist,
        album: None,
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
        is_liked: false,
        is_invalid: false,
        created_at: now,
    };

    let mut tags = tags::from_track(&track);
    tags::extract(
        &upload.description.chars().take(350).collect::<String>(),
        0.45,
        &mut tags,
    );
    Some(Song {
        track,
        mid: cand.uploader_mid,
        plays: cand.play_count,
        posted: upload.posted,
        tags,
    })
}
pub fn allowed(db: &Storage) -> DomainResult<HashMap<u64, &'static str>> {
    let mut set = HashMap::new();
    for (name, id) in LABELS {
        let mid = if id == 0 {
            db.rec_get("verified", name)?.unwrap_or(0)
        } else {
            id
        };
        if mid != 0 {
            set.insert(mid, name);
        }
    }
    Ok(set)
}
async fn page(
    db: &Storage,
    p: &BiliProvider,
    name: &str,
    id: u64,
    history: bool,
) -> DomainResult<()> {
    let today = Local::now().date_naive().to_string();
    if !history && db.rec_get::<String>("updated", name)?.as_ref() == Some(&today) {
        return Ok(());
    }
    let mid = match (id, db.rec_get::<u64>("verified", name)?) {
        (0, None) => {
            let n = p.verified_label(name).await?;
            db.rec_put("verified", name, &n)?;
            n
        }
        (0, Some(n)) => n,
        _ => id,
    };
    let pn = if history {
        db.rec_get("cursor", name)?.unwrap_or(2u32)
    } else {
        1
    };
    if pn == 0 {
        return Ok(());
    }
    let (items, more) = match p.label_page(mid, pn).await {
        Ok(v) => v,
        Err(e @ DomainError::RateLimited { .. }) => return Err(e),
        Err(e) if history => return Err(e),
        Err(_) => {
            let items = p
                .search_videos(name, false, "totalrank", 1)
                .await?
                .into_iter()
                .filter(|c| c.uploader_mid == mid)
                .map(|video| LabelUpload {
                    video,
                    description: String::new(),
                    posted: 0,
                })
                .collect();
            (items, false)
        }
    };
    if items.is_empty() && !history {
        return Err(DomainError::NotFound(format!("{name} 暂无有效投稿")));
    }
    for item in items {
        if item.video.uploader_mid != mid {
            continue;
        }
        if let Some(mut s) = song(item) {
            let key = &s.track.id;
            if let Some(old) = db.rec_get::<Song>("songs", key)? {
                if old.track.origin_title == s.track.origin_title {
                    s.tags.extend(old.tags);
                    s.posted = s.posted.max(old.posted);
                }
            }
            db.rec_put("songs", key, &s)?;
        }
    }
    if history {
        db.rec_put("cursor", name, &if more { pn + 1 } else { 0 })?;
    } else {
        db.rec_put("updated", name, &today)?;
    }
    Ok(())
}
pub async fn sync(db: &Storage, p: &BiliProvider, history: bool) -> DomainResult<()> {
    let _lock = SYNC.lock().await;
    let now = Utc::now().timestamp();
    if db.rec_get::<i64>("sync", "retry")?.unwrap_or_default() > now {
        return Ok(());
    }
    for (name, id) in LABELS {
        match timeout(Duration::from_secs(6), page(db, p, name, id, history)).await {
            Ok(Ok(())) => {}
            Ok(Err(DomainError::RateLimited { .. })) => {
                db.rec_put("sync", "retry", &(now + 1800))?;
                break;
            }
            other => tracing::warn!("音乐曲库同步失败 {name}: {other:?}"),
        }
        if history {
            tokio::time::sleep(Duration::from_millis(1200)).await;
        }
    }
    // Bound background requests. Start with tracks the listener is likely to see.
    if history {
        let daily = db.rec_get::<Daily>("daily", "state")?.unwrap_or_default();
        let mut budget = 6;
        for id in daily.ids {
            if budget == 0 {
                break;
            }
            if db.rec_get::<Tags>("video_tags", &id)?.is_some() {
                continue;
            }
            let Some(mut song) = db.rec_get::<Song>("songs", &id)? else {
                continue;
            };
            let Some(bvid) = &song.track.bvid else {
                continue;
            };
            budget -= 1;
            tokio::time::sleep(Duration::from_millis(1200)).await;
            match p.get_video_tags(bvid).await {
                Ok(raw) => {
                    let mut tags = Tags::new();
                    for term in raw {
                        tags::extract(&term, 1., &mut tags);
                    }
                    db.rec_put("video_tags", &id, &tags)?;
                    song.tags.extend(tags);
                    db.rec_put("songs", &id, &song)?;
                }
                Err(DomainError::RateLimited { .. }) => {
                    db.rec_put("sync", "retry", &(Utc::now().timestamp() + 1800))?;
                    break;
                }
                Err(_) => break,
            }
        }
    }
    Ok(())
}
pub fn enrich(db: &Storage, info: &lemusic_domain::BiliVideoInfo) -> DomainResult<()> {
    let id = format!("bili:{}:p1", info.bvid);
    let mut tags = Tags::new();
    for tag in &info.tags {
        tags::extract(tag, 1., &mut tags);
    }
    db.rec_put("video_tags", &id, &tags)?;
    if let Some(mut s) = db.rec_get::<Song>("songs", &id)? {
        s.tags.extend(tags);
        db.rec_put("songs", &id, &s)?;
    }
    Ok(())
}
