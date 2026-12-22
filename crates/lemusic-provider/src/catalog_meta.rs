use std::collections::HashMap;
use std::time::Duration;

use lemusic_domain::{ArtistCard, DomainError, DomainResult, QueryKind, VersionTag};
use lemusic_search::{
    artist_aliases, canonical_work_key, normalize_key, primary_artist, resolve_canonical_artist,
    to_halfwidth_and_simp,
};
use reqwest::Client;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct CatalogSongMeta {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_ms: u64,
    pub cover_url: String,
    pub version_tags: Vec<VersionTag>,
    pub work_key: String,
    pub score: f32,
}

#[derive(Debug, Clone)]
pub struct CatalogSearchResult {
    pub artist_card: Option<ArtistCard>,
    pub songs: Vec<CatalogSongMeta>,
    pub total_estimate: u64,
    pub has_more: bool,
}

/// Public, zero-cookie music metadata lookup (iTunes Search API + NetEase/QQ public endpoints).
/// NEVER receives or transmits Bilibili cookies/credentials.
pub async fn search_public_catalog(
    public_client: &Client,
    query: &str,
    query_kind: QueryKind,
    target_artist: Option<&str>,
    target_song: Option<&str>,
    page: u32,
    page_size: u32,
) -> DomainResult<CatalogSearchResult> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(CatalogSearchResult {
            artist_card: None,
            songs: vec![],
            total_estimate: 0,
            has_more: false,
        });
    }

    let limit = (page.saturating_mul(page_size).max(30)).min(80);
    let offset = page.saturating_sub(1) * page_size;

    let (itunes_res, netease_res, qq_res) = tokio::join!(
        fetch_itunes(public_client, trimmed, limit.min(60)),
        fetch_netease(public_client, trimmed, page_size.clamp(20, 40), offset),
        fetch_qq(public_client, trimmed, page.max(1), page_size.clamp(20, 40)),
    );

    let mut raw_songs = Vec::new();
    let mut succeeded = 0u8;
    if let Ok(list) = netease_res {
        if !list.is_empty() {
            succeeded += 1;
            raw_songs.extend(list);
        }
    }
    if let Ok(list) = qq_res {
        if !list.is_empty() {
            succeeded += 1;
            raw_songs.extend(list);
        }
    }
    if let Ok(list) = itunes_res {
        if !list.is_empty() {
            succeeded += 1;
            raw_songs.extend(list);
        }
    }

    if succeeded == 0 && raw_songs.is_empty() {
        return Err(DomainError::Network(
            "公开音乐目录暂时不可用，已自动切换至 B 站直搜".into(),
        ));
    }

    // Score, filter, and merge deduplicated canonical works
    let target_artist_canon = target_artist
        .map(|a| resolve_canonical_artist(a).unwrap_or(a))
        .unwrap_or("");
    let target_artist_norm = normalize_key(target_artist_canon);
    let target_song_norm = target_song.map(normalize_key).unwrap_or_default();
    let query_norm = normalize_key(trimmed);

    let mut merged: HashMap<String, CatalogSongMeta> = HashMap::new();
    let mut artist_counts: HashMap<String, (String, usize, Option<String>)> = HashMap::new();

    for (idx, mut song) in raw_songs.into_iter().enumerate() {
        if song.title.trim().is_empty() || song.artist.trim().is_empty() {
            continue;
        }
        // Normalize known artist aliases for consistent display (e.g. "Jay Chou" -> "周杰伦")
        let p_art = primary_artist(&song.artist);
        let canon_art = resolve_canonical_artist(&p_art)
            .map(str::to_string)
            .unwrap_or_else(|| p_art.clone());
        let art_norm = normalize_key(&canon_art);
        let title_norm = normalize_key(&song.title);
        if title_norm.is_empty() {
            continue;
        }

        // Reject obvious non-song spoken tracks / ringtones / karaoke unless requested
        let title_lower = to_halfwidth_and_simp(&song.title).to_lowercase();
        let is_karaoke = title_lower.contains("伴奏")
            || title_lower.contains("karaoke")
            || title_lower.contains("instrumental");
        if is_karaoke && !trimmed.contains("伴奏") && !trimmed.contains("纯音乐") {
            continue;
        }
        // Filter out cover/tribute albums when searching a real artist
        let album_lower = song
            .album
            .as_deref()
            .map(|a| to_halfwidth_and_simp(a).to_lowercase())
            .unwrap_or_default();
        if query_kind == QueryKind::ArtistQuery
            && (title_lower.contains("翻唱")
                || album_lower.contains("tribute to")
                || album_lower.contains("karaoke")
                || album_lower.contains("piano covers"))
        {
            continue;
        }

        // Strict artist ownership check when user searches an artist
        let artist_matches_target = !target_artist_norm.is_empty()
            && (art_norm == target_artist_norm
                || song
                    .artist
                    .split(['/', ',', '、', '&'])
                    .any(|part| {
                        let c = resolve_canonical_artist(part.trim()).unwrap_or(part.trim());
                        normalize_key(c) == target_artist_norm
                    }));

        if query_kind == QueryKind::ArtistQuery && !target_artist_norm.is_empty() && !artist_matches_target {
            continue;
        }

        // Compute ranking score
        let mut sc = 50.0 - (idx as f32 * 0.35).min(22.0);
        if query_kind == QueryKind::ArtistQuery {
            if artist_matches_target {
                sc += 35.0;
            }
            // Prefer studio originals over Live/Remix in artist top songs
            if !song.version_tags.contains(&VersionTag::Live)
                && !song.version_tags.contains(&VersionTag::Remix)
            {
                sc += 8.0;
            }
        } else if query_kind == QueryKind::ArtistAndSong {
            if !target_song_norm.is_empty() && title_norm == target_song_norm {
                sc += 35.0;
            } else if !target_song_norm.is_empty() && title_norm.contains(&target_song_norm) {
                sc += 24.0;
            }
            if artist_matches_target {
                sc += 25.0;
            }
        } else {
            if title_norm == query_norm {
                sc += 40.0;
            } else if title_norm.contains(&query_norm) {
                sc += 24.0;
            }
            if art_norm == query_norm {
                sc += 28.0;
            }
        }
        if song.duration_ms >= 60_000 && song.duration_ms <= 600_000 {
            sc += 5.0;
        }
        if !song.cover_url.is_empty() {
            sc += 2.0;
        }

        // Preserve collaborations like "周杰伦 / 费玉清" while standardizing primary artist
        if song.artist.contains('/') || song.artist.contains('、') {
            // Keep full multi-artist string
        } else {
            song.artist = canon_art.clone();
        }
        let version_bucket = if song.version_tags.contains(&VersionTag::Live) {
            ":live"
        } else {
            ""
        };
        let dedup_key = format!("{}{version_bucket}", canonical_work_key(&canon_art, &song.title));
        song.work_key = canonical_work_key(&canon_art, &song.title);
        song.score = sc;

        // Track artist frequency for ArtistCard
        let entry = artist_counts
            .entry(art_norm.clone())
            .or_insert_with(|| (canon_art.clone(), 0, None));
        entry.1 += 1;
        if entry.2.is_none() && !song.cover_url.is_empty() {
            entry.2 = Some(song.cover_url.clone());
        }

        merged
            .entry(dedup_key)
            .and_modify(|existing| {
                // Keep richer metadata (non-empty cover, album, duration) and higher score
                if existing.cover_url.is_empty() && !song.cover_url.is_empty() {
                    existing.cover_url = song.cover_url.clone();
                }
                if existing.album.is_none() && song.album.is_some() {
                    existing.album = song.album.clone();
                }
                if existing.duration_ms == 0 && song.duration_ms > 0 {
                    existing.duration_ms = song.duration_ms;
                }
                if song.score > existing.score {
                    existing.score = song.score;
                }
                // Cross-source consensus bonus!
                existing.score += 6.0;
            })
            .or_insert(song);
    }

    let mut songs: Vec<CatalogSongMeta> = merged.into_values().collect();
    songs.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.title.cmp(&b.title))
    });

    // Build ArtistCard if query is an artist query or overwhelmingly matches one artist
    let artist_card = if query_kind == QueryKind::ArtistQuery && !target_artist_canon.is_empty() {
        let avatar = artist_counts
            .get(&target_artist_norm)
            .and_then(|(_, _, cov)| cov.clone());
        Some(ArtistCard {
            name: target_artist_canon.to_string(),
            aliases: artist_aliases(target_artist_canon),
            avatar_url: avatar,
            local_track_count: 0,
            catalog_track_count: Some(songs.len()),
        })
    } else if !query_norm.is_empty() {
        artist_counts
            .get(&query_norm)
            .filter(|(_, cnt, _)| *cnt >= 3)
            .map(|(name, cnt, cov)| ArtistCard {
                name: name.clone(),
                aliases: artist_aliases(name),
                avatar_url: cov.clone(),
                local_track_count: 0,
                catalog_track_count: Some(*cnt),
            })
    } else {
        None
    };

    let total_estimate = songs.len() as u64;
    let start = ((page.saturating_sub(1)) * page_size) as usize;
    let end = (start + page_size as usize).min(songs.len());
    let has_more = end < songs.len() || (page == 1 && songs.len() >= page_size as usize);
    let page_songs = if start < songs.len() {
        songs[start..end].to_vec()
    } else {
        vec![]
    };

    Ok(CatalogSearchResult {
        artist_card,
        songs: page_songs,
        total_estimate,
        has_more,
    })
}

fn detect_catalog_version_tags(title: &str) -> Vec<VersionTag> {
    let lower = to_halfwidth_and_simp(title).to_lowercase();
    let mut tags = Vec::new();
    if lower.contains("live") || lower.contains("现场") || lower.contains("演唱会") {
        tags.push(VersionTag::Live);
    }
    if lower.contains("remix") || lower.contains("混音") {
        tags.push(VersionTag::Remix);
    }
    if lower.contains("伴奏") || lower.contains("instrumental") {
        tags.push(VersionTag::Instrumental);
    }
    tags
}

async fn fetch_itunes(client: &Client, query: &str, limit: u32) -> DomainResult<Vec<CatalogSongMeta>> {
    let resp = client
        .get("https://itunes.apple.com/search")
        .query(&[
            ("term", query),
            ("media", "music"),
            ("entity", "song"),
            ("country", "CN"),
            ("lang", "zh_cn"),
            ("limit", &limit.to_string()),
        ])
        .timeout(Duration::from_millis(2600))
        .send()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(DomainError::Network(format!("iTunes HTTP {}", resp.status())));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(e.to_string()))?;

    let mut out = Vec::new();
    if let Some(arr) = val.get("results").and_then(Value::as_array) {
        for item in arr {
            let title = item
                .get("trackName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let artist = item
                .get("artistName")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if title.is_empty() || artist.is_empty() {
                continue;
            }
            let album = item
                .get("collectionName")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let duration_ms = item
                .get("trackTimeMillis")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            let cover_url = item
                .get("artworkUrl100")
                .and_then(Value::as_str)
                .map(|u| u.replace("100x100bb", "300x300bb"))
                .unwrap_or_default();
            let version_tags = detect_catalog_version_tags(&title);
            let work_key = canonical_work_key(&artist, &title);
            out.push(CatalogSongMeta {
                title,
                artist,
                album,
                duration_ms,
                cover_url,
                version_tags,
                work_key,
                score: 0.0,
            });
        }
    }
    Ok(out)
}

async fn fetch_netease(
    client: &Client,
    query: &str,
    limit: u32,
    offset: u32,
) -> DomainResult<Vec<CatalogSongMeta>> {
    let resp = client
        .get("https://music.163.com/api/search/get/web")
        .header("Referer", "https://music.163.com/")
        .query(&[
            ("s", query),
            ("type", "1"),
            ("limit", &limit.to_string()),
            ("offset", &offset.to_string()),
        ])
        .timeout(Duration::from_millis(2400))
        .send()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(DomainError::Network(format!("NetEase HTTP {}", resp.status())));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(e.to_string()))?;

    let mut out = Vec::new();
    if let Some(arr) = val.pointer("/result/songs").and_then(Value::as_array) {
        for item in arr {
            let title = item
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let artist = item
                .get("artists")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.get("name").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            if title.is_empty() || artist.is_empty() {
                continue;
            }
            let album = item
                .pointer("/album/name")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let duration_ms = item.get("duration").and_then(Value::as_u64).unwrap_or(0);
            let cover_url = item
                .pointer("/album/artist/img1v1Url")
                .or_else(|| item.pointer("/album/picUrl"))
                .and_then(Value::as_str)
                .map(|u| u.replace("http://", "https://"))
                .unwrap_or_default();
            let version_tags = detect_catalog_version_tags(&title);
            let work_key = canonical_work_key(&artist, &title);
            out.push(CatalogSongMeta {
                title,
                artist,
                album,
                duration_ms,
                cover_url,
                version_tags,
                work_key,
                score: 0.0,
            });
        }
    }
    Ok(out)
}

async fn fetch_qq(
    client: &Client,
    query: &str,
    page: u32,
    limit: u32,
) -> DomainResult<Vec<CatalogSongMeta>> {
    let resp = client
        .get("https://c.y.qq.com/soso/fcgi-bin/client_search_cp")
        .header("Referer", "https://y.qq.com/")
        .query(&[
            ("w", query),
            ("format", "json"),
            ("p", &page.to_string()),
            ("n", &limit.to_string()),
        ])
        .timeout(Duration::from_millis(2400))
        .send()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(DomainError::Network(format!("QQ HTTP {}", resp.status())));
    }
    let val: Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(e.to_string()))?;

    let mut out = Vec::new();
    if let Some(arr) = val.pointer("/data/song/list").and_then(Value::as_array) {
        for item in arr {
            let title = item
                .get("songname")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            let artist = item
                .get("singer")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.get("name").and_then(Value::as_str))
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            if title.is_empty() || artist.is_empty() {
                continue;
            }
            let album = item
                .get("albumname")
                .and_then(Value::as_str)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            let duration_ms = item.get("interval").and_then(Value::as_u64).unwrap_or(0) * 1000;
            let albummid = item.get("albummid").and_then(Value::as_str).unwrap_or("");
            let cover_url = if !albummid.is_empty() {
                format!("https://y.gtimg.cn/music/photo_new/T002R300x300M000{albummid}.jpg")
            } else {
                String::new()
            };
            let version_tags = detect_catalog_version_tags(&title);
            let work_key = canonical_work_key(&artist, &title);
            out.push(CatalogSongMeta {
                title,
                artist,
                album,
                duration_ms,
                cover_url,
                version_tags,
                work_key,
                score: 0.0,
            });
        }
    }
    Ok(out)
}
