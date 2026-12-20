use lemusic_domain::{DomainError, DomainResult};
use reqwest::Client;
use serde::Deserialize;

#[derive(Debug, Deserialize)]
struct LrcLibItem {
    #[serde(rename = "trackName")]
    track_name: Option<String>,
    #[serde(rename = "artistName")]
    artist_name: Option<String>,
    duration: Option<f64>,
    #[serde(rename = "syncedLyrics")]
    synced_lyrics: Option<String>,
    #[serde(rename = "plainLyrics")]
    plain_lyrics: Option<String>,
}

/// Pure public lyric fetcher (never attaches Bilibili credentials)
pub async fn fetch_public_lyrics(
    public_client: &Client,
    title: &str,
    artist: &str,
    duration_ms: u64,
) -> DomainResult<Option<String>> {
    let q = if artist.trim().is_empty() || artist == "未知歌手" {
        title.trim().to_string()
    } else {
        format!("{} {}", title.trim(), artist.trim())
    };
    if q.is_empty() {
        return Ok(None);
    }

    let resp = public_client
        .get("https://lrclib.net/api/search")
        .query(&[("q", q.as_str())])
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Ok(None);
    }

    let items: Vec<LrcLibItem> = resp.json().await.unwrap_or_default();
    if items.is_empty() {
        return Ok(None);
    }

    let target_sec = (duration_ms as f64) / 1000.0;
    let title_lower = title.to_lowercase();
    let artist_lower = artist.to_lowercase();

    let best = items
        .into_iter()
        .filter(|it| it.synced_lyrics.is_some() || it.plain_lyrics.is_some())
        .max_by(|a, b| {
            let sa = score_lrc_item(a, &title_lower, &artist_lower, target_sec);
            let sb = score_lrc_item(b, &title_lower, &artist_lower, target_sec);
            sa.partial_cmp(&sb).unwrap_or(std::cmp::Ordering::Equal)
        });

    Ok(best.and_then(|it| it.synced_lyrics.or(it.plain_lyrics)))
}

fn score_lrc_item(it: &LrcLibItem, title_lower: &str, artist_lower: &str, target_sec: f64) -> f64 {
    let mut score = 0.0;
    if it.synced_lyrics.is_some() {
        score += 30.0;
    }
    if let Some(t) = &it.track_name {
        let tl = t.to_lowercase();
        if tl == title_lower {
            score += 40.0;
        } else if tl.contains(title_lower) || title_lower.contains(&tl) {
            score += 22.0;
        }
    }
    if let Some(a) = &it.artist_name {
        let al = a.to_lowercase();
        if !artist_lower.is_empty() && (al.contains(artist_lower) || artist_lower.contains(&al)) {
            score += 20.0;
        }
    }
    if let Some(dur) = it.duration {
        if target_sec > 10.0 {
            let diff = (dur - target_sec).abs();
            if diff <= 10.0 {
                score += 15.0;
            } else if diff <= 30.0 {
                score += 8.0;
            } else if diff > 90.0 {
                score -= 20.0;
            }
        }
    }
    score
}

/// Query free open AcoustID service with Chromaprint fingerprint (zero cookies)
pub async fn lookup_acoustid(
    public_client: &Client,
    duration_sec: u64,
    fingerprint: &str,
    client_key: Option<&str>,
) -> DomainResult<Option<(String, String, Option<String>)>> {
    // Public AcoustID requires a valid application key; if user hasn't configured one, skip cleanly.
    let Some(key) = client_key.filter(|k| !k.trim().is_empty()) else {
        return Ok(None);
    };
    let resp = public_client
        .get("https://api.acoustid.org/v2/lookup")
        .query(&[
            ("client", key),
            ("meta", "recordings+releasegroups"),
            ("duration", &duration_sec.to_string()),
            ("fingerprint", fingerprint),
        ])
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    let val: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(e.to_string()))?;

    let recording = val
        .get("results")
        .and_then(|r| r.as_array())
        .and_then(|arr| arr.first())
        .and_then(|first| first.get("recordings"))
        .and_then(|r| r.as_array())
        .and_then(|arr| arr.first());

    if let Some(rec) = recording {
        let title = rec
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let artist = rec
            .get("artists")
            .and_then(|a| a.as_array())
            .and_then(|arr| arr.first())
            .and_then(|x| x.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let album = rec
            .get("releasegroups")
            .and_then(|a| a.as_array())
            .and_then(|arr| arr.first())
            .and_then(|x| x.get("title"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        if !title.is_empty() {
            return Ok(Some((title, artist, album)));
        }
    }
    Ok(None)
}
