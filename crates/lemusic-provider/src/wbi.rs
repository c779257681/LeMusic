use chrono::Utc;

const MIXIN_KEY_ENC_TAB: [usize; 64] = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35, 27, 43, 5, 49, 33, 9, 42, 19, 29,
    28, 14, 39, 12, 38, 41, 13, 37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4, 22, 25,
    54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
];

#[derive(Debug, Clone)]
pub struct WbiKeys {
    pub img_key: String,
    pub sub_key: String,
    pub fetched_at: i64,
}

impl WbiKeys {
    pub fn is_expired(&self) -> bool {
        Utc::now().timestamp() - self.fetched_at > 1800
    }

    pub fn mixin_key(&self) -> String {
        let raw = format!("{}{}", self.img_key, self.sub_key);
        let bytes = raw.as_bytes();
        let mut out = String::with_capacity(32);
        for &idx in MIXIN_KEY_ENC_TAB.iter().take(32) {
            if let Some(&b) = bytes.get(idx) {
                out.push(b as char);
            }
        }
        out
    }

    pub fn sign_query_string(&self, mut params: Vec<(String, String)>) -> String {
        let wts = Utc::now().timestamp().to_string();
        params.push(("wts".to_string(), wts));
        params.sort_by(|a, b| a.0.cmp(&b.0));

        let query = params
            .iter()
            .map(|(k, v)| {
                let filtered: String = v
                    .chars()
                    .filter(|c| !matches!(c, '!' | '\'' | '(' | ')' | '*'))
                    .collect();
                format!("{}={}", percent_encode(k), percent_encode(&filtered))
            })
            .collect::<Vec<_>>()
            .join("&");

        let mixin = self.mixin_key();
        let w_rid = format!("{:x}", md5::compute(format!("{query}{mixin}")));
        format!("{query}&w_rid={w_rid}")
    }

    pub fn sign_params(&self, mut params: Vec<(String, String)>) -> Vec<(String, String)> {
        let wts = Utc::now().timestamp().to_string();
        params.push(("wts".to_string(), wts));
        params.sort_by(|a, b| a.0.cmp(&b.0));

        let query = params
            .iter()
            .map(|(k, v)| {
                let filtered: String = v
                    .chars()
                    .filter(|c| !matches!(c, '!' | '\'' | '(' | ')' | '*'))
                    .collect();
                format!("{}={}", percent_encode(k), percent_encode(&filtered))
            })
            .collect::<Vec<_>>()
            .join("&");

        let mixin = self.mixin_key();
        let w_rid = format!("{:x}", md5::compute(format!("{query}{mixin}")));
        params.push(("w_rid".to_string(), w_rid));
        params
    }
}

pub fn extract_key_from_url(url: &str) -> String {
    url.rsplit('/')
        .next()
        .unwrap_or("")
        .split('.')
        .next()
        .unwrap_or("")
        .to_string()
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wbi_mixin_key_length() {
        let keys = WbiKeys {
            img_key: "7cd084941338484aae1ad9425b84077c".into(),
            sub_key: "4932caff0ff746eab6f01bf08b70ac45".into(),
            fetched_at: Utc::now().timestamp(),
        };
        assert_eq!(keys.mixin_key(), "ea1db124af3c7062474693fa704f4ff8");
    }
}
