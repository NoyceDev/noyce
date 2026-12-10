//! WebSocket H.264 stream relay for the Device pane (`/api/v1/device/stream`).

use crate::api::{AppState, validate_pty_auth};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;
use std::time::Duration;

#[derive(Debug, Deserialize)]
pub(super) struct DeviceStreamQuery {
    pub serial: String,
    pub token: Option<String>,
}

/// Upgrades to a local authenticated WebSocket that relays scrcpy H.264 frames.
pub(super) async fn device_stream_handler(
    headers: HeaderMap,
    Query(query): Query<DeviceStreamQuery>,
    State(state): State<AppState>,
    ws: WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    validate_pty_auth(&headers, query.token.as_deref(), &state.bearer_token)?;
    let serial = noyce_core::device::validate_adb_serial(&query.serial)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    Ok(ws.on_upgrade(move |socket| relay_scrcpy_ws(socket, serial)))
}

async fn relay_scrcpy_ws(mut socket: WebSocket, serial: String) {
    let mut rx = match crate::device::scrcpy::subscribe(&serial).await {
        Some(rx) => rx,
        None => match crate::device::scrcpy::start_stream(&serial).await {
            Ok(_) => match crate::device::scrcpy::subscribe(&serial).await {
                Some(rx) => rx,
                None => {
                    let _ = socket
                        .send(Message::Text(
                            r#"{"type":"fallback","reason":"Stream ended immediately"}"#.into(),
                        ))
                        .await;
                    return;
                }
            },
            Err(reason) => {
                let msg = serde_json::json!({"type": "fallback", "reason": reason}).to_string();
                let _ = socket.send(Message::Text(msg.into())).await;
                return;
            }
        },
    };

    loop {
        match tokio::time::timeout(Duration::from_secs(3), rx.recv()).await {
            Ok(Ok(frame)) => {
                let mut pkt = Vec::with_capacity(17 + frame.payload.len());
                let flags = u8::from(frame.is_config) | (u8::from(frame.is_keyframe) << 1);
                pkt.push(flags);
                pkt.extend_from_slice(&frame.width.to_le_bytes());
                pkt.extend_from_slice(&frame.height.to_le_bytes());
                pkt.extend_from_slice(&frame.pts.to_le_bytes());
                pkt.extend_from_slice(&frame.payload);
                if socket.send(Message::Binary(pkt.into())).await.is_err() {
                    break;
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => continue,
            _ => {
                let _ = socket
                    .send(Message::Text(
                        r#"{"type":"fallback","reason":"H.264 stream stalled > 3s"}"#.into(),
                    ))
                    .await;
                break;
            }
        }
    }
}
