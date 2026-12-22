use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use lemusic_ai::AiService;
use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AdminSystemConfig, AdminSystemConfigPatch, DomainError, DomainResult, UserRole,
};
use lemusic_platform_server::{create_user_server_adapters, load_or_create_server_master_key};
use parking_lot::Mutex;

use crate::accounts::AccountStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistrationMode {
    InviteOnly,
    Open,
    Closed,
}

impl RegistrationMode {
    pub fn from_env_str(raw: Option<&str>) -> Self {
        match raw.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
            Some("open") => Self::Open,
            Some("closed") => Self::Closed,
            _ => Self::InviteOnly,
        }
    }

    pub fn parse_strict(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "invite_only" => Some(Self::InviteOnly),
            "open" => Some(Self::Open),
            "closed" => Some(Self::Closed),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::InviteOnly => "invite_only",
            Self::Open => "open",
            Self::Closed => "closed",
        }
    }
}

/// Multi-user server runtime:
/// - Isolated per-user SQLite DB (`<root>/users/<user_id>/lemusic.db`) & encrypted Bilibili secrets
/// - Globally shared audio disk cache (`<root>/cache/`) to deduplicate bandwidth & storage across accounts
/// - Persistent account & system settings store (`<root>/accounts.db`)
/// - Globally shared AI service (`<root>/ai.db`) with AES-256-GCM encrypted API keys
pub struct MultiUserRuntime {
    root_data_dir: PathBuf,
    shared_cache_dir: PathBuf,
    master_key_override: Option<String>,
    master_key_bytes: [u8; 32],
    accounts: Arc<AccountStore>,
    ai: Arc<AiService>,
    default_registration_mode: RegistrationMode,
    cores: Mutex<HashMap<String, Arc<LeMusicCore>>>,
}

impl MultiUserRuntime {
    pub fn new(
        root_data_dir: PathBuf,
        master_key_override: Option<String>,
        registration_mode: RegistrationMode,
    ) -> DomainResult<Arc<Self>> {
        fs::create_dir_all(&root_data_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
        let shared_cache_dir = root_data_dir.join("cache");
        fs::create_dir_all(&shared_cache_dir).map_err(|e| DomainError::Storage(e.to_string()))?;
        fs::create_dir_all(root_data_dir.join("users"))
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let master_key_bytes =
            load_or_create_server_master_key(&root_data_dir, master_key_override.as_deref())?;
        let accounts = Arc::new(AccountStore::open(&root_data_dir.join("accounts.db"))?);
        let ai = AiService::open(&root_data_dir.join("ai.db"), master_key_bytes)?;

        Ok(Arc::new(Self {
            root_data_dir,
            shared_cache_dir,
            master_key_override,
            master_key_bytes,
            accounts,
            ai,
            default_registration_mode: registration_mode,
            cores: Mutex::new(HashMap::new()),
        }))
    }

    pub fn accounts(&self) -> &Arc<AccountStore> {
        &self.accounts
    }

    pub fn ai(&self) -> &Arc<AiService> {
        &self.ai
    }

    pub fn master_key_bytes(&self) -> [u8; 32] {
        self.master_key_bytes
    }

    pub fn registration_mode(&self) -> RegistrationMode {
        self.accounts
            .get_system_setting("registration_mode")
            .ok()
            .flatten()
            .and_then(|s| RegistrationMode::parse_strict(&s))
            .unwrap_or(self.default_registration_mode)
    }

    pub fn set_registration_mode(&self, mode: RegistrationMode) -> DomainResult<()> {
        self.accounts
            .set_system_setting("registration_mode", mode.as_str())
    }

    pub fn site_notice(&self) -> String {
        self.accounts
            .get_system_setting("site_notice")
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    pub fn set_site_notice(&self, notice: &str) -> DomainResult<()> {
        let trimmed: String = notice.trim().chars().take(500).collect();
        self.accounts.set_system_setting("site_notice", &trimmed)
    }

    pub fn get_system_config(&self) -> DomainResult<AdminSystemConfig> {
        let ai_cfg = self.ai.get_global_config().unwrap_or_default();
        Ok(AdminSystemConfig {
            registration_mode: self.registration_mode().as_str().to_string(),
            site_notice: self.site_notice(),
            ai_enabled: ai_cfg.enabled,
            allow_member_ai_assist: ai_cfg.allow_member_ai_assist,
            server_version: env!("CARGO_PKG_VERSION").to_string(),
            auth_mode: "accounts".to_string(),
            user_count: self.accounts.count_users().unwrap_or(0),
        })
    }

    pub fn patch_system_config(
        &self,
        patch: AdminSystemConfigPatch,
    ) -> DomainResult<AdminSystemConfig> {
        if let Some(ref mode_str) = patch.registration_mode {
            let Some(mode) = RegistrationMode::parse_strict(mode_str) else {
                return Err(DomainError::InvalidInput(
                    "注册策略仅支持 invite_only / open / closed".into(),
                ));
            };
            self.set_registration_mode(mode)?;
        }
        if let Some(ref notice) = patch.site_notice {
            self.set_site_notice(notice)?;
        }
        if patch.ai_enabled.is_some() || patch.allow_member_ai_assist.is_some() {
            let mut ai_cfg = self.ai.get_global_config()?;
            if let Some(en) = patch.ai_enabled {
                ai_cfg.enabled = en;
            }
            if let Some(allow) = patch.allow_member_ai_assist {
                ai_cfg.allow_member_ai_assist = allow;
            }
            self.ai.update_global_config(ai_cfg)?;
        }
        self.get_system_config()
    }

    pub fn shared_cache_dir(&self) -> &Path {
        &self.shared_cache_dir
    }

    /// Seamlessly migrates any legacy single-user DB & encrypted secrets at `<root>/lemusic.db`
    /// into the newly initialized first Admin's isolated directory so upgrades lose zero user data.
    pub fn migrate_legacy_data_to_admin(&self, admin_user_id: &str) {
        let legacy_db = self.root_data_dir.join("lemusic.db");
        if !legacy_db.exists() {
            return;
        }
        let target_dir = self.root_data_dir.join("users").join(admin_user_id);
        if target_dir.join("lemusic.db").exists() {
            return;
        }
        if let Err(e) = fs::create_dir_all(&target_dir) {
            tracing::warn!("创建管理员数据目录失败，跳过旧数据迁移: {e}");
            return;
        }

        let files = [
            "lemusic.db",
            "lemusic.db-wal",
            "lemusic.db-shm",
            "bili_credentials.enc",
            "secrets.enc",
        ];
        let mut moved = 0usize;
        for name in files {
            let src = self.root_data_dir.join(name);
            let dst = target_dir.join(name);
            if src.exists() && !dst.exists() {
                if fs::rename(&src, &dst).is_ok() {
                    moved += 1;
                } else if fs::copy(&src, &dst).is_ok() {
                    let _ = fs::remove_file(&src);
                    moved += 1;
                }
            }
        }
        if moved > 0 {
            tracing::info!(
                "已自动将单用户旧数据（{} 个文件）无缝迁移至首个管理员账号目录 ({:?})",
                moved,
                target_dir
            );
        }
    }

    /// Lazily loads (or returns cached) isolated `LeMusicCore` for the given `user_id`.
    pub fn get_or_load_core(&self, user_id: &str) -> DomainResult<Arc<LeMusicCore>> {
        if let Some(existing) = self.cores.lock().get(user_id).cloned() {
            return Ok(existing);
        }

        let is_admin = self
            .accounts
            .get_user_by_id(user_id)
            .ok()
            .flatten()
            .is_some_and(|u| u.profile.role == UserRole::Admin);

        let adapters = create_user_server_adapters(
            &self.root_data_dir,
            user_id,
            &self.shared_cache_dir,
            self.master_key_override.as_deref(),
        )?;
        let core = LeMusicCore::new_with_ai(adapters, Some(Arc::clone(&self.ai)), is_admin)?;

        // Check race: if another request initialized this user concurrently, reuse it
        let mut guard = self.cores.lock();
        if let Some(existing) = guard.get(user_id).cloned() {
            return Ok(existing);
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            core.start_headless_tasks_with_handle(handle);
        }
        guard.insert(user_id.to_string(), Arc::clone(&core));
        Ok(core)
    }

    pub fn update_core_admin_flag(&self, user_id: &str, is_admin: bool) {
        if let Some(core) = self.cores.lock().get(user_id) {
            core.set_is_admin_user(is_admin);
        }
    }

    pub fn evict_core(&self, user_id: &str) {
        self.cores.lock().remove(user_id);
    }

    pub fn delete_user_data(&self, user_id: &str) {
        self.evict_core(user_id);
        let dir = self.root_data_dir.join("users").join(user_id);
        if dir.exists() {
            let _ = fs::remove_dir_all(&dir);
        }
    }
}
