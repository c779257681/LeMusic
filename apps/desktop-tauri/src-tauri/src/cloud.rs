use std::sync::Arc;
use std::time::Duration;

use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AppSettings, AuthState, BiliCredentials, CloudConnectionStatus, PlaybackReport, ServerHealth,
    UserProfile,
};
use parking_lot::RwLock;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

const CLOUD_SESSION_SECRET_KEY: &str = "lemusic_cloud_session_v1";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedCloudSession {
    server_url: String,
    token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudHttpResponse {
    pub status: u16,
    pub body: String,
}

#[derive(Debug, Deserialize)]
struct CredentialsSyncResp {
    credentials: Option<BiliCredentials>,
}

pub struct CloudBridge {
    client: reqwest::Client,
    session: RwLock<Option<SavedCloudSession>>,
}

impl CloudBridge {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .expect("failed to build reqwest client");
        Self {
            client,
            session: RwLock::new(None),
        }
    }

    pub fn normalize_server_url(raw: &str) -> Result<String, String> {
        let trimmed = raw.trim().trim_end_matches('/');
        if trimmed.is_empty() {
            return Err("请输入服务器地址，例如 http://118.190.132.242".into());
        }
        let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_string()
        } else {
            format!("http://{trimmed}")
        };
        let parsed = Url::parse(&with_scheme).map_err(|e| format!("服务器地址格式无效: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err("仅支持 http:// 或 https:// 服务器地址".into());
        }
        Ok(with_scheme.trim_end_matches('/').to_string())
    }

    pub async fn probe_server(&self, raw_url: &str) -> Result<(String, ServerHealth), String> {
        let base = Self::normalize_server_url(raw_url)?;
        let res = self
            .client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .map_err(|e| format!("无法连接到服务器 {base}: {e}"))?;
        if !res.status().is_success() {
            return Err(format!("服务器返回异常状态码 HTTP {}", res.status().as_u16()));
        }
        let health: ServerHealth = res
            .json()
            .await
            .map_err(|e| format!("目标地址不是有效的 LeMusic 服务端: {e}"))?;
        if !health.ok {
            return Err("目标 LeMusic 服务状态异常".into());
        }
        Ok((base, health))
    }

    async fn persist_session(
        &self,
        core: &LeMusicCore,
        session: Option<SavedCloudSession>,
    ) -> Result<(), String> {
        *self.session.write() = session.clone();
        let raw = match session {
            Some(s) => serde_json::to_string(&s).map_err(|e| e.to_string())?,
            None => String::new(),
        };
        core.save_secret_value(CLOUD_SESSION_SECRET_KEY, &raw)
            .await
            .map_err(|e| e.to_string())
    }

    fn current_session(&self) -> Option<SavedCloudSession> {
        self.session.read().clone()
    }

    async fn load_saved_session(&self, core: &LeMusicCore) -> Option<SavedCloudSession> {
        if let Some(cur) = self.current_session() {
            return Some(cur);
        }
        let raw = core.load_secret_value(CLOUD_SESSION_SECRET_KEY).await.ok()??;
        if raw.trim().is_empty() {
            return None;
        }
        serde_json::from_str::<SavedCloudSession>(&raw).ok()
    }

    pub async fn restore_or_check_status(&self, core: &LeMusicCore) -> CloudConnectionStatus {
        let Some(saved) = self.load_saved_session(core).await else {
            return CloudConnectionStatus {
                connected: false,
                server_url: None,
                user: None,
                health: None,
            };
        };

        let resp = self
            .client
            .get(format!("{}/api/v1/health", saved.server_url))
            .header("authorization", format!("Bearer {}", saved.token))
            .send()
            .await;

        let Ok(res) = resp else {
            // Keep saved credentials intact when temporarily offline
            return CloudConnectionStatus {
                connected: false,
                server_url: Some(saved.server_url),
                user: None,
                health: None,
            };
        };

        let Ok(health) = res.json::<ServerHealth>().await else {
            return CloudConnectionStatus {
                connected: false,
                server_url: Some(saved.server_url),
                user: None,
                health: None,
            };
        };

        if !health.authenticated {
            // Token expired or account disabled/password changed elsewhere
            let _ = self.persist_session(core, None).await;
            return CloudConnectionStatus {
                connected: false,
                server_url: Some(saved.server_url),
                user: None,
                health: Some(health),
            };
        }

        *self.session.write() = Some(saved.clone());
        let _ = self.pull_and_apply_cloud_settings(core).await;
        let _ = self.sync_bili_credentials_bidirectional(core).await;

        CloudConnectionStatus {
            connected: true,
            server_url: Some(saved.server_url),
            user: health.current_user.clone(),
            health: Some(health),
        }
    }

    pub async fn authenticate_and_connect(
        &self,
        core: &LeMusicCore,
        raw_url: &str,
        endpoint: &str,
        payload: Value,
    ) -> Result<CloudConnectionStatus, String> {
        let base = Self::normalize_server_url(raw_url)?;
        let res = self
            .client
            .post(format!("{base}{endpoint}"))
            .header("x-lemusic", "1")
            .json(&payload)
            .send()
            .await
            .map_err(|e| format!("请求云端服务失败: {e}"))?;

        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        if !status.is_success() {
            let msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v.get("message").and_then(Value::as_str).map(|s| s.to_string()))
                .unwrap_or_else(|| format!("认证失败 (HTTP {})", status.as_u16()));
            return Err(msg);
        }

        let body: Value =
            serde_json::from_str(&text).map_err(|e| format!("解析服务端响应失败: {e}"))?;
        let token = body
            .get("token")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "服务端未返回会话令牌，请确认服务端已升级至最新多账户版本".to_string())?
            .to_string();
        let user: Option<UserProfile> = body
            .get("user")
            .cloned()
            .and_then(|u| serde_json::from_value(u).ok());

        let saved = SavedCloudSession {
            server_url: base.clone(),
            token: token.clone(),
        };
        self.persist_session(core, Some(saved)).await?;

        // Pull cloud health, shared settings, and sync audio-source credentials immediately
        let health = self
            .client
            .get(format!("{base}/api/v1/health"))
            .header("authorization", format!("Bearer {token}"))
            .send()
            .await
            .ok()
            .and_then(|r| if r.status().is_success() { Some(r) } else { None });
        let health_val = match health {
            Some(r) => r.json::<ServerHealth>().await.ok(),
            None => None,
        };

        let _ = self.pull_and_apply_cloud_settings(core).await;
        let _ = self.sync_bili_credentials_bidirectional(core).await;

        Ok(CloudConnectionStatus {
            connected: true,
            server_url: Some(base),
            user: health_val
                .as_ref()
                .and_then(|h| h.current_user.clone())
                .or(user),
            health: health_val,
        })
    }

    pub async fn disconnect(&self, core: &LeMusicCore) -> CloudConnectionStatus {
        let saved_opt = self.current_session();
        if let Some(saved) = saved_opt {
            let _ = self
                .client
                .post(format!("{}/api/v1/session/logout", saved.server_url))
                .header("x-lemusic", "1")
                .header("authorization", format!("Bearer {}", saved.token))
                .send()
                .await;
        }
        let _ = self.persist_session(core, None).await;
        CloudConnectionStatus {
            connected: false,
            server_url: None,
            user: None,
            health: None,
        }
    }

    pub async fn request(
        &self,
        core: &LeMusicCore,
        method: &str,
        path: &str,
        body: Option<String>,
    ) -> Result<CloudHttpResponse, String> {
        if !path.starts_with("/api/v1/") {
            return Err("仅允许代理 /api/v1/ 云端接口".into());
        }
        let saved = self
            .session
            .read()
            .clone()
            .ok_or_else(|| "尚未连接云端账号".to_string())?;
        let http_method =
            Method::from_bytes(method.trim().to_ascii_uppercase().as_bytes())
                .map_err(|_| format!("不支持的 HTTP 方法: {method}"))?;

        let mut req = self
            .client
            .request(http_method.clone(), format!("{}{}", saved.server_url, path))
            .header("authorization", format!("Bearer {}", saved.token));
        if http_method != Method::GET && http_method != Method::HEAD {
            req = req.header("x-lemusic", "1");
            if let Some(b) = body {
                req = req
                    .header("content-type", "application/json")
                    .body(b);
            }
        }

        let res = req
            .send()
            .await
            .map_err(|e| format!("云端请求失败: {e}"))?;
        let status = res.status().as_u16();
        let resp_body = res.text().await.unwrap_or_default();

        // Keep desktop Bearer token in sync when user changes their password
        if status == 200 && path == "/api/v1/accounts/password" {
            if let Ok(v) = serde_json::from_str::<Value>(&resp_body) {
                if let Some(new_token) = v.get("token").and_then(Value::as_str) {
                    let updated = SavedCloudSession {
                        server_url: saved.server_url.clone(),
                        token: new_token.to_string(),
                    };
                    let _ = self.persist_session(core, Some(updated)).await;
                }
            }
        }

        Ok(CloudHttpResponse {
            status,
            body: resp_body,
        })
    }

    pub fn get_ws_url(&self) -> Option<String> {
        let saved = self.session.read().clone()?;
        let ws_base = if let Some(rest) = saved.server_url.strip_prefix("https://") {
            format!("wss://{rest}")
        } else if let Some(rest) = saved.server_url.strip_prefix("http://") {
            format!("ws://{rest}")
        } else {
            return None;
        };
        Some(format!("{ws_base}/api/v1/ws?token={}", saved.token))
    }

    pub async fn pull_and_apply_cloud_settings(&self, core: &LeMusicCore) -> Result<AppSettings, String> {
        let resp = self.request(core, "GET", "/api/v1/settings", None).await?;
        if resp.status != 200 {
            return Err(format!("拉取云端设置失败 (HTTP {})", resp.status));
        }
        let cloud_settings: AppSettings =
            serde_json::from_str(&resp.body).map_err(|e| format!("解析云端设置失败: {e}"))?;
        core.apply_synced_settings_local(&cloud_settings)
            .map_err(|e| e.to_string())
    }

    /// Bidirectional timestamp-aware Bilibili credential sync for the SAME user account
    pub async fn sync_bili_credentials_bidirectional(
        &self,
        core: &LeMusicCore,
    ) -> Result<AuthState, String> {
        let resp = self
            .request(core, "GET", "/api/v1/auth/credentials/sync", None)
            .await?;
        if resp.status != 200 {
            return Ok(core.get_auth_state());
        }
        let cloud_creds = serde_json::from_str::<CredentialsSyncResp>(&resp.body)
            .ok()
            .and_then(|r| r.credentials);
        let local_creds = core.export_bili_credentials().await.ok().flatten();

        match (local_creds, cloud_creds) {
            (Some(local), Some(cloud)) => {
                if local.sessdata == cloud.sessdata && local.dede_user_id == cloud.dede_user_id {
                    Ok(core.get_auth_state())
                } else if cloud.updated_at >= local.updated_at {
                    core.import_bili_credentials(Some(cloud))
                        .await
                        .map_err(|e| e.to_string())
                } else {
                    self.push_bili_credentials_raw(core, Some(local)).await?;
                    Ok(core.get_auth_state())
                }
            }
            (None, Some(cloud)) => core
                .import_bili_credentials(Some(cloud))
                .await
                .map_err(|e| e.to_string()),
            (Some(local), None) => {
                self.push_bili_credentials_raw(core, Some(local)).await?;
                Ok(core.get_auth_state())
            }
            (None, None) => Ok(core.get_auth_state()),
        }
    }

    pub async fn push_bili_credentials_from_local(
        &self,
        core: &LeMusicCore,
    ) -> Result<AuthState, String> {
        let local_creds = core
            .export_bili_credentials()
            .await
            .map_err(|e| e.to_string())?;
        self.push_bili_credentials_raw(core, local_creds).await?;
        Ok(core.get_auth_state())
    }

    pub async fn pull_bili_credentials_to_local(
        &self,
        core: &LeMusicCore,
    ) -> Result<AuthState, String> {
        let resp = self
            .request(core, "GET", "/api/v1/auth/credentials/sync", None)
            .await?;
        if resp.status != 200 {
            return Err(format!("拉取云端音源凭据失败 (HTTP {})", resp.status));
        }
        let cloud_creds = serde_json::from_str::<CredentialsSyncResp>(&resp.body)
            .map_err(|e| e.to_string())?
            .credentials;
        core.import_bili_credentials(cloud_creds)
            .await
            .map_err(|e| e.to_string())
    }

    async fn push_bili_credentials_raw(
        &self,
        core: &LeMusicCore,
        creds: Option<BiliCredentials>,
    ) -> Result<(), String> {
        let payload = serde_json::to_string(&json!({ "credentials": creds }))
            .map_err(|e| e.to_string())?;
        let resp = self
            .request(core, "POST", "/api/v1/auth/credentials/sync", Some(payload))
            .await?;
        if resp.status >= 400 {
            return Err(format!("同步音源凭据到云端失败 (HTTP {})", resp.status));
        }
        Ok(())
    }

    /// Fire-and-forget forwarding of desktop local playback telemetry to the connected cloud account
    pub fn spawn_forward_playback_report(self: &Arc<Self>, report: PlaybackReport) {
        let Some(saved) = self.session.read().clone() else {
            return;
        };
        let client = self.client.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let _ = client
                    .post(format!("{}/api/v1/events/playback", saved.server_url))
                    .header("authorization", format!("Bearer {}", saved.token))
                    .header("x-lemusic", "1")
                    .json(&report)
                    .send()
                    .await;
            });
        }
    }
}
