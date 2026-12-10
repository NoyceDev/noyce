//! Embedded scrcpy-server v3.1 manager, H.264 stream reader, and control socket writer.

use noyce_core::device::{
    ScrcpyVideoHeader, build_scrcpy_keycode_msg, build_scrcpy_text_msg, build_scrcpy_touch_msg,
    parse_scrcpy_frame_header, parse_scrcpy_video_header, validate_adb_serial,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Child;
use tokio::sync::{Mutex, broadcast};

/// Pinned Genymobile/scrcpy server version (Apache-2.0).
pub(crate) const SCRCPY_SERVER_VERSION: &str = "3.1";
/// Pinned SHA-256 of `crates/daemon/assets/scrcpy-server-v3.1`.
pub(crate) const SCRCPY_SERVER_SHA256: &str =
    "958f0944a62f23b1f33a16e9eb14844c1a04b882ca175a738c16d23cb22b86c0";
const SCRCPY_SERVER_BYTES: &[u8] = include_bytes!("../../assets/scrcpy-server-v3.1");

/// One H.264 frame packet relayed to WebCodecs in the console.
#[derive(Debug, Clone)]
pub(crate) struct ScrcpyFrame {
    pub is_config: bool,
    pub is_keyframe: bool,
    pub pts: u64,
    pub width: u32,
    pub height: u32,
    pub payload: Vec<u8>,
}

struct ActiveStream {
    child: Child,
    port: u16,
    header: ScrcpyVideoHeader,
    tx: broadcast::Sender<ScrcpyFrame>,
    control: Mutex<Option<TcpStream>>,
}

static STREAMS: LazyLock<Mutex<HashMap<String, std::sync::Arc<ActiveStream>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Verifies the embedded `scrcpy-server` SHA-256 and writes it to a temp path.
pub(crate) fn extract_verified_server() -> Result<std::path::PathBuf, String> {
    let digest = Sha256::digest(SCRCPY_SERVER_BYTES);
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    if hex != SCRCPY_SERVER_SHA256 {
        return Err(format!(
            "scrcpy-server SHA-256 mismatch: expected {SCRCPY_SERVER_SHA256}, got {hex}"
        ));
    }
    let path =
        std::env::temp_dir().join(format!("noyce-scrcpy-server-{SCRCPY_SERVER_VERSION}.jar"));
    if !path.exists() {
        std::fs::write(&path, SCRCPY_SERVER_BYTES)
            .map_err(|e| format!("Failed to write scrcpy-server temp file: {e}"))?;
    }
    Ok(path)
}

async fn pick_free_port() -> Result<u16, String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| format!("Could not bind ephemeral port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not read local addr: {e}"))?
        .port();
    drop(listener);
    Ok(port)
}

/// Starts `scrcpy-server` on `serial` and begins reading H.264 frames.
pub(crate) async fn start_stream(serial: &str) -> Result<ScrcpyVideoHeader, String> {
    let serial = validate_adb_serial(serial)?;
    if let Some(existing) = STREAMS.lock().await.get(&serial) {
        return Ok(existing.header.clone());
    }
    let jar_path = extract_verified_server()?;
    let jar_str = jar_path.to_string_lossy().into_owned();
    let (ok, _, err) = super::android::run_adb_timeout(
        &[
            "-s",
            &serial,
            "push",
            &jar_str,
            "/data/local/tmp/scrcpy-server.jar",
        ],
        Duration::from_secs(15),
    )
    .await?;
    if !ok {
        return Err(format!("Failed to push scrcpy-server: {}", err.trim()));
    }

    let port = pick_free_port().await?;
    let scid = format!(
        "{:08x}",
        (chrono::Utc::now().timestamp_millis() as u32) & 0x7FFF_FFFF
    );
    let socket_name = format!("localabstract:scrcpy_{scid}");
    let tcp_spec = format!("tcp:{port}");
    let (ok, _, err) = super::android::run_adb_timeout(
        &["-s", &serial, "forward", &tcp_spec, &socket_name],
        Duration::from_secs(10),
    )
    .await?;
    if !ok {
        return Err(format!("Failed to forward scrcpy socket: {}", err.trim()));
    }

    let scid_arg = format!("scid={scid}");
    let mut child = tokio::process::Command::new("adb")
        .args([
            "-s",
            &serial,
            "shell",
            "CLASSPATH=/data/local/tmp/scrcpy-server.jar",
            "app_process",
            "/",
            "com.genymobile.scrcpy.Server",
            SCRCPY_SERVER_VERSION,
            &scid_arg,
            "log_level=info",
            "video=true",
            "audio=false",
            "control=true",
            "tunnel_forward=true",
            "send_frame_meta=true",
            "send_codec_meta=true",
            "send_device_meta=true",
            "max_size=1280",
            "video_bit_rate=4000000",
            "max_fps=30",
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("Failed to spawn scrcpy-server: {e}"))?;

    // Wait briefly for server socket to listen, then connect video + control sockets.
    let mut video_stream = None;
    for _ in 0..20 {
        if let Ok(Ok(s)) = tokio::time::timeout(
            Duration::from_millis(250),
            TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        {
            video_stream = Some(s);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let Some(mut video) = video_stream else {
        let _ = child.kill().await;
        return Err("scrcpy-server did not open video socket in time".to_owned());
    };

    // Dummy byte on forward tunnel.
    let mut dummy = [0u8; 1];
    if tokio::time::timeout(Duration::from_secs(3), video.read_exact(&mut dummy))
        .await
        .is_err()
    {
        let _ = child.kill().await;
        return Err("scrcpy-server handshake timed out".to_owned());
    }

    let control = TcpStream::connect(("127.0.0.1", port)).await.ok();

    let mut hdr_buf = [0u8; 76];
    tokio::time::timeout(Duration::from_secs(3), video.read_exact(&mut hdr_buf))
        .await
        .map_err(|_| "Timed out reading scrcpy video header".to_owned())?
        .map_err(|e| format!("Failed reading scrcpy video header: {e}"))?;
    let header = parse_scrcpy_video_header(&hdr_buf)?;
    let (tx, _) = broadcast::channel(64);
    let stream_arc = std::sync::Arc::new(ActiveStream {
        child,
        port,
        header: header.clone(),
        tx: tx.clone(),
        control: Mutex::new(control),
    });
    STREAMS.lock().await.insert(serial.clone(), stream_arc);

    let serial_clone = serial.clone();
    let width = header.width;
    let height = header.height;
    tokio::spawn(async move {
        let mut fhdr = [0u8; 12];
        loop {
            match tokio::time::timeout(Duration::from_secs(3), video.read_exact(&mut fhdr)).await {
                Ok(Ok(_)) => {}
                _ => break,
            }
            let Ok(meta) = parse_scrcpy_frame_header(&fhdr) else {
                break;
            };
            if meta.size > 16 * 1024 * 1024 {
                break;
            }
            let mut payload = vec![0u8; meta.size as usize];
            if tokio::time::timeout(Duration::from_secs(3), video.read_exact(&mut payload))
                .await
                .is_err()
            {
                break;
            }
            let _ = tx.send(ScrcpyFrame {
                is_config: meta.is_config,
                is_keyframe: meta.is_keyframe,
                pts: meta.pts,
                width,
                height,
                payload,
            });
        }
        let _ = stop_stream(&serial_clone).await;
    });

    Ok(header)
}

/// Stops an active scrcpy stream and removes its adb forward.
pub(crate) async fn stop_stream(serial: &str) -> Result<(), String> {
    if let Some(arc) = STREAMS.lock().await.remove(serial)
        && let Ok(mut active) = std::sync::Arc::try_unwrap(arc)
    {
        let _ = active.child.kill().await;
        let tcp_spec = format!("tcp:{}", active.port);
        let _ = super::android::run_adb_timeout(
            &["-s", serial, "forward", "--remove", &tcp_spec],
            Duration::from_secs(5),
        )
        .await;
    }
    Ok(())
}

/// Subscribes to H.264 frames for `serial` if a stream is active.
pub(crate) async fn subscribe(serial: &str) -> Option<broadcast::Receiver<ScrcpyFrame>> {
    STREAMS.lock().await.get(serial).map(|s| s.tx.subscribe())
}

/// Returns `true` if a scrcpy stream is currently active for `serial`.
pub(crate) async fn is_active(serial: &str) -> bool {
    STREAMS.lock().await.contains_key(serial)
}

/// Sends a control message over the active scrcpy control socket if connected.
pub(crate) async fn send_control(serial: &str, bytes: &[u8]) -> Result<(), String> {
    let guard = STREAMS.lock().await;
    let Some(stream) = guard.get(serial).cloned() else {
        return Err("No active scrcpy stream".to_owned());
    };
    drop(guard);
    let mut ctrl_guard = stream.control.lock().await;
    let Some(ref mut sock) = *ctrl_guard else {
        return Err("scrcpy control socket unavailable".to_owned());
    };
    sock.write_all(bytes)
        .await
        .map_err(|e| format!("Failed writing scrcpy control message: {e}"))
}

pub(crate) async fn remote_start(request: &Value) -> Value {
    let Some(serial) = request.get("serial").and_then(Value::as_str) else {
        return json!({"type":"error","message":"Missing serial"});
    };
    match start_stream(serial).await {
        Ok(hdr) => json!({
            "type": "device_scrcpy_started",
            "serial": serial,
            "device_name": hdr.device_name,
            "width": hdr.width,
            "height": hdr.height,
            "codec": "h264",
        }),
        Err(msg) => json!({
            "type": "device_scrcpy_fallback",
            "serial": serial,
            "reason": msg,
        }),
    }
}

pub(crate) async fn remote_stop(request: &Value) -> Value {
    let Some(serial) = request.get("serial").and_then(Value::as_str) else {
        return json!({"type":"error","message":"Missing serial"});
    };
    let _ = stop_stream(serial).await;
    json!({"type":"device_scrcpy_stopped","serial":serial})
}

pub(crate) async fn remote_control(request: &Value) -> Value {
    let Some(serial) = request.get("serial").and_then(Value::as_str) else {
        return json!({"type":"error","message":"Missing serial"});
    };
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
    let res = match kind {
        "tap" => {
            let x = request.get("x").and_then(Value::as_i64).unwrap_or(0) as i32;
            let y = request.get("y").and_then(Value::as_i64).unwrap_or(0) as i32;
            let w = request.get("width").and_then(Value::as_u64).unwrap_or(1080) as u16;
            let h = request
                .get("height")
                .and_then(Value::as_u64)
                .unwrap_or(1920) as u16;
            let down = build_scrcpy_touch_msg(0, 1, x, y, w, h);
            let up = build_scrcpy_touch_msg(1, 1, x, y, w, h);
            let mut buf = Vec::with_capacity(64);
            buf.extend_from_slice(&down);
            buf.extend_from_slice(&up);
            send_control(serial, &buf).await
        }
        "text" => {
            let txt = request.get("text").and_then(Value::as_str).unwrap_or("");
            let msg = build_scrcpy_text_msg(txt);
            send_control(serial, &msg).await
        }
        "key" => {
            let keycode = request.get("keycode").and_then(Value::as_u64).unwrap_or(4) as u32;
            let down = build_scrcpy_keycode_msg(0, keycode, 0);
            let up = build_scrcpy_keycode_msg(1, keycode, 0);
            let mut buf = Vec::with_capacity(28);
            buf.extend_from_slice(&down);
            buf.extend_from_slice(&up);
            send_control(serial, &buf).await
        }
        _ => Err("Unsupported scrcpy control kind".to_owned()),
    };
    match res {
        Ok(()) => json!({"type":"device_scrcpy_control_ack","serial":serial,"kind":kind}),
        Err(msg) => json!({"type":"error","message":msg}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_scrcpy_server_matches_pinned_sha256() {
        let path = extract_verified_server().expect("sha256 must match pinned server");
        assert!(path.exists());
    }
}
