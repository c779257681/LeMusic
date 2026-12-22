use std::fs;
use std::path::Path;

use chrono::{Local, TimeZone, Utc};
use lemusic_domain::{
    AiCallLogEntry, AiGlobalConfig, AiProviderConfig, AiProviderUpsert, AiTaskKind,
    AiTaskRouteConfig, AiTaskRoutePatch, DomainError, DomainResult,
};
use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

use crate::crypto::{decrypt_secret, encrypt_secret, mask_api_key};
use crate::prompts::default_system_prompt;

const MAX_CALL_LOG_ROWS: i64 = 500;

#[derive(Debug, Clone)]
pub struct ResolvedProvider {
    pub config: AiProviderConfig,
    pub api_key_plain: String,
}

pub struct AiStore {
    conn: Mutex<Connection>,
    master_key: [u8; 32],
}

impl AiStore {
    pub fn open(db_path: &Path, master_key: [u8; 32]) -> DomainResult<Self> {
        if let Some(parent) = db_path.parent() {
            fs::create_dir_all(parent).map_err(|e| DomainError::Storage(e.to_string()))?;
        }
        let conn = Connection::open(db_path).map_err(|e| DomainError::Storage(e.to_string()))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             PRAGMA synchronous = NORMAL;",
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        let store = Self {
            conn: Mutex::new(conn),
            master_key,
        };
        store.migrate_and_seed()?;
        Ok(store)
    }

    fn migrate_and_seed(&self) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS ai_global_config (
                id          INTEGER PRIMARY KEY CHECK (id = 1),
                config_json TEXT NOT NULL,
                updated_at  INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ai_providers (
                id             TEXT PRIMARY KEY,
                name           TEXT NOT NULL,
                preset         TEXT NOT NULL DEFAULT 'custom',
                base_url       TEXT NOT NULL,
                api_key_enc    BLOB,
                api_key_masked TEXT NOT NULL DEFAULT '',
                env_var_name   TEXT,
                default_model  TEXT NOT NULL,
                timeout_secs   INTEGER NOT NULL DEFAULT 20,
                enabled        INTEGER NOT NULL DEFAULT 1,
                created_at     INTEGER NOT NULL,
                updated_at     INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ai_task_routes (
                task                 TEXT PRIMARY KEY,
                enabled              INTEGER NOT NULL DEFAULT 1,
                provider_id          TEXT,
                model_override       TEXT,
                temperature          REAL NOT NULL DEFAULT 0.1,
                timeout_secs         INTEGER,
                confidence_threshold REAL NOT NULL DEFAULT 0.75,
                score_gap_threshold  REAL NOT NULL DEFAULT 12.0,
                custom_prompt        TEXT,
                updated_at           INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS ai_cache (
                cache_key     TEXT PRIMARY KEY,
                task          TEXT NOT NULL,
                response_json TEXT NOT NULL,
                created_at    INTEGER NOT NULL,
                expires_at    INTEGER NOT NULL,
                hit_count     INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS ai_call_log (
                id                INTEGER PRIMARY KEY AUTOINCREMENT,
                task              TEXT NOT NULL,
                provider_name     TEXT NOT NULL,
                model             TEXT NOT NULL,
                status            TEXT NOT NULL,
                latency_ms        INTEGER NOT NULL DEFAULT 0,
                prompt_tokens     INTEGER NOT NULL DEFAULT 0,
                completion_tokens INTEGER NOT NULL DEFAULT 0,
                input_preview     TEXT NOT NULL DEFAULT '',
                output_preview    TEXT NOT NULL DEFAULT '',
                error_message     TEXT,
                created_at        INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_ai_cache_task ON ai_cache(task);
            CREATE INDEX IF NOT EXISTS idx_ai_cache_exp ON ai_cache(expires_at);
            CREATE INDEX IF NOT EXISTS idx_ai_log_time ON ai_call_log(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_ai_log_task ON ai_call_log(task, created_at DESC);
            "#,
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        let now = Utc::now().timestamp();

        // Seed default global config (disabled by default!)
        let default_cfg_json = serde_json::to_string(&AiGlobalConfig::default())
            .map_err(|e| DomainError::Parse(e.to_string()))?;
        conn.execute(
            "INSERT OR IGNORE INTO ai_global_config (id, config_json, updated_at) VALUES (1, ?1, ?2)",
            params![default_cfg_json, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        // Seed built-in DeepSeek provider preset if no provider exists yet
        let provider_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM ai_providers", [], |r| r.get(0))
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if provider_count == 0 {
            conn.execute(
                "INSERT INTO ai_providers
                 (id, name, preset, base_url, api_key_enc, api_key_masked, env_var_name, default_model, timeout_secs, enabled, created_at, updated_at)
                 VALUES ('deepseek', 'DeepSeek', 'deepseek', 'https://api.deepseek.com', NULL, '', 'LEMUSIC_DEEPSEEK_KEY', 'deepseek-chat', 20, 1, ?1, ?1)",
                params![now],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        }

        // Seed default task routes for all 5 tasks
        for task in AiTaskKind::ALL {
            let (conf_th, gap_th) = match task {
                AiTaskKind::TitleParse => (0.75_f32, 0.0_f32),
                AiTaskKind::MatchRerank => (0.75_f32, 12.0_f32),
                AiTaskKind::LyricsVerify => (0.85_f32, 10.0_f32),
                AiTaskKind::QueryRewrite => (0.70_f32, 0.0_f32),
                AiTaskKind::TagExtract => (0.60_f32, 0.0_f32),
            };
            conn.execute(
                "INSERT OR IGNORE INTO ai_task_routes
                 (task, enabled, provider_id, model_override, temperature, timeout_secs, confidence_threshold, score_gap_threshold, custom_prompt, updated_at)
                 VALUES (?1, 1, 'deepseek', NULL, 0.1, NULL, ?2, ?3, NULL, ?4)",
                params![task.as_str(), conf_th as f64, gap_th as f64, now],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        }

        Ok(())
    }

    pub fn load_global_config(&self) -> DomainResult<AiGlobalConfig> {
        let conn = self.conn.lock();
        let raw: Option<String> = conn
            .query_row(
                "SELECT config_json FROM ai_global_config WHERE id = 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        match raw {
            Some(s) => serde_json::from_str(&s).map_err(|e| DomainError::Parse(e.to_string())),
            None => Ok(AiGlobalConfig::default()),
        }
    }

    pub fn save_global_config(&self, mut cfg: AiGlobalConfig) -> DomainResult<AiGlobalConfig> {
        cfg.daily_limit = cfg.daily_limit.clamp(1, 100_000);
        cfg.max_concurrency = cfg.max_concurrency.clamp(1, 32);
        cfg.circuit_breaker_threshold = cfg.circuit_breaker_threshold.clamp(1, 50);
        cfg.circuit_breaker_cooldown_secs = cfg.circuit_breaker_cooldown_secs.clamp(10, 86_400);
        cfg.cache_ttl_hours = cfg.cache_ttl_hours.clamp(1, 24 * 365);

        let json = serde_json::to_string(&cfg).map_err(|e| DomainError::Parse(e.to_string()))?;
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO ai_global_config (id, config_json, updated_at) VALUES (1, ?1, ?2)",
            params![json, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(cfg)
    }

    fn resolve_provider_row(
        &self,
        id: String,
        name: String,
        preset: String,
        base_url: String,
        api_key_enc: Option<Vec<u8>>,
        stored_masked: String,
        env_var_name: Option<String>,
        default_model: String,
        timeout_secs: u64,
        enabled: bool,
        created_at: i64,
        updated_at: i64,
    ) -> ResolvedProvider {
        let clean_env = env_var_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        // Environment variable takes precedence over DB key (fallback/override)
        let env_secret = clean_env
            .as_deref()
            .and_then(|v| std::env::var(v).ok())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (api_key_plain, api_key_masked, has_api_key, api_key_source) =
            if let Some(secret) = env_secret {
                let masked = mask_api_key(&secret);
                (secret, masked, true, "env".to_string())
            } else if let Some(blob) = api_key_enc.filter(|b| !b.is_empty()) {
                match decrypt_secret(&self.master_key, &blob) {
                    Ok(plain) if !plain.trim().is_empty() => {
                        let masked = if stored_masked.is_empty() {
                            mask_api_key(&plain)
                        } else {
                            stored_masked
                        };
                        (plain, masked, true, "db".to_string())
                    }
                    Ok(_) => (String::new(), String::new(), false, "none".to_string()),
                    Err(e) => {
                        tracing::warn!("解密 AI 提供商 {id} 的 API Key 失败: {e}");
                        (String::new(), String::new(), false, "none".to_string())
                    }
                }
            } else {
                (String::new(), String::new(), false, "none".to_string())
            };

        ResolvedProvider {
            config: AiProviderConfig {
                id,
                name,
                preset,
                base_url,
                default_model,
                timeout_secs,
                enabled,
                api_key_masked,
                has_api_key,
                api_key_source,
                env_var_name: clean_env,
                created_at,
                updated_at,
            },
            api_key_plain,
        }
    }

    pub fn list_providers(&self) -> DomainResult<Vec<AiProviderConfig>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, name, preset, base_url, api_key_enc, api_key_masked, env_var_name,
                        default_model, timeout_secs, enabled, created_at, updated_at
                 FROM ai_providers ORDER BY created_at ASC, name ASC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<Vec<u8>>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?.max(3) as u64,
                    r.get::<_, i64>(9)? != 0,
                    r.get::<_, i64>(10)?,
                    r.get::<_, i64>(11)?,
                ))
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let mut out = Vec::new();
        for row in rows.flatten() {
            let resolved = self.resolve_provider_row(
                row.0, row.1, row.2, row.3, row.4, row.5, row.6, row.7, row.8, row.9, row.10,
                row.11,
            );
            out.push(resolved.config);
        }
        Ok(out)
    }

    pub fn get_resolved_provider(&self, id: &str) -> DomainResult<Option<ResolvedProvider>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT id, name, preset, base_url, api_key_enc, api_key_masked, env_var_name,
                        default_model, timeout_secs, enabled, created_at, updated_at
                 FROM ai_providers WHERE id = ?1",
                params![id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, Option<Vec<u8>>>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?.max(3) as u64,
                        r.get::<_, i64>(9)? != 0,
                        r.get::<_, i64>(10)?,
                        r.get::<_, i64>(11)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(row.map(|r| {
            self.resolve_provider_row(
                r.0, r.1, r.2, r.3, r.4, r.5, r.6, r.7, r.8, r.9, r.10, r.11,
            )
        }))
    }

    pub fn upsert_provider(&self, req: AiProviderUpsert) -> DomainResult<AiProviderConfig> {
        let name = req.name.trim().to_string();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(DomainError::InvalidInput("提供商名称长度需为 1~60 个字符".into()));
        }
        let base_url = req.base_url.trim().trim_end_matches('/').to_string();
        // Validate URL format upfront
        let _ = crate::client::build_chat_completions_url(&base_url)?;
        let default_model = req.default_model.trim().to_string();
        if default_model.is_empty() || default_model.chars().count() > 120 {
            return Err(DomainError::InvalidInput("默认模型名称不能为空".into()));
        }
        let preset = req.preset.trim().to_ascii_lowercase();
        let preset = if preset.is_empty() {
            "custom".to_string()
        } else {
            preset
        };
        let timeout_secs = req.timeout_secs.clamp(3, 120);
        let env_var_name = req
            .env_var_name
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if let Some(ref env_name) = env_var_name {
            if !env_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return Err(DomainError::InvalidInput(
                    "环境变量名仅支持英文字母、数字和下划线".into(),
                ));
            }
        }

        let now = Utc::now().timestamp();
        let id = req
            .id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("p_{}", Uuid::new_v4().simple()));

        let new_plain_key = req
            .api_key
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let conn = self.conn.lock();
        let existing: Option<(Option<Vec<u8>>, String, i64)> = conn
            .query_row(
                "SELECT api_key_enc, api_key_masked, created_at FROM ai_providers WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let (key_enc, key_masked, created_at) = if let Some((old_enc, old_mask, old_created)) =
            existing
        {
            if req.clear_api_key {
                (None, String::new(), old_created)
            } else if let Some(ref plain) = new_plain_key {
                let enc = encrypt_secret(&self.master_key, plain)?;
                (Some(enc), mask_api_key(plain), old_created)
            } else {
                // Leave blank on update => preserve existing encrypted key!
                (old_enc, old_mask, old_created)
            }
        } else if let Some(ref plain) = new_plain_key {
            let enc = encrypt_secret(&self.master_key, plain)?;
            (Some(enc), mask_api_key(plain), now)
        } else {
            (None, String::new(), now)
        };

        conn.execute(
            "INSERT INTO ai_providers
             (id, name, preset, base_url, api_key_enc, api_key_masked, env_var_name, default_model, timeout_secs, enabled, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(id) DO UPDATE SET
               name = excluded.name,
               preset = excluded.preset,
               base_url = excluded.base_url,
               api_key_enc = excluded.api_key_enc,
               api_key_masked = excluded.api_key_masked,
               env_var_name = excluded.env_var_name,
               default_model = excluded.default_model,
               timeout_secs = excluded.timeout_secs,
               enabled = excluded.enabled,
               updated_at = excluded.updated_at",
            params![
                id,
                name,
                preset,
                base_url,
                key_enc,
                key_masked,
                env_var_name,
                default_model,
                timeout_secs as i64,
                if req.enabled { 1 } else { 0 },
                created_at,
                now
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);

        self.get_resolved_provider(&id)?
            .map(|r| r.config)
            .ok_or_else(|| DomainError::Storage("保存提供商后读取失败".into()))
    }

    pub fn delete_provider(&self, id: &str) -> DomainResult<()> {
        let conn = self.conn.lock();
        let affected = conn
            .execute("DELETE FROM ai_providers WHERE id = ?1", params![id])
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(DomainError::NotFound("目标模型提供商不存在".into()));
        }
        // Clear dangling references in task routes
        let _ = conn.execute(
            "UPDATE ai_task_routes SET provider_id = NULL WHERE provider_id = ?1",
            params![id],
        );
        Ok(())
    }

    pub fn list_task_routes(&self) -> DomainResult<Vec<AiTaskRouteConfig>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT task, enabled, provider_id, model_override, temperature, timeout_secs,
                        confidence_threshold, score_gap_threshold, custom_prompt
                 FROM ai_task_routes",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let mut map = std::collections::HashMap::new();
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)? != 0,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, f64>(4)? as f32,
                    r.get::<_, Option<i64>>(5)?.map(|v| v.max(3) as u64),
                    r.get::<_, f64>(6)? as f32,
                    r.get::<_, f64>(7)? as f32,
                    r.get::<_, Option<String>>(8)?,
                ))
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        for row in rows.flatten() {
            if let Some(task) = AiTaskKind::from_str(&row.0) {
                map.insert(
                    task,
                    AiTaskRouteConfig {
                        task,
                        enabled: row.1,
                        provider_id: row.2.filter(|s| !s.trim().is_empty()),
                        model_override: row.3.filter(|s| !s.trim().is_empty()),
                        temperature: row.4,
                        timeout_secs: row.5,
                        confidence_threshold: row.6,
                        score_gap_threshold: row.7,
                        custom_prompt: row.8.filter(|s| !s.trim().is_empty()),
                        default_prompt: default_system_prompt(task).to_string(),
                    },
                );
            }
        }
        // Return in deterministic canonical order
        Ok(AiTaskKind::ALL
            .iter()
            .map(|&task| {
                map.remove(&task).unwrap_or_else(|| AiTaskRouteConfig {
                    task,
                    enabled: true,
                    provider_id: None,
                    model_override: None,
                    temperature: 0.1,
                    timeout_secs: None,
                    confidence_threshold: 0.75,
                    score_gap_threshold: 12.0,
                    custom_prompt: None,
                    default_prompt: default_system_prompt(task).to_string(),
                })
            })
            .collect())
    }

    pub fn get_task_route(&self, task: AiTaskKind) -> DomainResult<AiTaskRouteConfig> {
        let all = self.list_task_routes()?;
        Ok(all
            .into_iter()
            .find(|r| r.task == task)
            .expect("all canonical tasks present"))
    }

    pub fn update_task_route(
        &self,
        task: AiTaskKind,
        patch: AiTaskRoutePatch,
    ) -> DomainResult<AiTaskRouteConfig> {
        let provider_id = patch
            .provider_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let model_override = patch
            .model_override
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let custom_prompt = patch
            .custom_prompt
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let temp = patch.temperature.clamp(0.0, 2.0);
        let timeout_secs = patch.timeout_secs.map(|v| v.clamp(3, 120) as i64);
        let conf_th = patch.confidence_threshold.clamp(0.0, 1.0);
        let gap_th = patch.score_gap_threshold.clamp(0.0, 100.0);
        let now = Utc::now().timestamp();

        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO ai_task_routes
             (task, enabled, provider_id, model_override, temperature, timeout_secs, confidence_threshold, score_gap_threshold, custom_prompt, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(task) DO UPDATE SET
               enabled = excluded.enabled,
               provider_id = excluded.provider_id,
               model_override = excluded.model_override,
               temperature = excluded.temperature,
               timeout_secs = excluded.timeout_secs,
               confidence_threshold = excluded.confidence_threshold,
               score_gap_threshold = excluded.score_gap_threshold,
               custom_prompt = excluded.custom_prompt,
               updated_at = excluded.updated_at",
            params![
                task.as_str(),
                if patch.enabled { 1 } else { 0 },
                provider_id,
                model_override,
                temp as f64,
                timeout_secs,
                conf_th as f64,
                gap_th as f64,
                custom_prompt,
                now
            ],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        drop(conn);

        self.get_task_route(task)
    }

    // ---- Cache Operations ----

    pub fn cache_get(&self, cache_key: &str) -> Option<String> {
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT response_json, expires_at FROM ai_cache WHERE cache_key = ?1",
                params![cache_key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        match row {
            Some((json, exp)) if exp > now => {
                let _ = conn.execute(
                    "UPDATE ai_cache SET hit_count = hit_count + 1 WHERE cache_key = ?1",
                    params![cache_key],
                );
                Some(json)
            }
            Some(_) => {
                let _ = conn.execute("DELETE FROM ai_cache WHERE cache_key = ?1", params![cache_key]);
                None
            }
            None => None,
        }
    }

    pub fn cache_put(&self, cache_key: &str, task: AiTaskKind, response_json: &str, ttl_hours: u64) {
        let now = Utc::now().timestamp();
        let expires_at = now + (ttl_hours.max(1) as i64) * 3600;
        let conn = self.conn.lock();
        let _ = conn.execute(
            "INSERT OR REPLACE INTO ai_cache (cache_key, task, response_json, created_at, expires_at, hit_count)
             VALUES (?1, ?2, ?3, ?4, ?5, 0)",
            params![cache_key, task.as_str(), response_json, now, expires_at],
        );
    }

    pub fn clear_cache(&self, task: Option<AiTaskKind>) -> DomainResult<u64> {
        let conn = self.conn.lock();
        let affected = match task {
            Some(t) => conn
                .execute("DELETE FROM ai_cache WHERE task = ?1", params![t.as_str()])
                .map_err(|e| DomainError::Storage(e.to_string()))?,
            None => conn
                .execute("DELETE FROM ai_cache", [])
                .map_err(|e| DomainError::Storage(e.to_string()))?,
        };
        Ok(affected as u64)
    }

    pub fn count_valid_cache_entries(&self) -> u64 {
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT COUNT(*) FROM ai_cache WHERE expires_at > ?1",
            params![now],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
        .max(0) as u64
    }

    // ---- Call Audit Log & Daily Quota Telemetry ----

    #[allow(clippy::too_many_arguments)]
    pub fn record_call_log(
        &self,
        task: AiTaskKind,
        provider_name: &str,
        model: &str,
        status: &str,
        latency_ms: u64,
        prompt_tokens: u32,
        completion_tokens: u32,
        input_preview: &str,
        output_preview: &str,
        error_message: Option<&str>,
    ) {
        let now = Utc::now().timestamp();
        let in_clip: String = input_preview.chars().take(400).collect();
        let out_clip: String = output_preview.chars().take(600).collect();
        let err_clip: Option<String> = error_message.map(|s| s.chars().take(300).collect());

        let conn = self.conn.lock();
        let _ = conn.execute(
            "INSERT INTO ai_call_log
             (task, provider_name, model, status, latency_ms, prompt_tokens, completion_tokens, input_preview, output_preview, error_message, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                task.as_str(),
                provider_name,
                model,
                status,
                latency_ms as i64,
                prompt_tokens as i64,
                completion_tokens as i64,
                in_clip,
                out_clip,
                err_clip,
                now
            ],
        );
        // Keep bounded history
        let _ = conn.execute(
            "DELETE FROM ai_call_log WHERE id NOT IN (SELECT id FROM ai_call_log ORDER BY id DESC LIMIT ?1)",
            params![MAX_CALL_LOG_ROWS],
        );
    }

    pub fn list_call_logs(
        &self,
        task_filter: Option<AiTaskKind>,
        limit: usize,
    ) -> DomainResult<Vec<AiCallLogEntry>> {
        let lim = limit.clamp(1, 200) as i64;
        let conn = self.conn.lock();
        let mut out = Vec::new();
        if let Some(t) = task_filter {
            let mut stmt = conn
                .prepare(
                    "SELECT id, task, provider_name, model, status, latency_ms, prompt_tokens, completion_tokens,
                            input_preview, output_preview, error_message, created_at
                     FROM ai_call_log WHERE task = ?1 ORDER BY id DESC LIMIT ?2",
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![t.as_str(), lim], map_log_row)
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            for r in rows.flatten() {
                out.push(r);
            }
        } else {
            let mut stmt = conn
                .prepare(
                    "SELECT id, task, provider_name, model, status, latency_ms, prompt_tokens, completion_tokens,
                            input_preview, output_preview, error_message, created_at
                     FROM ai_call_log ORDER BY id DESC LIMIT ?1",
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map(params![lim], map_log_row)
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            for r in rows.flatten() {
                out.push(r);
            }
        }
        Ok(out)
    }

    /// Returns `(today_non_cache_calls, today_success, today_failed, today_cache_hits, prompt_tokens, completion_tokens)`.
    pub fn today_usage_summary(&self) -> (u32, u32, u32, u32, u64, u64) {
        let start_of_day = local_day_start_ts();
        let conn = self.conn.lock();
        let row: Result<(i64, i64, i64, i64, i64, i64), _> = conn.query_row(
            "SELECT
                COALESCE(SUM(CASE WHEN status IN ('ok', 'error', 'fallback') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'ok' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status IN ('error', 'fallback') THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status = 'cache_hit' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(prompt_tokens), 0),
                COALESCE(SUM(completion_tokens), 0)
             FROM ai_call_log WHERE created_at >= ?1",
            params![start_of_day],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        );
        match row {
            Ok((calls, ok, fail, hits, pt, ct)) => (
                calls.max(0) as u32,
                ok.max(0) as u32,
                fail.max(0) as u32,
                hits.max(0) as u32,
                pt.max(0) as u64,
                ct.max(0) as u64,
            ),
            Err(_) => (0, 0, 0, 0, 0, 0),
        }
    }
}

fn local_day_start_ts() -> i64 {
    let today = Local::now().date_naive();
    let naive = today.and_hms_opt(0, 0, 0).unwrap();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|dt| dt.timestamp())
        .unwrap_or_else(|| Utc::now().timestamp() - 86_400)
}

fn map_log_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<AiCallLogEntry> {
    let task_str: String = r.get(1)?;
    Ok(AiCallLogEntry {
        id: r.get(0)?,
        task: AiTaskKind::from_str(&task_str).unwrap_or(AiTaskKind::TitleParse),
        provider_name: r.get(2)?,
        model: r.get(3)?,
        status: r.get(4)?,
        latency_ms: r.get::<_, i64>(5)?.max(0) as u64,
        prompt_tokens: r.get::<_, i64>(6)?.max(0) as u32,
        completion_tokens: r.get::<_, i64>(7)?.max(0) as u32,
        input_preview: r.get(8)?,
        output_preview: r.get(9)?,
        error_message: r.get(10)?,
        created_at: r.get(11)?,
    })
}
