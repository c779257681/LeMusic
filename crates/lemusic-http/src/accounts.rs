use std::collections::HashMap;
use std::fs;
use std::num::NonZeroU32;
use std::path::Path;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::Utc;
use lemusic_domain::{DomainError, DomainResult, InviteCodeInfo, UserProfile, UserRole};
use parking_lot::Mutex;
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

const PBKDF2_ITERS: u32 = 100_000;
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;
const INVITE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const LOGIN_WINDOW_SECS: i64 = 300;
const LOGIN_MAX_FAILURES: usize = 10;

#[derive(Debug, Clone)]
pub struct UserRecord {
    pub profile: UserProfile,
    pub token_version: u32,
}

pub struct AccountStore {
    conn: Mutex<Connection>,
    rng: SystemRandom,
    login_failures: Mutex<HashMap<String, Vec<i64>>>,
}

impl AccountStore {
    pub fn open(db_path: &Path) -> DomainResult<Self> {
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
            rng: SystemRandom::new(),
            login_failures: Mutex::new(HashMap::new()),
        };
        store.migrate()?;
        Ok(store)
    }

    fn migrate(&self) -> DomainResult<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS users (
                id            TEXT PRIMARY KEY,
                username      TEXT NOT NULL UNIQUE COLLATE NOCASE,
                display_name  TEXT NOT NULL,
                password_hash TEXT NOT NULL,
                role          TEXT NOT NULL DEFAULT 'member',
                disabled      INTEGER NOT NULL DEFAULT 0,
                token_version INTEGER NOT NULL DEFAULT 1,
                created_at    INTEGER NOT NULL,
                last_login_at INTEGER
            );

            CREATE TABLE IF NOT EXISTS invite_codes (
                code          TEXT PRIMARY KEY,
                note          TEXT NOT NULL DEFAULT '',
                created_by    TEXT NOT NULL,
                created_at    INTEGER NOT NULL,
                expires_at    INTEGER,
                max_uses      INTEGER NOT NULL DEFAULT 1,
                used_count    INTEGER NOT NULL DEFAULT 0,
                revoked       INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS system_settings (
                key           TEXT PRIMARY KEY,
                value         TEXT NOT NULL,
                updated_at    INTEGER NOT NULL
            );
            "#,
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn count_users(&self) -> DomainResult<usize> {
        let conn = self.conn.lock();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(count.max(0) as usize)
    }

    /// Atomically creates the very first Admin account. Fails if any account already exists.
    pub fn setup_first_admin(
        &self,
        raw_username: &str,
        raw_display_name: Option<&str>,
        password: &str,
    ) -> DomainResult<UserRecord> {
        let username = validate_username(raw_username)?;
        let display_name = validate_display_name(raw_display_name, &username)?;
        validate_password(password)?;
        let pw_hash = self.hash_password(password)?;

        let mut conn = self.conn.lock();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let existing: i64 = tx
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if existing > 0 {
            return Err(DomainError::InvalidInput(
                "系统已完成初始化，请直接登录账号".into(),
            ));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp();
        tx.execute(
            "INSERT INTO users (id, username, display_name, password_hash, role, disabled, token_version, created_at, last_login_at)
             VALUES (?1, ?2, ?3, ?4, 'admin', 0, 1, ?5, ?5)",
            params![id, username, display_name, pw_hash, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        tx.commit().map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(UserRecord {
            profile: UserProfile {
                id,
                username,
                display_name,
                role: UserRole::Admin,
                created_at: now,
                last_login_at: Some(now),
                disabled: false,
            },
            token_version: 1,
        })
    }

    /// Registers a regular member account (requires a valid invite code unless `allow_open` is true).
    pub fn register_member(
        &self,
        raw_username: &str,
        raw_display_name: Option<&str>,
        password: &str,
        invite_code: Option<&str>,
        allow_open: bool,
    ) -> DomainResult<UserRecord> {
        let username = validate_username(raw_username)?;
        let display_name = validate_display_name(raw_display_name, &username)?;
        validate_password(password)?;
        let pw_hash = self.hash_password(password)?;

        let mut conn = self.conn.lock();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let total_users: i64 = tx
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if total_users == 0 {
            return Err(DomainError::InvalidInput(
                "尚未初始化管理员账号，请先完成首次管理员设置".into(),
            ));
        }

        let now = Utc::now().timestamp();
        let normalized_code = invite_code
            .map(|c| c.trim().to_ascii_uppercase())
            .filter(|c| !c.is_empty());

        if !allow_open {
            let Some(code) = normalized_code.as_deref() else {
                return Err(DomainError::InvalidInput("请输入管理员提供的邀请码".into()));
            };
            let row: Option<(Option<i64>, i64, i64, i64)> = tx
                .query_row(
                    "SELECT expires_at, max_uses, used_count, revoked FROM invite_codes WHERE code = ?1",
                    params![code],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional()
                .map_err(|e| DomainError::Storage(e.to_string()))?;

            let Some((expires_at, max_uses, used_count, revoked)) = row else {
                return Err(DomainError::InvalidInput("邀请码无效或不存在".into()));
            };
            if revoked != 0 {
                return Err(DomainError::InvalidInput("该邀请码已被管理员撤销".into()));
            }
            if let Some(exp) = expires_at {
                if now > exp {
                    return Err(DomainError::InvalidInput("该邀请码已过期".into()));
                }
            }
            if max_uses > 0 && used_count >= max_uses {
                return Err(DomainError::InvalidInput("该邀请码使用次数已用完".into()));
            }
            tx.execute(
                "UPDATE invite_codes SET used_count = used_count + 1 WHERE code = ?1",
                params![code],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        }

        let dup: Option<String> = tx
            .query_row(
                "SELECT id FROM users WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if dup.is_some() {
            return Err(DomainError::InvalidInput("该用户名已被占用，请更换".into()));
        }

        let id = Uuid::new_v4().to_string();
        tx.execute(
            "INSERT INTO users (id, username, display_name, password_hash, role, disabled, token_version, created_at, last_login_at)
             VALUES (?1, ?2, ?3, ?4, 'member', 0, 1, ?5, ?5)",
            params![id, username, display_name, pw_hash, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        tx.commit().map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(UserRecord {
            profile: UserProfile {
                id,
                username,
                display_name,
                role: UserRole::Member,
                created_at: now,
                last_login_at: Some(now),
                disabled: false,
            },
            token_version: 1,
        })
    }

    pub fn authenticate(&self, raw_username: &str, password: &str) -> DomainResult<UserRecord> {
        let username = raw_username.trim().to_ascii_lowercase();
        if username.is_empty() || password.is_empty() {
            return Err(DomainError::AuthRequired("请输入用户名和密码".into()));
        }

        let now = Utc::now().timestamp();
        {
            let mut map = self.login_failures.lock();
            let recent = map.entry(username.clone()).or_default();
            recent.retain(|ts| now - *ts <= LOGIN_WINDOW_SECS);
            if recent.len() >= LOGIN_MAX_FAILURES {
                return Err(DomainError::RateLimited {
                    code: 429,
                    message: "登录尝试过于频繁，请 5 分钟后再试".into(),
                });
            }
        }

        let conn = self.conn.lock();
        let row: Option<(String, String, String, String, String, i64, i64, i64, Option<i64>)> = conn
            .query_row(
                "SELECT id, username, display_name, password_hash, role, disabled, token_version, created_at, last_login_at
                 FROM users WHERE username = ?1",
                params![username],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let Some((id, uname, display_name, pw_hash, role_str, disabled, token_ver, created_at, _)) =
            row
        else {
            drop(conn);
            self.record_login_failure(&username, now);
            return Err(DomainError::AuthRequired("用户名或密码错误".into()));
        };

        if !verify_password(password, &pw_hash) {
            drop(conn);
            self.record_login_failure(&username, now);
            return Err(DomainError::AuthRequired("用户名或密码错误".into()));
        }

        if disabled != 0 {
            return Err(DomainError::AuthRequired("该账号已被管理员禁用".into()));
        }

        let _ = conn.execute(
            "UPDATE users SET last_login_at = ?1 WHERE id = ?2",
            params![now, id],
        );
        drop(conn);

        self.login_failures.lock().remove(&username);

        Ok(UserRecord {
            profile: UserProfile {
                id,
                username: uname,
                display_name,
                role: parse_role(&role_str),
                created_at,
                last_login_at: Some(now),
                disabled: false,
            },
            token_version: token_ver.max(1) as u32,
        })
    }

    fn record_login_failure(&self, username: &str, now: i64) {
        let mut map = self.login_failures.lock();
        let entry = map.entry(username.to_string()).or_default();
        entry.retain(|ts| now - *ts <= LOGIN_WINDOW_SECS);
        entry.push(now);
    }

    pub fn get_user_by_id(&self, user_id: &str) -> DomainResult<Option<UserRecord>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT id, username, display_name, role, disabled, token_version, created_at, last_login_at
                 FROM users WHERE id = ?1",
                params![user_id],
                |r| {
                    Ok(UserRecord {
                        profile: UserProfile {
                            id: r.get(0)?,
                            username: r.get(1)?,
                            display_name: r.get(2)?,
                            role: parse_role(&r.get::<_, String>(3)?),
                            disabled: r.get::<_, i64>(4)? != 0,
                            created_at: r.get(6)?,
                            last_login_at: r.get(7)?,
                        },
                        token_version: r.get::<_, i64>(5)?.max(1) as u32,
                    })
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(row)
    }

    pub fn list_users(&self) -> DomainResult<Vec<UserProfile>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT id, username, display_name, role, disabled, created_at, last_login_at
                 FROM users ORDER BY created_at ASC",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(UserProfile {
                    id: r.get(0)?,
                    username: r.get(1)?,
                    display_name: r.get(2)?,
                    role: parse_role(&r.get::<_, String>(3)?),
                    disabled: r.get::<_, i64>(4)? != 0,
                    created_at: r.get(5)?,
                    last_login_at: r.get(6)?,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn admin_create_user(
        &self,
        raw_username: &str,
        raw_display_name: Option<&str>,
        password: &str,
        role: UserRole,
    ) -> DomainResult<UserProfile> {
        let username = validate_username(raw_username)?;
        let display_name = validate_display_name(raw_display_name, &username)?;
        validate_password(password)?;
        let pw_hash = self.hash_password(password)?;

        let conn = self.conn.lock();
        let dup: Option<String> = conn
            .query_row(
                "SELECT id FROM users WHERE username = ?1",
                params![username],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if dup.is_some() {
            return Err(DomainError::InvalidInput("该用户名已存在".into()));
        }

        let id = Uuid::new_v4().to_string();
        let now = Utc::now().timestamp();
        conn.execute(
            "INSERT INTO users (id, username, display_name, password_hash, role, disabled, token_version, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 1, ?6)",
            params![id, username, display_name, pw_hash, role_to_str(role), now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(UserProfile {
            id,
            username,
            display_name,
            role,
            created_at: now,
            last_login_at: None,
            disabled: false,
        })
    }

    pub fn admin_update_user(
        &self,
        user_id: &str,
        display_name: Option<&str>,
        role: Option<UserRole>,
        disabled: Option<bool>,
        new_password: Option<&str>,
    ) -> DomainResult<UserProfile> {
        let pw_hash_opt = match new_password.filter(|s| !s.is_empty()) {
            Some(pw) => {
                validate_password(pw)?;
                Some(self.hash_password(pw)?)
            }
            None => None,
        };

        let mut conn = self.conn.lock();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let existing: Option<(String, String, String, i64, i64, i64, Option<i64>)> = tx
            .query_row(
                "SELECT username, display_name, role, disabled, token_version, created_at, last_login_at
                 FROM users WHERE id = ?1",
                params![user_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let Some((uname, cur_display, cur_role_str, cur_disabled, cur_tv, created_at, last_login)) =
            existing
        else {
            return Err(DomainError::NotFound("目标用户不存在".into()));
        };

        let cur_role = parse_role(&cur_role_str);
        let next_role = role.unwrap_or(cur_role);
        let next_disabled = disabled.unwrap_or(cur_disabled != 0);
        let next_display = match display_name {
            Some(d) => validate_display_name(Some(d), &uname)?,
            None => cur_display,
        };

        // Ensure at least one active admin always remains
        if cur_role == UserRole::Admin
            && cur_disabled == 0
            && (next_role != UserRole::Admin || next_disabled)
        {
            let active_admins: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled = 0",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            if active_admins <= 1 {
                return Err(DomainError::InvalidInput(
                    "系统至少需要保留一名可用管理员".into(),
                ));
            }
        }

        let bump_token = pw_hash_opt.is_some() || next_disabled;
        let next_tv = if bump_token { cur_tv + 1 } else { cur_tv };

        if let Some(new_hash) = pw_hash_opt {
            tx.execute(
                "UPDATE users SET display_name = ?1, role = ?2, disabled = ?3, password_hash = ?4, token_version = ?5 WHERE id = ?6",
                params![
                    next_display,
                    role_to_str(next_role),
                    if next_disabled { 1 } else { 0 },
                    new_hash,
                    next_tv,
                    user_id
                ],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        } else {
            tx.execute(
                "UPDATE users SET display_name = ?1, role = ?2, disabled = ?3, token_version = ?4 WHERE id = ?5",
                params![
                    next_display,
                    role_to_str(next_role),
                    if next_disabled { 1 } else { 0 },
                    next_tv,
                    user_id
                ],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        }

        tx.commit().map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(UserProfile {
            id: user_id.to_string(),
            username: uname,
            display_name: next_display,
            role: next_role,
            created_at,
            last_login_at: last_login,
            disabled: next_disabled,
        })
    }

    pub fn admin_delete_user(&self, acting_admin_id: &str, target_user_id: &str) -> DomainResult<()> {
        if acting_admin_id == target_user_id {
            return Err(DomainError::InvalidInput("不能删除当前登录的管理员自己".into()));
        }
        let mut conn = self.conn.lock();
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let target: Option<(String, i64)> = tx
            .query_row(
                "SELECT role, disabled FROM users WHERE id = ?1",
                params![target_user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let Some((role_str, disabled)) = target else {
            return Err(DomainError::NotFound("目标用户不存在".into()));
        };

        if parse_role(&role_str) == UserRole::Admin && disabled == 0 {
            let active_admins: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM users WHERE role = 'admin' AND disabled = 0",
                    [],
                    |r| r.get(0),
                )
                .map_err(|e| DomainError::Storage(e.to_string()))?;
            if active_admins <= 1 {
                return Err(DomainError::InvalidInput(
                    "系统至少需要保留一名可用管理员".into(),
                ));
            }
        }

        tx.execute("DELETE FROM users WHERE id = ?1", params![target_user_id])
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        tx.commit().map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    pub fn change_own_password(
        &self,
        user_id: &str,
        current_password: &str,
        new_password: &str,
    ) -> DomainResult<u32> {
        validate_password(new_password)?;
        let new_hash = self.hash_password(new_password)?;

        let conn = self.conn.lock();
        let row: Option<(String, i64)> = conn
            .query_row(
                "SELECT password_hash, token_version FROM users WHERE id = ?1",
                params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        let Some((cur_hash, cur_tv)) = row else {
            return Err(DomainError::NotFound("账号不存在".into()));
        };
        if !verify_password(current_password, &cur_hash) {
            return Err(DomainError::InvalidInput("当前密码不正确".into()));
        }

        let next_tv = (cur_tv.max(1) + 1) as u32;
        conn.execute(
            "UPDATE users SET password_hash = ?1, token_version = ?2 WHERE id = ?3",
            params![new_hash, next_tv as i64, user_id],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(next_tv)
    }

    pub fn create_invite(
        &self,
        created_by: &str,
        note: &str,
        max_uses: u32,
        expires_in_hours: Option<u64>,
    ) -> DomainResult<InviteCodeInfo> {
        let code = self.generate_invite_code()?;
        let now = Utc::now().timestamp();
        let expires_at = expires_in_hours
            .filter(|&h| h > 0)
            .map(|h| now + (h.min(24 * 365 * 5) as i64) * 3600);
        let clean_note = note.trim().chars().take(80).collect::<String>();

        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO invite_codes (code, note, created_by, created_at, expires_at, max_uses, used_count, revoked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0)",
            params![code, clean_note, created_by, now, expires_at, max_uses as i64],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;

        Ok(InviteCodeInfo {
            code,
            note: clean_note,
            created_by: created_by.to_string(),
            created_at: now,
            expires_at,
            max_uses,
            used_count: 0,
            revoked: false,
        })
    }

    pub fn list_invites(&self) -> DomainResult<Vec<InviteCodeInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare(
                "SELECT code, note, created_by, created_at, expires_at, max_uses, used_count, revoked
                 FROM invite_codes ORDER BY created_at DESC LIMIT 100",
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        let rows = stmt
            .query_map([], |r| {
                Ok(InviteCodeInfo {
                    code: r.get(0)?,
                    note: r.get(1)?,
                    created_by: r.get(2)?,
                    created_at: r.get(3)?,
                    expires_at: r.get(4)?,
                    max_uses: r.get::<_, i64>(5)?.max(0) as u32,
                    used_count: r.get::<_, i64>(6)?.max(0) as u32,
                    revoked: r.get::<_, i64>(7)? != 0,
                })
            })
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn revoke_invite(&self, code: &str) -> DomainResult<()> {
        let normalized = code.trim().to_ascii_uppercase();
        let conn = self.conn.lock();
        let affected = conn
            .execute(
                "UPDATE invite_codes SET revoked = 1 WHERE code = ?1",
                params![normalized],
            )
            .map_err(|e| DomainError::Storage(e.to_string()))?;
        if affected == 0 {
            return Err(DomainError::NotFound("邀请码不存在".into()));
        }
        Ok(())
    }

    pub fn get_system_setting(&self, key: &str) -> DomainResult<Option<String>> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT value FROM system_settings WHERE key = ?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| DomainError::Storage(e.to_string()))
    }

    pub fn set_system_setting(&self, key: &str, value: &str) -> DomainResult<()> {
        let now = Utc::now().timestamp();
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO system_settings (key, value, updated_at) VALUES (?1, ?2, ?3)",
            params![key, value, now],
        )
        .map_err(|e| DomainError::Storage(e.to_string()))?;
        Ok(())
    }

    fn hash_password(&self, password: &str) -> DomainResult<String> {
        let mut salt = [0u8; SALT_LEN];
        self.rng
            .fill(&mut salt)
            .map_err(|_| DomainError::Storage("生成密码随机盐失败".into()))?;
        let mut derived = [0u8; HASH_LEN];
        let iters = NonZeroU32::new(PBKDF2_ITERS).unwrap();
        pbkdf2::derive(
            pbkdf2::PBKDF2_HMAC_SHA256,
            iters,
            &salt,
            password.as_bytes(),
            &mut derived,
        );
        Ok(format!(
            "pbkdf2_sha256${PBKDF2_ITERS}${}${}",
            URL_SAFE_NO_PAD.encode(salt),
            URL_SAFE_NO_PAD.encode(derived)
        ))
    }

    fn generate_invite_code(&self) -> DomainResult<String> {
        let mut raw = [0u8; 8];
        self.rng
            .fill(&mut raw)
            .map_err(|_| DomainError::Storage("生成邀请码随机数失败".into()))?;
        let chars: Vec<char> = raw
            .iter()
            .map(|b| INVITE_ALPHABET[(*b as usize) % INVITE_ALPHABET.len()] as char)
            .collect();
        Ok(format!(
            "LM-{}-{}",
            chars[0..4].iter().collect::<String>(),
            chars[4..8].iter().collect::<String>()
        ))
    }
}

fn verify_password(password: &str, encoded: &str) -> bool {
    let parts: Vec<&str> = encoded.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2_sha256" {
        return false;
    }
    let Ok(iters_raw) = parts[1].parse::<u32>() else {
        return false;
    };
    let Some(iters) = NonZeroU32::new(iters_raw) else {
        return false;
    };
    let Ok(salt) = URL_SAFE_NO_PAD.decode(parts[2]) else {
        return false;
    };
    let Ok(expected) = URL_SAFE_NO_PAD.decode(parts[3]) else {
        return false;
    };
    pbkdf2::verify(
        pbkdf2::PBKDF2_HMAC_SHA256,
        iters,
        &salt,
        password.as_bytes(),
        &expected,
    )
    .is_ok()
}

fn validate_username(raw: &str) -> DomainResult<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.len() < 2 || trimmed.len() > 32 {
        return Err(DomainError::InvalidInput(
            "用户名长度需为 2～32 个字符".into(),
        ));
    }
    if trimmed.starts_with('.') || trimmed.ends_with('.') {
        return Err(DomainError::InvalidInput("用户名不能以点号开头或结尾".into()));
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
    {
        return Err(DomainError::InvalidInput(
            "用户名仅支持英文字母、数字、下划线(_)、短横线(-)和点(.)".into(),
        ));
    }
    Ok(trimmed)
}

fn validate_display_name(raw: Option<&str>, fallback: &str) -> DomainResult<String> {
    let trimmed = raw.map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or(fallback);
    if trimmed.chars().count() > 40 {
        return Err(DomainError::InvalidInput("昵称不能超过 40 个字符".into()));
    }
    Ok(trimmed.to_string())
}

fn validate_password(password: &str) -> DomainResult<()> {
    if password.len() < 6 {
        return Err(DomainError::InvalidInput("密码长度至少需要 6 位".into()));
    }
    if password.len() > 128 {
        return Err(DomainError::InvalidInput("密码长度不能超过 128 位".into()));
    }
    Ok(())
}

fn parse_role(raw: &str) -> UserRole {
    if raw.eq_ignore_ascii_case("admin") {
        UserRole::Admin
    } else {
        UserRole::Member
    }
}

fn role_to_str(role: UserRole) -> &'static str {
    match role {
        UserRole::Admin => "admin",
        UserRole::Member => "member",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db() -> (std::path::PathBuf, AccountStore) {
        let dir = std::env::temp_dir().join(format!(
            "lemusic-acct-test-{}",
            Uuid::new_v4().simple()
        ));
        let store = AccountStore::open(&dir.join("accounts.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn setup_invite_register_login_and_admin_guards() {
        let (dir, store) = temp_db();
        assert_eq!(store.count_users().unwrap(), 0);

        let admin = store
            .setup_first_admin("AdminUser", Some("站长"), "secret123")
            .unwrap();
        assert_eq!(admin.profile.username, "adminuser");
        assert_eq!(admin.profile.role, UserRole::Admin);

        // Cannot setup second admin via setup endpoint
        assert!(store
            .setup_first_admin("second", None, "secret123")
            .is_err());

        // Registration blocked without invite when invite_only
        assert!(store
            .register_member("alice", Some("爱丽丝"), "alicepass", None, false)
            .is_err());

        // Create single-use invite
        let invite = store
            .create_invite(&admin.profile.username, "朋友", 1, Some(24))
            .unwrap();
        assert!(invite.code.starts_with("LM-"));

        // Register alice with invite succeeds
        let alice = store
            .register_member(
                "alice",
                Some("爱丽丝"),
                "alicepass",
                Some(&invite.code),
                false,
            )
            .unwrap();
        assert_eq!(alice.profile.role, UserRole::Member);

        // Reusing exhausted single-use invite fails
        assert!(store
            .register_member("bob", None, "bobpass1", Some(&invite.code), false)
            .is_err());

        // Authenticate works case-insensitively on username
        let authed = store.authenticate("ALICE", "alicepass").unwrap();
        assert_eq!(authed.profile.id, alice.profile.id);
        assert!(store.authenticate("alice", "wrongpass").is_err());

        // Cannot disable last active admin
        assert!(store
            .admin_update_user(&admin.profile.id, None, None, Some(true), None)
            .is_err());

        // Password change bumps token version
        let next_tv = store
            .change_own_password(&alice.profile.id, "alicepass", "newpass99")
            .unwrap();
        assert_eq!(next_tv, 2);
        assert!(store.authenticate("alice", "newpass99").is_ok());

        let _ = fs::remove_dir_all(&dir);
    }
}
