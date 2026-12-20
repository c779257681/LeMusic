use async_trait::async_trait;
use keyring::Entry;
use lemusic_domain::{BiliCredentials, DomainError, DomainResult, SecretStore};

const SERVICE_NAME: &str = "LeMusic.Windows.Secrets";
const BILI_CREDS_KEY: &str = "bilibili_credentials_v1";

/// Windows Credential Manager (DPAPI-backed OS Vault) implementation of SecretStore
pub struct WindowsCredentialStore;

impl WindowsCredentialStore {
    fn entry(key: &str) -> DomainResult<Entry> {
        Entry::new(SERVICE_NAME, key).map_err(|e| DomainError::Platform(e.to_string()))
    }
}

#[async_trait]
impl SecretStore for WindowsCredentialStore {
    async fn save_bili_credentials(&self, creds: &BiliCredentials) -> DomainResult<()> {
        let json = serde_json::to_string(creds).map_err(|e| DomainError::Parse(e.to_string()))?;
        let entry = Self::entry(BILI_CREDS_KEY)?;
        entry
            .set_password(&json)
            .map_err(|e| DomainError::Platform(format!("写入 Windows 凭据管理器失败: {e}")))
    }

    async fn load_bili_credentials(&self) -> DomainResult<Option<BiliCredentials>> {
        let entry = Self::entry(BILI_CREDS_KEY)?;
        match entry.get_password() {
            Ok(json) => {
                let creds = serde_json::from_str(&json)
                    .map_err(|e| DomainError::Parse(e.to_string()))?;
                Ok(Some(creds))
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(DomainError::Platform(format!(
                "读取 Windows 凭据管理器失败: {e}"
            ))),
        }
    }

    async fn clear_bili_credentials(&self) -> DomainResult<()> {
        let entry = Self::entry(BILI_CREDS_KEY)?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(DomainError::Platform(format!(
                "清除 Windows 凭据管理器失败: {e}"
            ))),
        }
    }

    async fn save_secret(&self, key: &str, value: &str) -> DomainResult<()> {
        let entry = Self::entry(key)?;
        entry
            .set_password(value)
            .map_err(|e| DomainError::Platform(e.to_string()))
    }

    async fn load_secret(&self, key: &str) -> DomainResult<Option<String>> {
        let entry = Self::entry(key)?;
        match entry.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(DomainError::Platform(e.to_string())),
        }
    }
}
