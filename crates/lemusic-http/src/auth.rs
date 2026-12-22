use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use http::HeaderMap;
use ring::hmac;
use ring::rand::{SecureRandom, SystemRandom};

pub const SESSION_COOKIE_NAME: &str = "lemusic_session";
const SESSION_TTL_SECS: i64 = 60 * 60 * 24 * 30; // 30 days

pub struct SessionAuth {
    password: Option<String>,
    signing_key: hmac::Key,
    account_mode: bool,
}

impl SessionAuth {
    /// Legacy / Desktop-LAN single access password mode
    pub fn new(password: Option<String>) -> Self {
        let cleaned = password
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut key_bytes = [0u8; 32];
        if let Some(ref pw) = cleaned {
            let digest = ring::digest::digest(
                &ring::digest::SHA256,
                format!("lemusic-http-session-v1:{pw}").as_bytes(),
            );
            key_bytes.copy_from_slice(digest.as_ref());
        } else {
            let _ = SystemRandom::new().fill(&mut key_bytes);
        }
        Self {
            password: cleaned,
            signing_key: hmac::Key::new(hmac::HMAC_SHA256, &key_bytes),
            account_mode: false,
        }
    }

    /// Multi-user account session mode backed by persistent server master key.
    /// Optional `setup_password` (from LEMUSIC_ACCESS_PASSWORD) guards initial Admin creation on public VPSes.
    pub fn new_for_accounts(master_key: [u8; 32], setup_password: Option<String>) -> Self {
        let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
        ctx.update(b"lemusic-http-accounts-session-v1:");
        ctx.update(&master_key);
        let digest = ctx.finish();
        let cleaned = setup_password
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self {
            password: cleaned,
            signing_key: hmac::Key::new(hmac::HMAC_SHA256, digest.as_ref()),
            account_mode: true,
        }
    }

    pub fn is_account_mode(&self) -> bool {
        self.account_mode
    }

    pub fn is_required(&self) -> bool {
        self.account_mode || self.password.is_some()
    }

    pub fn requires_setup_password(&self) -> bool {
        self.account_mode && self.password.is_some()
    }

    pub fn verify_password(&self, candidate: &str) -> bool {
        let Some(ref expected) = self.password else {
            return true;
        };
        let expected_tag = hmac::sign(&self.signing_key, expected.as_bytes());
        hmac::verify(&self.signing_key, candidate.trim().as_bytes(), expected_tag.as_ref()).is_ok()
    }

    /// Issue single-user password session token (`v1:<exp>:<nonce>.<sig>`)
    pub fn issue_token(&self) -> String {
        let exp = chrono::Utc::now().timestamp() + SESSION_TTL_SECS;
        let nonce = random_nonce_b64();
        let payload = format!("v1:{exp}:{nonce}");
        let sig = hmac::sign(&self.signing_key, payload.as_bytes());
        format!("{payload}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
    }

    pub fn verify_token(&self, token: &str) -> bool {
        if self.account_mode {
            return false;
        }
        if self.password.is_none() {
            return true;
        }
        let Some((payload, sig_b64)) = token.split_once('.') else {
            return false;
        };
        let Ok(sig_bytes) = URL_SAFE_NO_PAD.decode(sig_b64) else {
            return false;
        };
        if hmac::verify(&self.signing_key, payload.as_bytes(), &sig_bytes).is_err() {
            return false;
        }
        let mut parts = payload.split(':');
        let Some("v1") = parts.next() else {
            return false;
        };
        let Some(exp_str) = parts.next() else {
            return false;
        };
        let Ok(exp) = exp_str.parse::<i64>() else {
            return false;
        };
        chrono::Utc::now().timestamp() <= exp
    }

    /// Issue multi-user account session token (`u1:<user_id>:<token_version>:<exp>:<nonce>.<sig>`)
    pub fn issue_account_token(&self, user_id: &str, token_version: u32) -> String {
        let exp = chrono::Utc::now().timestamp() + SESSION_TTL_SECS;
        let nonce = random_nonce_b64();
        let payload = format!("u1:{user_id}:{token_version}:{exp}:{nonce}");
        let sig = hmac::sign(&self.signing_key, payload.as_bytes());
        format!("{payload}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
    }

    /// Verify multi-user account session token and return `(user_id, token_version)`
    pub fn verify_account_token(&self, token: &str) -> Option<(String, u32)> {
        if !self.account_mode {
            return None;
        }
        let (payload, sig_b64) = token.split_once('.')?;
        let sig_bytes = URL_SAFE_NO_PAD.decode(sig_b64).ok()?;
        if hmac::verify(&self.signing_key, payload.as_bytes(), &sig_bytes).is_err() {
            return None;
        }
        let parts: Vec<&str> = payload.split(':').collect();
        if parts.len() != 5 || parts[0] != "u1" {
            return None;
        }
        let user_id = parts[1].to_string();
        let token_version = parts[2].parse::<u32>().ok()?;
        let exp = parts[3].parse::<i64>().ok()?;
        if chrono::Utc::now().timestamp() > exp {
            return None;
        }
        Some((user_id, token_version))
    }

    pub fn extract_token(&self, headers: &HeaderMap, query_token: Option<&str>) -> Option<String> {
        if let Some(tok) = query_token.filter(|s| !s.is_empty()) {
            return Some(tok.to_string());
        }
        if let Some(auth_hdr) = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(bearer) = auth_hdr.strip_prefix("Bearer ") {
                let t = bearer.trim();
                if !t.is_empty() {
                    return Some(t.to_string());
                }
            }
        }
        if let Some(cookie_hdr) = headers
            .get(http::header::COOKIE)
            .and_then(|v| v.to_str().ok())
        {
            for part in cookie_hdr.split(';') {
                let trimmed = part.trim();
                if let Some(val) = trimmed.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")) {
                    let t = val.trim();
                    if !t.is_empty() {
                        return Some(t.to_string());
                    }
                }
            }
        }
        None
    }

    pub fn is_request_authenticated(&self, headers: &HeaderMap, query_token: Option<&str>) -> bool {
        if !self.is_required() {
            return true;
        }
        let Some(tok) = self.extract_token(headers, query_token) else {
            return false;
        };
        if self.account_mode {
            self.verify_account_token(&tok).is_some()
        } else {
            self.verify_token(&tok)
        }
    }

    pub fn make_set_cookie(&self, token: &str) -> String {
        format!(
            "{SESSION_COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={SESSION_TTL_SECS}"
        )
    }

    pub fn make_clear_cookie() -> String {
        format!("{SESSION_COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
    }
}

fn random_nonce_b64() -> String {
    let mut nonce = [0u8; 12];
    let _ = SystemRandom::new().fill(&mut nonce);
    URL_SAFE_NO_PAD.encode(nonce)
}

/// Basic CSRF guard for mutating API endpoints (rejects cross-site browser requests & requires X-LeMusic header)
pub fn check_csrf(headers: &HeaderMap) -> bool {
    if let Some(site) = headers
        .get("sec-fetch-site")
        .and_then(|v| v.to_str().ok())
    {
        if site.eq_ignore_ascii_case("cross-site") {
            return false;
        }
    }
    headers
        .get("x-lemusic")
        .and_then(|v| v.to_str().ok())
        .map(|v| v == "1")
        .unwrap_or(false)
}
