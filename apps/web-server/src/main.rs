use std::path::PathBuf;

use lemusic_core::LeMusicCore;
use lemusic_http::{start_server, HttpServerConfig};
use lemusic_platform_server::create_server_adapters;

/// Standalone pure-Rust self-hosted LeMusic Web Server (NAS / Docker / Linux / Windows)
/// 100% shares `crates/lemusic-core` with the desktop client — zero Node.js runtime required!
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
        .map(PathBuf::from);
    let master_key = std::env::var("LEMUSIC_MASTER_KEY").ok();
    let access_password = std::env::var("LEMUSIC_ACCESS_PASSWORD")
        .ok()
        .filter(|s| !s.trim().is_empty());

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

    let adapters = create_server_adapters(data_dir, master_key.as_deref())?;
    let core = LeMusicCore::new(adapters)?;
    core.start_background_tasks();

    let mut handle = start_server(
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
        "LeMusic Server 已启动: http://{} (鉴权={}, 前端目录={:?})",
        handle.local_addr,
        if access_password.is_some() {
            "已开启访问口令"
        } else {
            "未设置口令"
        },
        dist_dir
    );
    if host != "127.0.0.1" && host != "localhost" && access_password.is_none() {
        tracing::warn!(
            "检测到监听非本机地址 ({host}) 且未设置 LEMUSIC_ACCESS_PASSWORD，公网部署强烈建议配置访问口令！"
        );
    }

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
