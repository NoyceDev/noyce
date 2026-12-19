//! WebSocket H.264 stream relay for the Device pane (`/api/v1/device/stream`).
//!
//! Local only: remote viewers get the screenshot loop (D5). Each socket holds a
//! [`Subscription`]; closing the socket drops it, and the last drop stops the scrcpy stream.

use crate::api::{AppState, validate_pty_auth};
use crate::device::scrcpy::{FrameGate, ScrcpyFrame, Subscription};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use serde::Deserialize;
use std::time::Duration;
use tokio::sync::broadcast::error::RecvError;

/// With no frame for this long the screen is simply static: keep the socket alive and check
/// the stream, instead of declaring it stalled.
const IDLE_CHECK: Duration = Duration::from_secs(3);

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
    validate_pty_auth(&headers, query.token.as_deref(), &state.bearer_token).inspect_err(
        |status| tracing::warn!(%status, "device video socket refused: authentication failed"),
    )?;
    let serial = noyce_core::device::validate_adb_serial(&query.serial).map_err(|_| {
        tracing::warn!("device video socket refused: invalid serial");
        StatusCode::BAD_REQUEST
    })?;
    Ok(ws.on_upgrade(move |socket| relay_scrcpy_ws(socket, serial)))
}

fn packet(frame: &ScrcpyFrame) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(17 + frame.payload.len());
    pkt.push(u8::from(frame.is_config) | (u8::from(frame.is_keyframe) << 1));
    pkt.extend_from_slice(&frame.width.to_le_bytes());
    pkt.extend_from_slice(&frame.height.to_le_bytes());
    pkt.extend_from_slice(&frame.pts.to_le_bytes());
    pkt.extend_from_slice(&frame.payload);
    pkt
}

async fn send_fallback(socket: &mut WebSocket, reason: &str) {
    let msg = serde_json::json!({"type": "fallback", "reason": reason}).to_string();
    let _ = socket.send(Message::Text(msg.into())).await;
}

/// Tells the viewer the stream ended, with the recorded reason when there is one.
async fn send_ended(socket: &mut WebSocket, serial: &str) {
    let reason = crate::device::scrcpy::last_failure(serial)
        .unwrap_or_else(|| "The device stream ended.".to_owned());
    send_fallback(socket, &reason).await;
}

async fn relay_scrcpy_ws(mut socket: WebSocket, serial: String) {
    let mut sub: Subscription = match crate::device::scrcpy::acquire(&serial).await {
        Ok(sub) => sub,
        Err(reason) => {
            send_fallback(&mut socket, &reason).await;
            return;
        }
    };
    let mut gate = FrameGate::new();
    if let Some(config) = sub.config.take()
        && socket
            .send(Message::Binary(packet(&config).into()))
            .await
            .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            inbound = socket.recv() => match inbound {
                Some(Ok(Message::Text(text))) => {
                    if let Ok(req) = serde_json::from_str::<serde_json::Value>(text.as_str())
                        && let Err(msg) = crate::device::scrcpy::local_control(&serial, &req).await
                    {
                        let err = serde_json::json!({"type": "control_error", "message": msg});
                        let _ = socket.send(Message::Text(err.to_string().into())).await;
                    }
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            frame = tokio::time::timeout(IDLE_CHECK, sub.rx.recv()) => match frame {
                Ok(Ok(frame)) => {
                    if gate.admit(&frame)
                        && socket.send(Message::Binary(packet(&frame).into())).await.is_err()
                    {
                        break;
                    }
                }
                Ok(Err(RecvError::Lagged(_))) => {
                    // Frames were lost: drop deltas until the next keyframe and ask for one.
                    gate.on_lag();
                    crate::device::scrcpy::request_keyframe(&serial).await;
                }
                Ok(Err(RecvError::Closed)) => {
                    send_ended(&mut socket, &serial).await;
                    break;
                }
                Err(_) => {
                    // No frame: a static screen. Only a dead stream or viewer ends the relay.
                    if !crate::device::scrcpy::is_active(&serial).await {
                        send_ended(&mut socket, &serial).await;
                        break;
                    }
                    if socket.send(Message::Ping(Vec::new().into())).await.is_err() {
                        break;
                    }
                }
            },
        }
    }
}
