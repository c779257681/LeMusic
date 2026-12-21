use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use http::header::{CONNECTION, SEC_WEBSOCKET_ACCEPT, SEC_WEBSOCKET_KEY, UPGRADE};
use http::{Request, Response, StatusCode};
use hyper::body::Incoming;
use hyper_util::rt::TokioIo;
use lemusic_core::LeMusicCore;
use lemusic_domain::CoreEvent;
use ring::digest::{digest, SHA1_FOR_LEGACY_USE_ONLY};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::range::{empty_body, full_body, HttpBody};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

pub fn compute_accept_key(sec_ws_key: &str) -> String {
    let combined = format!("{}{WS_GUID}", sec_ws_key.trim());
    let sha1 = digest(&SHA1_FOR_LEGACY_USE_ONLY, combined.as_bytes());
    STANDARD.encode(sha1.as_ref())
}

/// Upgrade an HTTP/1.1 request to RFC 6455 WebSocket and stream CoreEvent frames to the client
pub fn handle_ws_upgrade(
    req: Request<Incoming>,
    core: Arc<LeMusicCore>,
    include_local_playback: bool,
) -> Response<HttpBody> {
    let Some(ws_key) = req
        .headers()
        .get(SEC_WEBSOCKET_KEY)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string())
    else {
        return Response::builder()
            .status(StatusCode::BAD_REQUEST)
            .body(full_body("missing Sec-WebSocket-Key"))
            .unwrap();
    };

    let accept = compute_accept_key(&ws_key);

    tokio::spawn(async move {
        match hyper::upgrade::on(req).await {
            Ok(upgraded) => {
                let io = TokioIo::new(upgraded);
                run_ws_session(io, core, include_local_playback).await;
            }
            Err(e) => {
                tracing::debug!("WebSocket upgrade failed: {e}");
            }
        }
    });

    Response::builder()
        .status(StatusCode::SWITCHING_PROTOCOLS)
        .header(UPGRADE, "websocket")
        .header(CONNECTION, "Upgrade")
        .header(SEC_WEBSOCKET_ACCEPT, accept)
        .body(empty_body())
        .unwrap()
}

async fn run_ws_session<S>(io: S, core: Arc<LeMusicCore>, include_local_playback: bool)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut reader, mut writer) = tokio::io::split(io);
    let mut rx = core.subscribe();
    let mut heartbeat = tokio::time::interval(Duration::from_secs(25));
    heartbeat.tick().await;

    // If subscribed in remote-control mode, immediately push current desktop snapshot
    if include_local_playback {
        if let Ok(json) = serde_json::to_string(&CoreEvent::PlayerSnapshot(core.get_snapshot())) {
            if write_ws_frame(&mut writer, 0x1, json.as_bytes()).await.is_err() {
                return;
            }
        }
    }

    let mut read_buf = [0u8; 2];
    loop {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    Ok(event) => {
                        let is_local_only = matches!(
                            event,
                            CoreEvent::PlayerSnapshot(_)
                                | CoreEvent::PlaybackStatusChanged { .. }
                                | CoreEvent::ProgressTick { .. }
                                | CoreEvent::SpectrumFrame { .. }
                        );
                        if is_local_only && !include_local_playback {
                            continue;
                        }
                        if let Ok(json) = serde_json::to_string(&event) {
                            if write_ws_frame(&mut writer, 0x1, json.as_bytes()).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            _ = heartbeat.tick() => {
                if write_ws_frame(&mut writer, 0x9, b"ping").await.is_err() {
                    break;
                }
            }
            res = reader.read_exact(&mut read_buf) => {
                if res.is_err() {
                    break;
                }
                let opcode = read_buf[0] & 0x0F;
                let masked = (read_buf[1] & 0x80) != 0;
                let mut len = (read_buf[1] & 0x7F) as usize;
                if len == 126 {
                    let mut ext = [0u8; 2];
                    if reader.read_exact(&mut ext).await.is_err() {
                        break;
                    }
                    len = u16::from_be_bytes(ext) as usize;
                } else if len == 127 {
                    let mut ext = [0u8; 8];
                    if reader.read_exact(&mut ext).await.is_err() {
                        break;
                    }
                    let raw = u64::from_be_bytes(ext);
                    if raw > 65536 {
                        break;
                    }
                    len = raw as usize;
                }
                if len > 65536 {
                    break;
                }
                let mut mask = [0u8; 4];
                if masked && reader.read_exact(&mut mask).await.is_err() {
                    break;
                }
                let mut payload = vec![0u8; len];
                if len > 0 && reader.read_exact(&mut payload).await.is_err() {
                    break;
                }
                if masked {
                    for (i, b) in payload.iter_mut().enumerate() {
                        *b ^= mask[i % 4];
                    }
                }
                match opcode {
                    0x8 => {
                        let _ = write_ws_frame(&mut writer, 0x8, &[]).await;
                        break;
                    }
                    0x9 => {
                        if write_ws_frame(&mut writer, 0xA, &payload).await.is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn write_ws_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    opcode: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let mut header = Vec::with_capacity(10);
    header.push(0x80 | (opcode & 0x0F));
    let len = payload.len();
    if len < 126 {
        header.push(len as u8);
    } else if len <= u16::MAX as usize {
        header.push(126);
        header.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        header.push(127);
        header.extend_from_slice(&(len as u64).to_be_bytes());
    }
    writer.write_all(&header).await?;
    if !payload.is_empty() {
        writer.write_all(payload).await?;
    }
    writer.flush().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_key_matches_spec_vector() {
        // Official RFC 6455 Section 1.3 test vector
        assert_eq!(
            compute_accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }
}
