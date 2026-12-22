use std::fs;
use std::path::Path;

use lemusic_domain::{DomainError, DomainResult};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};

const MASTER_KEY_FILE_NAME: &str = ".master.key";

/// Load or create a 32-byte AES-256-GCM master key (aligned with `lemusic-platform-server`).
pub fn load_or_create_master_key(
    key_dir: &Path,
    master_key_override: Option<&str>,
) -> DomainResult<[u8; 32]> {
    fs::create_dir_all(key_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
    if let Some(secret) = master_key_override.filter(|s| !s.is_empty()) {
        return Ok(derive_key(secret.as_bytes()));
    }
    if let Ok(env_secret) = std::env::var("LEMUSIC_MASTER_KEY") {
        if !env_secret.is_empty() {
            return Ok(derive_key(env_secret.as_bytes()));
        }
    }
    let key_path = key_dir.join(MASTER_KEY_FILE_NAME);
    if key_path.exists() {
        let bytes = fs::read(&key_path).map_err(|e| DomainError::Storage(e.to_string()))?;
        if bytes.len() == 32 {
            let mut out = [0u8; 32];
            out.copy_from_slice(&bytes);
            return Ok(out);
        }
        return Ok(derive_key(&bytes));
    }
    let rng = SystemRandom::new();
    let mut key = [0u8; 32];
    rng.fill(&mut key)
        .map_err(|_| DomainError::Storage("生成主密钥失败".into()))?;
    fs::write(&key_path, key).map_err(|e| DomainError::Storage(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

fn derive_key(raw: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(b"lemusic-server-secret-v1:");
    hasher.update(raw);
    let digest = hasher.finalize();
    let mut out = [0u8; 32];
    out.copy_from_slice(&digest);
    out
}

/// Encrypt a UTF-8 secret with AES-256-GCM (prepends random 12-byte nonce, appends 16-byte tag).
pub fn encrypt_secret(key_bytes: &[u8; 32], plaintext: &str) -> DomainResult<Vec<u8>> {
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| DomainError::Storage("初始化 AES-256-GCM 密钥失败".into()))?;
    let key = LessSafeKey::new(unbound);
    let rng = SystemRandom::new();

    let mut nonce_raw = [0u8; NONCE_LEN];
    rng.fill(&mut nonce_raw)
        .map_err(|_| DomainError::Storage("生成加密随机数失败".into()))?;
    let nonce = Nonce::assume_unique_for_key(nonce_raw);

    let mut in_out = plaintext.as_bytes().to_vec();
    key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| DomainError::Storage("加密 API Key 失败".into()))?;

    let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
    out.extend_from_slice(&nonce_raw);
    out.extend_from_slice(&in_out);
    Ok(out)
}

/// Decrypt an AES-256-GCM encrypted secret blob back to UTF-8.
pub fn decrypt_secret(key_bytes: &[u8; 32], blob: &[u8]) -> DomainResult<String> {
    if blob.len() <= NONCE_LEN {
        return Err(DomainError::Storage("加密密钥数据损坏或格式无效".into()));
    }
    let unbound = UnboundKey::new(&AES_256_GCM, key_bytes)
        .map_err(|_| DomainError::Storage("初始化 AES-256-GCM 密钥失败".into()))?;
    let key = LessSafeKey::new(unbound);

    let mut nonce_raw = [0u8; NONCE_LEN];
    nonce_raw.copy_from_slice(&blob[..NONCE_LEN]);
    let nonce = Nonce::assume_unique_for_key(nonce_raw);

    let mut in_out = blob[NONCE_LEN..].to_vec();
    let plain = key
        .open_in_place(nonce, Aad::empty(), &mut in_out)
        .map_err(|_| DomainError::Storage("解密 API Key 失败（主密钥不匹配或密文被篡改）".into()))?;
    String::from_utf8(plain.to_vec()).map_err(|e| DomainError::Parse(e.to_string()))
}

/// Format an API key safely for UI display (never leaks middle characters).
pub fn mask_api_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 8 {
        return "****".to_string();
    }
    let tail: String = chars[chars.len() - 4..].iter().collect();
    if trimmed.starts_with("sk-") && chars.len() >= 10 {
        return format!("sk-****{tail}");
    }
    let head: String = chars[..3].iter().collect();
    format!("{head}****{tail}")
}

/// Lowercase SHA-256 hex digest for cache keys & prompt versioning.
pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aes_roundtrip_and_tamper_detection() {
        let key = derive_key(b"unit-test-secret");
        let enc = encrypt_secret(&key, "sk-deepseek-1234567890abcdef").unwrap();
        assert!(!String::from_utf8_lossy(&enc).contains("deepseek"));
        let dec = decrypt_secret(&key, &enc).unwrap();
        assert_eq!(dec, "sk-deepseek-1234567890abcdef");

        // Wrong key fails cleanly
        let other_key = derive_key(b"wrong-secret");
        assert!(decrypt_secret(&other_key, &enc).is_err());

        // Bit-flip tamper fails cleanly
        let mut tampered = enc.clone();
        let last = tampered.len() - 1;
        tampered[last] ^= 0x01;
        assert!(decrypt_secret(&key, &tampered).is_err());
    }

    #[test]
    fn api_key_masking_hides_secret_middle() {
        assert_eq!(mask_api_key(""), "");
        assert_eq!(mask_api_key("short"), "****");
        assert_eq!(mask_api_key("sk-1234567890abcd"), "sk-****abcd");
        assert_eq!(mask_api_key("ds_live_9876543210wxyz"), "ds_****wxyz");
    }
}
