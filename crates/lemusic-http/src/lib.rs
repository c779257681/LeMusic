pub mod auth;
pub mod range;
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
use lemusic_core::LeMusicCore;
use lemusic_domain::{
    AppCommand, DomainError, PlaybackReport, QualityTier, ServerHealth, Track,
};
use percent_encoding::percent_decode_str;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::auth::{check_csrf, SessionAuth};
use crate::range::{empty_body, full_body, serve_audio_file_range, HttpBody};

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

struct GatewayState {
    core: Arc<LeMusicCore>,
    config: HttpServerConfig,
    auth: SessionAuth,
    dist_canonical: Option<PathBuf>,
}

/// Start the reusable Rust HTTP + WebSocket + 206 Range gateway.
/// Used by both standalone `apps/web-server` and optional Desktop LAN Companion in `apps/desktop-tauri`.
pub async fn start_server(
    core: Arc<LeMusicCore>,
    config: HttpServerConfig,
) -> Result<HttpServerHandle, std::io::Error> {
    let listener = TcpListener::bind(&config.bind_addr).await?;
    let local_addr = listener.local_addr()?;
    let dist_canonical = config
        .dist_dir
        .as_ref()
        .and_then(|d| std::fs::canonicalize(d).ok());

    let state = Arc::new(GatewayState {
        core,
        auth: SessionAuth::new(config.access_password.clone()),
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

async fn handle_request(req: Request<Incoming>, state: Arc<GatewayState>) -> Response<HttpBody> {
    let method = req.method().clone();
    let path = req.uri().path().to_string();
    let query = parse_query(req.uri().query());

    // 1. Public health probes
    if path == "/healthz" && (method == Method::GET || method == Method::HEAD) {
        return json_response(StatusCode::OK, &json!({ "ok": true }));
    }

    if path == "/api/v1/health" && method == Method::GET {
        let authenticated = state
            .auth
            .is_request_authenticated(req.headers(), query.get("token").map(|s| s.as_str()));
        let health = ServerHealth {
            ok: true,
            version: env!("CARGO_PKG_VERSION").to_string(),
            mode: state.config.mode.clone(),
            remote_control_enabled: state.config.remote_control_enabled,
            auth_required: state.auth.is_required(),
            authenticated,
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

    // 3. Session login / logout
    if path == "/api/v1/session/login" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        let body: LoginReq = match read_json_body(req, 4096).await {
            Ok(v) => v,
            Err(r) => return r,
        };
        if !state.auth.verify_password(&body.password) {
            return error_response(StatusCode::UNAUTHORIZED, "访问口令错误");
        }
        let token = state.auth.issue_token();
        let mut resp = json_response(StatusCode::OK, &json!({ "authenticated": true }));
        if let Ok(hv) = http::HeaderValue::from_str(&state.auth.make_set_cookie(&token)) {
            resp.headers_mut().append(SET_COOKIE, hv);
        }
        return resp;
    }

    if path == "/api/v1/session/logout" && method == Method::POST {
        if !check_csrf(req.headers()) {
            return error_response(StatusCode::FORBIDDEN, "禁止跨站写入");
        }
        let mut resp = json_response(StatusCode::OK, &json!({ "authenticated": false }));
        if let Ok(hv) = http::HeaderValue::from_str(&SessionAuth::make_clear_cookie()) {
            resp.headers_mut().append(SET_COOKIE, hv);
        }
        return resp;
    }

    // 4. Enforce session auth when access_password is configured
    let query_token = query.get("token").map(|s| s.as_str());
    if !state
        .auth
        .is_request_authenticated(req.headers(), query_token)
    {
        return error_response(StatusCode::UNAUTHORIZED, "需要验证访问口令");
    }

    // 5. Enforce CSRF guard on state-changing API routes
    let is_read = method == Method::GET || method == Method::HEAD;
    if !is_read && !check_csrf(req.headers()) {
        return error_response(StatusCode::FORBIDDEN, "缺少安全校验头或禁止跨站写入");
    }

    // 6. WebSocket CoreEvent stream
    if path == "/api/v1/ws" && method == Method::GET {
        let want_remote = query.get("remote").map(|v| v == "1" || v == "true").unwrap_or(false)
            && state.config.remote_control_enabled;
        return ws::handle_ws_upgrade(req, Arc::clone(&state.core), want_remote);
    }

    // 7. REST API Routing (aligned with docs/多端架构设计文档.md Section 5.1)
    let route = path.strip_prefix("/api/v1").unwrap_or("");
    match (method.clone(), route) {
        // ---- Bilibili Auth ----
        (Method::GET, "/auth/state") => json_response(StatusCode::OK, &state.core.get_auth_state()),
        (Method::POST, "/auth/qr/start") => match state.core.start_qr_login().await {
            Ok(session) => json_response(StatusCode::OK, &session),
            Err(e) => domain_err_response(e),
        },
        (Method::POST, "/auth/qr/poll") => {
            let body: QrPollReq = match read_json_body(req, 4096).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state.core.poll_qr_login(&body.qrcode_key).await {
                Ok(res) => json_response(StatusCode::OK, &res),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/auth/logout") => match state.core.execute(AppCommand::LogoutBili).await {
            Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
            Err(e) => domain_err_response(e),
        },

        // ---- Discovery & Recommendations ----
        (Method::GET, "/search") => {
            let q = query.get("q").cloned().unwrap_or_default();
            if q.trim().is_empty() || q.len() > 240 {
                return error_response(StatusCode::BAD_REQUEST, "请提供有效的搜索关键词或链接");
            }
            let music_only = query
                .get("music_only")
                .map(|v| v != "false" && v != "0")
                .unwrap_or(true);
            let order = query
                .get("order")
                .cloned()
                .unwrap_or_else(|| "totalrank".to_string());
            let page = query
                .get("page")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 50);
            match state
                .core
                .search_or_parse_input(&q, music_only, &order, page)
                .await
            {
                Ok(tracks) => json_response(StatusCode::OK, &tracks),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/ranking") => {
            let rid = query
                .get("rid")
                .and_then(|v| v.parse::<u32>().ok())
                .unwrap_or(3);
            match state.core.get_music_ranking(rid).await {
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
            match state.core.get_daily_recommendations(count, seed).await {
                Ok(recs) => json_response(StatusCode::OK, &recs),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::POST, "/recommendations/fm-next") => {
            let body: FmNextReq = match read_json_body(req, 64 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state
                .core
                .next_fm_tracks(body.count, body.seed_bvid.as_deref(), &body.exclude_ids)
                .await
            {
                Ok(recs) => json_response(StatusCode::OK, &recs),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/recommendations/feedback") => {
            match state.core.list_recommendation_feedback() {
                Ok(list) => json_response(StatusCode::OK, &list),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Library, Playlists, Taste & Bilibili Favs ----
        (Method::GET, "/playlists") => match state.core.get_playlists() {
            Ok(list) => json_response(StatusCode::OK, &list),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/recent") => {
            let limit = query
                .get("limit")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(100)
                .clamp(1, 300);
            match state.core.get_recent_tracks(limit) {
                Ok(tracks) => json_response(StatusCode::OK, &tracks),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/taste") => match state.core.get_taste_summary() {
            Ok(summary) => json_response(StatusCode::OK, &summary),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/bili/favs") => match state.core.list_bili_favs().await {
            Ok(favs) => json_response(StatusCode::OK, &favs),
            Err(e) => domain_err_response(e),
        },

        // ---- Imports, Settings, Cache, Backup ----
        (Method::GET, "/imports") => match state.core.list_import_jobs() {
            Ok(jobs) => json_response(StatusCode::OK, &jobs),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/settings") => json_response(StatusCode::OK, &state.core.get_settings()),
        (Method::GET, "/cache/stats") => match state.core.get_cache_stats() {
            Ok(stats) => json_response(StatusCode::OK, &stats),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/audio-devices") => match state.core.list_audio_devices() {
            Ok(devs) => json_response(StatusCode::OK, &devs),
            Err(e) => domain_err_response(e),
        },
        (Method::GET, "/backup/export") => match state.core.export_backup_json() {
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
            match state.core.execute(cmd).await {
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
            match state
                .core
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
            match state.core.record_external_playback_event(report) {
                Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                Err(e) => domain_err_response(e),
            }
        }
        (Method::GET, "/proxy/image") => {
            let Some(url) = query.get("url").filter(|s| !s.is_empty()) else {
                return error_response(StatusCode::BAD_REQUEST, "缺少 url 参数");
            };
            match state.core.proxy_bili_image(url).await {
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
            json_response(StatusCode::OK, &state.core.get_snapshot())
        }
        (Method::POST, "/remote/command") => {
            if !state.config.remote_control_enabled {
                return error_response(StatusCode::NOT_FOUND, "当前服务未开启桌面端遥控模式");
            }
            let cmd: AppCommand = match read_json_body(req, 2 * 1024 * 1024).await {
                Ok(v) => v,
                Err(r) => return r,
            };
            match state.core.execute(cmd).await {
                Ok(()) => json_response(StatusCode::OK, &json!({ "ok": true })),
                Err(e) => domain_err_response(e),
            }
        }

        // ---- Parameterized Routes ----
        _ => handle_parameterized_route(method, route, req, &state).await,
    }
}

async fn handle_parameterized_route(
    method: Method,
    route: &str,
    req: Request<Incoming>,
    state: &Arc<GatewayState>,
) -> Response<HttpBody> {
    // GET /api/v1/playlists/{id}
    if method == Method::GET {
        if let Some(raw_id) = route.strip_prefix("/playlists/") {
            if !raw_id.contains('/') {
                let id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                return match state.core.get_playlist_detail(&id) {
                    Ok(detail) => json_response(StatusCode::OK, &detail),
                    Err(e) => domain_err_response(e),
                };
            }
        }

        // GET /api/v1/tracks/{id}
        if let Some(raw_id) = route.strip_prefix("/tracks/") {
            if !raw_id.contains('/') {
                let id = percent_decode_str(raw_id).decode_utf8_lossy().to_string();
                return match state.core.get_track(&id) {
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
                    return match state.core.list_import_job_items(&job_id) {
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
                match state.core.get_cached_audio_path(&cache_key) {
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

        handle.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
