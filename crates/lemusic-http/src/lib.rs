pub mod accounts;
pub mod auth;
pub mod range;
pub mod tenant;
pub mod ws;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use http::header::{CACHE_CONTROL, CONTENT_TYPE, SET_COOKIE};
use http::{Method, Request, Response, StatusCode};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use lemusic_ai::AiService;
use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AdminSystemConfig, AdminSystemConfigPatch, AiGlobalConfig, AiPlaygroundRequest,
    AiProviderTestRequest, AiProviderUpsert, AiTaskKind, AiTaskRoutePatch, AppCommand,
    BiliCredentials, DomainError, PinSourceRequest, PlaybackReport, QualityTier,
    ResolveSourceRequest, SearchMode, SearchRequest, SearchScope, SearchSort, SearchVersionFilter,
    ServerHealth, Track, UserProfile, UserRole,
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::auth::{check_csrf, SessionAuth};
use crate::range::{empty_body, full_body, serve_audio_file_range, HttpBody};
pub use crate::tenant::{MultiUserRuntime, RegistrationMode};

#[derive(Debug, Clone)]
pub struct HttpServerConfig {
    pub bind_addr: String,
    pub dist_dir: Option<PathBuf>,
    pub access_password: Option<String>,
    pub mode: String, // "server" | "desktop-host"
    pub remote_control_enabled: bool,
}

impl Default for HttpServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:8080".to_string(),
            dist_dir: None,
            access_password: None,
            mode: "server".to_string(),
            remote_control_enabled: false,
        }
    }
}

pub struct HttpServerHandle {
    pub local_addr: SocketAddr,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

impl HttpServerHandle {
    pub fn shutdown(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for HttpServerHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

enum CoreBackend {
    Single(Arc<LeMusicCore>),
    Multi(Arc<MultiUserRuntime>),
}

struct GatewayState {
    backend: CoreBackend,
    config: HttpServerConfig,
    auth: SessionAuth,
    dist_canonical: Option<PathBuf>,
}

/// Start the reusable Rust HTTP + WebSocket + 206 Range gateway in single-core mode.
/// Used by Desktop LAN Companion (`apps/desktop-tauri`) and legacy single-password deployments.
pub async fn start_server(
    core: Arc<LeMusicCore>,
    config: HttpServerConfig,
) -> Result<HttpServerHandle, std::io::Error> {
    let auth = SessionAuth::new(config.access_password.clone());
    start_gateway(CoreBackend::Single(core), auth, config).await
}

/// Start the gateway in multi-user account mode with isolated per-user DBs & shared audio disk cache.
pub async fn start_multi_user_server(
    runtime: Arc<MultiUserRuntime>,
    config: HttpServerConfig,
) -> Result<HttpServerHandle, std::io::Error> {
    let auth = SessionAuth::new_for_accounts(
        runtime.master_key_bytes(),
        config.access_password.clone(),
    );
    start_gateway(CoreBackend::Multi(runtime), auth, config).await
}

async fn start_gateway(
    backend: CoreBackend,
    auth: SessionAuth,
    config: HttpServerConfig,
) -> Result<HttpServerHandle, std::io::Error> {
    let listener = TcpListener::bind(&config.bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let dist_canonical = config
        .dist_dir
        .as_ref()
        .and_then(|d| std::fs::canonicalize(d).ok());

    let state = Arc::new(GatewayState {
        backend,
        auth,
        config,
        dist_canonical,
    });

    let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut shutdown_rx => {
                    tracing::info!("LeMusic HTTP gateway shutting down");
                    break;
                }
                accept_res = listener.accept() => {
                    let Ok((stream, _remote)) = accept_res else {
                        continue;
                    };
                    let io = TokioIo::new(stream);
                    let st = Arc::clone(&state);
                    tokio::spawn(async move {
                        let service = service_fn(move |req| {
                            let st_inner = Arc::clone(&st);
                            async move { Ok::<_, std::convert::Infallible>(handle_request(req, st_inner).await) }
                        });
                        let conn = http1::Builder::new()
                            .serve_connection(io, service)
                            .with_upgrades();
                        if let Err(e) = conn.await {
                            tracing::debug!("HTTP connection ended: {e}");
                        }
                    });
                }
            }
        }
    });

    Ok(HttpServerHandle {
        local_addr,
        shutdown_tx: Some(shutdown_tx),
    })
}

fn json_response(status: StatusCode, body: &impl serde::Serialize) -> Response<HttpBody> {
    let bytes = serde_json::to_vec(body).unwrap_or_else(|_| b"{}".to_vec());
    with_security_headers(
        Response::builder()
            .status(status)
            .header(CONTENT_TYPE, "application/json; charset=utf-8")
            .header(CACHE_CONTROL, "no-store")
            .body(full_body(bytes))
            .unwrap(),
    )
}

fn error_response(status: StatusCode, message: impl Into<String>) -> Response<HttpBody> {
    json_response(
        status,
        &json!({
            "code": status.as_u16(),
            "message": message.into()
        }),
    )
}

fn domain_err_response(err: DomainError) -> Response<HttpBody> {
    let status = match err {
        DomainError::InvalidInput(_) => StatusCode::BAD_REQUEST,
        DomainError::NotFound(_) => StatusCode::NOT_FOUND,
        DomainError::AuthRequired(_) => StatusCode::UNAUTHORIZED,
        DomainError::RateLimited { .. } => StatusCode::TOO_MANY_REQUESTS,
        DomainError::Network(_) => StatusCode::BAD_GATEWAY,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    };
    error_response(status, err.to_string())
}

fn with_security_headers(mut resp: Response<HttpBody>) -> Response<HttpBody> {
    let h = resp.headers_mut();
    h.entry("x-content-type-options")
        .or_insert_with(|| http::HeaderValue::from_static("nosniff"));
    h.entry("referrer-policy")
        .or_insert_with(|| http::HeaderValue::from_static("no-referrer"));
    h.entry("x-frame-options")
        .or_insert_with(|| http::HeaderValue::from_static("SAMEORIGIN"));
    resp
}

fn parse_query(raw_query: Option<&str>) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(q) = raw_query else {
        return map;
    };
    for pair in q.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let dk = percent_decode_str(&k.replace('+', " "))
            .decode_utf8_lossy()
            .to_string();
        let dv = percent_decode_str(&v.replace('+', " "))
            .decode_utf8_lossy()
            .to_string();
        map.insert(dk, dv);
    }
    map
}

async fn read_json_body<T: for<'de> Deserialize<'de>>(
    req: Request<Incoming>,
    max_bytes: usize,
) -> Result<T, Response<HttpBody>> {
    let collected = req
        .into_body()
        .collect()
        .await
        .map_err(|e| error_response(StatusCode::BAD_REQUEST, format!("读取请求体失败: {e}")))?;
    let bytes = collected.to_bytes();
    if bytes.len() > max_bytes {
        return Err(error_response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "请求体体积超限",
        ));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| error_response(StatusCode::BAD_REQUEST, format!("JSON 格式错误: {e}")))
}

#[derive(Deserialize)]
struct LoginReq {
    password: String,
}

#[derive(Deserialize)]
struct AccountSetupReq {
    username: String,
    #[serde(default)]
    display_name: Option<String>,
    password: String,
    #[serde(default)]
    setup_password: Option<String>,
}

#[derive(Deserialize)]
struct AccountLoginReq {
    username: String,
    password: String,
}

#[derive(Deserialize)]
struct AccountRegisterReq {
    username: String,
    #[serde(default)]
    display_name: Option<String>,
    password: String,
    #[serde(default)]
    invite_code: Option<String>,
}

#[derive(Deserialize)]
struct ChangePasswordReq {
    current_password: String,
    new_password: String,
}

#[derive(Deserialize)]
struct AdminCreateUserReq {
    username: String,
    #[serde(default)]
    display_name: Option<String>,
    password: String,
    #[serde(default = "default_member_role")]
    role: UserRole,
}

#[derive(Deserialize)]
struct AdminUpdateUserReq {
    #[serde(default)]
    display_name: Option<String>,
    #[serde(default)]
    role: Option<UserRole>,
    #[serde(default)]
    disabled: Option<bool>,
    #[serde(default)]
    new_password: Option<String>,
}

#[derive(Deserialize)]
struct CreateInviteReq {
    #[serde(default)]
    note: String,
    #[serde(default = "default_invite_max_uses")]
    max_uses: u32,
    #[serde(default)]
    expires_in_hours: Option<u64>,
}

fn default_member_role() -> UserRole {
    UserRole::Member
}

fn default_invite_max_uses() -> u32 {
    1
}

#[derive(Deserialize)]
struct SyncCredentialsReq {
    credentials: Option<BiliCredentials>,
}

#[derive(Deserialize)]
struct QrPollReq {
    qrcode_key: String,
}

#[derive(Deserialize)]
struct PrepareTrackReq {
    track: Track,
    #[serde(default)]
    quality_override: Option<QualityTier>,
    #[serde(default = "default_true")]
    allow_flac: bool,
}

#[derive(Deserialize)]
struct FmNextReq {
    #[serde(default = "default_fm_count")]
    count: usize,
    #[serde(default)]
    seed_bvid: Option<String>,
    #[serde(default)]
    exclude_ids: Vec<String>,
}

fn default_true() -> bool {
    true
}

fn default_fm_count() -> usize {
    5
}

fn is_local_playback_command(cmd: &AppCommand) -> bool {
    matches!(
        cmd,
        AppCommand::PlayTrack { .. }
            | AppCommand::PlayQueueIndex { .. }
            | AppCommand::TogglePlayPause
            | AppCommand::Pause
            | AppCommand::Resume
            | AppCommand::Stop
            | AppCommand::NextTrack
            | AppCommand::PrevTrack
            | AppCommand::Seek { .. }
            | AppCommand::SetVolume { .. }
            | AppCommand::SetSpeed { .. }
            | AppCommand::SetRepeatMode { .. }
            | AppCommand::SetQualityOverride { .. }
            | AppCommand::SetEq { .. }
            | AppCommand::EnqueueNext { .. }
            | AppCommand::RemoveFromQueue { .. }
            | AppCommand::ClearQueue
            | AppCommand::PlaySearchResult { .. }
            | AppCommand::StartPrivateFm
    )
}

fn resolve_current_account(
    state: &GatewayState,
    headers: &http::HeaderMap,
    query_token: Option<&str>,
) -> Option<UserProfile> {
    let CoreBackend::Multi(ref rt) = state.backend else {
        return None;
    };
    let tok = state.auth.extract_token(headers, query_token)?;
    let (user_id, token_ver) = state.auth.verify_account_token(&tok)?;
    let rec = rt.accounts().get_user_by_id(&user_id).ok().flatten()?;
    if rec.profile.disabled || rec.token_version != token_ver {
        return None;
    }
    Some(rec.profile)
}

fn with_session_cookie(mut resp: Response<HttpBody>, cookie: String) -> Response<HttpBody> {
    if let Ok(hv) = http::HeaderValue::from_str(&cookie) {
        resp.headers_mut().append(SET_COOKIE, hv);
    }
    resp
}

async fn handle_request(req: Request<Incoming>, state: Arc<GatewayState>) -> Response<HttpBody> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = parse_query(req.uri().query());

    // 1. Public health probes
    if path == "/healthz" && (method == Method::GET || method == Method::HEAD) {
        return json_response(StatusCode::OK, &json!({ "ok": true }));
    }

    if path == "/api/v1/health" && method == Method::GET {
        let query_token = query.get("token").map(|s| s.as_str());
        let health = match &state.backend {
            CoreBackend::Single(c) => {
                let authenticated = state
                    .auth
                    .is_request_authenticated(req.headers(), query_token);
                let ai_enabled = c.ai_service().map(|a| a.is_enabled()).unwrap_or(false);
                ServerHealth {
                    ok: true,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    mode: state.config.mode.clone(),
                    remote_control_enabled: state.config.remote_control_enabled,
                    auth_required: state.auth.is_required(),
                    authenticated,
                    auth_mode: if state.auth.is_required() {
                        "password".to_string()
                    } else {
                        "none".to_string()
                    },
                    needs_setup: false,
                    setup_requires_password: false,
                    registration_mode: "closed".to_string(),
                    current_user: None,
                    ai_enabled,
                    site_notice: None,
                }
            }
            CoreBackend::Multi(rt) => {
                let current_user = resolve_current_account(&state, req.headers(), query_token);
                let needs_setup = rt.accounts().count_users().unwrap_or(0) == 0;
                let notice = rt.site_notice();
                ServerHealth {
                    ok: true,
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    mode: state.config.mode.clone(),
                    remote_control_enabled: state.config.remote_control_enabled,
                    auth_required: true,
                    authenticated: current_user.is_some(),
                    auth_mode: "accounts".to_string(),
                    needs_setup,
                    setup_requires_password: state.auth.requires_setup_password(),
                    registration_mode: rt.registration_mode().as_str().to_string(),
                    current_user,
                    ai_enabled: rt.ai().is_enabled(),
                    site_notice: (!notice.is_empty()).then_some(notice),
                }
            }
        };
        return json_response(StatusCode::OK, &health);
    }

    // 2. Non-API static SPA & PWA assets
    if !path.starts_with("/api/") {
        if method != Method::GET && method != Method::HEAD {
            return error_response(StatusCode::METHOD_NOT_ALLOWED, "方法不支持");
        }
        return serve_static_asset(&state, &path, &method).await;
    }

    // 3. Public Session / Account Auth Endpoints
    if path == "/api/v1/session/logout" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        return with_session_cookie(
            json_response(StatusCode::OK, &json!({ "authenticated": false })),
            SessionAuth::make_clear_cookie(),
        );
    }

    if path == "/api/v1/session/login" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        if state.auth.is_account_mode() {
            return error_response(
                StatusCode::BAD_REQUEST,
                "当前服务端已开启多账户模式，请使用用户名和密码登录",
            );
        }
        let body: LoginReq = match read_json_body(req, 4096).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        if !state.auth.verify_password(&body.password) {
            return error_response(StatusCode::UNAUTHORIZED, "访问口令错误");
        }
        let token = state.auth.issue_token();
        return with_session_cookie(
            json_response(StatusCode::OK, &json!({ "authenticated": true })),
            state.auth.make_set_cookie(&token),
        );
    }

    if path == "/api/v1/accounts/setup" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        let CoreBackend::Multi(ref rt) = state.backend else {
            return error_response(StatusCode::BAD_REQUEST, "当前模式不支持多用户账号初始化");
        };
        let body: AccountSetupReq = match read_json_body(req, 8192).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        if state.auth.requires_setup_password() {
            let candidate = body.setup_password.as_deref().unwrap_or("");
            if !state.auth.verify_password(candidate) {
                return error_response(StatusCode::UNAUTHORIZED, "管理员部署口令不正确");
            }
        }
        let rec = match rt.accounts().setup_first_admin(
            &body.username,
            body.display_name.as_deref(),
            &body.password,
        ) {
            Ok(r) => r,
            Err(e) => return domain_err_response(e),
        };
        rt.migrate_legacy_data_to_admin(&rec.profile.id);
        let _ = rt.get_or_load_core(&rec.profile.id);
        let token = state
            .auth
            .issue_account_token(&rec.profile.id, rec.token_version);
        return with_session_cookie(
            json_response(
                StatusCode::OK,
                &json!({ "authenticated": true, "user": rec.profile, "token": token }),
            ),
            state.auth.make_set_cookie(&token),
        );
    }

    if path == "/api/v1/accounts/login" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        let CoreBackend::Multi(ref rt) = state.backend else {
            return error_response(StatusCode::BAD_REQUEST, "当前模式未开启多账户登录");
        };
        let body: AccountLoginReq = match read_json_body(req, 8192).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        let rec = match rt.accounts().authenticate(&body.username, &body.password) {
            Ok(r) => r,
            Err(e) => return domain_err_response(e),
        };
        let _ = rt.get_or_load_core(&rec.profile.id);
        let token = state
            .auth
            .issue_account_token(&rec.profile.id, rec.token_version);
        return with_session_cookie(
            json_response(
                StatusCode::OK,
                &json!({ "authenticated": true, "user": rec.profile, "token": token }),
            ),
            state.auth.make_set_cookie(&token),
        );
    }

    if path == "/api/v1/accounts/register" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        let CoreBackend::Multi(ref rt) = state.backend else {
            return error_response(StatusCode::BAD_REQUEST, "当前模式未开启多账户注册");
        };
        if rt.registration_mode() == RegistrationMode::Closed {
            return error_response(StatusCode::FORBIDDEN, "管理员已关闭自助注册，请联系管理员创建账号");
        }
        let body: AccountRegisterReq = match read_json_body(req, 8192).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        let rec = match rt.accounts().register_member(
            &body.username,
            body.display_name.as_deref(),
            &body.password,
            body.invite_code.as_deref(),
            rt.registration_mode() == RegistrationMode::Open,
        ) {
            Ok(r) => r,
            Err(e) => return domain_err_response(e),
        };
        let _ = rt.get_or_load_core(&rec.profile.id);
        let token = state
            .auth
            .issue_account_token(&rec.profile.id, rec.token_version);
        return with_session_cookie(
            json_response(
                StatusCode::OK,
                &json!({ "authenticated": true, "user": rec.profile, "token": token }),
            ),
            state.auth.make_set_cookie(&token),
        );
    }

    // 4. Enforce session authentication and resolve isolated LeMusicCore for this caller
    let query_token = query.get("token").map(|s| s.as_str());
    let (core, current_user): (Arc<LeMusicCore>, Option<UserProfile>) = match &state.backend {
        CoreBackend::Single(c) => {
            if !state.auth.is_request_authenticated(req.headers(), query_token) {
                return error_response(StatusCode::UNAUTHORIZED, "需要验证访问口令");
            }
            (Arc::clone(c), None)
        }
        CoreBackend::Multi(rt) => {
            let Some(user) = resolve_current_account(&state, req.headers(), query_token) else {
                return error_response(StatusCode::UNAUTHORIZED, "请先登录账号");
            };
            match rt.get_or_load_core(&user.id) {
                Ok(c) => (c, Some(user)),
                Err(e) => return domain_err_response(e),
            }
        }
    };

    // 5. Enforce CSRF guard on state-changing API routes
    let is_read = method == Method::GET || method == Method::HEAD;
    if !is_read && !check_csrf(req.headers()) {
        return error_response(StatusCode::FORBIDDEN, "缺少安全校验头或禁止跨站写入");
    }

    // 6. WebSocket CoreEvent stream (strictly scoped to the authenticated user's core!)
    if path == "/api/v1/ws" && method == Method::GET {
        let want_remote = query
            .get("remote")
            .map(|v| v == "1" || v == "true")
            .unwrap_or(false)
            && state.config.remote_control_enabled;
        return ws::handle_ws_upgrade(req, core, want_remote);
    }

    // 7. REST API Routing
    let route = path.strip_prefix("/api/v1").unwrap_or("");

    // 7a. Account Self-Service & Admin Management Routes (multi-user mode)
    if let CoreBackend::Multi(ref rt) = state.backend {
        if let Some(ref user) = current_user {
            if route == "/accounts/me" && method == Method::GET {
                return json_response(StatusCode::OK, user);
            }
            if route == "/accounts/password" && method == Method::POST {
                let body: ChangePasswordReq = match read_json_body(req, 4096).await {
                    Ok(v) => v,
                    Err(r) => return r,
                };
                return match rt.accounts().change_own_password(
                    &user.id,
                    &body.current_password,
                    &body.new_password,
                ) {
                    Ok(next_tv) => {
                        let token = state.auth.issue_account_token(&user.id, next_tv);
                        with_session_cookie(
                            json_response(StatusCode::OK, &json!({ "ok": true, "token": token })),
                            state.auth.make_set_cookie(&token),
                        )
                    }
                    Err(e) => domain_err_response(e),
                };
            }
            if route.starts_with("/admin/") {
                if user.role != UserRole::Admin {
                    return error_response(StatusCode::FORBIDDEN, "需要管理员权限");
                }
                return handle_admin_route(method, route, &query, req, rt, user).await;
            }
        }
    } else if route.starts_with("/admin/") {
        return handle_single_admin_route(method, route, &query, req, &core, &state).await;
    }

    match (method.clone(), route) {
        // ---- Bilibili Auth ----
        (Method::GET, "/auth/state") => json_response(StatusCode::OK, &core.get_auth_state()),
        (Method::POST, "/auth/qr/start") => match core.start_qr_login().await {
            Ok(session) => json_response(StatusCode::OK, &session),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/auth/qr/poll") => {
            let body: QrPollReq = match read_json_body(req, 4096).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.poll_qr_login(&body.qrcode_key).await {
                Ok(res) => json_response(StatusCode::OK, &res),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/auth/logout") => match core.execute(AppCommand::LogoutBili).await {
            Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/auth/credentials/sync") => match core.export_bili_credentials().await {
            Ok(credentials) => json_response(StatusCode::OK, &json!({ "credentials": credentials })),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/auth/credentials/sync") => {
            let body: SyncCredentialsReq = match read_json_body(req, 16 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.import_bili_credentials(body.credentials).await {
                Ok(auth) => json_response(StatusCode::OK, &json!({ "auth": auth })),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Discovery & Recommendations ----
        (Method::GET, "/search") => {
            let q = query.get("q").cloned().unwrap_or_default();
            if q.trim().is_empty() || q.len() > 240 {
                return error_response(StatusCode::BAD_REQUEST, "请提供有效的搜索关键词或链接");
            }
            let mode = query.get("mode").and_then(|v| match v.as_str() {
                "music_catalog" => Some(SearchMode::MusicCatalog),
                "bili_direct" => Some(SearchMode::BiliDirect),
                _ => None,
            });
            let scope = if let Some(s) = query.get("scope") {
                match s.as_str() {
                    "music_zone" => SearchScope::MusicZone,
                    "all_zones" => SearchScope::AllZones,
                    "local" => SearchScope::Local,
                    _ => SearchScope::All,
                }
            } else if let Some(mo) = query.get("music_only") {
                if mo == "false" || mo == "0" {
                    SearchScope::AllZones
                } else {
                    SearchScope::MusicZone
                }
            } else {
                SearchScope::All
            };
            let tid = query.get("tid").and_then(|v| v.parse::<u32>().ok());
            let sort = match query
                .get("sort")
                .or_else(|| query.get("order"))
                .map(|s| s.as_str())
                .unwrap_or("smart")
            {
                "play_count" | "click" => SearchSort::PlayCount,
                "latest" | "pubdate" => SearchSort::Latest,
                "favorites" | "stow" => SearchSort::Favorites,
                _ => SearchSort::Smart,
            };
            let version = match query.get("version").map(|s| s.as_str()).unwrap_or("all") {
                "original_only" => SearchVersionFilter::OriginalOnly,
                "live" => SearchVersionFilter::Live,
                "cover" => SearchVersionFilter::Cover,
                "instrumental" => SearchVersionFilter::Instrumental,
                _ => SearchVersionFilter::All,
            };
            let page = query
                .get("page")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 50);
            let page_size = query
                .get("page_size")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(20)
                .clamp(1, 50);

            let req_obj = SearchRequest {
                query: q,
                mode,
                scope,
                tid,
                sort,
                version,
                page,
                page_size,
            };
            let legacy_flat = query
                .get("legacy")
                .map(|v| v == "1" || v == "true")
                .unwrap_or(false);
            match core.search(req_obj).await {
                Ok(resp) => {
                    if legacy_flat {
                        let tracks: Vec<Track> = resp.items.into_iter().map(|i| i.track).collect();
                        json_response(StatusCode::OK, &tracks)
                    } else {
                        json_response(StatusCode::OK, &resp)
                    }
                }
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/search/suggest") => {
            let q = query.get("q").cloned().unwrap_or_default();
            if q.trim().is_empty() || q.len() > 120 {
                return json_response(StatusCode::OK, &Vec::<serde_json::Value>::new());
            }
            match core.search_suggest(&q).await {
                Ok(list) => json_response(StatusCode::OK, &list),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/search/resolve-source") => {
            let body: ResolveSourceRequest = match read_json_body(req, 64 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.resolve_search_source(body).await {
                Ok(res) => json_response(StatusCode::OK, &res),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/search/pin-source") => {
            let body: PinSourceRequest = match read_json_body(req, 256 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.pin_search_source(body) {
                Ok(track) => json_response(StatusCode::OK, &track),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/ranking") => {
            let rid = query
                .get("rid")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(3);
            match core.get_music_ranking(rid).await {
                Ok(tracks) => json_response(StatusCode::OK, &tracks),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/recommendations/daily") => {
            let count = query
                .get("count")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(30)
                .clamp(1, 60);
            let seed = query.get("seed_bvid").filter(|s| !s.is_empty()).map(|s| s.as_str());
            match core.get_daily_recommendations(count, seed).await {
                Ok(recs) => json_response(StatusCode::OK, &recs),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/recommendations/fm-next") => {
            let body: FmNextReq = match read_json_body(req, 64 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core
                .next_fm_tracks(body.count, body.seed_bvid.as_deref(), &body.exclude_ids)
                .await
            {
                Ok(recs) => json_response(StatusCode::OK, &recs),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/recommendations/feedback") => {
            match core.list_recommendation_feedback() {
                Ok(list) => json_response(StatusCode::OK, &list),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Library, Playlists, Taste & Bilibili Favs ----
        (Method::GET, "/playlists") => match core.get_playlists() {
            Ok(list) => json_response(StatusCode::OK, &list),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/recent") => {
            let limit = query
                .get("limit")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 300);
            match core.get_recent_tracks(limit) {
                Ok(tracks) => json_response(StatusCode::OK, &tracks),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/taste") => match core.get_taste_summary() {
            Ok(summary) => json_response(StatusCode::OK, &summary),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/bili/favs") => match core.list_bili_favs().await {
            Ok(favs) => json_response(StatusCode::OK, &favs),
            Err(e) => domain_err_response(e),
        },

        // ---- Imports, Settings, Cache, Backup ----
        (Method::GET, "/imports") => match core.list_import_jobs() {
            Ok(jobs) => json_response(StatusCode::OK, &jobs),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/settings") => json_response(StatusCode::OK, &core.get_settings()),
        (Method::GET, "/cache/stats") => match core.get_cache_stats() {
            Ok(stats) => json_response(StatusCode::OK, &stats),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/audio-devices") => match core.list_audio_devices() {
            Ok(devs) => json_response(StatusCode::OK, &devs),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/backup/export") => match core.export_backup_json() {
            Ok(json_str) => with_security_headers(
                Response::builder()
                    .status(StatusCode::OK)
                    .header(CONTENT_TYPE, "application/json; charset=utf-8")
                    .header(CACHE_CONTROL, "no-store")
                    .body(full_body(json_str))
                    .unwrap(),
            ),
            Err(e) => domain_err_response(e),
        },

        // ---- Unified Domain Command Dispatcher ----
        (Method::POST, "/commands") => {
            let cmd: AppCommand = match read_json_body(req, 2 * 1024 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            if is_local_playback_command(&cmd) && !state.config.remote_control_enabled {
                return error_response(
                    StatusCode::BAD_REQUEST,
                    "独立服务端不负责本机发声，请在网页播放器中通过 /api/v1/tracks/prepare 播放",
                );
            }
            if matches!(cmd, AppCommand::ClearAudioCache) {
                if let Some(ref u) = current_user {
                    if u.role != UserRole::Admin {
                        return error_response(
                            StatusCode::FORBIDDEN,
                            "共享音频缓存仅管理员可清空",
                        );
                    }
                }
            }
            match core.execute(cmd).await {
                Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Web Audio Preparation, Streaming, Cover Proxy & Telemetry ----
        (Method::POST, "/tracks/prepare") => {
            let body: PrepareTrackReq = match read_json_body(req, 512 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core
                .prepare_track_audio(body.track, body.quality_override, body.allow_flac)
                .await
            {
                Ok(prepared) => json_response(StatusCode::OK, &prepared),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/events/playback") => {
            let report: PlaybackReport = match read_json_body(req, 256 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.record_external_playback_event(report) {
                Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/proxy/image") => {
            let Some(url) = query.get("url").filter(|s| !s.is_empty()) else {
                return error_response(StatusCode::BAD_REQUEST, "缺少 url 参数");
            };
            match core.proxy_bili_image(url).await {
                Ok((bytes, ct)) => with_security_headers(
                    Response::builder()
                        .status(StatusCode::OK)
                        .header(CONTENT_TYPE, ct)
                        .header(CACHE_CONTROL, "public, max-age=86400")
                        .body(full_body(bytes))
                        .unwrap(),
                ),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Optional Desktop Remote Control Endpoints ----
        (Method::GET, "/remote/snapshot") => {
            if !state.config.remote_control_enabled {
                return error_response(StatusCode::NOT_FOUND, "当前服务未开启桌面端遥控模式");
            }
            json_response(StatusCode::OK, &core.get_snapshot())
        }
        (Method::POST, "/remote/command") => {
            if !state.config.remote_control_enabled {
                return error_response(StatusCode::NOT_FOUND, "当前服务未开启桌面端遥控模式");
            }
            let cmd: AppCommand = match read_json_body(req, 2 * 1024 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match core.execute(cmd).await {
                Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Parameterized Routes ----
        _ => handle_parameterized_route(method, route, req, &core).await,
    }
}

#[derive(Deserialize, Default)]
struct ClearAiCacheReq {
    #[serde(default)]
    task: Option<AiTaskKind>,
}

async fn handle_single_admin_route(
    method: Method,
    route: &str,
    query: &HashMap<String, String>,
    req: Request<Incoming>,
    core: &Arc<LeMusicCore>,
    state: &GatewayState,
) -> Response<HttpBody> {
    if route.starts_with("/admin/ai/") {
        let Some(ai) = core.ai_service() else {
            return error_response(StatusCode::SERVICE_UNAVAILABLE, "AI 服务未初始化");
        };
        return handle_ai_admin_route(method, route, query, req, &ai).await;
    }
    if route == "/admin/system" {
        let ai = core.ai_service();
        if method == Method::GET {
            let ai_cfg = ai
                .as_ref()
                .and_then(|a| a.get_global_config().ok())
                .unwrap_or_default();
            return json_response(
                StatusCode::OK,
                &AdminSystemConfig {
                    registration_mode: "closed".into(),
                    site_notice: String::new(),
                    ai_enabled: ai_cfg.enabled,
                    allow_member_ai_assist: ai_cfg.allow_member_ai_assist,
                    server_version: env!("CARGO_PKG_VERSION").to_string(),
                    auth_mode: if state.auth.is_required() {
                        "password".into()
                    } else {
                        "none".into()
                    },
                    user_count: 1,
                },
            );
        }
        if method == Method::PATCH {
            let patch: AdminSystemConfigPatch = match read_json_body(req, 8192).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            if let Some(ref ai_svc) = ai {
                if patch.ai_enabled.is_some() || patch.allow_member_ai_assist.is_some() {
                    if let Ok(mut cfg) = ai_svc.get_global_config() {
                        if let Some(en) = patch.ai_enabled {
                            cfg.enabled = en;
                        }
                        if let Some(allow) = patch.allow_member_ai_assist {
                            cfg.allow_member_ai_assist = allow;
                        }
                        if let Err(e) = ai_svc.update_global_config(cfg) {
                            return domain_err_response(e);
                        }
                    }
                }
            }
            let ai_cfg = ai
                .as_ref()
                .and_then(|a| a.get_global_config().ok())
                .unwrap_or_default();
            return json_response(
                StatusCode::OK,
                &AdminSystemConfig {
                    registration_mode: "closed".into(),
                    site_notice: String::new(),
                    ai_enabled: ai_cfg.enabled,
                    allow_member_ai_assist: ai_cfg.allow_member_ai_assist,
                    server_version: env!("CARGO_PKG_VERSION").to_string(),
                    auth_mode: if state.auth.is_required() {
                        "password".into()
                    } else {
                        "none".into()
                    },
                    user_count: 1,
                },
            );
        }
    }
    error_response(StatusCode::NOT_FOUND, "当前单用户模式不支持多用户管理接口")
}

async fn handle_ai_admin_route(
    method: Method,
    route: &str,
    query: &HashMap<String, String>,
    req: Request<Incoming>,
    ai: &Arc<AiService>,
) -> Response<HttpBody> {
    match (method.clone(), route) {
        (Method::GET, "/admin/ai/overview") => match ai.get_overview() {
            Ok(ov) => json_response(StatusCode::OK, &ov),
            Err(e) => domain_err_response(e),
        },
        (Method::PUT, "/admin/ai/config") => {
            let body: AiGlobalConfig = match read_json_body(req, 16 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match ai.update_global_config(body) {
                Ok(saved) => json_response(StatusCode::OK, &saved),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/admin/ai/providers") => match ai.list_providers() {
            Ok(list) => json_response(StatusCode::OK, &list),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/admin/ai/providers") => {
            let body: AiProviderUpsert = match read_json_body(req, 32 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match ai.upsert_provider(body) {
                Ok(saved) => json_response(StatusCode::OK, &saved),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/admin/ai/providers/test") => {
            let body: AiProviderTestRequest = match read_json_body(req, 32 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            let res = ai.test_provider(body).await;
            json_response(StatusCode::OK, &res)
        }
        (Method::GET, "/admin/ai/routes") => match ai.list_task_routes() {
            Ok(list) => json_response(StatusCode::OK, &list),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/admin/ai/stats") => match ai.get_usage_stats() {
            Ok(st) => json_response(StatusCode::OK, &st),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/admin/ai/logs") => {
            let task_filter = query
                .get("task")
                .filter(|s| !s.is_empty() && s.as_str() != "all")
                .and_then(|s| AiTaskKind::from_str(s));
            let limit = query
                .get("limit")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 200);
            match ai.list_call_logs(task_filter, limit) {
                Ok(logs) => json_response(StatusCode::OK, &logs),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/admin/ai/cache/clear") => {
            let body: ClearAiCacheReq = read_json_body(req, 4096).await.unwrap_or_default();
            match ai.clear_cache(body.task) {
                Ok(cleared) => json_response(StatusCode::OK, &json!({ "cleared": cleared })),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/admin/ai/circuit-breaker/reset") => {
            ai.reset_circuit_breaker();
            json_response(StatusCode::OK, &json!({ "ok": true }))
        }
        (Method::POST, "/admin/ai/playground") => {
            let body: AiPlaygroundRequest = match read_json_body(req, 64 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            let res = ai.playground_run(body).await;
            json_response(StatusCode::OK, &res)
        }
        _ => {
            // /admin/ai/providers/{id}/test
            if let Some(rest) = route.strip_prefix("/admin/ai/providers/") {
                if let Some(raw_id) = rest.strip_suffix("/test") {
                    if !raw_id.contains('/') && method == Method::POST {
                        let id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                        let res = ai
                            .test_provider(AiProviderTestRequest {
                                provider_id: Some(id),
                                base_url: None,
                                api_key: None,
                                model: None,
                                timeout_secs: None,
                                env_var_name: None,
                            })
                            .await;
                        return json_response(StatusCode::OK, &res);
                    }
                } else if !rest.contains('/') {
                    let id = percent_decode_str(rest).decode_utf8_lossy().to_string();
                    if method == Method::PUT {
                        let mut body: AiProviderUpsert = match read_json_body(req, 32 * 1024).await {
                            Ok(v) => v,
                            Err(r) => return r,
                        };
                        body.id = Some(id);
                        return match ai.upsert_provider(body) {
                            Ok(saved) => json_response(StatusCode::OK, &saved),
                            Err(e) => domain_err_response(e),
                        };
                    }
                    if method == Method::DELETE {
                        return match ai.delete_provider(&id) {
                            Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                            Err(e) => domain_err_response(e),
                        };
                    }
                }
            }
            // /admin/ai/routes/{task}
            if let Some(raw_task) = route.strip_prefix("/admin/ai/routes/") {
                if !raw_task.contains('/') && method == Method::PUT {
                    let task_str = percent_decode_str(raw_task).decode_utf8_lossy().to_string();
                    let Some(task) = AiTaskKind::from_str(&task_str) else {
                        return error_response(StatusCode::BAD_REQUEST, "未知的 AI 任务类型");
                    };
                    let patch: AiTaskRoutePatch = match read_json_body(req, 64 * 1024).await {
                        Ok(v) => v,
                        Err(r) => return r,
                    };
                    return match ai.update_task_route(task, patch) {
                        Ok(updated) => json_response(StatusCode::OK, &updated),
                        Err(e) => domain_err_response(e),
                    };
                }
            }
            error_response(StatusCode::NOT_FOUND, "AI 管理接口不存在")
        }
    }
}

async fn handle_admin_route(
    method: Method,
    route: &str,
    query: &HashMap<String, String>,
    req: Request<Incoming>,
    rt: &Arc<MultiUserRuntime>,
    admin: &UserProfile,
) -> Response<HttpBody> {
    if route.starts_with("/admin/ai/") {
        return handle_ai_admin_route(method, route, query, req, rt.ai()).await;
    }

    match (method.clone(), route) {
        (Method::GET, "/admin/system") => match rt.get_system_config() {
            Ok(cfg) => json_response(StatusCode::OK, &cfg),
            Err(e) => domain_err_response(e),
        },
        (Method::PATCH, "/admin/system") => {
            let patch: AdminSystemConfigPatch = match read_json_body(req, 8192).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match rt.patch_system_config(patch) {
                Ok(cfg) => json_response(StatusCode::OK, &cfg),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/admin/users") => match rt.accounts().list_users() {
            Ok(users) => json_response(StatusCode::OK, &users),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/admin/users") => {
            let body: AdminCreateUserReq = match read_json_body(req, 8192).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match rt.accounts().admin_create_user(
                &body.username,
                body.display_name.as_deref(),
                &body.password,
                body.role,
            ) {
                Ok(profile) => json_response(StatusCode::OK, &profile),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/admin/invites") => match rt.accounts().list_invites() {
            Ok(list) => json_response(StatusCode::OK, &list),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/admin/invites") => {
            let body: CreateInviteReq = match read_json_body(req, 4096).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match rt.accounts().create_invite(
                &admin.username,
                &body.note,
                body.max_uses,
                body.expires_in_hours,
            ) {
                Ok(invite) => json_response(StatusCode::OK, &invite),
                Err(e) => domain_err_response(e),
            }
        }
        _ => {
            if let Some(raw_id) = route.strip_prefix("/admin/users/") {
                if !raw_id.contains('/') {
                    let user_id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                    if method == Method::PATCH {
                        let body: AdminUpdateUserReq = match read_json_body(req, 8192).await {
                            Ok(v) => v,
                            Err(r) => return r,
                        };
                        return match rt.accounts().admin_update_user(
                            &user_id,
                            body.display_name.as_deref(),
                            body.role,
                            body.disabled,
                            body.new_password.as_deref(),
                        ) {
                            Ok(profile) => {
                                if profile.disabled {
                                    rt.evict_core(&profile.id);
                                } else {
                                    rt.update_core_admin_flag(
                                        &profile.id,
                                        profile.role == UserRole::Admin,
                                    );
                                }
                                json_response(StatusCode::OK, &profile)
                            }
                            Err(e) => domain_err_response(e),
                        };
                    }
                    if method == Method::DELETE {
                        return match rt.accounts().admin_delete_user(&admin.id, &user_id) {
                            Ok(()) => {
                                rt.delete_user_data(&user_id);
                                json_response(StatusCode::OK, &json!({ "ok": true }))
                            }
                            Err(e) => domain_err_response(e),
                        };
                    }
                }
            }
            if let Some(raw_code) = route.strip_prefix("/admin/invites/") {
                if !raw_code.contains('/') && method == Method::DELETE {
                    let code = percent_decode_str(raw_code).decode_utf8_lossy().to_string();
                    return match rt.accounts().revoke_invite(&code) {
                        Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                        Err(e) => domain_err_response(e),
                    };
                }
            }
            error_response(StatusCode::NOT_FOUND, "管理接口不存在")
        }
    }
}

async fn handle_parameterized_route(
    method: Method,
    route: &str,
    req: Request<Incoming>,
    core: &Arc<LeMusicCore>,
) -> Response<HttpBody> {
    // GET /api/v1/playlists/{id}
    if method == Method::GET {
        if let Some(raw_id) = route.strip_prefix("/playlists/") {
            if !raw_id.contains('/') {
                let id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                return match core.get_playlist_detail(&id) {
                    Ok(detail) => json_response(StatusCode::OK, &detail),
                    Err(e) => domain_err_response(e),
                };
            }
        }

        // GET /api/v1/videos/{bvid}/tracks
        if let Some(rest) = route.strip_prefix("/videos/") {
            if let Some(raw_bvid) = rest.strip_suffix("/tracks") {
                if !raw_bvid.contains('/') {
                    let bvid = percent_decode_str(raw_bvid).decode_utf8_lossy().to_string();
                    let valid = bvid.len() == 12
                        && bvid.starts_with("BV")
                        && bvid[2..].chars().all(|c| c.is_ascii_alphanumeric());
                    if !valid {
                        return error_response(StatusCode::BAD_REQUEST, "非法 BV 号格式");
                    }
                    return match core.expand_bili_video_tracks_hydrated(&bvid).await {
                        Ok(tracks) => json_response(StatusCode::OK, &tracks),
                        Err(e) => domain_err_response(e),
                    };
                }
            }
        }

        // GET /api/v1/tracks/{id}
        if let Some(raw_id) = route.strip_prefix("/tracks/") {
            if !raw_id.contains('/') {
                let id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                return match core.get_track(&id) {
                    Ok(Some(track)) => json_response(StatusCode::OK, &track),
                    Ok(None) => error_response(StatusCode::NOT_FOUND, "曲目不存在"),
                    Err(e) => domain_err_response(e),
                };
            }
        }

        // GET /api/v1/imports/{job_id}/items
        if let Some(rest) = route.strip_prefix("/imports/") {
            if let Some(raw_job_id) = rest.strip_suffix("/items") {
                if !raw_job_id.contains('/') {
                    let job_id = percent_decode_str(raw_job_id)
                        .decode_utf8_lossy()
                        .to_string();
                    return match core.list_import_job_items(&job_id) {
                        Ok(items) => json_response(StatusCode::OK, &items),
                        Err(e) => domain_err_response(e),
                    };
                }
            }
        }
    }

    // GET / HEAD /api/v1/stream/{cache_key}
    if method == Method::GET || method == Method::HEAD {
        if let Some(raw_key) = route.strip_prefix("/stream/") {
            if !raw_key.contains('/') {
                let cache_key = percent_decode_str(raw_key).decode_utf8_lossy().to_string();
                let mime = if cache_key.ends_with(":30251") {
                    "audio/flac"
                } else {
                    "audio/mp4"
                };
                match core.get_cached_audio_path(&cache_key) {
                    Ok(Some(file_path)) => {
                        return match serve_audio_file_range(&file_path, mime, &method, req.headers())
                            .await
                        {
                            Ok(resp) => with_security_headers(resp),
                            Err(e) => error_response(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                format!("读取音频缓存流失败: {e}"),
                            ),
                        };
                    }
                    Ok(None) => {
                        return error_response(
                            StatusCode::NOT_FOUND,
                            "音频缓存未就绪或已过期，请重新触发播放",
                        );
                    }
                    Err(e) => return domain_err_response(e),
                }
            }
        }
    }

    error_response(StatusCode::NOT_FOUND, "接口不存在")
}

async fn serve_static_asset(
    state: &GatewayState,
    raw_path: &str,
    method: &Method,
) -> Response<HttpBody> {
    let Some(ref root) = state.dist_canonical else {
        return error_response(
            StatusCode::NOT_FOUND,
            "未配置前端静态目录（LEMUSIC_WEB_DIST），API 服务运行正常",
        );
    };

    let decoded = percent_decode_str(raw_path.trim_start_matches('/'))
        .decode_utf8_lossy()
        .to_string();

    // Prevent directory traversal
    let mut rel = PathBuf::new();
    for comp in Path::new(&decoded).components() {
        match comp {
            Component::Normal(seg) => rel.push(seg),
            Component::CurDir => {}
            _ => return error_response(StatusCode::BAD_REQUEST, "非法路径"),
        }
    }

    let candidate = if rel.as_os_str().is_empty() {
        root.join("index.html")
    } else {
        root.join(&rel)
    };

    // Resolve static file, falling back to index.html for SPA History API routes (when not requesting a missing asset file)
    let file_path = match std::fs::canonicalize(&candidate) {
        Ok(p) if p.starts_with(root) && p.is_file() => p,
        _ => {
            if decoded.starts_with("assets/") {
                return error_response(StatusCode::NOT_FOUND, "静态资源不存在");
            }
            let fallback = root.join("index.html");
            match std::fs::canonicalize(&fallback) {
                Ok(p) if p.starts_with(root) && p.is_file() => p,
                _ => return error_response(StatusCode::NOT_FOUND, "index.html 不存在"),
            }
        }
    };

    let mime = guess_mime(&file_path);
    let cache = if decoded.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else if decoded == "sw.js" {
        "no-cache"
    } else {
        "no-cache"
    };

    if *method == Method::HEAD {
        return with_security_headers(
            Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, mime)
                .header(CACHE_CONTROL, cache)
                .body(empty_body())
                .unwrap(),
        );
    }

    match tokio::fs::read(&file_path).await {
        Ok(bytes) => with_security_headers(
            Response::builder()
                .status(StatusCode::OK)
                .header(CONTENT_TYPE, mime)
                .header(CACHE_CONTROL, cache)
                .body(full_body(bytes))
                .unwrap(),
        ),
        Err(_) => error_response(StatusCode::NOT_FOUND, "读取静态资源失败"),
    }
}

fn guess_mime(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// Helper to build a JSON error payload for unit tests / external callers
pub fn health_json(v: &Value) -> bool {
    v.get("ok").and_then(Value::as_bool).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lemusic_domain::{AnalysisStatus, PlayEventType};
    use lemusic_platform_server::create_server_adapters;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn make_temp_core() -> (Arc<LeMusicCore>, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "lemusic-http-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let adapters = create_server_adapters(Some(dir.clone()), Some("unit-test-key")).unwrap();
        let core = LeMusicCore::new(adapters).unwrap();
        (core, dir)
    }

    #[tokio::test]
    async fn gateway_auth_playlists_range_stream_ssrf_and_telemetry() {
        let (core, dir) = make_temp_core();

        // Seed a fake cached audio file for deterministic 206 Range testing
        let sample_bytes = b"0123456789abcdefghijklmnopqrstuvwxyz";
        core.cache_audio_bytes("BV1test12345:100:30280", 30280, sample_bytes)
            .unwrap();

        let dist_dir = dir.join("dist");
        std::fs::create_dir_all(&dist_dir).unwrap();
        std::fs::write(dist_dir.join("index.html"), "<html><body>LeMusic Web</body></html>")
            .unwrap();

        let mut handle = start_server(
            Arc::clone(&core),
            HttpServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                dist_dir: Some(dist_dir),
                access_password: Some("secret-pass".into()),
                mode: "server".into(),
                remote_control_enabled: false,
            },
        )
        .await
        .unwrap();

        let base = format!("http://{}", handle.local_addr);
        let client = reqwest::Client::builder().build().unwrap();

        // 1. Health endpoint works without auth & reports auth_required
        let h: ServerHealth = client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(h.ok);
        assert!(h.auth_required);
        assert!(!h.authenticated);
        assert_eq!(h.mode, "server");

        // 2. Unauthenticated API access is rejected with 401
        let unauth = client
            .get(format!("{base}/api/v1/playlists"))
            .send()
            .await
            .unwrap();
        assert_eq!(unauth.status(), 401);

        // 3. Login without CSRF header fails (403); wrong password fails (401); right password sets cookie
        let no_csrf = client
            .post(format!("{base}/api/v1/session/login"))
            .json(&json!({ "password": "secret-pass" }))
            .send()
            .await
            .unwrap();
        assert_eq!(no_csrf.status(), 403);

        let bad_pw = client
            .post(format!("{base}/api/v1/session/login"))
            .header("x-lemusic", "1")
            .json(&json!({ "password": "wrong" }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_pw.status(), 401);

        let login_res = client
            .post(format!("{base}/api/v1/session/login"))
            .header("x-lemusic", "1")
            .json(&json!({ "password": "secret-pass" }))
            .send()
            .await
            .unwrap();
        assert_eq!(login_res.status(), 200);
        let set_cookie = login_res
            .headers()
            .get(SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_string();
        let cookie_pair = set_cookie.split(';').next().unwrap().to_string();

        // 4. Create playlist via unified /api/v1/commands & list playlists
        let create_res = client
            .post(format!("{base}/api/v1/commands"))
            .header("cookie", &cookie_pair)
            .header("x-lemusic", "1")
            .json(&AppCommand::CreatePlaylist {
                name: "夜跑歌单".into(),
                description: "Web 创建".into(),
            })
            .send()
            .await
            .unwrap();
        assert_eq!(create_res.status(), 200);

        let playlists: Vec<lemusic_domain::Playlist> = client
            .get(format!("{base}/api/v1/playlists"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(playlists.iter().any(|p| p.name == "夜跑歌单"));

        // 5. Local soundcard playback command is blocked in pure server mode
        let blocked_play = client
            .post(format!("{base}/api/v1/commands"))
            .header("cookie", &cookie_pair)
            .header("x-lemusic", "1")
            .json(&AppCommand::TogglePlayPause)
            .send()
            .await
            .unwrap();
        assert_eq!(blocked_play.status(), 400);

        // 6. HTTP 206 Partial Content Range streaming & 416 handling
        let range_res = client
            .get(format!("{base}/api/v1/stream/BV1test12345:100:30280"))
            .header("cookie", &cookie_pair)
            .header("range", "bytes=10-15")
            .send()
            .await
            .unwrap();
        assert_eq!(range_res.status(), 206);
        assert_eq!(
            range_res.headers().get("accept-ranges").unwrap(),
            "bytes"
        );
        assert_eq!(
            range_res.headers().get("content-range").unwrap(),
            "bytes 10-15/36"
        );
        assert_eq!(range_res.headers().get("content-type").unwrap(), "audio/mp4");
        assert_eq!(range_res.text().await.unwrap(), "abcdef");

        let bad_range = client
            .get(format!("{base}/api/v1/stream/BV1test12345:100:30280"))
            .header("cookie", &cookie_pair)
            .header("range", "bytes=500-600")
            .send()
            .await
            .unwrap();
        assert_eq!(bad_range.status(), 416);

        // 7. Image proxy strictly blocks SSRF domains
        let ssrf = client
            .get(format!("{base}/api/v1/proxy/image?url=https://example.com/a.jpg"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(ssrf.status(), 400);

        // 8. Playback telemetry reporting updates SQLite recent & taste profile
        let track = Track {
            id: "bili:BV1test12345:p1".into(),
            source_id: "bili:BV1test12345".into(),
            bvid: Some("BV1test12345".into()),
            cid: Some(100),
            part_index: 1,
            title: "测试单曲".into(),
            origin_title: "测试单曲".into(),
            artist: "测试歌手".into(),
            album: None,
            cover_url: String::new(),
            total_dur_ms: 180_000,
            trim_start_ms: 0,
            trim_end_ms: 180_000,
            loudness_lufs: None,
            chromaprint: None,
            audio_embedding: None,
            lyric_content: None,
            lyric_offset_ms: 0,
            analysis_status: AnalysisStatus::Pending,
            analysis_method: None,
            quality_tier: Some(QualityTier::High192k),
            is_user_edited: false,
            is_liked: false,
            is_invalid: false,
            created_at: 1700000000,
        };
        let ev_res = client
            .post(format!("{base}/api/v1/events/playback"))
            .header("cookie", &cookie_pair)
            .header("x-lemusic", "1")
            .json(&PlaybackReport {
                track,
                listen_ms: 175_000,
                completion_rate: 0.97,
                event_type: PlayEventType::Complete,
            })
            .send()
            .await
            .unwrap();
        assert_eq!(ev_res.status(), 200);

        let recent: Vec<Track> = client
            .get(format!("{base}/api/v1/recent"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].title, "测试单曲");

        // 9. SPA History API route falls back to index.html
        let spa = client.get(format!("{base}/playlist/123")).send().await.unwrap();
        assert_eq!(spa.status(), 200);
        assert!(spa.text().await.unwrap().contains("LeMusic Web"));

        // 10. WebSocket handshake & CoreEvent broadcast
        let mut tcp = tokio::net::TcpStream::connect(handle.local_addr)
            .await
            .unwrap();
        let req_raw = format!(
            "GET /api/v1/ws HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\nCookie: {}\r\n\r\n",
            handle.local_addr, cookie_pair
        );
        tcp.write_all(req_raw.as_bytes()).await.unwrap();
        let mut hdr_buf = vec![0u8; 512];
        let n = tcp.read(&mut hdr_buf).await.unwrap();
        let hdr_str = String::from_utf8_lossy(&hdr_buf[..n]);
        assert!(hdr_str.contains("101 Switching Protocols"));
        assert!(hdr_str.contains("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="));

        // Trigger a CoreEvent via command and verify WS receives frame
        let _ = client
            .post(format!("{base}/api/v1/commands"))
            .header("cookie", &cookie_pair)
            .header("x-lemusic", "1")
            .json(&AppCommand::CreatePlaylist {
                name: "WS广播测试".into(),
                description: "".into(),
            })
            .send()
            .await
            .unwrap();

        let mut ws_buf = vec![0u8; 1024];
        let wn = tokio::time::timeout(std::time::Duration::from_secs(3), tcp.read(&mut ws_buf))
            .await
            .unwrap()
            .unwrap();
        assert!(wn > 2);
        assert_eq!(ws_buf[0] & 0x0F, 0x1); // Text frame

        // 11. Search API: external playlist hint, local hydrated search, pin-source & invalid bvid guard
        let ext_res: lemusic_domain::SearchResponse = client
            .get(format!("{base}/api/v1/search?q=https%3A%2F%2Fmusic.163.com%2F%23%2Fplaylist%3Fid%3D12345"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(ext_res.intent, lemusic_domain::SearchIntent::ExternalPlaylistHint);
        assert_eq!(ext_res.external_platform.as_deref(), Some("网易云音乐"));

        let local_res: lemusic_domain::SearchResponse = client
            .get(format!("{base}/api/v1/search?q=%E6%B5%8B%E8%AF%95%E5%8D%95%E6%9B%B2&scope=local"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(local_res.intent, lemusic_domain::SearchIntent::LocalLibrary);
        assert_eq!(local_res.items.len(), 1);
        assert_eq!(local_res.items[0].track.title, "测试单曲");

        let bad_bvid = client
            .get(format!("{base}/api/v1/videos/notabvid/tracks"))
            .header("cookie", &cookie_pair)
            .send()
            .await
            .unwrap();
        assert_eq!(bad_bvid.status(), 400);

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn multi_user_setup_legacy_migration_isolation_shared_cache_and_admin_controls() {
        let dir = std::env::temp_dir().join(format!(
            "lemusic-multi-user-test-{}",
            uuid::Uuid::new_v4().simple()
        ));

        // 0. Seed a legacy single-user DB at `<root>/lemusic.db` to prove seamless upgrade migration
        {
            let legacy_adapters =
                create_server_adapters(Some(dir.clone()), Some("server-master-key")).unwrap();
            let legacy_core = LeMusicCore::new(legacy_adapters).unwrap();
            legacy_core
                .execute(AppCommand::CreatePlaylist {
                    name: "升级前旧歌单".into(),
                    description: "legacy".into(),
                })
                .await
                .unwrap();
        }

        let runtime = MultiUserRuntime::new(
            dir.clone(),
            Some("server-master-key".into()),
            RegistrationMode::InviteOnly,
        )
        .unwrap();

        let mut handle = start_multi_user_server(
            Arc::clone(&runtime),
            HttpServerConfig {
                bind_addr: "127.0.0.1:0".into(),
                dist_dir: None,
                access_password: Some("deploy-guard-pass".into()),
                mode: "server".into(),
                remote_control_enabled: false,
            },
        )
        .await
        .unwrap();

        let base = format!("http://{}", handle.local_addr);
        let client = reqwest::Client::builder().build().unwrap();

        // 1. Health reports accounts mode + needs_setup + setup_requires_password
        let h: ServerHealth = client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(h.auth_mode, "accounts");
        assert!(h.needs_setup);
        assert!(h.setup_requires_password);
        assert!(!h.authenticated);
        assert_eq!(h.registration_mode, "invite_only");

        // 2. Setup rejected with wrong setup_password (401), succeeds with valid setup_password
        let bad_setup = client
            .post(format!("{base}/api/v1/accounts/setup"))
            .header("x-lemusic", "1")
            .json(&json!({
                "username": "owner",
                "display_name": "站长",
                "password": "admin-password-1",
                "setup_password": "wrong-guard-password"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(bad_setup.status(), 401);

        let setup_res = client
            .post(format!("{base}/api/v1/accounts/setup"))
            .header("x-lemusic", "1")
            .json(&json!({
                "username": "owner",
                "display_name": "站长",
                "password": "admin-password-1",
                "setup_password": "deploy-guard-pass"
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(setup_res.status(), 200);
        let admin_cookie = setup_res
            .headers()
            .get(SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();

        // Admin inherits the legacy playlist seamlessly!
        let admin_playlists: Vec<lemusic_domain::Playlist> = client
            .get(format!("{base}/api/v1/playlists"))
            .header("cookie", &admin_cookie)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(admin_playlists.iter().any(|p| p.name == "升级前旧歌单"));

        // 3. Admin creates 1-use invite code; Member registers with it
        let invite: lemusic_domain::InviteCodeInfo = client
            .post(format!("{base}/api/v1/admin/invites"))
            .header("cookie", &admin_cookie)
            .header("x-lemusic", "1")
            .json(&json!({ "note": "给朋友", "max_uses": 1 }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();

        let reg_res = client
            .post(format!("{base}/api/v1/accounts/register"))
            .header("x-lemusic", "1")
            .json(&json!({
                "username": "friend1",
                "display_name": "小明",
                "password": "friend-password-1",
                "invite_code": invite.code
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(reg_res.status(), 200);
        let member_cookie = reg_res
            .headers()
            .get(SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_string();
        let reg_body: Value = reg_res.json().await.unwrap();
        let member_id = reg_body["user"]["id"].as_str().unwrap().to_string();
        let member_bearer = reg_body["token"].as_str().unwrap().to_string();
        assert!(member_bearer.starts_with("u1:"));

        // Desktop-style Bearer token auth works on /api/v1/accounts/me & credential sync
        let me_bearer: UserProfile = client
            .get(format!("{base}/api/v1/accounts/me"))
            .header("authorization", format!("Bearer {member_bearer}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(me_bearer.id, member_id);

        let sync_empty: Value = client
            .get(format!("{base}/api/v1/auth/credentials/sync"))
            .header("authorization", format!("Bearer {member_bearer}"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(sync_empty["credentials"].is_null());

        // 4. Per-user isolation: Member does NOT see Admin's legacy playlist, and creates own playlist
        let member_playlists_before: Vec<lemusic_domain::Playlist> = client
            .get(format!("{base}/api/v1/playlists"))
            .header("cookie", &member_cookie)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!member_playlists_before.iter().any(|p| p.name == "升级前旧歌单"));

        let _ = client
            .post(format!("{base}/api/v1/commands"))
            .header("cookie", &member_cookie)
            .header("x-lemusic", "1")
            .json(&AppCommand::CreatePlaylist {
                name: "小明的私密歌单".into(),
                description: "".into(),
            })
            .send()
            .await
            .unwrap();

        let admin_playlists_after: Vec<lemusic_domain::Playlist> = client
            .get(format!("{base}/api/v1/playlists"))
            .header("cookie", &admin_cookie)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!admin_playlists_after.iter().any(|p| p.name == "小明的私密歌单"));

        // 5. Shared audio disk cache: Admin caches a track, Member streams 206 Partial Content immediately
        let admin_profile: UserProfile = client
            .get(format!("{base}/api/v1/accounts/me"))
            .header("cookie", &admin_cookie)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let admin_core = runtime.get_or_load_core(&admin_profile.id).unwrap();
        admin_core
            .cache_audio_bytes("BV1shared0001:200:30280", 30280, b"SHARED_AUDIO_STREAM_BYTES")
            .unwrap();

        let member_stream = client
            .get(format!("{base}/api/v1/stream/BV1shared0001:200:30280"))
            .header("cookie", &member_cookie)
            .header("range", "bytes=0-5")
            .send()
            .await
            .unwrap();
        assert_eq!(member_stream.status(), 206);
        assert_eq!(member_stream.text().await.unwrap(), "SHARED");

        // 6. RBAC enforcement: Member cannot access admin APIs or clear shared cache
        let forbidden_admin = client
            .get(format!("{base}/api/v1/admin/users"))
            .header("cookie", &member_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_admin.status(), 403);

        let forbidden_ai = client
            .get(format!("{base}/api/v1/admin/ai/overview"))
            .header("cookie", &member_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_ai.status(), 403);

        let forbidden_sys = client
            .get(format!("{base}/api/v1/admin/system"))
            .header("cookie", &member_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_sys.status(), 403);

        // 6b. Admin AI & System Config CRUD + API Key encryption/masking
        let ov: lemusic_domain::AiAdminOverview = client
            .get(format!("{base}/api/v1/admin/ai/overview"))
            .header("cookie", &admin_cookie)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(!ov.config.enabled);
        assert_eq!(ov.routes.len(), 5);

        let saved_p: lemusic_domain::AiProviderConfig = client
            .put(format!("{base}/api/v1/admin/ai/providers/deepseek"))
            .header("cookie", &admin_cookie)
            .header("x-lemusic", "1")
            .json(&json!({
                "name": "DeepSeek",
                "preset": "deepseek",
                "base_url": "https://api.deepseek.com",
                "api_key": "sk-test-secret-99998888wxyz",
                "default_model": "deepseek-chat",
                "timeout_secs": 20,
                "enabled": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert!(saved_p.has_api_key);
        assert_eq!(saved_p.api_key_masked, "sk-****wxyz");

        let sys_updated: AdminSystemConfig = client
            .patch(format!("{base}/api/v1/admin/system"))
            .header("cookie", &admin_cookie)
            .header("x-lemusic", "1")
            .json(&json!({
                "registration_mode": "open",
                "site_notice": "欢迎使用 LeMusic AI 版",
                "ai_enabled": true
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(sys_updated.registration_mode, "open");
        assert_eq!(sys_updated.site_notice, "欢迎使用 LeMusic AI 版");
        assert!(sys_updated.ai_enabled);

        let health_after: ServerHealth = client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health_after.registration_mode, "open");
        assert!(health_after.ai_enabled);
        assert_eq!(
            health_after.site_notice.as_deref(),
            Some("欢迎使用 LeMusic AI 版")
        );

        let forbidden_clear = client
            .post(format!("{base}/api/v1/commands"))
            .header("cookie", &member_cookie)
            .header("x-lemusic", "1")
            .json(&AppCommand::ClearAudioCache)
            .send()
            .await
            .unwrap();
        assert_eq!(forbidden_clear.status(), 403);

        // 7. Admin disables Member -> Member's active session cookie is immediately invalidated (401)
        let disable_res = client
            .patch(format!("{base}/api/v1/admin/users/{member_id}"))
            .header("cookie", &admin_cookie)
            .header("x-lemusic", "1")
            .json(&json!({ "disabled": true }))
            .send()
            .await
            .unwrap();
        assert_eq!(disable_res.status(), 200);

        let kicked = client
            .get(format!("{base}/api/v1/playlists"))
            .header("cookie", &member_cookie)
            .send()
            .await
            .unwrap();
        assert_eq!(kicked.status(), 401);

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
