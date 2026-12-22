use std::path::PathBuf;

use lemusic_core::LeMusicCore;
use lemusic_http::{
    start_multi_user_server, start_server, HttpServerConfig, MultiUserRuntime, RegistrationMode,
};
use lemusic_platform_server::create_server_adapters;

/// Standalone pure-Rust self-hosted LeMusic Web Server (NAS / Docker / Linux / Windows)
/// Supports multi-user isolated accounts with shared audio disk cache by default
/// (or legacy single-password mode via `LEMUSIC_AUTH_MODE=legacy`).
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "lemusic_server=info,lemusic_http=info,lemusic_core=info".into()),
        )
        .init();

    let host = std::env::var("HOST").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port: u16 = std::env::var("PORT")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(8080);
    let bind_addr = format!("{host}:{port}");

    let data_dir = std::env::var_os("LEMUSIC_DATA_DIR")
        .or_else(|| std::env::var_os("DATA_DIR"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("lemusic_data"));
    let master_key = std::env::var("LEMUSIC_MASTER_KEY").ok();
    let access_password = std::env::var("LEMUSIC_ACCESS_PASSWORD")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let auth_mode = std::env::var("LEMUSIC_AUTH_MODE")
        .unwrap_or_else(|_| "accounts".to_string())
        .trim()
        .to_ascii_lowercase();
    let registration_mode =
        RegistrationMode::from_env_str(std::env::var("LEMUSIC_REGISTRATION_MODE").ok().as_deref());

    let dist_dir = std::env::var_os("LEMUSIC_WEB_DIST")
        .map(PathBuf::from)
        .or_else(|| {
            for candidate in ["apps/web-app/dist", "web-app/dist", "./dist"] {
                let p = PathBuf::from(candidate);
                if p.join("index.html").exists() {
                    return Some(p);
                }
            }
            None
        });

    let mut handle = if auth_mode == "legacy" || auth_mode == "password" {
        let adapters = create_server_adapters(Some(data_dir.clone()), master_key.as_deref())?;
        let core = LeMusicCore::new(adapters)?;
        core.start_headless_tasks();

        let h = start_server(
            core,
            HttpServerConfig {
                bind_addr: bind_addr.clone(),
                dist_dir: dist_dir.clone(),
                access_password: access_password.clone(),
                mode: "server".to_string(),
                remote_control_enabled: false,
            },
        )
        .await?;

        tracing::info!(
            "LeMusic Server 已启动 (单用户兼容模式): http://{} (鉴权={}, 前端目录={:?})",
            h.local_addr,
            if access_password.is_some() {
                "访问口令"
            } else {
                "无口令"
            },
            dist_dir
        );
        h
    } else {
        let runtime = MultiUserRuntime::new(data_dir.clone(), master_key, registration_mode)?;
        let user_count = runtime.accounts().count_users().unwrap_or(0);
        let h = start_multi_user_server(
            runtime,
            HttpServerConfig {
                bind_addr: bind_addr.clone(),
                dist_dir: dist_dir.clone(),
                access_password: access_password.clone(),
                mode: "server".to_string(),
                remote_control_enabled: false,
            },
        )
        .await?;

        tracing::info!(
            "LeMusic Server 已启动 (多账户隔离 + 共享音频缓存): http://{} (已有账号={}, 注册策略={}, 首次初始化口令保护={}, 前端目录={:?})",
            h.local_addr,
            user_count,
            registration_mode.as_str(),
            access_password.is_some(),
            dist_dir
        );
        if user_count == 0 && host != "127.0.0.1" && host != "localhost" && access_password.is_none()
        {
            tracing::warn!(
                "检测到公网监听 ({host}) 且尚未初始化管理员账号，建议设置 LEMUSIC_ACCESS_PASSWORD 保护首次管理员创建！"
            );
        }
        h
    };

    wait_for_shutdown().await;
    tracing::info!("收到退出信号，正在优雅关闭 LeMusic Server...");
    handle.shutdown();
    Ok(())
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}
