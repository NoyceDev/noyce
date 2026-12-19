//! Embedded scrcpy-server v3.1 manager, H.264 stream reader, and control socket writer.
//!
//! One stream per device is shared by every WebSocket viewer. Viewers hold a [`Subscription`];
//! when the last one is dropped (socket closed, pane closed) the stream is torn down: the
//! `adb shell` child is killed, the `adb forward` is removed and the pushed jar is deleted.
//! [`shutdown_all`] does the same for every stream when the daemon exits. Children are also
//! spawned with `kill_on_drop` so they do not outlive the daemon on a crash path where the
//! normal teardown never runs. Windows has no job object in `noyce-platform`; the fallback is
//! `kill_on_drop`, `shutdown_all` on Ctrl+C, and the device-side server exiting when its
//! `adb shell` session closes.

use noyce_core::device::{
    ScrcpyVideoHeader, build_scrcpy_keycode_msg, build_scrcpy_text_msg, build_scrcpy_touch_msg,
    parse_scrcpy_frame_header, parse_scrcpy_video_header, scrcpy_keycode, validate_adb_serial,
    validate_scrcpy_tap,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::process::Child;
use tokio::sync::{Mutex, broadcast, watch};

/// Pinned Genymobile/scrcpy server version (Apache-2.0).
pub(crate) const SCRCPY_SERVER_VERSION: &str = "3.1";
/// Pinned SHA-256 of `crates/daemon/assets/scrcpy-server-v3.1`.
pub(crate) const SCRCPY_SERVER_SHA256: &str =
    "958f0944a62f23b1f33a16e9eb14844c1a04b882ca175a738c16d23cb22b86c0";
const SCRCPY_SERVER_BYTES: &[u8] = include_bytes!("../../assets/scrcpy-server-v3.1");

/// H.264 FourCC the handshake must announce.
const CODEC_H264: u32 = 0x6832_3634;
/// Largest relayed frame; a bigger packet is a protocol error and ends the stream.
pub(crate) const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
/// Frames buffered per viewer before it lags.
const CHANNEL_FRAMES: usize = 16;
// Upper bound on bytes queued per viewer (`CHANNEL_FRAMES` frames of at most `MAX_FRAME_BYTES`).
const _: () = assert!(CHANNEL_FRAMES * MAX_FRAME_BYTES <= 64 * 1024 * 1024);
/// A frame body must arrive within this long once its header was read.
const PAYLOAD_TIMEOUT: Duration = Duration::from_secs(10);
/// `SC_CONTROL_MSG_TYPE_RESET_VIDEO`: asks the encoder for a fresh keyframe.
const RESET_VIDEO_MSG: [u8; 1] = [17];
/// Tries to reach the server's video socket, about 100 ms apart: it needs a moment to start.
const VIDEO_CONNECT_ATTEMPTS: usize = 50;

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

/// Drops delta frames after a gap until the next keyframe, so a decoder never sees a broken
/// reference chain. Config packets always pass.
#[derive(Debug)]
pub(crate) struct FrameGate {
    waiting_keyframe: bool,
}

impl FrameGate {
    /// A new viewer starts by waiting for a keyframe.
    pub(crate) fn new() -> Self {
        Self {
            waiting_keyframe: true,
        }
    }

    /// Call after a lagged receive: frames were lost.
    pub(crate) fn on_lag(&mut self) {
        self.waiting_keyframe = true;
    }

    /// Returns whether `frame` may be forwarded.
    pub(crate) fn admit(&mut self, frame: &ScrcpyFrame) -> bool {
        if frame.is_config {
            return true;
        }
        if self.waiting_keyframe {
            if !frame.is_keyframe {
                return false;
            }
            self.waiting_keyframe = false;
        }
        true
    }
}

struct ActiveStream {
    serial: String,
    adb: PathBuf,
    child: Mutex<Option<Child>>,
    port: u16,
    device_jar: String,
    header: ScrcpyVideoHeader,
    tx: broadcast::Sender<ScrcpyFrame>,
    control: Mutex<Option<TcpStream>>,
    config: std::sync::Mutex<Option<ScrcpyFrame>>,
    subscribers: AtomicUsize,
    torn_down: AtomicBool,
    shutdown: watch::Sender<bool>,
}

/// A viewer's handle on a shared stream. Dropping the last one stops the stream.
pub(crate) struct Subscription {
    pub rx: broadcast::Receiver<ScrcpyFrame>,
    /// Latest codec config packet, to send before the first keyframe.
    pub config: Option<ScrcpyFrame>,
    stream: Arc<ActiveStream>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if self.stream.subscribers.fetch_sub(1, Ordering::SeqCst) == 1
            && let Ok(handle) = tokio::runtime::Handle::try_current()
        {
            let stream = self.stream.clone();
            handle.spawn(async move { stop_if_current(&stream).await });
        }
    }
}

static STREAMS: LazyLock<Mutex<HashMap<String, Arc<ActiveStream>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Why live video last stopped or failed to start, per device, for the readiness checklist.
static LAST_FAILURE: LazyLock<std::sync::Mutex<HashMap<String, String>>> =
    LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));
/// Serializes stream starts so two viewers never start two servers for one device.
static START_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TEST_JAR_DIR: PathBuf;
}

fn random_hex(bytes: usize) -> Result<String, String> {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).map_err(|e| format!("No randomness available: {e}"))?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Per-user private folder for the extracted jar (`<noyce home>/device`, mode 0700).
fn private_jar_dir() -> Result<PathBuf, String> {
    #[cfg(test)]
    let dir = TEST_JAR_DIR
        .try_with(|p| p.clone())
        .unwrap_or_else(|_| noyce_platform::noyce_home().join("device"));
    #[cfg(not(test))]
    let dir = noyce_platform::noyce_home().join("device");
    create_private_dir(&dir)?;
    Ok(dir)
}

fn create_private_dir(dir: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("Could not create private device folder: {e}"))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
            .map_err(|e| format!("Could not create private device folder: {e}"))
    }
}

/// Verifies the embedded `scrcpy-server` SHA-256 and writes it to a new, unpredictable file in
/// `dir` (`create_new`, mode 0600). Never reuses an existing path.
pub(crate) fn extract_verified_server_in(dir: &Path) -> Result<PathBuf, String> {
    let hex = sha256_hex(SCRCPY_SERVER_BYTES);
    if hex != SCRCPY_SERVER_SHA256 {
        return Err(format!(
            "scrcpy-server SHA-256 mismatch: expected {SCRCPY_SERVER_SHA256}, got {hex}"
        ));
    }
    let path = dir.join(format!(
        "scrcpy-server-{SCRCPY_SERVER_VERSION}-{}.jar",
        random_hex(8)?
    ));
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts
        .open(&path)
        .map_err(|e| format!("Failed to create scrcpy-server temp file: {e}"))?;
    std::io::Write::write_all(&mut file, SCRCPY_SERVER_BYTES)
        .map_err(|e| format!("Failed to write scrcpy-server temp file: {e}"))?;
    Ok(path)
}

/// Re-reads `path` and checks the pinned hash; call right before pushing.
pub(crate) fn verify_server_file(path: &Path) -> Result<(), String> {
    let bytes =
        std::fs::read(path).map_err(|e| format!("Could not re-read scrcpy-server file: {e}"))?;
    if sha256_hex(&bytes) != SCRCPY_SERVER_SHA256 {
        return Err("scrcpy-server file changed on disk; refusing to push it.".to_owned());
    }
    Ok(())
}

/// Extracts the verified server into the private per-user folder.
pub(crate) fn extract_verified_server() -> Result<PathBuf, String> {
    extract_verified_server_in(&private_jar_dir()?)
}

/// Parses the port that `adb forward tcp:0 ...` prints.
pub(crate) fn parse_forward_port(stdout: &[u8]) -> Result<u16, String> {
    String::from_utf8_lossy(stdout)
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|p| *p > 0)
        .ok_or_else(|| "adb forward did not report a local port".to_owned())
}

async fn adb(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<(bool, Vec<u8>, String), String> {
    super::android::run_adb_with(program, args, timeout).await
}

/// Starts `scrcpy-server` on `serial` (or joins the running one) and returns a viewer handle.
pub(crate) async fn acquire(serial: &str) -> Result<Subscription, String> {
    let serial = validate_adb_serial(serial)?;
    let _start = START_LOCK.lock().await;
    if let Some(existing) = STREAMS.lock().await.get(&serial).cloned() {
        return Ok(join(&existing));
    }
    let stream = start_server(&serial)
        .await
        .inspect_err(|error| record_failure(&serial, "daemon", error))?;
    if let Ok(mut map) = LAST_FAILURE.lock() {
        map.remove(&serial);
    }
    tracing::info!("device video stream started");
    STREAMS.lock().await.insert(serial, stream.clone());
    Ok(join(&stream))
}

/// Logs why live video failed for `serial` and keeps the reason for the readiness checklist.
/// `origin` says who saw it: the daemon, or the console (decoder, blocked socket).
pub(crate) fn record_failure(serial: &str, origin: &str, reason: &str) {
    // Debug formatting escapes newlines, so a reason cannot forge extra log lines.
    let reason: String = reason.chars().take(300).collect();
    tracing::warn!(origin, reason = ?reason, "device live video unavailable; the Device pane uses screenshots");
    if let Ok(mut map) = LAST_FAILURE.lock() {
        map.insert(serial.to_owned(), reason);
    }
}

/// The last recorded live-video failure for `serial`, if any.
pub(crate) fn last_failure(serial: &str) -> Option<String> {
    LAST_FAILURE.lock().ok()?.get(serial).cloned()
}

fn join(stream: &Arc<ActiveStream>) -> Subscription {
    stream.subscribers.fetch_add(1, Ordering::SeqCst);
    Subscription {
        rx: stream.tx.subscribe(),
        config: stream.config.lock().ok().and_then(|c| c.clone()),
        stream: stream.clone(),
    }
}

/// Kills the server process, removes the adb forward and the pushed jar. Runs once per stream.
async fn teardown(stream: &Arc<ActiveStream>) {
    if stream.torn_down.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = stream.shutdown.send(true);
    if let Some(mut child) = stream.child.lock().await.take() {
        let _ = child.kill().await;
    }
    let tcp_spec = format!("tcp:{}", stream.port);
    let t = Duration::from_secs(5);
    let _ = adb(
        &stream.adb,
        &["-s", &stream.serial, "forward", "--remove", &tcp_spec],
        t,
    )
    .await;
    let _ = adb(
        &stream.adb,
        &[
            "-s",
            &stream.serial,
            "shell",
            "rm",
            "-f",
            &stream.device_jar,
        ],
        t,
    )
    .await;
}

async fn stop_if_current(stream: &Arc<ActiveStream>) {
    {
        let mut map = STREAMS.lock().await;
        if map
            .get(&stream.serial)
            .is_some_and(|cur| Arc::ptr_eq(cur, stream))
        {
            map.remove(&stream.serial);
        }
    }
    teardown(stream).await;
}

async fn start_server(serial: &str) -> Result<Arc<ActiveStream>, String> {
    let adb_path = super::android::adb_program();
    let jar_path = extract_verified_server()?;
    let device_jar = format!("/data/local/tmp/noyce-scrcpy-{}.jar", random_hex(8)?);
    let pushed = async {
        verify_server_file(&jar_path)?;
        let jar_str = jar_path.to_string_lossy().into_owned();
        adb(
            &adb_path,
            &["-s", serial, "push", &jar_str, &device_jar],
            Duration::from_secs(15),
        )
        .await
    }
    .await;
    let _ = std::fs::remove_file(&jar_path);
    let (ok, _, err) = pushed?;
    if !ok {
        return Err(format!("Failed to push scrcpy-server: {}", err.trim()));
    }

    let scid = random_hex(4).map(|h| {
        let n = u32::from_str_radix(&h, 16).unwrap_or(1) & 0x7FFF_FFFF;
        format!("{n:08x}")
    })?;
    let socket_name = format!("localabstract:scrcpy_{scid}");
    // `tcp:0` lets adb pick the port, so there is no pick-then-bind race with other processes.
    let (ok, out, err) = adb(
        &adb_path,
        &["-s", serial, "forward", "tcp:0", &socket_name],
        Duration::from_secs(10),
    )
    .await?;
    if !ok {
        remove_device_jar(&adb_path, serial, &device_jar).await;
        return Err(format!("Failed to forward scrcpy socket: {}", err.trim()));
    }
    let port = match parse_forward_port(&out) {
        Ok(p) => p,
        Err(e) => {
            remove_device_jar(&adb_path, serial, &device_jar).await;
            return Err(e);
        }
    };

    let classpath = format!("CLASSPATH={device_jar}");
    let scid_arg = format!("scid={scid}");
    let spawned = super::android::adb_command(&adb_path)
        .args([
            "-s",
            serial,
            "shell",
            &classpath,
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
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn();
    let child = match spawned {
        Ok(c) => c,
        Err(e) => {
            remove_forward(&adb_path, serial, port).await;
            remove_device_jar(&adb_path, serial, &device_jar).await;
            return Err(format!("Failed to spawn scrcpy-server: {e}"));
        }
    };

    let (tx, _) = broadcast::channel(CHANNEL_FRAMES);
    let (shutdown, _) = watch::channel(false);
    let handshake = handshake(port).await;
    let (video, control, header) = match handshake {
        Ok(parts) => parts,
        Err(e) => {
            let stream = Arc::new(ActiveStream {
                serial: serial.to_owned(),
                adb: adb_path,
                child: Mutex::new(Some(child)),
                port,
                device_jar,
                header: ScrcpyVideoHeader {
                    device_name: String::new(),
                    codec_id: 0,
                    width: 0,
                    height: 0,
                },
                tx,
                control: Mutex::new(None),
                config: std::sync::Mutex::new(None),
                subscribers: AtomicUsize::new(0),
                torn_down: AtomicBool::new(false),
                shutdown,
            });
            teardown(&stream).await;
            return Err(e);
        }
    };
    let stream = Arc::new(ActiveStream {
        serial: serial.to_owned(),
        adb: adb_path,
        child: Mutex::new(Some(child)),
        port,
        device_jar,
        header: header.clone(),
        tx,
        control: Mutex::new(Some(control)),
        config: std::sync::Mutex::new(None),
        subscribers: AtomicUsize::new(0),
        torn_down: AtomicBool::new(false),
        shutdown,
    });
    spawn_reader(stream.clone(), video);
    spawn_child_watch(stream.clone());
    Ok(stream)
}

async fn remove_forward(program: &Path, serial: &str, port: u16) {
    let spec = format!("tcp:{port}");
    let _ = adb(
        program,
        &["-s", serial, "forward", "--remove", &spec],
        Duration::from_secs(5),
    )
    .await;
}

async fn remove_device_jar(program: &Path, serial: &str, device_jar: &str) {
    let _ = adb(
        program,
        &["-s", serial, "shell", "rm", "-f", device_jar],
        Duration::from_secs(5),
    )
    .await;
}

/// Connects the video and control sockets and verifies the scrcpy forward-tunnel handshake:
/// the first socket receives a dummy byte, then a 64-byte device name and H.264 codec meta; the
/// control socket must stay open and silent. A stranger on the port fails these checks.
async fn handshake(port: u16) -> Result<(TcpStream, TcpStream, ScrcpyVideoHeader), String> {
    // adb accepts a forwarded connection before the server on the device listens, then closes it
    // at once, so a connection counts only once the server's first (dummy) byte arrives. The
    // server takes a second or two to start, so keep retrying, as scrcpy's own client does.
    let mut video = None;
    let mut last_error = "scrcpy-server did not open video socket in time".to_owned();
    for _ in 0..VIDEO_CONNECT_ATTEMPTS {
        if let Ok(Ok(mut s)) = tokio::time::timeout(
            Duration::from_millis(250),
            TcpStream::connect(("127.0.0.1", port)),
        )
        .await
        {
            let mut dummy = [0u8; 1];
            match tokio::time::timeout(Duration::from_secs(1), s.read_exact(&mut dummy)).await {
                Ok(Ok(_)) => {
                    video = Some(s);
                    break;
                }
                Ok(Err(e)) => last_error = format!("scrcpy-server handshake failed: {e}"),
                Err(_) => last_error = "scrcpy-server handshake timed out".to_owned(),
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let Some(mut video) = video else {
        return Err(last_error);
    };

    let mut control = TcpStream::connect(("127.0.0.1", port))
        .await
        .map_err(|e| format!("Could not open scrcpy control socket: {e}"))?;

    let mut hdr_buf = [0u8; 76];
    tokio::time::timeout(Duration::from_secs(3), video.read_exact(&mut hdr_buf))
        .await
        .map_err(|_| "Timed out reading scrcpy video header".to_owned())?
        .map_err(|e| format!("Failed reading scrcpy video header: {e}"))?;
    let header = parse_scrcpy_video_header(&hdr_buf)?;
    if header.codec_id != CODEC_H264 || header.width == 0 || header.height == 0 {
        return Err("Unexpected scrcpy handshake; the port is not a scrcpy-server.".to_owned());
    }

    let mut probe = [0u8; 1];
    match tokio::time::timeout(Duration::from_millis(300), control.read(&mut probe)).await {
        Err(_) => {}
        Ok(Ok(0)) => return Err("scrcpy control socket closed during handshake".to_owned()),
        Ok(Ok(_)) => return Err("Unexpected data on scrcpy control socket".to_owned()),
        Ok(Err(e)) => return Err(format!("scrcpy control socket error: {e}")),
    }
    Ok((video, control, header))
}

fn spawn_reader(stream: Arc<ActiveStream>, mut video: TcpStream) {
    tokio::spawn(async move {
        let mut shutdown = stream.shutdown.subscribe();
        let width = stream.header.width;
        let height = stream.header.height;
        let mut fhdr = [0u8; 12];
        let mut ended: Option<String> = None;
        loop {
            // No idle timeout: a static screen sends no frames. The socket closing (device
            // unplugged, server died) or an explicit shutdown ends this loop.
            tokio::select! {
                r = video.read_exact(&mut fhdr) => {
                    if let Err(e) = r {
                        ended = Some(format!("The phone closed the video connection ({e})."));
                        break;
                    }
                }
                _ = shutdown.changed() => break,
            }
            let meta = match parse_scrcpy_frame_header(&fhdr) {
                Ok(meta) => meta,
                Err(e) => {
                    ended = Some(format!("The phone sent an unreadable video packet ({e})."));
                    break;
                }
            };
            let size = meta.size as usize;
            if size > MAX_FRAME_BYTES {
                ended = Some(format!(
                    "The phone sent a video packet of {size} bytes, over the limit."
                ));
                break;
            }
            let mut payload = vec![0u8; size];
            match tokio::time::timeout(PAYLOAD_TIMEOUT, video.read_exact(&mut payload)).await {
                Ok(Ok(_)) => {}
                Ok(Err(e)) => {
                    ended = Some(format!("The phone closed the video connection ({e})."));
                    break;
                }
                Err(_) => {
                    ended = Some("A video packet from the phone stopped arriving.".to_owned());
                    break;
                }
            }
            let frame = ScrcpyFrame {
                is_config: meta.is_config,
                is_keyframe: meta.is_keyframe,
                pts: meta.pts,
                width,
                height,
                payload,
            };
            if frame.is_config
                && let Ok(mut cfg) = stream.config.lock()
            {
                *cfg = Some(frame.clone());
            }
            let _ = stream.tx.send(frame);
        }
        if let Some(reason) = ended {
            record_failure(&stream.serial, "daemon", &reason);
        }
        stop_if_current(&stream).await;
    });
}

/// Ends the stream if the `adb shell` child exits on its own.
fn spawn_child_watch(stream: Arc<ActiveStream>) {
    tokio::spawn(async move {
        let mut shutdown = stream.shutdown.subscribe();
        loop {
            tokio::select! {
                () = tokio::time::sleep(Duration::from_secs(2)) => {}
                _ = shutdown.changed() => return,
            }
            let exited = match stream.child.lock().await.as_mut() {
                Some(child) => !matches!(child.try_wait(), Ok(None)),
                None => true,
            };
            if exited {
                record_failure(
                    &stream.serial,
                    "daemon",
                    "scrcpy-server on the phone stopped.",
                );
                stop_if_current(&stream).await;
                return;
            }
        }
    });
}

/// Stops the stream for `serial`, if any.
#[cfg(all(test, unix))]
pub(crate) async fn stop_stream(serial: &str) {
    let stream = STREAMS.lock().await.remove(serial);
    if let Some(stream) = stream {
        teardown(&stream).await;
    }
}

/// Stops every stream; called when the daemon exits.
pub(crate) async fn shutdown_all() {
    let all: Vec<_> = STREAMS.lock().await.drain().map(|(_, s)| s).collect();
    for stream in all {
        teardown(&stream).await;
    }
}

/// Returns `true` if a scrcpy stream is currently active for `serial`.
pub(crate) async fn is_active(serial: &str) -> bool {
    STREAMS.lock().await.contains_key(serial)
}

/// Asks the encoder for a fresh keyframe (best effort) after a viewer lagged.
pub(crate) async fn request_keyframe(serial: &str) {
    let _ = send_control(serial, &RESET_VIDEO_MSG).await;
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

/// Builds a validated scrcpy control message from a local pane request. Allow-listed keys,
/// bounds-checked taps; never a raw keycode.
pub(crate) fn control_message(request: &Value) -> Result<Vec<u8>, String> {
    match request.get("kind").and_then(Value::as_str).unwrap_or("") {
        "tap" => {
            let get = |k: &str| request.get(k).and_then(Value::as_i64);
            let (Some(x), Some(y), Some(w), Some(h)) =
                (get("x"), get("y"), get("width"), get("height"))
            else {
                return Err("tap needs x, y, width and height".to_owned());
            };
            let (x, y, w, h) = validate_scrcpy_tap(x, y, w, h)?;
            let mut buf = Vec::with_capacity(64);
            buf.extend_from_slice(&build_scrcpy_touch_msg(0, 1, x, y, w, h));
            buf.extend_from_slice(&build_scrcpy_touch_msg(1, 1, x, y, w, h));
            Ok(buf)
        }
        "text" => {
            let txt = request.get("text").and_then(Value::as_str).unwrap_or("");
            if txt.is_empty() || txt.chars().any(char::is_control) {
                return Err("text must be non-empty with no control characters".to_owned());
            }
            Ok(build_scrcpy_text_msg(txt))
        }
        "key" => {
            let name = request.get("key").and_then(Value::as_str).unwrap_or("");
            let code = scrcpy_keycode(name)?;
            let mut buf = Vec::with_capacity(28);
            buf.extend_from_slice(&build_scrcpy_keycode_msg(0, code, 0));
            buf.extend_from_slice(&build_scrcpy_keycode_msg(1, code, 0));
            Ok(buf)
        }
        _ => Err("Unsupported scrcpy control kind".to_owned()),
    }
}

/// Applies a local pane control request to the stream for `serial`.
pub(crate) async fn local_control(serial: &str, request: &Value) -> Result<(), String> {
    let msg = control_message(request)?;
    send_control(serial, &msg).await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use tokio::net::TcpListener;

    /// The stream registry is process-global; stream tests must not overlap.
    #[cfg(unix)]
    static SERIAL: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    #[test]
    fn a_recorded_failure_is_kept_per_device_and_capped() {
        record_failure("failure-test-a", "console", &"x".repeat(400));
        record_failure("failure-test-b", "daemon", "line one\nline two");
        assert_eq!(last_failure("failure-test-a").map(|r| r.len()), Some(300));
        assert_eq!(
            last_failure("failure-test-b").as_deref(),
            Some("line one\nline two")
        );
        assert_eq!(last_failure("failure-test-none"), None);
    }

    fn frame(is_config: bool, is_keyframe: bool) -> ScrcpyFrame {
        ScrcpyFrame {
            is_config,
            is_keyframe,
            pts: 0,
            width: 1,
            height: 1,
            payload: vec![0],
        }
    }

    #[test]
    fn embedded_scrcpy_server_matches_pinned_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let path = extract_verified_server_in(dir.path()).expect("sha256 must match pinned server");
        assert!(path.exists());
        verify_server_file(&path).unwrap();
    }

    #[test]
    fn jar_path_is_unpredictable_private_and_rehashed() {
        let dir = tempfile::tempdir().unwrap();
        let a = extract_verified_server_in(dir.path()).unwrap();
        let b = extract_verified_server_in(dir.path()).unwrap();
        assert_ne!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Tampering between extract and push is caught by the re-hash.
        std::fs::write(&a, b"evil").unwrap();
        assert!(verify_server_file(&a).is_err());
        verify_server_file(&b).unwrap();
    }

    #[test]
    fn gate_drops_deltas_after_lag_until_keyframe() {
        let mut g = FrameGate::new();
        assert!(g.admit(&frame(true, false)));
        assert!(
            !g.admit(&frame(false, false)),
            "delta before first keyframe"
        );
        assert!(g.admit(&frame(false, true)));
        assert!(g.admit(&frame(false, false)));
        g.on_lag();
        assert!(!g.admit(&frame(false, false)));
        assert!(!g.admit(&frame(false, false)));
        assert!(g.admit(&frame(true, false)), "config always passes");
        assert!(g.admit(&frame(false, true)));
        assert!(g.admit(&frame(false, false)));
    }

    #[test]
    fn frames_are_capped_at_two_mebibytes() {
        assert_eq!(MAX_FRAME_BYTES, 2 * 1024 * 1024);
    }

    #[test]
    fn forward_port_is_parsed_from_adb_output() {
        assert_eq!(parse_forward_port(b"41234\n"), Ok(41234));
        assert!(parse_forward_port(b"error").is_err());
        assert!(parse_forward_port(b"0\n").is_err());
        assert!(parse_forward_port(b"").is_err());
    }

    #[test]
    fn control_messages_are_allow_listed_and_bounds_checked() {
        use serde_json::json;
        assert!(control_message(&json!({"kind":"key","key":"back"})).is_ok());
        assert!(control_message(&json!({"kind":"key","key":"power"})).is_err());
        assert!(control_message(&json!({"kind":"key","keycode":26})).is_err());
        assert!(
            control_message(&json!({"kind":"tap","x":5,"y":5,"width":100,"height":100})).is_ok()
        );
        assert!(
            control_message(&json!({"kind":"tap","x":500,"y":5,"width":100,"height":100})).is_err()
        );
        assert!(
            control_message(&json!({"kind":"tap","x":5,"y":5,"width":70000,"height":100})).is_err()
        );
        assert!(control_message(&json!({"kind":"text","text":"a\nb"})).is_err());
        assert!(control_message(&json!({"kind":"nope"})).is_err());
    }

    /// Fake scrcpy-server: accepts the video then control socket and speaks the handshake.
    #[cfg(unix)]
    async fn fake_server(
        codec: u32,
        frames: Vec<(bool, bool, Vec<u8>)>,
    ) -> (u16, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let h = tokio::spawn(async move {
            let (mut video, _) = listener.accept().await.unwrap();
            video.write_all(&[0u8]).await.unwrap();
            let (_control, _) = listener.accept().await.unwrap();
            let mut hs = Vec::new();
            let mut name = [0u8; 64];
            name[..4].copy_from_slice(b"fake");
            hs.extend_from_slice(&name);
            hs.extend_from_slice(&codec.to_be_bytes());
            hs.extend_from_slice(&1080u32.to_be_bytes());
            hs.extend_from_slice(&1920u32.to_be_bytes());
            video.write_all(&hs).await.unwrap();
            for (config, key, payload) in frames {
                let mut flags = 0u64;
                if config {
                    flags |= 1 << 63;
                }
                if key {
                    flags |= 1 << 62;
                }
                video.write_all(&flags.to_be_bytes()).await.unwrap();
                video
                    .write_all(&(payload.len() as u32).to_be_bytes())
                    .await
                    .unwrap();
                video.write_all(&payload).await.unwrap();
            }
            // Static screen: stay connected and silent.
            tokio::time::sleep(Duration::from_secs(60)).await;
        });
        (port, h)
    }

    #[cfg(unix)]
    struct Fake {
        _dir: tempfile::TempDir,
        adb: PathBuf,
        log: PathBuf,
        pidfile: PathBuf,
        jars: tempfile::TempDir,
    }

    #[cfg(unix)]
    fn fake_adb(port: u16) -> Fake {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("calls.log");
        let pidfile = dir.path().join("pid");
        let adb = dir.path().join("adb");
        // Rejection can stop the shell mid-startup; never publish a partially written PID.
        let body = format!(
            "#!/bin/sh\necho \"$@\" >> {log}\ncase \"$3\" in\n  forward) if [ \"$4\" = \"tcp:0\" ]; then echo {port}; fi; exit 0;;\n  push) exit 0;;\n  shell) case \"$4\" in CLASSPATH=*) echo $$ > {pid}.tmp; mv {pid}.tmp {pid}; exec sleep 60;; esac; exit 0;;\nesac\nexit 0\n",
            log = log.display(),
            pid = pidfile.display()
        );
        std::fs::write(&adb, body).unwrap();
        std::fs::set_permissions(&adb, std::fs::Permissions::from_mode(0o755)).unwrap();
        Fake {
            _dir: dir,
            adb,
            log,
            pidfile,
            jars: tempfile::tempdir().unwrap(),
        }
    }

    #[cfg(unix)]
    fn pid_alive(pidfile: &Path) -> bool {
        let Ok(raw) = std::fs::read_to_string(pidfile) else {
            return false;
        };
        let pid: i32 = raw.trim().parse().unwrap();
        // `ps` works on Linux and macOS (no /proc on macOS). A zombie still shows up in `ps`
        // with state Z; the kill path reaps the child so it must be gone.
        let out = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let stat = String::from_utf8_lossy(&out.stdout);
        let stat = stat.trim();
        !stat.is_empty() && !stat.starts_with('Z')
    }

    #[cfg(unix)]
    async fn with_fake<F, Fut>(f: &Fake, run: F) -> Fut::Output
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future,
    {
        super::super::android::TEST_ADB_PATH
            .scope(
                f.adb.clone(),
                TEST_JAR_DIR.scope(f.jars.path().to_path_buf(), run()),
            )
            .await
    }

    /// Issue: video never started on a real phone ("handshake failed: early eof"). adb accepts a
    /// forwarded connection before the server listens and then closes it, and the handshake gave
    /// up on that first closed connection instead of trying again.
    #[tokio::test]
    async fn handshake_retries_while_adb_drops_connections_before_the_server_listens() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            // Server still starting: adb accepts, then closes at once.
            for _ in 0..3 {
                drop(listener.accept().await.unwrap());
            }
            let (mut video, _) = listener.accept().await.unwrap();
            video.write_all(&[0u8]).await.unwrap();
            let (_control, _) = listener.accept().await.unwrap();
            let mut hs = vec![0u8; 64];
            hs[..4].copy_from_slice(b"fake");
            hs.extend_from_slice(&CODEC_H264.to_be_bytes());
            hs.extend_from_slice(&1080u32.to_be_bytes());
            hs.extend_from_slice(&1920u32.to_be_bytes());
            video.write_all(&hs).await.unwrap();
            tokio::time::sleep(Duration::from_secs(5)).await;
        });
        let (_, _, header) = handshake(port).await.expect("handshake after retries");
        assert_eq!((header.width, header.height), (1080, 1920));
        server.abort();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stream_lifecycle_cleans_up_and_survives_a_static_screen() {
        let _serial = SERIAL.lock().await;
        let (port, server) = fake_server(
            CODEC_H264,
            vec![(true, false, vec![1, 2]), (false, true, vec![3, 4, 5])],
        )
        .await;
        let fake = fake_adb(port);
        let serial = "fake-serial-1";
        with_fake(&fake, || async {
            let mut sub = acquire(serial).await.expect("acquire");
            let first = sub.rx.recv().await.unwrap();
            assert!(first.is_config);
            let second = sub.rx.recv().await.unwrap();
            assert!(second.is_keyframe);

            // Static screen: no frames for longer than the old 3 s stall limit must not kill it.
            tokio::time::sleep(Duration::from_millis(3500)).await;
            assert!(
                is_active(serial).await,
                "healthy static stream was torn down"
            );
            assert!(pid_alive(&fake.pidfile));

            // A second viewer shares the stream and gets the cached config.
            let sub2 = acquire(serial).await.unwrap();
            assert!(sub2.config.is_some());
            drop(sub);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(is_active(serial).await, "one viewer left, stream must stay");
            drop(sub2);
            for _ in 0..40 {
                if !is_active(serial).await && !pid_alive(&fake.pidfile) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(
                !is_active(serial).await,
                "last viewer left, stream must stop"
            );
            assert!(!pid_alive(&fake.pidfile), "adb shell child leaked");
        })
        .await;
        // Teardown finishes its adb cleanup calls shortly after the stream leaves the registry.
        for _ in 0..40 {
            let l = std::fs::read_to_string(&fake.log).unwrap_or_default();
            if l.contains("rm -f /data/local/tmp/noyce-scrcpy-") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let log = std::fs::read_to_string(&fake.log).unwrap();
        assert!(log.contains("forward tcp:0 localabstract:scrcpy_"), "{log}");
        assert!(
            log.contains(&format!("forward --remove tcp:{port}")),
            "{log}"
        );
        assert!(log.contains("rm -f /data/local/tmp/noyce-scrcpy-"), "{log}");
        // The extracted jar never lingers on the host.
        assert_eq!(std::fs::read_dir(fake.jars.path()).unwrap().count(), 0);
        server.abort();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn sessions_use_distinct_device_paths_and_stop_stream_kills_child() {
        let _serial = SERIAL.lock().await;
        let (port, server) = fake_server(CODEC_H264, vec![]).await;
        let fake = fake_adb(port);
        with_fake(&fake, || async {
            let sub = acquire("fake-serial-2").await.unwrap();
            assert!(pid_alive(&fake.pidfile));
            std::mem::forget(sub); // simulate a leaked handle: stop_stream must not need it
            stop_stream("fake-serial-2").await;
            assert!(!pid_alive(&fake.pidfile));
        })
        .await;
        let (port2, server2) = fake_server(CODEC_H264, vec![]).await;
        let fake2 = fake_adb(port2);
        with_fake(&fake2, || async {
            let _sub = acquire("fake-serial-2").await.unwrap();
            shutdown_all().await;
            assert!(!is_active("fake-serial-2").await);
        })
        .await;
        let push = |p: &Path| {
            std::fs::read_to_string(p)
                .unwrap()
                .lines()
                .find(|l| l.contains(" push "))
                .unwrap()
                .split_whitespace()
                .last()
                .unwrap()
                .to_owned()
        };
        assert_ne!(push(&fake.log), push(&fake2.log));
        server.abort();
        server2.abort();
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn wrong_handshake_is_rejected_and_cleaned_up() {
        let _serial = SERIAL.lock().await;
        let (port, server) = fake_server(0x1234_5678, vec![]).await;
        let fake = fake_adb(port);
        with_fake(&fake, || async {
            let err = acquire("fake-serial-3").await.err().expect("must fail");
            assert!(err.contains("not a scrcpy-server"), "{err}");
            assert!(!is_active("fake-serial-3").await);
            assert!(!pid_alive(&fake.pidfile));
        })
        .await;
        let log = std::fs::read_to_string(&fake.log).unwrap();
        assert!(
            log.contains(&format!("forward --remove tcp:{port}")),
            "{log}"
        );
        server.abort();
    }
}
