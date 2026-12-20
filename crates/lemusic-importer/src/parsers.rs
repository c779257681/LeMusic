use lemusic_domain::{DomainError, DomainResult, ImportTrackInput};
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct ParsedPlaylistSource {
    pub platform: String,
    pub suggested_name: String,
    pub items: Vec<ImportTrackInput>,
}

/// Auto-detect and parse external playlist inputs (NetEase / QQ Music / Kugou / Spotify public link,
/// plain text song list, M3U8, CSV, or JSON from LX Music / Listen1 / MusicFree)
pub async fn parse_external_input(
    public_client: &Client,
    raw_input: &str,
) -> DomainResult<ParsedPlaylistSource> {
    let trimmed = raw_input.trim();
    if trimmed.is_empty() {
        return Err(DomainError::InvalidInput("导入内容不能为空".into()));
    }

    // 1. JSON format (LX Music / Listen1 / MusicFree / LeMusic backup)
    if trimmed.starts_with('{') || trimmed.starts_with('[') {
        if let Some(parsed) = parse_json_playlist(trimmed) {
            return Ok(parsed);
        }
    }

    // 2. NetEase Cloud Music public playlist link
    if trimmed.contains("music.163.com") {
        if let Some(id) = extract_regex_group(trimmed, r"[?&]id=(\d+)") {
            return fetch_netease_playlist(public_client, &id).await;
        }
    }

    // 3. QQ Music public playlist link
    if trimmed.contains("y.qq.com") || trimmed.contains("qqmusic") {
        if let Some(id) = extract_regex_group(trimmed, r"(?:playlist/|id=|disstid=)(\d+)") {
            return fetch_qq_playlist(public_client, &id).await;
        }
    }

    // 4. Spotify public playlist link (parses embedded public HTML metadata without API key)
    if trimmed.contains("open.spotify.com/playlist/") {
        return fetch_spotify_public_playlist(public_client, trimmed).await;
    }

    // 5. M3U / M3U8 playlist text
    if trimmed.contains("#EXTM3U") || trimmed.contains("#EXTINF:") {
        let items = parse_m3u_text(trimmed);
        if !items.is_empty() {
            return Ok(ParsedPlaylistSource {
                platform: "m3u8".into(),
                suggested_name: "导入的 M3U8 歌单".into(),
                items,
            });
        }
    }

    // 6. CSV text (e.g. Exportify / TuneMyMusic)
    if trimmed.lines().count() >= 2 && trimmed.lines().next().unwrap_or("").contains(',') {
        let first_lower = trimmed.lines().next().unwrap_or("").to_lowercase();
        if first_lower.contains("track") || first_lower.contains("song") || first_lower.contains("歌名") {
            let items = parse_csv_text(trimmed);
            if !items.is_empty() {
                return Ok(ParsedPlaylistSource {
                    platform: "csv".into(),
                    suggested_name: "导入的 CSV 歌单".into(),
                    items,
                });
            }
        }
    }

    // 7. Universal plain-text list fallback ("歌名 - 歌手", numbered lists, etc.)
    let items = parse_plain_text_list(trimmed);
    if items.is_empty() {
        return Err(DomainError::Parse(
            "未能识别有效歌曲条目，请粘贴公开歌单链接或按行输入“歌名 - 歌手”".into(),
        ));
    }

    Ok(ParsedPlaylistSource {
        platform: "text".into(),
        suggested_name: "导入的文字歌单".into(),
        items,
    })
}

async fn fetch_netease_playlist(
    public_client: &Client,
    playlist_id: &str,
) -> DomainResult<ParsedPlaylistSource> {
    let url = format!("https://music.163.com/api/v6/playlist/detail?id={playlist_id}&n=500");
    let resp = public_client
        .get(&url)
        .header("Referer", "https://music.163.com/")
        .send()
        .await
        .map_err(|e| DomainError::Network(format!("请求网易云歌单失败: {e}")))?;

    let val: Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(format!("解析网易云歌单 JSON 失败: {e}")))?;

    let name = val
        .pointer("/playlist/name")
        .and_then(|v| v.as_str())
        .unwrap_or("网易云导入歌单")
        .to_string();

    let mut items = Vec::new();
    if let Some(tracks) = val.pointer("/playlist/tracks").and_then(|v| v.as_array()) {
        for t in tracks {
            let title = t.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let artist = t
                .get("ar")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let album = t
                .pointer("/al/name")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let duration_ms = t.get("dt").and_then(|v| v.as_u64());
            items.push(ImportTrackInput {
                raw_title: title.to_string(),
                raw_artist: artist,
                raw_album: album,
                raw_duration_ms: duration_ms,
            });
        }
    }

    if items.is_empty() {
        return Err(DomainError::Parse(
            "网易云公开接口未返回曲目（可能为私密歌单或受限），建议复制文字歌单粘贴导入".into(),
        ));
    }

    Ok(ParsedPlaylistSource {
        platform: "netease".into(),
        suggested_name: name,
        items,
    })
}

async fn fetch_qq_playlist(
    public_client: &Client,
    disstid: &str,
) -> DomainResult<ParsedPlaylistSource> {
    let url = format!(
        "https://c.y.qq.com/qzone/fcg-bin/fcg_ucc_getcdinfo_byids_cp.fcg?type=1&json=1&utf8=1&onlysong=0&disstid={disstid}&format=json"
    );
    let resp = public_client
        .get(&url)
        .header("Referer", "https://y.qq.com/")
        .send()
        .await
        .map_err(|e| DomainError::Network(format!("请求 QQ 音乐歌单失败: {e}")))?;

    let val: Value = resp
        .json()
        .await
        .map_err(|e| DomainError::Parse(format!("解析 QQ 音乐歌单失败: {e}")))?;

    let cd = val
        .pointer("/cdlist/0")
        .ok_or_else(|| DomainError::Parse("QQ 音乐歌单为空或为私密歌单，建议使用文字歌单导入".into()))?;

    let name = cd
        .get("dissname")
        .and_then(|v| v.as_str())
        .unwrap_or("QQ音乐导入歌单")
        .to_string();

    let mut items = Vec::new();
    if let Some(songs) = cd.get("songlist").and_then(|v| v.as_array()) {
        for s in songs {
            let title = s
                .get("songname")
                .or_else(|| s.get("name"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                continue;
            }
            let artist = s
                .get("singer")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let album = s
                .get("albumname")
                .and_then(|v| v.as_str())
                .map(|x| x.to_string());
            let duration_ms = s.get("interval").and_then(|v| v.as_u64()).map(|sec| sec * 1000);
            items.push(ImportTrackInput {
                raw_title: title.to_string(),
                raw_artist: artist,
                raw_album: album,
                raw_duration_ms: duration_ms,
            });
        }
    }

    if items.is_empty() {
        return Err(DomainError::Parse(
            "未解析到 QQ 音乐公开曲目，建议复制文字歌单粘贴导入".into(),
        ));
    }

    Ok(ParsedPlaylistSource {
        platform: "qq".into(),
        suggested_name: name,
        items,
    })
}

async fn fetch_spotify_public_playlist(
    public_client: &Client,
    url: &str,
) -> DomainResult<ParsedPlaylistSource> {
    let embed_url = url.replace("open.spotify.com/playlist/", "open.spotify.com/embed/playlist/");
    let html = public_client
        .get(&embed_url)
        .send()
        .await
        .map_err(|e| DomainError::Network(format!("请求 Spotify 公开歌单失败: {e}")))?
        .text()
        .await
        .map_err(|e| DomainError::Network(e.to_string()))?;

    let re = Regex::new(r#"<script id="__NEXT_DATA__" type="application/json">(.*?)</script>"#).unwrap();
    let json_str = re
        .captures(&html)
        .map(|c| c[1].to_string())
        .ok_or_else(|| DomainError::Parse("未能从 Spotify 公开页提取歌单数据，建议导出 CSV 后导入".into()))?;

    let val: Value = serde_json::from_str(&json_str)
        .map_err(|e| DomainError::Parse(e.to_string()))?;

    let entity = val.pointer("/props/pageProps/state/data/entity");
    let name = entity
        .and_then(|e| e.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Spotify 导入歌单")
        .to_string();

    let mut items = Vec::new();
    if let Some(track_list) = entity
        .and_then(|e| e.get("trackList"))
        .and_then(|v| v.as_array())
    {
        for t in track_list {
            let title = t.get("title").and_then(|v| v.as_str()).unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let artist = t
                .get("subtitle")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let duration_ms = t.get("duration").and_then(|v| v.as_u64());
            items.push(ImportTrackInput {
                raw_title: title.to_string(),
                raw_artist: artist,
                raw_album: None,
                raw_duration_ms: duration_ms,
            });
        }
    }

    if items.is_empty() {
        return Err(DomainError::Parse(
            "未解析到 Spotify 曲目，建议使用 Exportify 导出 CSV 后导入".into(),
        ));
    }

    Ok(ParsedPlaylistSource {
        platform: "spotify".into(),
        suggested_name: name,
        items,
    })
}

fn parse_json_playlist(raw: &str) -> Option<ParsedPlaylistSource> {
    let val: Value = serde_json::from_str(raw).ok()?;
    let mut items = Vec::new();
    let mut name = "导入的 JSON 歌单".to_string();

    // Supports LX Music, MusicFree, Listen1, and generic array of {name/title, singer/artist}
    let list_opt = if let Some(arr) = val.as_array() {
        Some(arr)
    } else if let Some(arr) = val.get("list").and_then(|v| v.as_array()) {
        if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
            name = n.to_string();
        }
        Some(arr)
    } else if let Some(arr) = val.get("tracks").and_then(|v| v.as_array()) {
        if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
            name = n.to_string();
        }
        Some(arr)
    } else if let Some(arr) = val.pointer("/data/list").and_then(|v| v.as_array()) {
        Some(arr)
    } else {
        None
    };

    if let Some(arr) = list_opt {
        for item in arr {
            let title = item
                .get("name")
                .or_else(|| item.get("title"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if title.is_empty() {
                continue;
            }
            let artist = item
                .get("singer")
                .or_else(|| item.get("artist"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let album = item
                .get("albumName")
                .or_else(|| item.get("album"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            items.push(ImportTrackInput {
                raw_title: title.to_string(),
                raw_artist: artist,
                raw_album: album,
                raw_duration_ms: None,
            });
        }
    }

    if items.is_empty() {
        None
    } else {
        Some(ParsedPlaylistSource {
            platform: "json".into(),
            suggested_name: name,
            items,
        })
    }
}

fn parse_m3u_text(raw: &str) -> Vec<ImportTrackInput> {
    let re = Regex::new(r"^#EXTINF:(-?\d+)\s*,\s*(.+)$").unwrap();
    let mut items = Vec::new();
    for line in raw.lines() {
        if let Some(cap) = re.captures(line.trim()) {
            let secs = cap[1].parse::<i64>().unwrap_or(0);
            let dur = if secs > 0 { Some((secs as u64) * 1000) } else { None };
            let (title, artist) = split_song_artist(cap[2].trim());
            if !title.is_empty() {
                items.push(ImportTrackInput {
                    raw_title: title,
                    raw_artist: artist,
                    raw_album: None,
                    raw_duration_ms: dur,
                });
            }
        }
    }
    items
}

fn parse_csv_text(raw: &str) -> Vec<ImportTrackInput> {
    let mut lines = raw.lines();
    let header: Vec<String> = lines
        .next()
        .unwrap_or("")
        .split(',')
        .map(|s| s.trim().trim_matches('"').to_lowercase())
        .collect();
    let title_col = header
        .iter()
        .position(|h| h.contains("track name") || h == "title" || h == "song" || h.contains("歌名"))
        .unwrap_or(0);
    let artist_col = header
        .iter()
        .position(|h| h.contains("artist") || h.contains("歌手"))
        .unwrap_or(1);
    let dur_col = header
        .iter()
        .position(|h| h.contains("duration") || h.contains("时长"));

    let mut items = Vec::new();
    for line in lines {
        let cols: Vec<String> = split_csv_line(line);
        let title = cols.get(title_col).map(|s| s.trim()).unwrap_or("");
        if title.is_empty() {
            continue;
        }
        let artist = cols.get(artist_col).map(|s| s.trim()).unwrap_or("").to_string();
        let dur_ms = dur_col
            .and_then(|i| cols.get(i))
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|v| if v < 3600 { v * 1000 } else { v });
        items.push(ImportTrackInput {
            raw_title: title.to_string(),
            raw_artist: artist,
            raw_album: None,
            raw_duration_ms: dur_ms,
        });
    }
    items
}

fn split_csv_line(line: &str) -> Vec<String> {
    let mut cols = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => {
                cols.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    cols.push(cur.trim().to_string());
    cols
}

pub fn parse_plain_text_list(raw: &str) -> Vec<ImportTrackInput> {
    let prefix_re = Regex::new(r"^\s*\d+[\.\)、\s]+").unwrap();
    let mut items = Vec::new();
    for line in raw.lines() {
        let cleaned = prefix_re.replace(line.trim(), "").trim().to_string();
        if cleaned.is_empty() || cleaned.starts_with("http://") || cleaned.starts_with("https://") {
            continue;
        }
        let (title, artist) = split_song_artist(&cleaned);
        if !title.is_empty() {
            items.push(ImportTrackInput {
                raw_title: title,
                raw_artist: artist,
                raw_album: None,
                raw_duration_ms: None,
            });
        }
    }
    items
}

fn split_song_artist(line: &str) -> (String, String) {
    for sep in [" - ", " — ", " – ", " / ", " | ", "\t", "-"] {
        if let Some((a, b)) = line.split_once(sep) {
            let left = a.trim();
            let right = b.trim();
            if !left.is_empty() && !right.is_empty() {
                return (left.to_string(), right.to_string());
            }
        }
    }
    (line.trim().to_string(), String::new())
}

fn extract_regex_group(text: &str, pattern: &str) -> Option<String> {
    let re = Regex::new(pattern).ok()?;
    re.captures(text).map(|c| c[1].to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_plain_text_playlist() {
        let raw = "1. 晴天 - 周杰伦\n2. 富士山下 - 陈奕迅\n3. 夜に駆ける - YOASOBI";
        let items = parse_plain_text_list(raw);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].raw_title, "晴天");
        assert_eq!(items[0].raw_artist, "周杰伦");
        assert_eq!(items[2].raw_title, "夜に駆ける");
    }
}
