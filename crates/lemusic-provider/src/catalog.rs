use crate::{normalize_url, parse_duration_str_ms, strip_html_tags, BiliProvider};
use lemusic_domain::{BiliSearchCandidate, DomainError, DomainResult};
use serde_json::Value;

pub struct LabelUpload {
    pub video: BiliSearchCandidate,
    pub description: String,
    pub posted: i64,
}
fn number(v: &Value) -> u64 {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .unwrap_or_default()
}
fn string(v: &Value) -> String {
    strip_html_tags(v.as_str().unwrap_or_default())
}

impl BiliProvider {
    pub async fn verified_label(&self, name: &str) -> DomainResult<u64> {
        self.throttle(500).await;
        let data = self
            .bili_get_wbi(
                "https://api.bilibili.com/x/web-interface/wbi/search/type",
                vec![
                    ("search_type".into(), "bili_user".into()),
                    ("keyword".into(), name.into()),
                    ("page".into(), "1".into()),
                ],
            )
            .await?;
        Self::verified_mid(&data, name)
    }
    fn verified_mid(data: &Value, name: &str) -> DomainResult<u64> {
        data["data"]["result"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|user| {
                string(&user["uname"]) == name
                    && number(&user["official_verify"]["type"]) == 1
                    && number(&user["mid"]) > 0
            })
            .map(|user| number(&user["mid"]))
            .ok_or_else(|| DomainError::NotFound(name.into()))
    }
    pub async fn label_page(&self, mid: u64, page: u32) -> DomainResult<(Vec<LabelUpload>, bool)> {
        self.throttle(500).await;
        let data = self
            .bili_get_wbi(
                "https://api.bilibili.com/x/space/wbi/arc/search",
                vec![
                    ("mid".into(), mid.to_string()),
                    ("pn".into(), page.to_string()),
                    ("ps".into(), "30".into()),
                    ("order".into(), "pubdate".into()),
                    ("tid".into(), "0".into()),
                ],
            )
            .await?;
        Self::uploads(&data, mid)
    }
    fn uploads(data: &Value, mid: u64) -> DomainResult<(Vec<LabelUpload>, bool)> {
        let rows = data["data"]["list"]["vlist"]
            .as_array()
            .ok_or_else(|| DomainError::Parse("无法读取音乐账号投稿".into()))?;
        let mut result = vec![];
        for v in rows {
            if number(&v["mid"]) != mid || !string(&v["bvid"]).starts_with("BV") {
                continue;
            }
            result.push(LabelUpload {
                video: BiliSearchCandidate {
                    bvid: string(&v["bvid"]),
                    cid: None,
                    title: string(&v["title"]),
                    uploader: string(&v["author"]),
                    uploader_mid: mid,
                    cover_url: normalize_url(&string(&v["pic"])),
                    duration_ms: parse_duration_str_ms(&string(&v["length"])),
                    play_count: number(&v["play"]),
                    tid: number(&v["typeid"]) as u32,
                    match_score: 0.,
                    score_reason: String::new(),
                },
                description: string(&v["description"]),
                posted: v["created"].as_i64().unwrap_or_default(),
            });
        }
        Ok((result, rows.len() == 30))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn label_requires_exact_verified_organization() {
        let data = json!({"data":{"result":[
        {"uname":"环球音乐中国","mid":1,"official_verify":{"type":0}},
        {"uname":"环球音乐中国歌迷","mid":2,"official_verify":{"type":1}},
        {"uname":"<em>环球音乐中国</em>","mid":"3","official_verify":{"type":1}}
        ]}});
        assert_eq!(
            BiliProvider::verified_mid(&data, "环球音乐中国").unwrap(),
            3
        );
        assert!(BiliProvider::verified_mid(&data, "环球音乐").is_err());
    }
    #[test]
    fn reject_foreign_and_missing_uploader_even_if_name_matches() {
        let data = json!({"data":{"list":{"vlist":[
        {"author":"歌手","mid":999,"bvid":"BV123"},
        {"author":"歌手","bvid":"BV124"},
        {"mid":"123","bvid":"BV125","title":"歌手《单曲》","length":"03:35","typeid":28}
        ]}}});
        let (rows, more) = BiliProvider::uploads(&data, 123).unwrap();
        assert!(!more);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].video.duration_ms, 215000);
        assert_eq!(rows[0].video.bvid, "BV125");
        assert!(BiliProvider::uploads(&json!({}), 123).is_err());
    }
}
