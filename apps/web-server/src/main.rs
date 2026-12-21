use lemusic_domain::{DomainResult, QualityPreference};
use lemusic_provider::BiliProvider;
use serde_json::{json, Value};
use tokio::io::{self, AsyncBufReadExt, BufReader};
use tokio::time::{timeout, Duration};

async fn query(p: &BiliProvider, req: &Value) -> DomainResult<Value> {
    let key = req["key"].as_str().unwrap_or_default();
    match req["op"].as_str() {
        Some("stream") => {
            let s = p
                .resolve_audio_stream(
                    key,
                    req["cid"].as_u64().unwrap_or_default(),
                    QualityPreference::Balanced192k,
                    None,
                )
                .await?;
            let mut urls = vec![s.url];
            urls.extend(s.backup_urls);
            Ok(json!(urls))
        }
        Some("video") => {
            let v = p.get_video_info(key).await?;
            let parts: Vec<_> = v.pages.iter().map(|page| json!({
                "bvid":v.bvid, "cid":page.cid, "cover_url":v.cover_url,
                "title":if v.pages.len()>1 && !page.part_title.is_empty() { &page.part_title } else { &v.title },
                "uploader":v.uploader, "duration_ms":page.duration_ms
            })).collect();
            Ok(json!(parts))
        }
        Some("charts") => Ok(json!(p.get_music_ranking(key.parse().unwrap_or(3)).await?)),
        Some("search") => {
            let mut hits = p
                .search_videos(
                    key,
                    true,
                    "totalrank",
                    req["page"].as_u64().unwrap_or(1) as u32,
                )
                .await?;
            hits.sort_by_key(|item| !item.is_preferred_label());
            Ok(json!(hits))
        }
        _ => Ok(Value::Null),
    }
}

// Multiplex requests over stdin so a chart lookup cannot block playback.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let provider = std::sync::Arc::new(BiliProvider::new()?);
    let mut lines = BufReader::new(io::stdin()).lines();
    while let Some(line) = lines.next_line().await? {
        let req: Value = serde_json::from_str(&line)?;
        let p = provider.clone();
        tokio::spawn(async move {
            let result = timeout(Duration::from_secs(26), query(&p, &req)).await;
            let response = match result {
                Ok(Ok(data)) => json!({"id":req["id"],"data":data}),
                Ok(Err(e)) => {
                    let msg = e.to_string();
                    let status =
                        if msg.contains("-352") || msg.contains("-412") || msg.contains("429") {
                            429
                        } else {
                            502
                        };
                    json!({"id":req["id"],"error":status})
                }
                Err(_) => json!({"id":req["id"],"error":504}),
            };
            println!("{}", response);
        });
    }
    Ok(())
}
