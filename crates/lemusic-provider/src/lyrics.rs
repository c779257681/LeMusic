use base64::{engine::general_purpose::STANDARD, Engine};
use lemusic_domain::{DomainError, DomainResult};
use reqwest::{Client, RequestBuilder};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, Debug)]
enum Source {
    NetEase,
    QQ,
    Kugou,
    LrcLib,
}

impl Source {
    fn label(self) -> &'static str {
        match self {
            Self::NetEase => "NetEase",
            Self::QQ => "QQ",
            Self::Kugou => "Kugou",
            Self::LrcLib => "LrcLib",
        }
    }
}

/// Candidate lyric item with metadata & full content, used when AI verifies ambiguous matches.
#[derive(Debug, Clone)]
pub struct LyricCandidateMatch {
    pub source: &'static str,
    pub title: String,
    pub artist: String,
    pub duration_sec: u64,
    pub rule_score: u8,
    pub is_synced: bool,
    pub content: String,
}

struct Candidate {
    source: Source,
    title: String,
    artist: String,
    seconds: u64,
    data: Value,
}

fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default().trim()
}
fn normalize(s: &str) -> String {
    s.to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn version(s: &str) -> u8 {
    let lower = s.to_lowercase();
    let words = lower
        .split(|c: char| !c.is_ascii_alphabetic())
        .collect::<Vec<_>>();
    let mut flags = 0;
    for (i, (en, cn)) in [
        ("live", "现场"),
        ("cover", "翻唱"),
        ("remix", "混音"),
        ("instrumental", "伴奏"),
        ("sped", "加速"),
        ("slowed", "慢速"),
        ("acoustic", "不插电"),
        ("dj", "电音版"),
    ]
    .iter()
    .enumerate()
    {
        if words.contains(en) || lower.contains(cn) {
            flags |= 1 << i;
        }
    }
    flags
}

fn base_title(s: &str) -> String {
    let mut title = s.trim();
    while let Some((base, suffix)) = title.rsplit_once(['(', '（', '[', '【']) {
        if base.trim().is_empty() || version(suffix) == 0 {
            break;
        }
        title = base.trim();
    }
    normalize(title)
}

struct Query<'a> {
    title: &'a str,
    artist: &'a str,
    original: &'a str,
    seconds: u64,
}

impl Query<'_> {
    fn score(&self, c: &Candidate) -> Option<u8> {
        let title = base_title(self.title);
        if title.is_empty()
            || title != base_title(&c.title)
            || version(self.original) != version(&c.title)
        {
            return None;
        }
        let diff = self.seconds.abs_diff(c.seconds);
        let known = self.seconds > 0 && c.seconds > 0;
        if known && diff > 30 {
            return None;
        }
        let artist = normalize(self.artist);
        if artist.is_empty() {
            // Require a close duration match when no reliable artist is available.
            return (known && diff <= 3).then_some(85);
        }
        if !c
            .artist
            .split(['/', ',', '、', ';', '&'])
            .any(|a| normalize(a) == artist)
            && normalize(&c.artist) != artist
        {
            return None;
        }
        Some(
            40 + 30
                + 10
                + if !known {
                    5
                } else if diff <= 3 {
                    20
                } else if diff <= 10 {
                    15
                } else {
                    5
                },
        )
    }
}

fn items(source: Source, json: Value) -> Vec<Candidate> {
    let rows = match source {
        Source::NetEase => json.pointer("/result/songs"),
        Source::QQ => json.pointer("/data/song/list"),
        Source::Kugou => json.get("candidates"),
        Source::LrcLib => Some(&json),
    };
    rows.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(30)
        .map(|v| {
            let names = |k: &str| {
                v[k].as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| field(a, "name"))
                    .collect::<Vec<_>>()
                    .join("/")
            };
            let (title, artist, seconds) = match source {
                Source::NetEase => (
                    field(v, "name"),
                    names("artists"),
                    v["duration"].as_u64().unwrap_or(0) / 1000,
                ),
                Source::QQ => (
                    field(v, "songname"),
                    names("singer"),
                    v["interval"].as_u64().unwrap_or(0),
                ),
                Source::Kugou => (
                    field(v, "song"),
                    field(v, "singer").into(),
                    v["duration"].as_u64().unwrap_or(0) / 1000,
                ),
                Source::LrcLib => (
                    field(v, "trackName"),
                    field(v, "artistName").into(),
                    v["duration"].as_f64().unwrap_or(0.).round() as u64,
                ),
            };
            Candidate {
                source,
                title: title.into(),
                artist,
                seconds,
                data: v.clone(),
            }
        })
        .collect()
}

pub(crate) async fn json(req: RequestBuilder) -> Option<Value> {
    let mut resp = req
        .timeout(Duration::from_secs(4))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 2_000_000 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).ok()
}

async fn search(client: &Client, source: Source, q: &str, ms: u64) -> Vec<Candidate> {
    let req = match source {
        Source::NetEase => client
            .get("https://music.163.com/api/search/get/web")
            .header("Referer", "https://music.163.com/")
            .query(&[("s", q), ("type", "1"), ("limit", "15"), ("offset", "0")]),
        Source::QQ => client
            .get("https://c.y.qq.com/soso/fcgi-bin/client_search_cp")
            .header("Referer", "https://y.qq.com/")
            .query(&[("w", q), ("format", "json"), ("p", "1"), ("n", "15")]),
        Source::Kugou => client.get("https://lyrics.kugou.com/search").query(&[
            ("ver", "1"),
            ("man", "yes"),
            ("client", "pc"),
            ("keyword", q),
            ("duration", &ms.to_string()),
        ]),
        Source::LrcLib => client
            .get("https://lrclib.net/api/search")
            .query(&[("q", q)]),
    };
    json(req)
        .await
        .map(|v| items(source, v))
        .unwrap_or_default()
}

fn bilingual(raw: &str, translation: &str) -> String {
    if translation.is_empty() {
        return raw.to_owned();
    }
    let map: std::collections::HashMap<_, _> = translation
        .lines()
        .filter_map(|s| s.split_once(']'))
        .collect();
    raw.lines()
        .map(|s| {
            if let Some((stamp, text)) = s.split_once(']') {
                if let Some(other) = map.get(stamp) {
                    if !text.trim().is_empty()
                        && !other.trim().is_empty()
                        && text.trim() != other.trim()
                    {
                        return format!("{s} / {}", other.trim());
                    }
                }
            }
            s.to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

async fn download(client: &Client, c: &Candidate) -> Option<String> {
    let v = &c.data;
    let raw = match c.source {
        Source::NetEase => {
            let id = v["id"].as_u64()?.to_string();
            let r = json(
                client
                    .get("https://music.163.com/api/song/lyric")
                    .header("Referer", "https://music.163.com/")
                    .query(&[("id", id.as_str()), ("lv", "-1"), ("tv", "-1")]),
            )
            .await?;
            if r["nolyric"] == true {
                return None;
            }
            bilingual(field(&r["lrc"], "lyric"), field(&r["tlyric"], "lyric"))
        }
        Source::QQ => {
            let mid = v["songmid"].as_str()?;
            let r = json(
                client
                    .get("https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg")
                    .header("Referer", "https://y.qq.com/")
                    .query(&[
                        ("songmid", mid),
                        ("format", "json"),
                        ("nobase64", "1"),
                        ("g_tk", "5381"),
                    ]),
            )
            .await?;
            field(&r, "lyric")
                .replace("&#10;", "\n")
                .replace("&#13;", "")
                .replace("&apos;", "'")
                .replace("&amp;", "&")
        }
        Source::Kugou => {
            let id = v["id"]
                .as_str()
                .map(str::to_owned)
                .or_else(|| v["id"].as_u64().map(|n| n.to_string()))?;
            let r = json(client.get("https://lyrics.kugou.com/download").query(&[
                ("id", id.as_str()),
                ("accesskey", v["accesskey"].as_str()?),
                ("fmt", "lrc"),
                ("charset", "utf8"),
                ("client", "pc"),
                ("ver", "1"),
            ]))
            .await?;
            String::from_utf8(STANDARD.decode(field(&r, "content")).ok()?).ok()?
        }
        Source::LrcLib => {
            let synced = field(v, "syncedLyrics");
            if synced.is_empty() {
                field(v, "plainLyrics").to_owned()
            } else {
                synced.to_owned()
            }
        }
    };
    let content = raw.trim();
    (!content.is_empty() && !content.contains("纯音乐，请欣赏") && !content.starts_with('<'))
        .then(|| content.to_string())
}

pub fn timed(text: &str) -> bool {
    static STAMP: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    STAMP
        .get_or_init(|| regex::Regex::new(r"\[\d{1,2}:\d{2}(?:\.\d{1,3})?\]\s*\S").unwrap())
        .is_match(text)
}

async fn best(
    client: &Client,
    source: Source,
    query: &Query<'_>,
    keywords: &str,
) -> Option<(bool, u8, String)> {
    let mut rows = search(client, source, keywords, query.seconds * 1000)
        .await
        .into_iter()
        .filter_map(|c| query.score(&c).map(|s| (s, c)))
        .collect::<Vec<_>>();
    rows.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
    if query.artist.is_empty()
        && rows
            .iter()
            .skip(1)
            .any(|(_, c)| normalize(&c.artist) != normalize(&rows[0].1.artist))
    {
        return None;
    }
    let mut plain = None;
    for (score, c) in rows.into_iter().take(2) {
        if let Some(raw) = download(client, &c).await {
            if timed(&raw) {
                return Some((true, score, raw));
            }
            if plain.is_none() {
                plain = Some((false, score, raw))
            }
        }
    }
    plain
}

pub async fn match_lyrics(
    client: &Client,
    title: &str,
    artist: &str,
    original: &str,
    ms: u64,
) -> Option<String> {
    let title = title.trim();
    if title.is_empty() {
        return None;
    }
    let artist = match artist.trim() {
        "未知歌手" => "",
        s => s,
    };
    let query = Query {
        title,
        artist,
        original,
        seconds: ms / 1000,
    };
    let full = format!("{title} {artist}");
    let mut fallback = None;
    for keywords in [full.trim(), title] {
        let query = &query;
        let run = |source| async move {
            tokio::time::timeout(
                Duration::from_secs(6),
                best(client, source, query, keywords),
            )
            .await
            .ok()
            .flatten()
        };
        let (a, b, c, d) = tokio::join!(
            run(Source::NetEase),
            run(Source::QQ),
            run(Source::Kugou),
            run(Source::LrcLib)
        );
        if let Some((sync, _, raw)) = [d, c, b, a]
            .into_iter()
            .flatten()
            .max_by_key(|(sync, score, _)| (*sync, *score))
        {
            if sync {
                return Some(raw);
            }
            fallback.get_or_insert(raw);
        }
        if artist.is_empty() {
            break;
        }
    }
    fallback
}

pub async fn fetch_public_lyrics(
    client: &Client,
    title: &str,
    artist: &str,
    ms: u64,
) -> DomainResult<Option<String>> {
    Ok(match_lyrics(client, title, artist, title, ms).await)
}

/// Search across all 4 lyric providers and download up to 5 top candidates (including relaxed fuzzy
/// candidates when strict equality matching yields no hits) for AI verification.
pub async fn search_lyric_candidates(
    client: &Client,
    title: &str,
    artist: &str,
    original: &str,
    ms: u64,
) -> Vec<LyricCandidateMatch> {
    let title = title.trim();
    if title.is_empty() {
        return vec![];
    }
    let artist = match artist.trim() {
        "未知歌手" => "",
        s => s,
    };
    let query = Query {
        title,
        artist,
        original,
        seconds: ms / 1000,
    };
    let full = format!("{title} {artist}");
    let keywords = full.trim();
    let query = &query;

    let fetch_source = |source: Source| async move {
        tokio::time::timeout(Duration::from_secs(6), async move {
            let mut rows = search(client, source, keywords, ms).await;
            if rows.is_empty() && !artist.is_empty() {
                rows = search(client, source, title, ms).await;
            }
            let target_norm = base_title(title);
            let mut scored: Vec<(u8, Candidate)> = rows
                .into_iter()
                .filter_map(|c| {
                    if let Some(s) = query.score(&c) {
                        return Some((s, c));
                    }
                    // Relaxed candidate for AI disambiguation (e.g. translated title / alias artist / version mismatch)
                    let c_norm = base_title(&c.title);
                    let title_overlap = !target_norm.is_empty()
                        && (c_norm.contains(&target_norm) || target_norm.contains(&c_norm));
                    let dur_ok = query.seconds == 0
                        || c.seconds == 0
                        || query.seconds.abs_diff(c.seconds) <= 60;
                    if title_overlap && dur_ok {
                        Some((55, c))
                    } else {
                        None
                    }
                })
                .collect();
            scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
            let mut out = Vec::new();
            for (rule_score, cand) in scored.into_iter().take(2) {
                if let Some(content) = download(client, &cand).await {
                    let is_synced = timed(&content);
                    out.push(LyricCandidateMatch {
                        source: cand.source.label(),
                        title: cand.title,
                        artist: cand.artist,
                        duration_sec: cand.seconds,
                        rule_score,
                        is_synced,
                        content,
                    });
                }
            }
            out
        })
        .await
        .unwrap_or_default()
    };

    let (a, b, c, d) = tokio::join!(
        fetch_source(Source::NetEase),
        fetch_source(Source::QQ),
        fetch_source(Source::Kugou),
        fetch_source(Source::LrcLib)
    );
    let mut all: Vec<LyricCandidateMatch> = [a, b, c, d].into_iter().flatten().collect();
    all.sort_by(|x, y| {
        y.rule_score
            .cmp(&x.rule_score)
            .then_with(|| y.is_synced.cmp(&x.is_synced))
    });
    all.truncate(5);
    all
}

pub(crate) fn captions(data: &Value, start: u64, end: u64) -> Option<String> {
    let lines = data["body"]
        .as_array()?
        .iter()
        .filter_map(|line| {
            let at = (line["from"].as_f64()? * 1000.).round() as u64;
            let text = field(line, "content").replace(['\r', '\n'], " ");
            if at < start || at >= end || text.is_empty() {
                return None;
            }
            let ms = at - start;
            Some(format!(
                "[{:02}:{:02}.{:03}]{}",
                ms / 60000,
                ms / 1000 % 60,
                ms % 1000,
                text
            ))
        })
        .collect::<Vec<_>>();
    (lines.len() >= 2).then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn clips_subtitles_and_pairs_translations() {
        let data = json!({"body":[{"from":0,"content":"before"},{"from":10.4,"content":"one"},{"from":12,"content":"two"},{"from":13,"content":"after"}]});
        assert_eq!(
            captions(&data, 10000, 13000).unwrap(),
            "[00:00.400]one\n[00:02.000]two"
        );
        assert_eq!(bilingual("[00:01]one", "[00:01]一"), "[00:01]one / 一");
    }
    #[test]
    fn sources_agree() {
        let q = Query {
            title: "晴天",
            artist: "周杰伦",
            original: "周杰伦《晴天》官方MV",
            seconds: 269,
        };
        for (s, v) in [
            (
                Source::NetEase,
                json!({"result":{"songs":[{"name":"晴天","artists":[{"name":"周杰伦"}],"duration":269000}]}}),
            ),
            (
                Source::QQ,
                json!({"data":{"song":{"list":[{"songname":"晴天","singer":[{"name":"周杰伦"}],"interval":269}]}}}),
            ),
            (
                Source::Kugou,
                json!({"candidates":[{"song":"晴天","singer":"周杰伦","duration":269000}]}),
            ),
            (
                Source::LrcLib,
                json!([{"trackName":"晴天","artistName":"周杰伦","duration":269.0}]),
            ),
        ] {
            assert_eq!(q.score(&items(s, v)[0]), Some(100));
            assert!(items(s, Value::Null).is_empty());
        }
    }
    #[test]
    fn rejects_wrong_songs() {
        let mut q = Query {
            title: "晴天",
            artist: "周杰伦",
            original: "晴天",
            seconds: 269,
        };
        let mut c = items(
            Source::LrcLib,
            json!([{"trackName":"晴天 (Live)","artistName":"周杰伦","duration":269}]),
        )
        .remove(0);
        assert_eq!(q.score(&c), None);
        q.original = "【现场】晴天";
        assert_eq!(q.score(&c), Some(100));
        c.artist = "其他歌手".into();
        assert_eq!(q.score(&c), None);
        q.artist = "";
        assert_eq!(q.score(&c), Some(85));
        c.seconds = 280;
        assert_eq!(q.score(&c), None);
        c.seconds = 269;
        c.title = "晴天娃娃 (Live)".into();
        assert_eq!(q.score(&c), None);
        assert!(!timed("[ar:歌手]\n普通歌词"));
        assert!(timed("[01:02.50]歌词"));
    }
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

    if val
        .pointer("/results/0/score")
        .and_then(Value::as_f64)
        .unwrap_or_default()
        < 0.85
    {
        return Ok(None);
    }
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
