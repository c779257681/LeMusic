use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::Utc;
use lemusic_domain::{
    BiliCredentials, BiliFavFolder, BiliSearchCandidate, BiliUserInfo, BiliVideoInfo,
    BiliVideoPart, DomainError, DomainResult, MusicSegment, QualityPreference, QualityTier,
    QrLoginPollResult, QrLoginSession, ResolvedAudioStream, AnalysisMethod,
};
use parking_lot::RwLock;
use qrcode::render::svg;
use qrcode::QrCode;
use regex::Regex;
use reqwest::header::{HeaderMap, HeaderValue, COOKIE, REFERER, USER_AGENT};
use reqwest::{Client, Url};
use serde_json::Value;
use tokio::sync::Mutex as AsyncMutex;

use crate::wbi::{extract_key_from_url, WbiKeys};

const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const BILI_REFERER: &str = "https://www.bilibili.com/";

/// Enforces strict host isolation: Bilibili credentials are NEVER sent outside bilibili.com/bilivideo.com
fn assert_bili_host(raw_url: &str) -> DomainResult<Url> {
    let url = Url::parse(raw_url).map_err(|e| DomainError::InvalidInput(e.to_string()))?;
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let allowed = host == "bilibili.com"
        || host.ends_with(".bilibili.com")
        || host == "bilivideo.com"
        || host.ends_with(".bilivideo.com")
        || host.ends_with(".bilivideo.cn")
        || host.ends_with(".akamaized.net")
        || host.ends_with(".hdslb.com")
        || host == "b23.tv";
    if !allowed {
        return Err(DomainError::AuthRequired(format!(
            "安全策略拦截：拒绝向非 B 站域名 ({host}) 发送带凭据请求"
        )));
    }
    Ok(url)
}

#[derive(Debug, Clone)]
pub struct BiliPagedSearch {
    pub candidates: Vec<BiliSearchCandidate>,
    pub total_results: u64,
    pub total_pages: u32,
}

pub struct BiliProvider {
    /// Strictly scoped to *.bilibili.com / *.bilivideo.com
    bili_client: Client,
    /// Dedicated no-redirect client for hop-by-hop SSRF-safe shortlink resolution
    no_redirect_client: Client,
    /// Completely isolated, zero cookies, used for lyrics / AcoustID / external playlists / suggest
    public_client: Client,
    credentials: RwLock<Option<BiliCredentials>>,
    guest_buvid3: RwLock<Option<String>>,
    wbi_keys: RwLock<Option<WbiKeys>>,
    interactive_gate: Arc<AsyncMutex<Instant>>,
    background_gate: Arc<AsyncMutex<Instant>>,
    last_interactive_at: RwLock<Instant>,
    interactive_cooldown_until: RwLock<Option<Instant>>,
}

impl BiliProvider {
    pub fn new() -> DomainResult<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
        default_headers.insert(REFERER, HeaderValue::from_static(BILI_REFERER));

        let bili_client = Client::builder()
            .default_headers(default_headers.clone())
            .timeout(Duration::from_secs(15))
            .build()
            .map_err(|e| DomainError::Network(e.to_string()))?;

        let no_redirect_client = Client::builder()
            .default_headers(default_headers)
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| DomainError::Network(e.to_string()))?;

        let mut pub_headers = HeaderMap::new();
        pub_headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_UA));
        let public_client = Client::builder()
            .default_headers(pub_headers)
            .timeout(Duration::from_secs(12))
            .build()
            .map_err(|e| DomainError::Network(e.to_string()))?;

        let past = Instant::now() - Duration::from_secs(10);
        Ok(Self {
            bili_client,
            no_redirect_client,
            public_client,
            credentials: RwLock::new(None),
            guest_buvid3: RwLock::new(None),
            wbi_keys: RwLock::new(None),
            interactive_gate: Arc::new(AsyncMutex::new(past)),
            background_gate: Arc::new(AsyncMutex::new(past)),
            last_interactive_at: RwLock::new(past),
            interactive_cooldown_until: RwLock::new(None),
        })
    }

    pub fn public_client(&self) -> &Client {
        &self.public_client
    }

    /// SSRF-safe cover image proxy strictly restricted to Bilibili image hosts (*.hdslb.com / *.bilibili.com)
    pub async fn fetch_bili_image(&self, raw_url: &str) -> DomainResult<(Vec<u8>, String)> {
        let mut parsed =
            Url::parse(raw_url).map_err(|e| DomainError::InvalidInput(format!("非法图片地址: {e}")))?;
        match parsed.scheme() {
            "http" => {
                let _ = parsed.set_scheme("https");
            }
            "https" => {}
            other => {
                return Err(DomainError::InvalidInput(format!(
                    "不支持的图片协议: {other}"
                )));
            }
        }
        if !parsed.username().is_empty() || parsed.password().is_some() || parsed.port().is_some() {
            return Err(DomainError::InvalidInput("拒绝带认证或自定义端口的图片地址".into()));
        }
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        let allowed = host == "hdslb.com"
            || host.ends_with(".hdslb.com")
            || host == "bilibili.com"
            || host.ends_with(".bilibili.com");
        if !allowed {
            return Err(DomainError::InvalidInput(format!(
                "安全策略拦截：仅允许代理 B 站图床域名 ({host})"
            )));
        }

        let res = self
            .public_client
            .get(parsed)
            .header(REFERER, BILI_REFERER)
            .header(USER_AGENT, BROWSER_UA)
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?;

        if !res.status().is_success() {
            return Err(DomainError::Network(format!(
                "拉取封面图片失败: HTTP {}",
                res.status()
            )));
        }
        let content_type = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_string();
        if !content_type.to_ascii_lowercase().starts_with("image/") {
            return Err(DomainError::InvalidInput("目标响应不是有效图片".into()));
        }
        let bytes = res
            .bytes()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(DomainError::InvalidInput("图片体积超过 8MB 上限".into()));
        }
        Ok((bytes.to_vec(), content_type))
    }

    pub fn set_credentials(&self, creds: Option<BiliCredentials>) {
        *self.credentials.write() = creds;
        // Refresh WBI keys when auth state changes
        *self.wbi_keys.write() = None;
    }

    pub fn get_credentials(&self) -> Option<BiliCredentials> {
        self.credentials.read().clone()
    }

    fn build_cookie_header(&self) -> Option<String> {
        if let Some(c) = self.credentials.read().as_ref() {
            let mut parts = vec![format!("SESSDATA={}", c.sessdata)];
            if !c.bili_jct.is_empty() {
                parts.push(format!("bili_jct={}", c.bili_jct));
            }
            if !c.dede_user_id.is_empty() {
                parts.push(format!("DedeUserID={}", c.dede_user_id));
            }
            if let Some(b3) = self.guest_buvid3.read().as_ref() {
                parts.push(format!("buvid3={b3}"));
            }
            return Some(parts.join("; "));
        }
        self.guest_buvid3
            .read()
            .as_ref()
            .map(|b3| format!("buvid3={b3}"))
    }

    /// High-priority throttle for foreground interactive requests (search, resolve, expand).
    pub(crate) async fn throttle_interactive(&self, min_gap_ms: u64) {
        *self.last_interactive_at.write() = Instant::now();
        let mut last = self.interactive_gate.lock().await;
        let elapsed = last.elapsed();
        let target = Duration::from_millis(min_gap_ms);
        if elapsed < target {
            tokio::time::sleep(target - elapsed).await;
        }
        *last = Instant::now();
    }

    /// Low-priority throttle for background tasks (catalog sync, batch imports).
    /// Yields automatically whenever interactive traffic was active within the last 2.5 seconds.
    pub(crate) async fn throttle(&self, min_gap_ms: u64) {
        let mut last = self.background_gate.lock().await;
        let since_interactive = self.last_interactive_at.read().elapsed();
        if since_interactive < Duration::from_millis(2500) {
            tokio::time::sleep(Duration::from_millis(2500) - since_interactive).await;
        }
        let elapsed = last.elapsed();
        let target = Duration::from_millis(min_gap_ms.max(450));
        if elapsed < target {
            tokio::time::sleep(target - elapsed).await;
        }
        *last = Instant::now();
    }

    pub fn interactive_cooldown_remaining_sec(&self) -> Option<u64> {
        let until = (*self.interactive_cooldown_until.read())?;
        let now = Instant::now();
        if until > now {
            Some((until - now).as_secs().max(1))
        } else {
            None
        }
    }

    fn note_rate_limited(&self, secs: u64) {
        let until = Instant::now() + Duration::from_secs(secs);
        let mut slot = self.interactive_cooldown_until.write();
        if slot.map(|cur| until > cur).unwrap_or(true) {
            *slot = Some(until);
        }
    }

    async fn ensure_guest_buvid3(&self) {
        if self.guest_buvid3.read().is_some() {
            return;
        }
        if let Ok(resp) = self
            .bili_client
            .get("https://api.bilibili.com/x/frontend/finger/spi")
            .send()
            .await
        {
            if let Ok(v) = resp.json::<Value>().await {
                if let Some(b3) = v.pointer("/data/b_3").and_then(|x| x.as_str()) {
                    *self.guest_buvid3.write() = Some(b3.to_string());
                }
            }
        }
    }

    async fn bili_get_json(&self, url: &str, query: &[(String, String)]) -> DomainResult<Value> {
        let parsed = assert_bili_host(url)?;
        let api_path = parsed.path().to_string();
        self.ensure_guest_buvid3().await;

        let mut req = self.bili_client.get(parsed);
        if !query.is_empty() {
            req = req.query(query);
        }
        if let Some(cookie) = self.build_cookie_header() {
            req = req.header(COOKIE, cookie);
        }

        let resp = req
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?;

        if matches!(resp.status().as_u16(), 412 | 429) {
            self.note_rate_limited(30);
            return Err(DomainError::RateLimited {
                code: -(resp.status().as_u16() as i64),
                message: "请求过于频繁触发 B 站风控，请稍后再试或扫码登录账号".into(),
            });
        }

        let val: Value = resp
            .json()
            .await
            .map_err(|e| DomainError::Parse(e.to_string()))?;

        let code = val.get("code").and_then(|c| c.as_i64()).unwrap_or(0);
        if matches!(code, -412 | -352 | -509 | -429) {
            self.note_rate_limited(30);
            return Err(DomainError::RateLimited {
                code,
                message: val
                    .get("message")
                    .and_then(|m| m.as_str())
                    .unwrap_or("触发平台风控校验")
                    .to_string(),
            });
        }
        if code != 0 {
            let msg = val
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("B 站接口返回异常");
            return Err(DomainError::Network(format!(
                "B 站接口错误 ({code}) [{api_path}]: {msg}"
            )));
        }

        Ok(val)
    }

    async fn ensure_wbi_keys(&self) -> DomainResult<WbiKeys> {
        if let Some(k) = self.wbi_keys.read().as_ref() {
            if !k.is_expired() {
                return Ok(k.clone());
            }
        }

        let parsed = assert_bili_host("https://api.bilibili.com/x/web-interface/nav")?;
        let mut req = self.bili_client.get(parsed);
        if let Some(cookie) = self.build_cookie_header() {
            req = req.header(COOKIE, cookie);
        }
        let val: Value = req
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?
            .json()
            .await
            .map_err(|e| DomainError::Parse(e.to_string()))?;

        let img_url = val
            .pointer("/data/wbi_img/img_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DomainError::Parse("未能获取 B 站 WBI img_url".into()))?;
        let sub_url = val
            .pointer("/data/wbi_img/sub_url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DomainError::Parse("未能获取 B 站 WBI sub_url".into()))?;

        let keys = WbiKeys {
            img_key: extract_key_from_url(img_url),
            sub_key: extract_key_from_url(sub_url),
            fetched_at: Utc::now().timestamp(),
        };
        *self.wbi_keys.write() = Some(keys.clone());
        Ok(keys)
    }

    pub(crate) async fn bili_get_wbi(&self, url: &str, params: Vec<(String, String)>) -> DomainResult<Value> {
        let keys = self.ensure_wbi_keys().await?;
        let signed_qs = keys.sign_query_string(params.clone());
        let full_url = format!("{url}?{signed_qs}");
        match self.bili_get_json(&full_url, &[]).await {
            Ok(v) => Ok(v),
            Err(DomainError::Network(ref msg))
                if (msg.contains("(-403)") || msg.contains("(-400)"))
                    && Utc::now().timestamp() - keys.fetched_at > 60 =>
            {
                // Self-heal rotated WBI keys once
                *self.wbi_keys.write() = None;
                let fresh = self.ensure_wbi_keys().await?;
                let retry_qs = fresh.sign_query_string(params);
                let retry_url = format!("{url}?{retry_qs}");
                self.bili_get_json(&retry_url, &[]).await
            }
            Err(e) => Err(e),
        }
    }

    // ---- Bilibili Authentication (QR Login + User Info) ----

    pub async fn generate_qr_login(&self) -> DomainResult<QrLoginSession> {
        let val = self
            .bili_get_json(
                "https://passport.bilibili.com/x/passport-login/web/qrcode/generate",
                &[],
            )
            .await?;
        let url = val
            .pointer("/data/url")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DomainError::Parse("二维码链接缺失".into()))?
            .to_string();
        let qrcode_key = val
            .pointer("/data/qrcode_key")
            .and_then(|v| v.as_str())
            .ok_or_else(|| DomainError::Parse("qrcode_key 缺失".into()))?
            .to_string();

        let code = QrCode::new(url.as_bytes()).map_err(|e| DomainError::Internal(e.to_string()))?;
        let qr_svg = code
            .render::<svg::Color<'_>>()
            .min_dimensions(200, 200)
            .quiet_zone(true)
            .dark_color(svg::Color("#111827"))
            .light_color(svg::Color("#FFFFFF"))
            .build();

        Ok(QrLoginSession {
            qrcode_key,
            url,
            qr_svg,
        })
    }

    pub async fn poll_qr_login(
        &self,
        qrcode_key: &str,
    ) -> DomainResult<(QrLoginPollResult, Option<BiliCredentials>)> {
        let url = assert_bili_host(
            "https://passport.bilibili.com/x/passport-login/web/qrcode/poll",
        )?;
        let resp = self
            .bili_client
            .get(url)
            .query(&[("qrcode_key", qrcode_key)])
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?;

        // Extract Set-Cookie before consuming body
        let mut sessdata = String::new();
        let mut bili_jct = String::new();
        let mut dede_user_id = String::new();
        for hv in resp.headers().get_all(reqwest::header::SET_COOKIE) {
            if let Ok(s) = hv.to_str() {
                if let Some(pair) = s.split(';').next() {
                    if let Some((k, v)) = pair.split_once('=') {
                        match k.trim() {
                            "SESSDATA" => sessdata = v.trim().to_string(),
                            "bili_jct" => bili_jct = v.trim().to_string(),
                            "DedeUserID" => dede_user_id = v.trim().to_string(),
                            _ => {}
                        }
                    }
                }
            }
        }

        let val: Value = resp
            .json()
            .await
            .map_err(|e| DomainError::Parse(e.to_string()))?;

        let status_code = val.pointer("/data/code").and_then(|v| v.as_i64()).unwrap_or(-1);
        match status_code {
            86101 => Ok((QrLoginPollResult::Waiting, None)),
            86090 => Ok((QrLoginPollResult::Scanned, None)),
            86038 => Ok((QrLoginPollResult::Expired, None)),
            0 => {
                // Fallback: also parse query params from data.url if Set-Cookie omitted any
                if let Some(login_url) = val.pointer("/data/url").and_then(|v| v.as_str()) {
                    if let Ok(u) = Url::parse(login_url) {
                        for (k, v) in u.query_pairs() {
                            if k == "SESSDATA" && sessdata.is_empty() {
                                sessdata = v.to_string();
                            } else if k == "bili_jct" && bili_jct.is_empty() {
                                bili_jct = v.to_string();
                            } else if k == "DedeUserID" && dede_user_id.is_empty() {
                                dede_user_id = v.to_string();
                            }
                        }
                    }
                }
                let refresh_token = val
                    .pointer("/data/refresh_token")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string());

                let creds = BiliCredentials {
                    sessdata,
                    bili_jct,
                    dede_user_id,
                    refresh_token,
                    updated_at: Utc::now().timestamp(),
                };
                self.set_credentials(Some(creds.clone()));
                let user = self.fetch_current_user().await?.ok_or_else(|| {
                    DomainError::AuthRequired("登录已确认但获取用户信息失败".into())
                })?;
                Ok((QrLoginPollResult::Success { user }, Some(creds)))
            }
            other => {
                let msg = val
                    .pointer("/data/message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("扫码登录异常");
                Ok((
                    QrLoginPollResult::Error {
                        message: format!("状态码 {other}: {msg}"),
                    },
                    None,
                ))
            }
        }
    }

    pub async fn fetch_current_user(&self) -> DomainResult<Option<BiliUserInfo>> {
        if self.credentials.read().is_none() {
            return Ok(None);
        }
        let parsed = assert_bili_host("https://api.bilibili.com/x/web-interface/nav")?;
        let mut req = self.bili_client.get(parsed);
        if let Some(cookie) = self.build_cookie_header() {
            req = req.header(COOKIE, cookie);
        }
        let val: Value = req
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?
            .json()
            .await
            .map_err(|e| DomainError::Parse(e.to_string()))?;

        let is_login = val
            .pointer("/data/isLogin")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        if !is_login {
            return Ok(None);
        }

        Ok(Some(BiliUserInfo {
            mid: val.pointer("/data/mid").and_then(|v| v.as_u64()).unwrap_or(0),
            uname: val
                .pointer("/data/uname")
                .and_then(|v| v.as_str())
                .unwrap_or("B站用户")
                .to_string(),
            face: normalize_url(
                val.pointer("/data/face")
                    .and_then(|v| v.as_str())
                    .unwrap_or(""),
            ),
            vip_status: val
                .pointer("/data/vipStatus")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u8,
            vip_label: val
                .pointer("/data/vip/label/text")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            level: val
                .pointer("/data/level_info/current_level")
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as u8,
        }))
    }

    pub async fn check_cookie_needs_refresh(&self) -> DomainResult<bool> {
        if self.credentials.read().is_none() {
            return Ok(false);
        }
        let val = self
            .bili_get_json(
                "https://passport.bilibili.com/x/passport-login/web/cookie/info",
                &[],
            )
            .await?;
        Ok(val
            .pointer("/data/refresh")
            .and_then(|v| v.as_bool())
            .unwrap_or(false))
    }

    pub async fn like_video(&self, bvid: &str) -> DomainResult<()> {
        let creds = self
            .credentials
            .read()
            .clone()
            .ok_or_else(|| DomainError::AuthRequired("请先扫码登录 B 站账号后再点赞".into()))?;
        let url = assert_bili_host("https://api.bilibili.com/x/web-interface/archive/like")?;
        let cookie = self.build_cookie_header().unwrap_or_default();
        let resp = self
            .bili_client
            .post(url)
            .header(COOKIE, cookie)
            .form(&[("bvid", bvid), ("like", "1"), ("csrf", &creds.bili_jct)])
            .send()
            .await
            .map_err(|e| DomainError::Network(e.to_string()))?;
        let val: Value = resp
            .json()
            .await
            .map_err(|e| DomainError::Parse(e.to_string()))?;
        let code = val.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        if code != 0 && code != 65006 {
            // 65006 = 已赞过
            return Err(DomainError::Network(
                val.get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("点赞失败")
                    .to_string(),
            ));
        }
        Ok(())
    }

    // ---- Video Info, Multi-P, Chapters & Comments ----

    /// Resolve `b23.tv` shortlinks hop-by-hop (max 3 hops) validating EVERY hop against `assert_bili_host`
    /// to prevent SSRF or off-domain redirect abuse. Returns the final validated Bilibili URL.
    pub async fn resolve_short_link_url(&self, raw: &str) -> DomainResult<String> {
        let mut current = lemusic_search::extract_b23_url(raw)
            .unwrap_or_else(|| raw.trim().to_string());
        for _ in 0..3 {
            let parsed = assert_bili_host(&current)?;
            let resp = self
                .no_redirect_client
                .get(parsed.clone())
                .send()
                .await
                .map_err(|e| DomainError::Network(e.to_string()))?;
            if resp.status().is_redirection() {
                let Some(loc) = resp.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()) else {
                    break;
                };
                let next_url = parsed
                    .join(loc)
                    .map_err(|e| DomainError::InvalidInput(format!("非法短链重定向: {e}")))?;
                let next_str = next_url.to_string();
                assert_bili_host(&next_str)?;
                current = next_str;
            } else {
                break;
            }
        }
        assert_bili_host(&current)?;
        Ok(current)
    }

    pub async fn resolve_short_link(&self, raw: &str) -> DomainResult<String> {
        if let Some(bvid) = lemusic_search::extract_bvid_canonical(raw) {
            return Ok(bvid);
        }
        if raw.contains("b23.tv") {
            let final_url = self.resolve_short_link_url(raw).await?;
            if let Some(bvid) = lemusic_search::extract_bvid_canonical(&final_url) {
                return Ok(bvid);
            }
        }
        Err(DomainError::InvalidInput(format!(
            "未能从输入中解析出有效 BV 号: {raw}"
        )))
    }

    pub async fn get_video_info(&self, bvid: &str) -> DomainResult<BiliVideoInfo> {
        self.get_video_info_query(&[("bvid".into(), bvid.to_string())], bvid)
            .await
    }

    pub async fn get_video_info_by_aid(&self, aid: u64) -> DomainResult<BiliVideoInfo> {
        self.get_video_info_query(&[("aid".into(), aid.to_string())], &format!("av{aid}"))
            .await
    }

    async fn get_video_info_query(
        &self,
        query: &[(String, String)],
        label: &str,
    ) -> DomainResult<BiliVideoInfo> {
        let val = self
            .bili_get_json("https://api.bilibili.com/x/web-interface/view", query)
            .await?;

        let d = val
            .get("data")
            .ok_or_else(|| DomainError::NotFound(format!("未找到视频 {label}")))?;

        let mut pages = Vec::new();
        if let Some(arr) = d.get("pages").and_then(|p| p.as_array()) {
            for p in arr {
                pages.push(BiliVideoPart {
                    cid: p.get("cid").and_then(|v| v.as_u64()).unwrap_or(0),
                    page: p.get("page").and_then(|v| v.as_u64()).unwrap_or(1) as u32,
                    part_title: p
                        .get("part")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    duration_ms: p.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) * 1000,
                });
            }
        }

        let resolved_bvid = d
            .get("bvid")
            .and_then(|v| v.as_str())
            .unwrap_or(label)
            .to_string();
        let tags = self.get_video_tags(&resolved_bvid).await.unwrap_or_default();

        Ok(BiliVideoInfo {
            bvid: resolved_bvid,
            aid: d.get("aid").and_then(|v| v.as_u64()).unwrap_or(0),
            title: d
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            desc: d
                .get("desc")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            cover_url: normalize_url(d.get("pic").and_then(|v| v.as_str()).unwrap_or("")),
            uploader: d
                .pointer("/owner/name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            uploader_mid: d
                .pointer("/owner/mid")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            tid: d.get("tid").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
            duration_ms: d.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) * 1000,
            play_count: d
                .pointer("/stat/view")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            like_count: d
                .pointer("/stat/like")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            fav_count: d
                .pointer("/stat/favorite")
                .and_then(|v| v.as_u64())
                .unwrap_or(0),
            tags,
            pages,
        })
    }

    pub async fn get_video_tags(&self, bvid: &str) -> DomainResult<Vec<String>> {
        let val = self
            .bili_get_json(
                "https://api.bilibili.com/x/tag/archive/tags",
                &[("bvid".into(), bvid.to_string())],
            )
            .await?;
        let tags = val
            .get("data")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|t| t.get("tag_name").and_then(|n| n.as_str()))
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        Ok(tags)
    }

    /// Fetch caption text with the cookie-free client. Keep only this track's interval.
    pub async fn lyric_subtitles(&self, bvid: &str, cid: u64, start: u64, end: u64) -> Option<String> {
        let player = self.bili_get_wbi(
            "https://api.bilibili.com/x/player/wbi/v2",
            vec![("bvid".into(), bvid.into()), ("cid".into(), cid.to_string())],
        ).await.ok()?;
        let entries = player.pointer("/data/subtitle/subtitles")?.as_array()?;
        let sub = entries.iter().filter(|s| s["subtitle_url"].as_str().is_some_and(|u| !u.is_empty()))
            .min_by_key(|s| {
                let lang = s["lan"].as_str().unwrap_or_default();
                (lang.starts_with("ai-"), !lang.contains("zh"))
            })?;
        let raw = sub["subtitle_url"].as_str()?;
        let url = url::Url::parse(&if raw.starts_with("//") { format!("https:{raw}") } else { raw.into() }).ok()?;
        if url.scheme() != "https" || !url.host_str()?.ends_with(".hdslb.com") {
            return None;
        }
        let body = crate::lyrics::json(self.public_client().get(url)).await?;
        crate::lyrics::captions(&body, start, end)
    }

    /// Fetch official Bilibili video chapters (view_points) for L1 instant music segmentation
    pub async fn get_video_chapters(&self, bvid: &str, cid: u64) -> DomainResult<Vec<MusicSegment>> {
        let val = self
            .bili_get_wbi(
                "https://api.bilibili.com/x/player/wbi/v2",
                vec![
                    ("bvid".into(), bvid.to_string()),
                    ("cid".into(), cid.to_string()),
                ],
            )
            .await?;

        let mut segments = Vec::new();
        if let Some(points) = val.pointer("/data/view_points").and_then(|v| v.as_array()) {
            for pt in points {
                let from = pt.get("from").and_then(|v| v.as_u64()).unwrap_or(0) * 1000;
                let to = pt.get("to").and_then(|v| v.as_u64()).unwrap_or(0) * 1000;
                let content = pt
                    .get("content")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim()
                    .to_string();
                if to > from + 15_000 {
                    segments.push(MusicSegment {
                        start_ms: from,
                        end_ms: to,
                        confidence: 0.96,
                        suggested_title: if content.is_empty() {
                            None
                        } else {
                            Some(content)
                        },
                        method: AnalysisMethod::Chapter,
                    });
                }
            }
        }
        Ok(segments)
    }

    /// Fetch top comments for L1 "空降指挥部" timestamp parsing
    pub async fn get_top_comments(&self, aid: u64) -> DomainResult<Vec<String>> {
        if aid == 0 {
            return Ok(vec![]);
        }
        let val = self
            .bili_get_json(
                "https://api.bilibili.com/x/v2/reply",
                &[
                    ("type".into(), "1".into()),
                    ("oid".into(), aid.to_string()),
                    ("sort".into(), "2".into()), // 按热度
                    ("ps".into(), "8".into()),
                ],
            )
            .await?;

        let mut out = Vec::new();
        if let Some(top) = val
            .pointer("/data/upper/top/content/message")
            .and_then(|v| v.as_str())
        {
            out.push(top.to_string());
        }
        if let Some(replies) = val.pointer("/data/replies").and_then(|v| v.as_array()) {
            for r in replies {
                if let Some(msg) = r.pointer("/content/message").and_then(|v| v.as_str()) {
                    out.push(msg.to_string());
                }
            }
        }
        Ok(out)
    }

    // ---- High-Quality DASH Audio Stream Resolution (Hi-Res FLAC / Dolby / 192K / 132K / 64K) ----

    pub async fn resolve_audio_stream(
        &self,
        bvid: &str,
        cid: u64,
        pref: QualityPreference,
        override_tier: Option<QualityTier>,
    ) -> DomainResult<ResolvedAudioStream> {
        let val = self
            .bili_get_wbi(
                "https://api.bilibili.com/x/player/wbi/playurl",
                vec![
                    ("bvid".into(), bvid.to_string()),
                    ("cid".into(), cid.to_string()),
                    ("fnval".into(), "4048".into()), // Enable all DASH + Hi-Res FLAC + Dolby nodes
                    ("fnver".into(), "0".into()),
                    ("fourk".into(), "1".into()),
                ],
            )
            .await?;

        let dash = val
            .pointer("/data/dash")
            .ok_or_else(|| DomainError::NotFound("该视频未返回 DASH 纯音频流（可能受地区或版权限制）".into()))?;

        let mut streams: Vec<ResolvedAudioStream> = Vec::new();

        // 1. Hi-Res FLAC (30251)
        if let Some(flac) = dash.pointer("/flac/audio") {
            if let Some(s) = parse_dash_audio_node(flac, Some(QualityTier::HiRes)) {
                streams.push(s);
            }
        }
        // 2. Dolby (30250)
        if let Some(dolby_arr) = dash.pointer("/dolby/audio").and_then(|v| v.as_array()) {
            if let Some(first) = dolby_arr.first() {
                if let Some(s) = parse_dash_audio_node(first, Some(QualityTier::Dolby)) {
                    streams.push(s);
                }
            }
        }
        // 3. Standard DASH audio tracks (30280 / 30232 / 30216)
        if let Some(arr) = dash.get("audio").and_then(|v| v.as_array()) {
            for node in arr {
                if let Some(s) = parse_dash_audio_node(node, None) {
                    streams.push(s);
                }
            }
        }

        if streams.is_empty() {
            return Err(DomainError::NotFound("未解析到可用纯音频流地址".into()));
        }

        let mut available: Vec<QualityTier> = streams.iter().map(|s| s.quality).collect();
        available.dedup();

        // Compatibility-first priority order (note: Symphonia natively decodes FLAC & AAC;
        // Dolby E-AC-3/AC-4 is skipped automatically unless user specifically tests override)
        let priority: Vec<QualityTier> = if let Some(ov) = override_tier {
            vec![
                ov,
                QualityTier::HiRes,
                QualityTier::High192k,
                QualityTier::Medium132k,
                QualityTier::Low64k,
            ]
        } else {
            match pref {
                QualityPreference::AutoHighest | QualityPreference::HiResFirst => vec![
                    QualityTier::HiRes,
                    QualityTier::High192k,
                    QualityTier::Medium132k,
                    QualityTier::Low64k,
                ],
                QualityPreference::Balanced192k => vec![
                    QualityTier::High192k,
                    QualityTier::Medium132k,
                    QualityTier::HiRes,
                    QualityTier::Low64k,
                ],
                QualityPreference::DataSaver => vec![
                    QualityTier::Medium132k,
                    QualityTier::Low64k,
                    QualityTier::High192k,
                ],
            }
        };

        let mut chosen = priority
            .iter()
            .find_map(|tier| streams.iter().find(|s| s.quality == *tier).cloned())
            .unwrap_or_else(|| streams[0].clone());

        chosen.available_qualities = available;
        Ok(chosen)
    }

    pub async fn download_audio_bytes(&self, stream: &ResolvedAudioStream) -> DomainResult<Vec<u8>> {
        let mut urls = vec![stream.url.clone()];
        urls.extend(stream.backup_urls.clone());

        let mut last_err = String::new();
        for raw_url in urls {
            if raw_url.is_empty() {
                continue;
            }
            let Ok(parsed) = assert_bili_host(&raw_url) else {
                continue;
            };
            let res = self
                .bili_client
                .get(parsed)
                .header(REFERER, BILI_REFERER)
                .header(USER_AGENT, BROWSER_UA)
                .timeout(Duration::from_secs(45))
                .send()
                .await;

            match res {
                Ok(resp) if resp.status().is_success() => {
                    let bytes = resp
                        .bytes()
                        .await
                        .map_err(|e| DomainError::Network(e.to_string()))?;
                    if !bytes.is_empty() {
                        return Ok(bytes.to_vec());
                    }
                }
                Ok(resp) => {
                    last_err = format!("HTTP {}", resp.status());
                }
                Err(e) => {
                    last_err = e.to_string();
                }
            }
        }
        Err(DomainError::Network(format!("音频流下载失败: {last_err}")))
    }

    // ---- Search, Music Ranking, Related Videos & Favorites ----

    pub async fn search_videos(
        &self,
        keyword: &str,
        music_only: bool,
        order: &str,
        page: u32,
    ) -> DomainResult<Vec<BiliSearchCandidate>> {
        self.search_videos_with_tid(keyword, if music_only { Some(3) } else { None }, order, page)
            .await
    }

    pub async fn search_videos_with_tid(
        &self,
        keyword: &str,
        tid: Option<u32>,
        order: &str,
        page: u32,
    ) -> DomainResult<Vec<BiliSearchCandidate>> {
        Ok(self
            .search_videos_paged_internal(keyword, tid, order, page, false)
            .await?
            .candidates)
    }

    /// Interactive foreground paginated video search returning total_results & total_pages.
    pub async fn search_videos_paged(
        &self,
        keyword: &str,
        tid: Option<u32>,
        order: &str,
        page: u32,
    ) -> DomainResult<BiliPagedSearch> {
        self.search_videos_paged_internal(keyword, tid, order, page, true)
            .await
    }

    async fn search_videos_paged_internal(
        &self,
        keyword: &str,
        tid: Option<u32>,
        order: &str,
        page: u32,
        interactive: bool,
    ) -> DomainResult<BiliPagedSearch> {
        let kw = keyword.trim();
        if kw.is_empty() {
            return Ok(BiliPagedSearch {
                candidates: vec![],
                total_results: 0,
                total_pages: 0,
            });
        }
        if interactive {
            if let Some(secs) = self.interactive_cooldown_remaining_sec() {
                return Err(DomainError::RateLimited {
                    code: -429,
                    message: format!("搜索触发平台限流，请在 {secs} 秒后重试或扫码登录"),
                });
            }
            self.throttle_interactive(250).await;
        } else {
            self.throttle(450).await;
        }
        let valid_order = match order {
            "totalrank" | "click" | "pubdate" | "dm" | "stow" | "scores" => order,
            _ => "totalrank",
        };
        let mut params = vec![
            ("search_type".into(), "video".into()),
            ("keyword".into(), kw.to_string()),
            ("page".into(), page.max(1).to_string()),
            ("order".into(), valid_order.to_string()),
        ];
        if let Some(t) = tid {
            params.push(("tids".into(), t.to_string()));
        }

        let val = self
            .bili_get_wbi("https://api.bilibili.com/x/web-interface/wbi/search/type", params)
            .await?;

        let total_results = val
            .pointer("/data/numResults")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let total_pages = val
            .pointer("/data/numPages")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32;

        if !val.pointer("/data/result").is_some_and(Value::is_array) && total_results != 0 {
            return Err(DomainError::Parse("B 站搜索响应缺少结果列表".into()));
        }
        let mut results = Vec::new();
        if let Some(arr) = val.pointer("/data/result").and_then(|v| v.as_array()) {
            for item in arr {
                let bvid = item
                    .get("bvid")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if bvid.is_empty() {
                    continue;
                }
                let raw_title = item.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let title = strip_html_tags(raw_title);
                let dur_str = item.get("duration").and_then(|v| v.as_str()).unwrap_or("0:00");
                let tid = item
                    .get("typeid")
                    .and_then(|v| {
                        v.as_u64()
                            .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
                    })
                    .unwrap_or(0) as u32;

                results.push(BiliSearchCandidate {
                    bvid,
                    cid: None,
                    title,
                    uploader: strip_html_tags(item.get("author").and_then(Value::as_str).unwrap_or("")),
                    uploader_mid: item
                        .get("mid")
                        .and_then(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()))
                        .unwrap_or(0),
                    cover_url: normalize_url(item.get("pic").and_then(|v| v.as_str()).unwrap_or("")),
                    duration_ms: parse_duration_str_ms(dur_str),
                    play_count: item.get("play").and_then(|v| v.as_u64()).unwrap_or(0),
                    tid,
                    match_score: 0.0,
                    score_reason: String::new(),
                });
            }
        }
        Ok(BiliPagedSearch {
            candidates: results,
            total_results,
            total_pages,
        })
    }

    /// Zero-cookie public keyword suggestions (swallows upstream failures silently).
    pub async fn fetch_bili_suggest(&self, term: &str) -> Vec<String> {
        let q = term.trim();
        if q.is_empty() {
            return vec![];
        }
        let Ok(resp) = self
            .public_client
            .get("https://s.search.bilibili.com/main/suggest")
            .query(&[("term", q), ("main_ver", "v1")])
            .timeout(Duration::from_millis(1800))
            .send()
            .await
        else {
            return vec![];
        };
        let Ok(val) = resp.json::<Value>().await else {
            return vec![];
        };
        let mut out = Vec::new();
        if let Some(arr) = val.pointer("/result/tag").and_then(Value::as_array) {
            for entry in arr.iter().take(8) {
                if let Some(raw) = entry.get("value").and_then(Value::as_str) {
                    let clean = strip_html_tags(raw);
                    if !clean.is_empty() && !out.contains(&clean) {
                        out.push(clean);
                    }
                }
            }
        }
        out
    }

    /// Fast single-page favorite folder fetch for paginated search view.
    pub async fn get_fav_folder_page(
        &self,
        media_id: u64,
        page: u32,
    ) -> DomainResult<(String, u64, bool, Vec<BiliSearchCandidate>)> {
        if media_id == 0 {
            return Err(DomainError::InvalidInput("收藏夹 ID 无效".into()));
        }
        self.throttle_interactive(250).await;
        let val = self
            .bili_get_json(
                "https://api.bilibili.com/x/v3/fav/resource/list",
                &[
                    ("media_id".into(), media_id.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "20".into()),
                    ("platform".into(), "web".into()),
                ],
            )
            .await?;

        let folder_title = val
            .pointer("/data/info/title")
            .and_then(|v| v.as_str())
            .unwrap_or("B站收藏夹")
            .to_string();
        let total = val
            .pointer("/data/info/media_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let has_more = val
            .pointer("/data/has_more")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let mut list = Vec::new();
        if let Some(arr) = val.pointer("/data/medias").and_then(|v| v.as_array()) {
            for m in arr {
                let bvid = m
                    .get("bvid")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let title = m.get("title").and_then(|v| v.as_str()).unwrap_or("");
                if bvid.is_empty() || title == "已失效视频" {
                    continue;
                }
                list.push(BiliSearchCandidate {
                    bvid,
                    cid: None,
                    title: title.to_string(),
                    uploader: m
                        .pointer("/upper/name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    uploader_mid: m
                        .pointer("/upper/mid")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    cover_url: normalize_url(m.get("cover").and_then(|v| v.as_str()).unwrap_or("")),
                    duration_ms: m.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) * 1000,
                    play_count: m
                        .pointer("/cnt_info/play")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    tid: 3,
                    match_score: 100.0,
                    score_reason: "B站收藏夹".into(),
                });
            }
        }
        Ok((folder_title, total, has_more, list))
    }

    /// Paginated fetch of a Bilibili user's uploaded videos (prefers music zone tid=3, falls back to all).
    pub async fn get_space_videos_page(
        &self,
        mid: u64,
        page: u32,
        music_only: bool,
    ) -> DomainResult<(String, u64, bool, Vec<BiliSearchCandidate>)> {
        if mid == 0 {
            return Err(DomainError::InvalidInput("UP 主 UID 无效".into()));
        }
        self.throttle_interactive(250).await;
        let val = self
            .bili_get_wbi(
                "https://api.bilibili.com/x/space/wbi/arc/search",
                vec![
                    ("mid".into(), mid.to_string()),
                    ("pn".into(), page.max(1).to_string()),
                    ("ps".into(), "20".into()),
                    ("order".into(), "pubdate".into()),
                    ("tid".into(), if music_only { "3".into() } else { "0".into() }),
                ],
            )
            .await?;

        let total = val
            .pointer("/data/page/count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let mut list = Vec::new();
        let mut up_name = format!("UP主 {mid}");
        if let Some(arr) = val.pointer("/data/list/vlist").and_then(|v| v.as_array()) {
            for v in arr {
                let bvid = v.get("bvid").and_then(|x| x.as_str()).unwrap_or("").to_string();
                if bvid.is_empty() {
                    continue;
                }
                let author = strip_html_tags(v.get("author").and_then(|x| x.as_str()).unwrap_or(""));
                if !author.is_empty() {
                    up_name = author.clone();
                }
                list.push(BiliSearchCandidate {
                    bvid,
                    cid: None,
                    title: strip_html_tags(v.get("title").and_then(|x| x.as_str()).unwrap_or("")),
                    uploader: author,
                    uploader_mid: mid,
                    cover_url: normalize_url(v.get("pic").and_then(|x| x.as_str()).unwrap_or("")),
                    duration_ms: parse_duration_str_ms(
                        v.get("length").and_then(|x| x.as_str()).unwrap_or("0:00"),
                    ),
                    play_count: v
                        .get("play")
                        .and_then(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok()))
                        .unwrap_or(0),
                    tid: v.get("typeid").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
                    match_score: 0.0,
                    score_reason: "UP主投稿".into(),
                });
            }
        }
        let has_more = (page as u64 * 20) < total;
        Ok((up_name, total, has_more, list))
    }

    /// Fetch music zone hot tracks using reliable ranking/region (avoids ranking/v2 -400/-352)
    /// supplemented with curated WBI music-zone search for full-length songs.
    pub async fn get_music_ranking(&self, rid: u32) -> DomainResult<Vec<BiliSearchCandidate>> {
        let mut list = Vec::new();
        let mut seen = std::collections::HashSet::new();

        // 1. Official regional hot list (supports rid 3, 28, 31, 30, 59, 29 without -400/-352)
        if let Ok(val) = self
            .bili_get_json(
                "https://api.bilibili.com/x/web-interface/ranking/region",
                &[
                    ("rid".into(), rid.to_string()),
                    ("day".into(), "7".into()),
                    ("original".into(), "0".into()),
                ],
            )
            .await
        {
            if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
                for item in arr {
                    let bvid = item
                        .get("bvid")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if bvid.is_empty() || !seen.insert(bvid.clone()) {
                        continue;
                    }
                    let duration_ms = item
                        .get("duration")
                        .and_then(|v| {
                            v.as_str()
                                .map(parse_duration_str_ms)
                                .or_else(|| v.as_u64().map(|s| s * 1000))
                        })
                        .unwrap_or(0);
                    // Skip very short non-song clips (< 45s)
                    if duration_ms > 0 && duration_ms < 45_000 {
                        continue;
                    }
                    list.push(BiliSearchCandidate {
                        bvid,
                        cid: None,
                        title: item
                            .get("title")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        uploader: item
                            .get("author")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        uploader_mid: item.get("mid").and_then(|v| v.as_u64()).unwrap_or(0),
                        cover_url: normalize_url(
                            item.get("pic").and_then(|v| v.as_str()).unwrap_or(""),
                        ),
                        duration_ms,
                        play_count: item.get("play").and_then(|v| v.as_u64()).unwrap_or(0),
                        tid: rid,
                        match_score: 0.0,
                        score_reason: "B 站音乐区热榜".into(),
                    });
                }
            }
        }

        // 2. Supplement with curated WBI music-partition search so every tab has 20+ full songs
        let seed_kw = match rid {
            28 => "原创音乐 纯享",
            31 => "翻唱 高音质",
            30 => "VOCALOID 原创",
            59 => "钢琴 吉他 演奏",
            29 => "现场 Live 纯享",
            _ => "无损 纯享 MV",
        };
        if let Ok(extra) = self
            .search_videos_with_tid(seed_kw, Some(rid), "stow", 1)
            .await
        {
            for mut item in extra {
                if item.duration_ms >= 60_000
                    && item.duration_ms <= 900_000
                    && seen.insert(item.bvid.clone())
                {
                    item.score_reason = "B 站音乐区高收藏精选".into();
                    list.push(item);
                }
            }
        }

        if list.is_empty() {
            return Err(DomainError::Network(
                "暂未拉取到 B 站音乐区榜单，请稍后重试或扫码登录".into(),
            ));
        }
        Ok(list)
    }

    pub async fn get_related_videos(&self, bvid: &str) -> DomainResult<Vec<BiliSearchCandidate>> {
        self.throttle(250).await;
        let val = self
            .bili_get_json(
                "https://api.bilibili.com/x/web-interface/archive/related",
                &[("bvid".into(), bvid.to_string())],
            )
            .await?;

        let mut list = Vec::new();
        if let Some(arr) = val.get("data").and_then(|v| v.as_array()) {
            for item in arr {
                let bvid = item
                    .get("bvid")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if bvid.is_empty() {
                    continue;
                }
                list.push(BiliSearchCandidate {
                    bvid,
                    cid: item.get("cid").and_then(|v| v.as_u64()),
                    title: item
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    uploader: item
                        .pointer("/owner/name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string(),
                    uploader_mid: item
                        .pointer("/owner/mid")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    cover_url: normalize_url(item.get("pic").and_then(|v| v.as_str()).unwrap_or("")),
                    duration_ms: item.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) * 1000,
                    play_count: item
                        .pointer("/stat/view")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                    tid: item.get("tid").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                    match_score: 0.0,
                    score_reason: String::new(),
                });
            }
        }
        Ok(list)
    }

    pub async fn list_user_fav_folders(&self, mid: u64) -> DomainResult<Vec<BiliFavFolder>> {
        if mid == 0 {
            return Ok(vec![]);
        }
        let val = self
            .bili_get_json(
                "https://api.bilibili.com/x/v3/fav/folder/created/list-all",
                &[("up_mid".into(), mid.to_string())],
            )
            .await?;

        let mut out = Vec::new();
        if let Some(arr) = val.pointer("/data/list").and_then(|v| v.as_array()) {
            for item in arr {
                let attr = item.get("attr").and_then(|v| v.as_u64()).unwrap_or(0);
                out.push(BiliFavFolder {
                    id: item.get("id").and_then(|v| v.as_u64()).unwrap_or(0),
                    title: item
                        .get("title")
                        .and_then(|v| v.as_str())
                        .unwrap_or("收藏夹")
                        .to_string(),
                    media_count: item
                        .get("media_count")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32,
                    cover_url: normalize_url(
                        item.get("cover").and_then(|v| v.as_str()).unwrap_or(""),
                    ),
                    is_private: (attr & 1) != 0,
                });
            }
        }
        Ok(out)
    }

    pub async fn get_fav_folder_medias(
        &self,
        media_id: u64,
    ) -> DomainResult<(String, Vec<BiliSearchCandidate>)> {
        if media_id == 0 {
            return Err(DomainError::InvalidInput("收藏夹 ID 无效".into()));
        }
        let mut all = Vec::new();
        let mut folder_title = format!("B站收藏夹 {media_id}");
        for page in 1..=10 {
            self.throttle(300).await;
            let val = self
                .bili_get_json(
                    "https://api.bilibili.com/x/v3/fav/resource/list",
                    &[
                        ("media_id".into(), media_id.to_string()),
                        ("pn".into(), page.to_string()),
                        ("ps".into(), "20".into()),
                        ("platform".into(), "web".into()),
                    ],
                )
                .await?;

            if page == 1 {
                if let Some(t) = val.pointer("/data/info/title").and_then(|v| v.as_str()) {
                    folder_title = t.to_string();
                }
            }

            if let Some(arr) = val.pointer("/data/medias").and_then(|v| v.as_array()) {
                for m in arr {
                    let bvid = m
                        .get("bvid")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let title = m.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    if bvid.is_empty() || title == "已失效视频" {
                        continue;
                    }
                    all.push(BiliSearchCandidate {
                        bvid,
                        cid: None,
                        title: title.to_string(),
                        uploader: m
                            .pointer("/upper/name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        uploader_mid: m
                            .pointer("/upper/mid")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0),
                        cover_url: normalize_url(
                            m.get("cover").and_then(|v| v.as_str()).unwrap_or(""),
                        ),
                        duration_ms: m.get("duration").and_then(|v| v.as_u64()).unwrap_or(0) * 1000,
                        play_count: m
                            .pointer("/cnt_info/play")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0),
                        tid: 3,
                        match_score: 100.0,
                        score_reason: "B站收藏夹".into(),
                    });
                }
            }

            let has_more = val
                .pointer("/data/has_more")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            if !has_more {
                break;
            }
        }
        Ok((folder_title, all))
    }
}

fn parse_dash_audio_node(
    node: &Value,
    forced_tier: Option<QualityTier>,
) -> Option<ResolvedAudioStream> {
    let url = node
        .get("baseUrl")
        .or_else(|| node.get("base_url"))
        .and_then(|v| v.as_str())?
        .to_string();
    if url.is_empty() {
        return None;
    }
    let id = node.get("id").and_then(|v| v.as_u64()).unwrap_or(30216) as u32;
    let backup_urls = node
        .get("backupUrl")
        .or_else(|| node.get("backup_url"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    Some(ResolvedAudioStream {
        url,
        backup_urls,
        quality: forced_tier.unwrap_or_else(|| QualityTier::from_bili_id(id)),
        bandwidth: node.get("bandwidth").and_then(|v| v.as_u64()).unwrap_or(0),
        codecs: node
            .get("codecs")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        mime_type: node
            .get("mimeType")
            .or_else(|| node.get("mime_type"))
            .and_then(|v| v.as_str())
            .unwrap_or("audio/mp4")
            .to_string(),
        available_qualities: vec![],
    })
}

pub fn extract_bvid(text: &str) -> Option<String> {
    let re = Regex::new(r"(?i)(BV[0-9A-Za-z]{10})").ok()?;
    re.captures(text).map(|c| c[1].to_string())
}

pub fn extract_fav_media_id(text: &str) -> Option<u64> {
    let re = Regex::new(r"(?:fid=|ml)(\d{5,})").ok()?;
    re.captures(text)
        .and_then(|c| c[1].parse::<u64>().ok())
}

pub fn normalize_url(raw: &str) -> String {
    if raw.starts_with("//") {
        format!("https:{raw}")
    } else if raw.starts_with("http://") {
        raw.replacen("http://", "https://", 1)
    } else {
        raw.to_string()
    }
}

pub fn strip_html_tags(s: &str) -> String {
    let re = Regex::new(r"<[^>]+>").unwrap();
    re.replace_all(s, "")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .trim()
        .to_string()
}

pub fn parse_duration_str_ms(s: &str) -> u64 {
    let parts: Vec<u64> = s.split(':').filter_map(|p| p.trim().parse().ok()).collect();
    match parts.as_slice() {
        [m, sec] => (m * 60 + sec) * 1000,
        [h, m, sec] => (h * 3600 + m * 60 + sec) * 1000,
        [sec] => sec * 1000,
        _ => 0,
    }
}

pub fn is_bili_music_tid(tid: u32) -> bool {
    matches!(
        tid,
        3 | 28 | 29 | 30 | 31 | 59 | 130 | 193 | 194 | 243 | 244 | 266 | 267
    )
}
