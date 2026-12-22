use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use lemusic_domain::{
    AudioDeviceInfo, AudioOutputBackend, AudioOutputMode, AudioStreamHandle, BiliCredentials,
    DomainError, DomainResult, MediaKeyAction, PathProvider, PlatformAdapters, PlaybackStatus,
    SecretStore, SystemMediaBridge,
};
use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM, NONCE_LEN};
use ring::rand::{SecureRandom, SystemRandom};
use sha2::{Digest, Sha256};

const CRED_FILE_NAME: &str = "bili_credentials.enc";
const SECRETS_FILE_NAME: &str = "secrets.enc";
const MASTER_KEY_FILE_NAME: &str = ".master.key";

/// Headless server AudioOutputBackend (browsers play audio locally via HTTP 206 Range streams)
pub struct NoopAudioOutput;

impl AudioOutputBackend for NoopAudioOutput {
    fn list_devices(&self) -> DomainResult<Vec<AudioDeviceInfo>> {
        Ok(vec![])
    }

    fn start_stream(
        &self,
        _sample_rate: u32,
        _channels: u16,
        _mode: AudioOutputMode,
        _device_name: Option<&str>,
        _producer: Box<dyn FnMut(&mut [f32]) + Send + 'static>,
    ) -> DomainResult<Box<dyn AudioStreamHandle>> {
        Err(DomainError::Audio(
            "当前为无头服务端模式，不支持服务端本机发声，请使用网页端音频流播放".into(),
        ))
    }
}

/// Headless server SystemMediaBridge (Web clients use browser Media Session API)
pub struct NoopMediaBridge;

impl SystemMediaBridge for NoopMediaBridge {
    fn update_metadata(
        &self,
        _title: &str,
        _artist: &str,
        _album: Option<&str>,
        _cover_url: Option<&str>,
    ) {
    }

    fn update_playback(&self, _status: PlaybackStatus, _position_ms: u64, _duration_ms: u64) {}

    fn on_media_command(&self, _handler: Arc<dyn Fn(MediaKeyAction) + Send + Sync>) {}
}

/// Server / Docker / NAS path resolver driven by LEMUSIC_DATA_DIR / DATA_DIR
pub struct ServerPathProvider {
    data_dir: PathBuf,
    cache_dir: PathBuf,
}

impl ServerPathProvider {
    pub fn new(custom_dir: Option<PathBuf>) -> Self {
        let dir = custom_dir
            .or_else(|| std::env::var_os("LEMUSIC_DATA_DIR").map(PathBuf::from))
            .or_else(|| std::env::var_os("DATA_DIR").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("lemusic_data"));
        let cache_dir = dir.join("cache");
        Self::new_with_shared_cache(dir, cache_dir)
    }

    pub fn new_with_shared_cache(data_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&cache_dir);
        Self {
            data_dir,
            cache_dir,
        }
    }
}

impl PathProvider for ServerPathProvider {
    fn data_dir(&self) -> PathBuf {
        self.data_dir.clone()
    }

    fn cache_dir(&self) -> PathBuf {
        self.cache_dir.clone()
    }

    fn db_path(&self) -> PathBuf {
        self.data_dir.join("lemusic.db")
    }

    fn is_portable(&self) -> bool {
        true
    }
}

/// Load or generate a persistent 32-byte server master key from env or `<key_dir>/.master.key`
pub fn load_or_create_server_master_key(
    key_dir: &Path,
    master_key_override: Option<&str>,
) -> DomainResult<[u8; 32]> {
    fs::create_dir_all(key_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
    let rng = SystemRandom::new();
    if let Some(secret) = master_key_override.filter(|s| !s.is_empty()) {
        Ok(derive_key(secret.as_bytes()))
    } else if let Ok(env_secret) = std::env::var("LEMUSIC_MASTER_KEY") {
        if !env_secret.is_empty() {
            Ok(derive_key(env_secret.as_bytes()))
        } else {
            load_or_create_key_file(key_dir, &rng)
        }
    } else {
        load_or_create_key_file(key_dir, &rng)
    }
}

/// AES-256-GCM encrypted on-disk secret store for headless Linux / NAS / Docker deployments
pub struct EncryptedFileSecretStore {
    data_dir: PathBuf,
    key_bytes: [u8; 32],
    rng: SystemRandom,
}

impl EncryptedFileSecretStore {
    pub fn new(data_dir: PathBuf, master_key_override: Option<&str>) -> DomainResult<Self> {
        let key_dir = data_dir.clone();
        Self::new_with_key_dir(data_dir, key_dir, master_key_override)
    }

    pub fn new_with_key_dir(
        data_dir: PathBuf,
        key_dir: PathBuf,
        master_key_override: Option<&str>,
    ) -> DomainResult<Self> {
        fs::create_dir_all(&data_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
        let key_bytes = load_or_create_server_master_key(&key_dir, master_key_override)?;
        Ok(Self {
            data_dir,
            key_bytes,
            rng: SystemRandom::new(),
        })
    }

    fn encrypt_bytes(&self, plaintext: &[u8]) -> DomainResult<Vec<u8>> {
        let unbound = UnboundKey::new(&AES_256_GCM, &self.key_bytes)
            .map_err(|_| DomainError::Storage("初始化 AES-256-GCM 密钥失败".into()))?;
        let key = LessSafeKey::new(unbound);

        let mut nonce_raw = [0u8; NONCE_LEN];
        self.rng
            .fill(&mut nonce_raw)
            .map_err(|_| DomainError::Storage("生成加密随机数失败".into()))?;
        let nonce = Nonce::assume_unique_for_key(nonce_raw);

        let mut in_out = plaintext.to_vec();
        key.seal_in_place_append_tag(nonce, Aad::empty(), &mut in_out)
            .map_err(|_| DomainError::Storage("加密凭据失败".into()))?;

        let mut out = Vec::with_capacity(NONCE_LEN + in_out.len());
        out.extend_from_slice(&nonce_raw);
        out.extend_from_slice(&in_out);
        Ok(out)
    }

    fn decrypt_bytes(&self, blob: &[u8]) -> DomainResult<Vec<u8>> {
        if blob.len() <= NONCE_LEN {
            return Err(DomainError::Storage("加密凭据文件损坏或格式无效".into()));
        }
        let unbound = UnboundKey::new(&AES_256_GCM, &self.key_bytes)
            .map_err(|_| DomainError::Storage("初始化 AES-256-GCM 密钥失败".into()))?;
        let key = LessSafeKey::new(unbound);

        let mut nonce_raw = [0u8; NONCE_LEN];
        nonce_raw.copy_from_slice(&blob[..NONCE_LEN]);
        let nonce = Nonce::assume_unique_for_key(nonce_raw);

        let mut in_out = blob[NONCE_LEN..].to_vec();
        let plain = key
            .open_in_place(nonce, Aad::empty(), &mut in_out)
            .map_err(|_| DomainError::Storage("解密凭据失败（密钥不匹配或文件被篡改）".into()))?;
        Ok(plain.to_vec())
    }

    fn cred_path(&self) -> PathBuf {
        self.data_dir.join(CRED_FILE_NAME)
    }

    fn secrets_path(&self) -> PathBuf {
        self.data_dir.join(SECRETS_FILE_NAME)
    }

    fn load_secret_map(&self) -> DomainResult<HashMap<String, String>> {
        let path = self.secrets_path();
        if !path.exists() {
            return Ok(HashMap::new());
        }
        let blob = fs::read(&path).map_err(|e| DomainError::Storage(e.to_string()))?;
        let plain = self.decrypt_bytes(&blob)?;
        serde_json::from_slice(&plain).map_err(|e| DomainError::Parse(e.to_string()))
    }

    fn save_secret_map(&self, map: &HashMap<String, String>) -> DomainResult<()> {
        let plain = serde_json::to_vec(map).map_err(|e| DomainError::Parse(e.to_string()))?;
        let blob = self.encrypt_bytes(&plain)?;
        write_private_file(&self.secrets_path(), &blob)
    }
}

#[async_trait]
impl SecretStore for EncryptedFileSecretStore {
    async fn save_bili_credentials(&self, creds: &BiliCredentials) -> DomainResult<()> {
        let plain = serde_json::to_vec(creds).map_err(|e| DomainError::Parse(e.to_string()))?;
        let blob = self.encrypt_bytes(&plain)?;
        write_private_file(&self.cred_path(), &blob)
    }

    async fn load_bili_credentials(&self) -> DomainResult<Option<BiliCredentials>> {
        let path = self.cred_path();
        if !path.exists() {
            return Ok(None);
        }
        let blob = fs::read(&path).map_err(|e| DomainError::Storage(e.to_string()))?;
        match self.decrypt_bytes(&blob) {
            Ok(plain) => {
                let creds =
                    serde_json::from_slice(&plain).map_err(|e| DomainError::Parse(e.to_string()))?;
                Ok(Some(creds))
            }
            Err(e) => {
                tracing::warn!("无法解密历史 B 站凭据文件，将按未登录处理: {e}");
                Ok(None)
            }
        }
    }

    async fn clear_bili_credentials(&self) -> DomainResult<()> {
        let path = self.cred_path();
        if path.exists() {
            fs::remove_file(path).map_err(|e| DomainError::Storage(e.to_string()))?;
        }
        Ok(())
    }

    async fn save_secret(&self, key: &str, value: &str) -> DomainResult<()> {
        let mut map = self.load_secret_map().unwrap_or_default();
        map.insert(key.to_string(), value.to_string());
        self.save_secret_map(&map)
    }

    async fn load_secret(&self, key: &str) -> DomainResult<Option<String>> {
        let map = self.load_secret_map().unwrap_or_default();
        Ok(map.get(key).cloned())
    }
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

fn load_or_create_key_file(data_dir: &Path, rng: &SystemRandom) -> DomainResult<[u8; 32]> {
    let key_path = data_dir.join(MASTER_KEY_FILE_NAME);
    if key_path.exists() {
        let bytes = fs::read(&key_path).map_err(|e| DomainError::Storage(e.to_string()))?;
        if bytes.len() == 32 {
            let mut out = [0u8; 32];
            out.copy_from_slice(&bytes);
            return Ok(out);
        }
        return Ok(derive_key(&bytes));
    }
    let mut key = [0u8; 32];
    rng.fill(&mut key)
        .map_err(|_| DomainError::Storage("生成服务端主密钥失败".into()))?;
    write_private_file(&key_path, &key)?;
    Ok(key)
}

fn write_private_file(path: &Path, bytes: &[u8]) -> DomainResult<()> {
    fs::write(path, bytes).map_err(|e| DomainError::Storage(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Build the complete PlatformAdapters bundle for headless / Docker / NAS web-server mode
pub fn create_server_adapters(
    data_dir: Option<PathBuf>,
    master_key: Option<&str>,
) -> DomainResult<PlatformAdapters> {
    let paths = Arc::new(ServerPathProvider::new(data_dir));
    let secret_store = Arc::new(EncryptedFileSecretStore::new(
        paths.data_dir(),
        master_key,
    )?);
    Ok(PlatformAdapters {
        audio_output: Arc::new(NoopAudioOutput),
        secret_store,
        media_bridge: Arc::new(NoopMediaBridge),
        paths,
    })
}

/// Build an isolated per-user PlatformAdapters bundle backed by a shared audio cache directory
/// and the root server master key (`<root_data_dir>/.master.key` or `LEMUSIC_MASTER_KEY`).
pub fn create_user_server_adapters(
    root_data_dir: &Path,
    user_id: &str,
    shared_cache_dir: &Path,
    master_key: Option<&str>,
) -> DomainResult<PlatformAdapters> {
    if user_id.is_empty()
        || user_id.contains('/')
        || user_id.contains('\\')
        || user_id.contains("..")
    {
        return Err(DomainError::InvalidInput("非法的用户标识".into()));
    }
    let user_dir = root_data_dir.join("users").join(user_id);
    let paths = Arc::new(ServerPathProvider::new_with_shared_cache(
        user_dir.clone(),
        shared_cache_dir.to_path_buf(),
    ));
    let secret_store = Arc::new(EncryptedFileSecretStore::new_with_key_dir(
        user_dir,
        root_data_dir.to_path_buf(),
        master_key,
    )?);
    Ok(PlatformAdapters {
        audio_output: Arc::new(NoopAudioOutput),
        secret_store,
        media_bridge: Arc::new(NoopMediaBridge),
        paths,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn encrypted_secret_store_roundtrip_and_tamper_detection() {
        let dir = std::env::temp_dir().join(format!(
            "lemusic-plat-srv-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = EncryptedFileSecretStore::new(dir.clone(), Some("test-master-secret")).unwrap();

        let creds = BiliCredentials {
            sessdata: "sess-123".into(),
            bili_jct: "jct-456".into(),
            dede_user_id: "789".into(),
            refresh_token: Some("rt-abc".into()),
            updated_at: 1700000000,
        };
        store.save_bili_credentials(&creds).await.unwrap();

        // Raw file must NOT contain plaintext SESSDATA
        let raw = fs::read(dir.join(CRED_FILE_NAME)).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("sess-123"));

        // Decrypt with same key succeeds
        let loaded = store.load_bili_credentials().await.unwrap().unwrap();
        assert_eq!(loaded.sessdata, "sess-123");
        assert_eq!(loaded.refresh_token.as_deref(), Some("rt-abc"));

        // Generic secret roundtrip
        store.save_secret("k1", "v1").await.unwrap();
        assert_eq!(store.load_secret("k1").await.unwrap().as_deref(), Some("v1"));

        // Wrong master key gracefully returns None rather than panicking
        let wrong = EncryptedFileSecretStore::new(dir.clone(), Some("other-key")).unwrap();
        assert!(wrong.load_bili_credentials().await.unwrap().is_none());

        store.clear_bili_credentials().await.unwrap();
        assert!(store.load_bili_credentials().await.unwrap().is_none());
        let _ = fs::remove_dir_all(&dir);
    }
}
