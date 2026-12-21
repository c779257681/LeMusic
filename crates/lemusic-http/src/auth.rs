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
}

impl SessionAuth {
    pub fn new(password: Option<String>) -> Self {
        let cleaned = password
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let mut key_bytes = [0u8; 32];
        if let Some(ref pw) = cleaned {
            // Stable key across restarts for the same password so cookies survive container restarts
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
        }
    }

    pub fn is_required(&self) -> bool {
        self.password.is_some()
    }

    pub fn verify_password(&self, candidate: &str) -> bool {
        let Some(ref expected) = self.password else {
            return true;
        };
        let expected_tag = hmac::sign(&self.signing_key, expected.as_bytes());
        hmac::verify(&self.signing_key, candidate.as_bytes(), expected_tag.as_ref()).is_ok()
    }

    pub fn issue_token(&self) -> String {
        let exp = chrono::Utc::now().timestamp() + SESSION_TTL_SECS;
        let payload = format!("v1:{exp}");
        let sig = hmac::sign(&self.signing_key, payload.as_bytes());
        format!("{payload}.{}", URL_SAFE_NO_PAD.encode(sig.as_ref()))
    }

    pub fn verify_token(&self, token: &str) -> bool {
        if !self.is_required() {
            return true;
        }
        let Some((payload, sig_b64)) = token.rsplit_once('.') else {
            return false;
        };
        let Ok(sig_bytes) = URL_SAFE_NO_PAD.decode(sig_b64) else {
            return false;
        };
        if hmac::verify(&self.signing_key, payload.as_bytes(), &sig_bytes).is_err() {
            return false;
        }
        let Some(exp_str) = payload.strip_prefix("v1:") else {
            return false;
        };
        let Ok(exp) = exp_str.parse::<i64>() else {
            return false;
        };
        exp > chrono::Utc::now().timestamp()
    }

    pub fn is_request_authenticated(&self, headers: &HeaderMap, query_token: Option<&str>) -> bool {
        if !self.is_required() {
            return true;
        }
        if let Some(tok) = query_token {
            if self.verify_token(tok) {
                return true;
            }
        }
        if let Some(auth_hdr) = headers
            .get(http::header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
        {
            if let Some(bearer) = auth_hdr.strip_prefix("Bearer ") {
                if self.verify_token(bearer.trim()) {
                    return true;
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
                    if self.verify_token(val.trim()) {
                        return true;
                    }
                }
            }
        }
        false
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
