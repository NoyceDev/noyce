//! Android ADB device discovery, actions, and scoped automation.

use noyce_core::device::{
    ADB_CONNECT_SERVICE, AndroidDevice, DisplayInfo, UiNode, UiSelector, adb_qr_pairing_payload,
    default_android_serial, detect_crash_in_logs, find_connect_service, find_element_center,
    find_qr_pairing_service, map_rotated_tap, parse_adb_devices, parse_adb_mdns_services,
    parse_display_info, parse_uiautomator_xml, render_qr_svg, ui_tree_hash,
    uiautomator_has_empty_webview, validate_adb_serial, validate_package_name,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::Mutex;

static CANCELLED_OPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

const ADB_TIMEOUT: Duration = Duration::from_secs(15);
const ADB_LONG_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_UI_NODES: usize = 150;

#[cfg(test)]
tokio::task_local! {
    pub(crate) static TEST_ADB_PATH: std::path::PathBuf;
}

/// The `adb` program to run (overridable per task in tests).
#[cfg(test)]
pub(crate) fn adb_program() -> std::path::PathBuf {
    TEST_ADB_PATH
        .try_with(|p| p.clone())
        .unwrap_or_else(|_| std::path::PathBuf::from("adb"))
}

/// The `adb` program to run: PATH, else the Android SDK's platform-tools.
#[cfg(not(test))]
pub(crate) fn adb_program() -> std::path::PathBuf {
    noyce_platform::executables::adb_executable()
}

/// Runs `adb` with argv only (never a shell) and a hard timeout.
pub(crate) async fn run_adb_timeout(
    args: &[&str],
    timeout: Duration,
) -> Result<(bool, Vec<u8>, String), String> {
    run_adb_with(&adb_program(), args, timeout).await
}

/// Like [`run_adb_timeout`] for an explicit program path (used by background teardown).
pub(crate) async fn run_adb_with(
    program: &Path,
    args: &[&str],
    timeout: Duration,
) -> Result<(bool, Vec<u8>, String), String> {
    if !matches!(
        args.first().copied(),
        Some("version" | "start-server" | "kill-server")
    ) {
        start_server(program, timeout).await;
    }
    let mut cmd = adb_command(program);
    // kill_on_drop: when the timeout drops the output future, the child is killed, not leaked.
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    let fut = cmd.output();
    let out = tokio::time::timeout(timeout, fut)
        .await
        .map_err(|_| format!("adb timed out after {}s", timeout.as_secs()))?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "adb not found on PATH or in the Android SDK. Install Android SDK platform-tools, or set ANDROID_HOME to your SDK folder.".to_owned()
            } else {
                format!("Could not run adb: {e}")
            }
        })?;
    Ok((
        out.status.success(),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

/// Starts the adb server with no inherited output. A server that `adb devices` starts itself
/// keeps that command's stdout open (on Windows it inherits the handle), so reading the output
/// would wait for the server to exit. Errors surface on the real command.
async fn start_server(program: &Path, timeout: Duration) {
    let mut cmd = adb_command(program);
    cmd.arg("start-server")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let _ = tokio::time::timeout(timeout, cmd.status()).await;
}

/// A hidden `adb` command run from adb's own folder: the server it may start lives on after
/// Noyce, and would otherwise keep Noyce's working folder in use.
pub(crate) fn adb_command(program: &Path) -> tokio::process::Command {
    let mut cmd = noyce_platform::executables::background_command(program);
    cmd.current_dir(noyce_platform::executables::program_dir(program));
    tokio::process::Command::from(cmd)
}

/// Port of the local adb server (`ANDROID_ADB_SERVER_PORT`, else 5037).
pub(crate) fn adb_server_port() -> u16 {
    std::env::var("ANDROID_ADB_SERVER_PORT")
        .ok()
        .and_then(|port| port.trim().parse().ok())
        .unwrap_or(5037)
}

/// How many devices an adb server that is already running on `port` reports, asked over adb's
/// own loopback protocol so nothing starts or restarts a server. `None` when none is listening.
pub(crate) async fn running_server_device_count(port: u16) -> Option<usize> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let ask = async {
        let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .ok()?;
        let request = "host:devices-l";
        stream
            .write_all(format!("{:04x}{request}", request.len()).as_bytes())
            .await
            .ok()?;
        let mut head = [0u8; 8];
        stream.read_exact(&mut head).await.ok()?;
        let len = std::str::from_utf8(&head[4..])
            .ok()
            .and_then(|hex| usize::from_str_radix(hex, 16).ok())
            .filter(|_| &head[..4] == b"OKAY")?;
        let mut body = vec![0; len];
        stream.read_exact(&mut body).await.ok()?;
        Some(parse_adb_devices(&String::from_utf8_lossy(&body)).len())
    };
    tokio::time::timeout(Duration::from_secs(2), ask)
        .await
        .ok()
        .flatten()
}

async fn run_adb_text(args: &[&str]) -> Result<(bool, String, String), String> {
    let (ok, stdout, stderr) = run_adb_timeout(args, ADB_TIMEOUT).await?;
    Ok((ok, String::from_utf8_lossy(&stdout).into_owned(), stderr))
}

fn validate_device_ready<'a>(
    devices: &'a [AndroidDevice],
    serial: &str,
) -> Result<&'a AndroidDevice, String> {
    let Some(dev) = devices.iter().find(|d| d.serial == serial) else {
        return Err(format!("Device '{serial}' is disconnected or unplugged."));
    };
    match dev.state.as_str() {
        "device" => Ok(dev),
        "unauthorized" => Err(format!(
            "Device '{serial}' is unauthorized. Tap Allow on the phone."
        )),
        "offline" => Err(format!(
            "Device '{serial}' is offline. Reconnect USB or run adb reconnect."
        )),
        other => Err(format!("Device '{serial}' is {other}.")),
    }
}

/// Reads the result of `adb pair`, `connect` or `disconnect`. adb exits 0 even when it prints
/// "failed to connect" (and sometimes reports failures on stdout), so the text decides too.
fn adb_host_result(ok: bool, out: &str, err: &str) -> Result<String, String> {
    let out = out.trim();
    let err = err.trim();
    let lower = out.to_ascii_lowercase();
    let failed = !ok
        || lower.starts_with("failed")
        || lower.contains("failed to connect")
        || lower.contains("cannot connect")
        || lower.contains("unable to connect")
        || lower.starts_with("error");
    if !failed {
        return Ok(out.to_owned());
    }
    let msg = if err.is_empty() { out } else { err };
    Err(if msg.is_empty() {
        "adb reported a failure with no message.".to_owned()
    } else {
        msg.to_owned()
    })
}

/// Puts a plain explanation before adb's own words for a failed `adb pair`. The pairing port and
/// code change each time the phone's pairing screen opens and stop working when it closes, and adb
/// reports that as a dropped connection or a protocol fault.
fn pair_failure_message(adb: &str) -> String {
    format!(
        "Pairing failed. Keep Pair device with pairing code open on the phone and enter the \
         IP:port and code it shows now; both change each time it opens. adb said: {adb}"
    )
}

/// How long the phone has to scan the QR code, and then to advertise its connect address.
const QR_SCAN_WINDOW: Duration = Duration::from_secs(90);
const QR_CONNECT_WINDOW: Duration = Duration::from_secs(30);

/// The one QR pairing in progress. The password lives only here and in the QR code, and is
/// dropped once `adb pair` has run or the flow ends.
struct QrPairing {
    name: String,
    password: Option<String>,
    pair_address: Option<String>,
    host: String,
    deadline: tokio::time::Instant,
}

// shortcut: one QR pairing per daemon. A second console window that starts one replaces the
// first, which then reads "no longer active"; two people pairing phones at the same moment on one
// computer is rare enough not to key pairings by caller.
static QR_PAIRING: LazyLock<Mutex<Option<QrPairing>>> = LazyLock::new(|| Mutex::new(None));

const MDNS_BLOCKED: &str = "Make sure the phone and this computer are on the same Wi-Fi; some \
     networks (guest or office Wi-Fi, VPNs, firewalls) block the discovery it needs. Use Pair \
     device with pairing code instead.";

/// `len` random characters from `[a-z0-9]` (and `[A-Z]` when `upper`).
fn random_text(len: usize, upper: bool) -> Result<String, String> {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let pool = if upper { CHARS } else { &CHARS[..36] };
    let mut bytes = vec![0u8; len];
    getrandom::fill(&mut bytes).map_err(|_| "Could not make a pairing password.".to_owned())?;
    Ok(bytes
        .iter()
        .map(|b| pool[usize::from(*b) % pool.len()] as char)
        .collect())
}

/// Reads `adb mdns services` into the services adb sees now.
async fn mdns_services() -> Result<Vec<noyce_core::device::AdbMdnsService>, String> {
    match run_adb_text(&["mdns", "services"]).await? {
        (true, out, _) => Ok(parse_adb_mdns_services(&out)),
        (false, _, err) => Err(format!("adb could not list mDNS services: {}", err.trim())),
    }
}

/// Ends the QR pairing named `name`, if it is still the current one.
async fn end_qr_pairing(name: &str) {
    let mut st = QR_PAIRING.lock().await;
    if st.as_ref().is_some_and(|p| p.name == name) {
        *st = None;
    }
}

/// Pair device with QR code (issue 759): `qr_pair_start` shows a code, `qr_pair_poll` moves the
/// flow one step (`waiting`, `found`, `paired`, `connected`), `qr_pair_cancel` ends it.
async fn qr_pair_command(action: &str, request: &Value) -> Value {
    let name = request
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    match action {
        "qr_pair_start" => {
            let check = run_adb_text(&["mdns", "check"]).await;
            let available = matches!(&check, Ok((true, out, _))
                if !out.to_ascii_lowercase().contains("unavailable")
                    && !out.trim_start().to_ascii_lowercase().starts_with("error"));
            if !available {
                let said = match check {
                    Ok((_, out, err)) => format!("{} {}", out.trim(), err.trim()).trim().to_owned(),
                    Err(msg) => msg,
                };
                return json!({"type":"error","message":format!(
                    "adb's mDNS discovery is not running on this computer, so pairing with a QR \
                     code cannot find the phone. Use Pair device with pairing code instead. adb said: {said}"
                )});
            }
            let (name, password) = match (random_text(10, false), random_text(12, true)) {
                (Ok(n), Ok(p)) => (format!("noyce-{n}"), p),
                (Err(msg), _) | (_, Err(msg)) => return json!({"type":"error","message":msg}),
            };
            let svg = match render_qr_svg(&adb_qr_pairing_payload(&name, &password)) {
                Ok(svg) => svg,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            let deadline = tokio::time::Instant::now() + QR_SCAN_WINDOW;
            *QR_PAIRING.lock().await = Some(QrPairing {
                name: name.clone(),
                password: Some(password),
                pair_address: None,
                host: String::new(),
                deadline,
            });
            // Drop the password when the window ends, even if the console stops asking.
            let expiring = name.clone();
            tokio::spawn(async move {
                loop {
                    let deadline = match QR_PAIRING.lock().await.as_ref() {
                        Some(p) if p.name == expiring => p.deadline,
                        _ => return,
                    };
                    tokio::time::sleep_until(deadline + Duration::from_secs(5)).await;
                    let mut st = QR_PAIRING.lock().await;
                    if st.as_ref().is_some_and(|p| {
                        p.name == expiring && p.deadline <= tokio::time::Instant::now()
                    }) {
                        *st = None;
                        return;
                    }
                }
            });
            json!({"type":"android_action_ack","action":"qr_pair_start","name":name,"svg":svg,
                   "expires_in_ms": QR_SCAN_WINDOW.as_millis() as u64})
        }
        "qr_pair_cancel" => {
            end_qr_pairing(&name).await;
            json!({"type":"android_action_ack","action":"qr_pair_cancel","name":name})
        }
        "qr_pair_poll" => {
            let (password, pair_address, host) = {
                let mut st = QR_PAIRING.lock().await;
                let Some(p) = st.as_ref().filter(|p| p.name == name) else {
                    return json!({"type":"error","message":"This QR code is no longer active. Show a new one."});
                };
                if tokio::time::Instant::now() >= p.deadline {
                    let paired = p.password.is_none();
                    *st = None;
                    return json!({"type":"error","message": if paired {
                        format!("The phone paired but did not announce its connect address. Enter the IP address and port from Wireless debugging in Connect IP:port below and select Pair and connect. {MDNS_BLOCKED}")
                    } else {
                        format!("The phone did not appear within {} seconds. Scan the code from Developer options > Wireless debugging > Pair device with QR code. {MDNS_BLOCKED}", QR_SCAN_WINDOW.as_secs())
                    }});
                }
                (p.password.clone(), p.pair_address.clone(), p.host.clone())
            };
            let state = |state: &str| json!({"type":"android_action_ack","action":"qr_pair_poll","name":name,"state":state});
            match (password, pair_address) {
                (Some(password), Some(address)) => {
                    let result = run_adb_text(&["pair", &address, &password])
                        .await
                        .and_then(|(ok, out, err)| adb_host_result(ok, &out, &err));
                    let mut st = QR_PAIRING.lock().await;
                    let Some(p) = st.as_mut().filter(|p| p.name == name) else {
                        return state("cancelled");
                    };
                    match result {
                        Ok(_) => {
                            p.password = None;
                            p.deadline = tokio::time::Instant::now() + QR_CONNECT_WINDOW;
                            state("paired")
                        }
                        Err(msg) => {
                            *st = None;
                            tracing::warn!(action = "qr_pair", reason = ?msg, "adb Wi-Fi action failed");
                            json!({"type":"error","message":format!("Pairing failed. Show a new QR code and scan it again. adb said: {msg}")})
                        }
                    }
                }
                (Some(_), None) => {
                    let services = match mdns_services().await {
                        Ok(s) => s,
                        Err(msg) => {
                            end_qr_pairing(&name).await;
                            return json!({"type":"error","message":msg});
                        }
                    };
                    let Some(found) = find_qr_pairing_service(&services, &name) else {
                        return state("waiting");
                    };
                    let mut st = QR_PAIRING.lock().await;
                    let Some(p) = st.as_mut().filter(|p| p.name == name) else {
                        return state("cancelled");
                    };
                    p.pair_address = Some(found.address.clone());
                    p.host = found.host().to_owned();
                    state("found")
                }
                (None, _) => {
                    let services = match mdns_services().await {
                        Ok(s) => s,
                        Err(msg) => {
                            end_qr_pairing(&name).await;
                            return json!({"type":"error","message":msg});
                        }
                    };
                    let Some(found) = find_connect_service(&services, &host) else {
                        return state("paired");
                    };
                    // adb may already have connected to the phone by its mDNS name.
                    let mdns_serial = format!("{}.{ADB_CONNECT_SERVICE}", found.instance);
                    let already =
                        run_adb_text(&["devices", "-l"])
                            .await
                            .is_ok_and(|(_, out, _)| {
                                parse_adb_devices(&out)
                                    .iter()
                                    .any(|d| d.serial == mdns_serial && d.state == "device")
                            });
                    let serial = if already {
                        mdns_serial
                    } else {
                        let result = run_adb_text(&["connect", &found.address])
                            .await
                            .and_then(|(ok, out, err)| adb_host_result(ok, &out, &err));
                        if let Err(msg) = result {
                            end_qr_pairing(&name).await;
                            tracing::warn!(action = "qr_connect", reason = ?msg, "adb Wi-Fi action failed");
                            return json!({"type":"error","message":format!("Paired, but connecting failed. Enter the IP address and port from Wireless debugging in Connect IP:port below. adb said: {msg}")});
                        }
                        found.address.clone()
                    };
                    end_qr_pairing(&name).await;
                    let mut ack = state("connected");
                    ack["serial"] = json!(serial);
                    ack
                }
            }
        }
        _ => json!({"type":"error","message":"Unsupported QR pairing action"}),
    }
}

/// True only for `host:port` (IPv4 or hostname with a numeric port); mDNS serials and
/// emulators are never reconnected with `adb connect`.
fn is_wifi_serial(serial: &str) -> bool {
    if serial.starts_with("emulator-") || serial.starts_with("adb-") || serial.contains("._tcp") {
        return false;
    }
    let Some((host, port)) = serial.rsplit_once(':') else {
        return false;
    };
    !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        && port.parse::<u16>().is_ok_and(|p| p > 0)
}

/// Ensures a device is ready, attempting up to 3 reconnects with backoff for `host:port` Wi-Fi devices.
async fn ensure_device_ready(serial: &str) -> Result<AndroidDevice, String> {
    let mut attempts = 0usize;
    loop {
        let (ok, stdout, stderr) = run_adb_text(&["devices", "-l"]).await?;
        if !ok {
            return Err(stderr.trim().to_owned());
        }
        let devices = parse_adb_devices(&stdout);
        match validate_device_ready(&devices, serial) {
            Ok(dev) => return Ok(dev.clone()),
            Err(msg) if is_wifi_serial(serial) && attempts < 3 => {
                attempts += 1;
                let _ = run_adb_text(&["connect", serial]).await;
                tokio::time::sleep(Duration::from_millis(250 * attempts as u64)).await;
                if attempts == 3 {
                    let (_, out2, _) = run_adb_text(&["devices", "-l"]).await?;
                    let devs2 = parse_adb_devices(&out2);
                    if let Ok(dev) = validate_device_ready(&devs2, serial) {
                        return Ok(dev.clone());
                    }
                    return Err(format!(
                        "Wi-Fi connection to '{serial}' dropped after 3 reconnect attempts: {msg}"
                    ));
                }
            }
            Err(msg) => return Err(msg),
        }
    }
}

/// Maps named keys to Android `KEYCODE_*` constants; refuses `power` and unknown keys.
pub(crate) fn android_keycode(name: &str) -> Result<&'static str, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "back" => Ok("KEYCODE_BACK"),
        "home" => Ok("KEYCODE_HOME"),
        "recents" => Ok("KEYCODE_APP_SWITCH"),
        "enter" => Ok("KEYCODE_ENTER"),
        "delete" | "backspace" => Ok("KEYCODE_DEL"),
        "tab" => Ok("KEYCODE_TAB"),
        "volume_up" => Ok("KEYCODE_VOLUME_UP"),
        "volume_down" => Ok("KEYCODE_VOLUME_DOWN"),
        "power" => {
            Err("Refusing power key to avoid locking or shutting down the device.".to_owned())
        }
        other => Err(format!("Unsupported Android key '{other}'")),
    }
}

/// Validates that an `.apk` path is inside `repo_root` and exists.
fn validate_apk_in_project(apk_path: &str, repo_root: Option<&str>) -> Result<String, String> {
    let Some(root) = repo_root.filter(|r| !r.trim().is_empty()) else {
        return Err("No project folder bound to this chat for APK install.".to_owned());
    };
    let apk = Path::new(apk_path);
    if apk.extension().and_then(|e| e.to_str()) != Some("apk") {
        return Err("Only .apk files can be installed.".to_owned());
    }
    let canon_root = std::fs::canonicalize(root)
        .map_err(|e| format!("Could not resolve project folder '{root}': {e}"))?;
    let canon_apk = std::fs::canonicalize(apk)
        .map_err(|e| format!("APK file not found at '{apk_path}': {e}"))?;
    if !canon_apk.starts_with(&canon_root) {
        return Err("Refusing APK outside the chat's project folder.".to_owned());
    }
    Ok(canon_apk.to_string_lossy().into_owned())
}

pub(crate) async fn query_display_info(serial: &str) -> DisplayInfo {
    let wm = run_adb_text(&["-s", serial, "shell", "wm", "size"])
        .await
        .ok()
        .filter(|(ok, _, _)| *ok)
        .map(|(_, out, _)| out)
        .unwrap_or_default();
    let input = run_adb_text(&["-s", serial, "shell", "dumpsys", "input"])
        .await
        .ok()
        .filter(|(ok, _, _)| *ok)
        .map(|(_, out, _)| out)
        .unwrap_or_default();
    parse_display_info(&wm, &input)
}

pub(crate) async fn query_foreground_package(serial: &str) -> Option<String> {
    match run_adb_text(&["-s", serial, "shell", "dumpsys", "window"]).await {
        Ok((true, out, _)) => noyce_core::device::parse_foreground_package(&out),
        _ => None,
    }
}

async fn fetch_ui_tree(serial: &str) -> Result<Vec<UiNode>, String> {
    let dump = || async {
        let (ok, stdout, stderr) =
            run_adb_text(&["-s", serial, "exec-out", "uiautomator", "dump", "/dev/tty"]).await?;
        if ok {
            Ok(stdout)
        } else {
            Err(stderr.trim().to_owned())
        }
    };
    let mut xml = dump().await?;
    if uiautomator_has_empty_webview(&xml) {
        // The first dump asked Android to build the WebView's tree; read it once more.
        tokio::time::sleep(Duration::from_millis(400)).await;
        xml = dump().await?;
    }
    Ok(parse_uiautomator_xml(&xml, MAX_UI_NODES))
}

fn parse_selector(request: &Value) -> UiSelector {
    UiSelector {
        resource_id: request
            .get("resource_id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        text: request
            .get("text")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        content_desc: request
            .get("content_desc")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
    }
}

async fn running_pid_arg(serial: &str, validated_pkg: Option<&str>) -> Option<String> {
    let pkg = validated_pkg?;
    let (ok, pid_out, _) = run_adb_text(&["-s", serial, "shell", "pidof", "-s", pkg])
        .await
        .ok()?;
    if !ok {
        return None;
    }
    let trimmed = pid_out.trim();
    if !trimmed.is_empty() && trimmed.bytes().all(|b| b.is_ascii_digit()) {
        Some(trimmed.to_owned())
    } else {
        None
    }
}

fn extract_crash_context(lines: &[String], crash_line: &str) -> Vec<String> {
    let Some(idx) = lines.iter().position(|l| l == crash_line) else {
        return vec![crash_line.to_owned()];
    };
    let start = idx.saturating_sub(2);
    let end = (idx + 18).min(lines.len());
    lines[start..end].to_vec()
}

/// Handles `android_devices` and `android_action` remote commands.
pub(crate) async fn remote_command(request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("android_devices") => match run_adb_text(&["devices", "-l"]).await {
            Ok((true, stdout, _)) => {
                let devices = parse_adb_devices(&stdout);
                let default_serial = default_android_serial(&devices);
                json!({
                    "type": "android_devices",
                    "devices": devices,
                    "default_serial": default_serial,
                })
            }
            Ok((false, _, stderr)) => json!({"type":"error","message":stderr.trim()}),
            Err(msg) => json!({
                "type": "android_devices",
                "devices": [],
                "default_serial": null,
                "unavailable": msg,
            }),
        },
        Some("android_action") => {
            let action = request.get("action").and_then(Value::as_str).unwrap_or("");
            let op_id = request
                .get("op_id")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_owned();
            if action == "cancel" {
                CANCELLED_OPS.lock().await.insert(op_id.clone());
                return json!({"type":"android_action_ack","action":"cancel","op_id":op_id,"cancelled":true});
            }
            if CANCELLED_OPS.lock().await.remove(&op_id) {
                return json!({"type":"android_action_ack","action":action,"op_id":op_id,"cancelled":true});
            }

            // Host-level pairing/connection actions do not require an existing serial.
            match action {
                "pair" => {
                    let host = request
                        .get("host")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let code = request
                        .get("code")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if validate_adb_serial(host).is_err()
                        || code.is_empty()
                        || !code.bytes().all(|b| b.is_ascii_digit())
                    {
                        return json!({"type":"error","message":"Provide host:port and 6-digit pairing code."});
                    }
                    return match run_adb_text(&["pair", host, code]).await {
                        Ok((ok, out, err)) => match adb_host_result(ok, &out, &err) {
                            Ok(out) => {
                                json!({"type":"android_action_ack","action":"pair","output":out})
                            }
                            Err(msg) => {
                                tracing::warn!(action = "pair", reason = ?msg, "adb Wi-Fi action failed");
                                json!({"type":"error","message":pair_failure_message(&msg)})
                            }
                        },
                        Err(msg) => json!({"type":"error","message":msg}),
                    };
                }
                "connect" => {
                    let host = request
                        .get("host")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if validate_adb_serial(host).is_err() {
                        return json!({"type":"error","message":"Invalid host:port for adb connect."});
                    }
                    return match run_adb_text(&["connect", host]).await {
                        Ok((ok, out, err)) => match adb_host_result(ok, &out, &err) {
                            Ok(out) => {
                                json!({"type":"android_action_ack","action":"connect","output":out})
                            }
                            Err(msg) => {
                                tracing::warn!(action = "connect", reason = ?msg, "adb Wi-Fi action failed");
                                json!({"type":"error","message":msg})
                            }
                        },
                        Err(msg) => json!({"type":"error","message":msg}),
                    };
                }
                "disconnect" => {
                    let host = request
                        .get("host")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    if validate_adb_serial(host).is_err() {
                        return json!({"type":"error","message":"Invalid host:port for adb disconnect."});
                    }
                    return match run_adb_text(&["disconnect", host]).await {
                        Ok((ok, out, err)) => match adb_host_result(ok, &out, &err) {
                            Ok(out) => {
                                json!({"type":"android_action_ack","action":"disconnect","output":out})
                            }
                            Err(msg) => {
                                tracing::warn!(action = "disconnect", reason = ?msg, "adb Wi-Fi action failed");
                                json!({"type":"error","message":msg})
                            }
                        },
                        Err(msg) => json!({"type":"error","message":msg}),
                    };
                }
                "qr_pair_start" | "qr_pair_poll" | "qr_pair_cancel" => {
                    return qr_pair_command(action, request).await;
                }
                "mdns_services" => {
                    return match run_adb_text(&["mdns", "services"]).await {
                        Ok((true, out, _)) => {
                            json!({"type":"android_action_ack","action":"mdns_services","output":out.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    };
                }
                _ => {}
            }

            let serial = match request
                .get("serial")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing or invalid ADB serial".to_owned())
                .and_then(validate_adb_serial)
            {
                Ok(s) => s,
                Err(msg) => return json!({"type":"error","message":msg}),
            };

            let validated_pkg = if let Some(pkg) = request.get("package").and_then(Value::as_str) {
                match validate_package_name(pkg) {
                    Ok(p) => Some(p),
                    Err(msg) => return json!({"type":"error","message":msg}),
                }
            } else {
                None
            };

            if request.get("dry_run").and_then(Value::as_bool) == Some(true) {
                if let Some(devices_raw) =
                    request.get("mock_devices_output").and_then(Value::as_str)
                {
                    let devices = parse_adb_devices(devices_raw);
                    if let Err(msg) = validate_device_ready(&devices, &serial) {
                        return json!({"type":"error","message":msg});
                    }
                }
                return json!({"type":"android_action_ack","serial":serial,"action":action,"dry_run":true});
            }

            if let Err(msg) = ensure_device_ready(&serial).await {
                return json!({"type":"error","message":msg});
            }

            match action {
                // The package hint next to Package name: the app in front now, never a launcher.
                "foreground_app" => {
                    let app = query_foreground_package(&serial)
                        .await
                        .filter(|p| noyce_core::device::is_suggestable_app(p));
                    json!({"type":"android_action_ack","serial":serial,"action":"foreground_app","foreground_app":app})
                }
                "screenshot" => {
                    let info = query_display_info(&serial).await;
                    match run_adb_timeout(
                        &["-s", &serial, "exec-out", "screencap", "-p"],
                        ADB_LONG_TIMEOUT,
                    )
                    .await
                    {
                        Ok((true, bytes, _)) if !bytes.is_empty() => {
                            let b64 = super::encode_base64(&bytes);
                            json!({
                                "type": "android_action_ack",
                                "serial": serial,
                                "action": "screenshot",
                                "png_base64": b64,
                                "width": info.width,
                                "height": info.height,
                                "rotation": info.rotation_deg,
                            })
                        }
                        Ok((true, _, _)) => {
                            json!({"type":"error","message":"screencap returned empty output"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "tap" => {
                    let x = request.get("x").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let y = request.get("y").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let explicit_rot = request.get("rotation").and_then(Value::as_u64);
                    let (w, h, rot) = match (
                        request.get("width").and_then(Value::as_u64),
                        request.get("height").and_then(Value::as_u64),
                    ) {
                        (Some(w), Some(h)) => {
                            (w as u32, h as u32, explicit_rot.unwrap_or(0) as u16)
                        }
                        _ => {
                            let info = query_display_info(&serial).await;
                            (
                                info.width,
                                info.height,
                                explicit_rot.map_or(info.rotation_deg, |r| r as u16),
                            )
                        }
                    };
                    let (tx, ty) = match map_rotated_tap(x, y, w, h, rot) {
                        Ok(pt) => pt,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let xs = tx.to_string();
                    let ys = ty.to_string();
                    match run_adb_text(&["-s", &serial, "shell", "input", "tap", &xs, &ys]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"tap","x":tx,"y":ty})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "long_press" => {
                    let x = request.get("x").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let y = request.get("y").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let ms = request
                        .get("duration_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(600)
                        .clamp(200, 5000);
                    let xs = x.to_string();
                    let ys = y.to_string();
                    let d = ms.to_string();
                    match run_adb_text(&[
                        "-s", &serial, "shell", "input", "swipe", &xs, &ys, &xs, &ys, &d,
                    ])
                    .await
                    {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"long_press","x":x,"y":y})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "swipe" => {
                    let x1 = request.get("x1").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let y1 = request.get("y1").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let x2 = request.get("x2").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let y2 = request.get("y2").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let ms = request
                        .get("duration_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(300)
                        .clamp(50, 5000);
                    let (a, b, c, d, e) = (
                        x1.to_string(),
                        y1.to_string(),
                        x2.to_string(),
                        y2.to_string(),
                        ms.to_string(),
                    );
                    match run_adb_text(&[
                        "-s", &serial, "shell", "input", "swipe", &a, &b, &c, &d, &e,
                    ])
                    .await
                    {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"swipe"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "text" => {
                    let raw_text = request.get("text").and_then(Value::as_str).unwrap_or("");
                    let Some(steps) = noyce_core::device::adb_text_steps(raw_text) else {
                        return json!({"type":"error","message":"Text is empty or contains non-ASCII characters not supported by adb shell input text."});
                    };
                    for step in steps {
                        let res = match &step {
                            noyce_core::device::AdbTextStep::Text(t) => {
                                run_adb_text(&["-s", &serial, "shell", "input", "text", t]).await
                            }
                            noyce_core::device::AdbTextStep::Minus => {
                                run_adb_text(&[
                                    "-s",
                                    &serial,
                                    "shell",
                                    "input",
                                    "keyevent",
                                    "KEYCODE_MINUS",
                                ])
                                .await
                            }
                        };
                        match res {
                            Ok((true, _, _)) => {}
                            Ok((false, _, err)) => {
                                return json!({"type":"error","message":err.trim()});
                            }
                            Err(msg) => return json!({"type":"error","message":msg}),
                        }
                    }
                    json!({"type":"android_action_ack","serial":serial,"action":"text","length":raw_text.chars().count()})
                }
                "key" => {
                    let key_name = request.get("key").and_then(Value::as_str).unwrap_or("");
                    let keycode = match android_keycode(key_name) {
                        Ok(kc) => kc,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    match run_adb_text(&["-s", &serial, "shell", "input", "keyevent", keycode])
                        .await
                    {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"key","key":key_name})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "ui_tree" => match fetch_ui_tree(&serial).await {
                    Ok(nodes) => {
                        json!({"type":"android_action_ack","serial":serial,"action":"ui_tree","nodes":nodes,"count":nodes.len()})
                    }
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                "tap_element" => {
                    let selector = parse_selector(request);
                    let nodes = match fetch_ui_tree(&serial).await {
                        Ok(n) => n,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let Some((tx, ty)) = find_element_center(&nodes, &selector) else {
                        return json!({"type":"error","message":"No UI element matched selector."});
                    };
                    let xs = tx.to_string();
                    let ys = ty.to_string();
                    match run_adb_text(&["-s", &serial, "shell", "input", "tap", &xs, &ys]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"tap_element","x":tx,"y":ty})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "wait_idle" => {
                    let timeout_ms = request
                        .get("timeout_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(6000)
                        .min(15_000);
                    let started = tokio::time::Instant::now();
                    let deadline = started + Duration::from_millis(timeout_ms);
                    // One real-device uiautomator dump takes ~1.5-2s; ensure at least 2 samples
                    // up to a bounded ceiling before declaring timeout.
                    let hard_deadline =
                        started + Duration::from_millis(timeout_ms.saturating_add(4000));
                    let mut prev_hash: Option<u64> = None;
                    let mut samples = 0usize;
                    loop {
                        match fetch_ui_tree(&serial).await {
                            Ok(nodes) => {
                                samples += 1;
                                let h = ui_tree_hash(&nodes);
                                if prev_hash == Some(h) {
                                    return json!({"type":"android_action_ack","serial":serial,"action":"wait_idle","idle":true});
                                }
                                prev_hash = Some(h);
                            }
                            Err(msg) => return json!({"type":"error","message":msg}),
                        }
                        let now = tokio::time::Instant::now();
                        if (samples >= 2 && now >= deadline) || now >= hard_deadline {
                            return json!({"type":"error","message":"Timed out waiting for UI to settle."});
                        }
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                }
                "wait_for" => {
                    let selector = parse_selector(request);
                    let timeout_ms = request
                        .get("timeout_ms")
                        .and_then(Value::as_u64)
                        .unwrap_or(5000)
                        .min(15_000);
                    let deadline = tokio::time::Instant::now() + Duration::from_millis(timeout_ms);
                    loop {
                        match fetch_ui_tree(&serial).await {
                            Ok(nodes) => {
                                if let Some((x, y)) = find_element_center(&nodes, &selector) {
                                    return json!({"type":"android_action_ack","serial":serial,"action":"wait_for","found":true,"x":x,"y":y});
                                }
                            }
                            Err(msg) => return json!({"type":"error","message":msg}),
                        }
                        if tokio::time::Instant::now() >= deadline {
                            return json!({"type":"error","message":"Timed out waiting for element."});
                        }
                        tokio::time::sleep(Duration::from_millis(350)).await;
                    }
                }
                "install" => {
                    let apk = request
                        .get("apk_path")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let repo_root = request.get("repo_root").and_then(Value::as_str);
                    let valid_apk = match validate_apk_in_project(apk, repo_root) {
                        Ok(p) => p,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    match run_adb_timeout(
                        &["-s", &serial, "install", "-r", &valid_apk],
                        ADB_LONG_TIMEOUT,
                    )
                    .await
                    {
                        Ok((true, out, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"install","output":String::from_utf8_lossy(&out).trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "launch" => {
                    let Some(pkg) = validated_pkg.as_deref() else {
                        return json!({"type":"error","message":"Missing package for launch"});
                    };
                    match run_adb_text(&[
                        "-s",
                        &serial,
                        "shell",
                        "monkey",
                        "-p",
                        pkg,
                        "-c",
                        "android.intent.category.LAUNCHER",
                        "1",
                    ])
                    .await
                    {
                        Ok((true, out, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"launch","package":pkg,"output":out.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "stop" => {
                    let Some(pkg) = validated_pkg.as_deref() else {
                        return json!({"type":"error","message":"Missing package for stop"});
                    };
                    match run_adb_text(&["-s", &serial, "shell", "am", "force-stop", pkg]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"stop","package":pkg})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "clear_data" => {
                    let Some(pkg) = validated_pkg.as_deref() else {
                        return json!({"type":"error","message":"Missing package for clear_data"});
                    };
                    match run_adb_text(&["-s", &serial, "shell", "pm", "clear", pkg]).await {
                        Ok((true, out, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"clear_data","package":pkg,"output":out.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "uninstall" => {
                    let Some(pkg) = validated_pkg.as_deref() else {
                        return json!({"type":"error","message":"Missing package for uninstall"});
                    };
                    match run_adb_text(&["-s", &serial, "uninstall", pkg]).await {
                        Ok((true, out, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"uninstall","package":pkg,"output":out.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "logs" => {
                    // Logs are only ever one app's: the picked app, else the app in front.
                    // The whole phone's log is unrelated system noise and other apps' data.
                    let (pkg, note) = match validated_pkg {
                        Some(pkg) => (pkg, None),
                        None => match query_foreground_package(&serial)
                            .await
                            .and_then(|fg| validate_package_name(&fg).ok())
                        {
                            Some(pkg) => {
                                let note = format!(
                                    "No app is picked, so these are the logs of the app in front ({pkg})."
                                );
                                (pkg, Some(note))
                            }
                            None => {
                                return json!({"type":"error","message":"Pick the app to read logs from in the Device pane. Noyce does not read the whole device log."});
                            }
                        },
                    };
                    let Some(pid) = running_pid_arg(&serial, Some(&pkg)).await else {
                        return json!({
                            "type": "android_action_ack",
                            "serial": serial,
                            "action": "logs",
                            "package": pkg,
                            "lines": [],
                            "crash_detected": false,
                            "note": format!("{pkg} is not running, so it has no logs to show. Launch it and try again."),
                        });
                    };
                    match run_adb_text(&["-s", &serial, "logcat", "-d", "-t", "80", "--pid", &pid])
                        .await
                    {
                        Ok((true, stdout, _)) => {
                            let lines = super::bounded_logcat(&stdout, 80);
                            let crash = detect_crash_in_logs(&lines);
                            json!({
                                "type": "android_action_ack",
                                "serial": serial,
                                "action": "logs",
                                "package": pkg,
                                "lines": lines,
                                "crash_detected": crash.is_some(),
                                "crash_line": crash,
                                "note": note,
                            })
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "crash_check" => {
                    let crash_res = run_adb_text(&[
                        "-s",
                        serial.as_str(),
                        "logcat",
                        "-d",
                        "-b",
                        "crash",
                        "-t",
                        "60",
                    ])
                    .await;
                    let mut main_args = vec!["-s", serial.as_str(), "logcat", "-d", "-t", "150"];
                    let pid_str = running_pid_arg(&serial, validated_pkg.as_deref()).await;
                    if let Some(ref pid) = pid_str {
                        main_args.push("--pid");
                        main_args.push(pid);
                    }
                    let main_res = run_adb_text(&main_args).await;

                    let crash_lines = match crash_res {
                        Ok((true, out, _)) => super::bounded_logcat(&out, 60),
                        _ => Vec::new(),
                    };
                    let (main_lines, main_err) = match main_res {
                        Ok((true, out, _)) => (super::bounded_logcat(&out, 150), None),
                        Ok((false, _, err)) => (Vec::new(), Some(err.trim().to_owned())),
                        Err(msg) => (Vec::new(), Some(msg)),
                    };
                    if main_err.is_some() && crash_lines.is_empty() {
                        return json!({"type":"error","message":main_err.unwrap_or_default()});
                    }
                    let (crash_line, crash_context) =
                        if let Some(found) = detect_crash_in_logs(&crash_lines) {
                            let ctx = extract_crash_context(&crash_lines, &found);
                            (Some(found), ctx)
                        } else if let Some(found) = detect_crash_in_logs(&main_lines) {
                            let ctx = extract_crash_context(&main_lines, &found);
                            (Some(found), ctx)
                        } else {
                            (None, Vec::new())
                        };
                    json!({
                        "type": "android_action_ack",
                        "serial": serial,
                        "action": "crash_check",
                        "crash_detected": crash_line.is_some(),
                        "crash_line": crash_line,
                        "crash_context": crash_context,
                    })
                }
                _ => {
                    json!({"type":"error","message":format!("Unsupported Android action: {action}")})
                }
            }
        }
        _ => json!({"type": "error", "message": "Unsupported android command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adb_wifi_results_read_failures_from_text_and_exit_code() {
        assert_eq!(
            adb_host_result(true, "connected to 192.168.1.42:41234\r\n", ""),
            Ok("connected to 192.168.1.42:41234".to_owned())
        );
        assert_eq!(
            adb_host_result(
                true,
                "Successfully paired to 192.168.1.42:37123 [guid=adb-x]",
                ""
            ),
            Ok("Successfully paired to 192.168.1.42:37123 [guid=adb-x]".to_owned())
        );
        assert_eq!(
            adb_host_result(
                true,
                "failed to connect to '192.168.1.42:5555': No connection could be made",
                ""
            ),
            Err("failed to connect to '192.168.1.42:5555': No connection could be made".to_owned())
        );
        assert_eq!(
            adb_host_result(
                false,
                "Failed: Wrong password or connection was dropped.",
                ""
            ),
            Err("Failed: Wrong password or connection was dropped.".to_owned())
        );
        assert_eq!(
            adb_host_result(true, "cannot connect to 10.0.0.2:5555: timed out", ""),
            Err("cannot connect to 10.0.0.2:5555: timed out".to_owned())
        );
        assert!(adb_host_result(false, "", "").is_err());
        let msg =
            pair_failure_message("error: protocol fault (couldn't read status message): No error");
        assert!(msg.starts_with("Pairing failed. Keep Pair device with pairing code open"));
        assert!(
            msg.ends_with(
                "adb said: error: protocol fault (couldn't read status message): No error"
            )
        );
    }

    #[tokio::test]
    async fn handles_unplug_unauthorized_and_cancellation() {
        let unauth_out = "List of devices attached\nemulator-5554\tunauthorized\n";
        let r1 = remote_command(&json!({
            "type": "android_action",
            "serial": "emulator-5554",
            "action": "tap",
            "dry_run": true,
            "mock_devices_output": unauth_out
        }))
        .await;
        assert_eq!(r1["type"], "error");
        assert!(r1["message"].as_str().unwrap().contains("unauthorized"));

        let r2 = remote_command(&json!({
            "type": "android_action",
            "serial": "emulator-9999",
            "action": "tap",
            "dry_run": true,
            "mock_devices_output": unauth_out
        }))
        .await;
        assert_eq!(r2["type"], "error");
        assert!(r2["message"].as_str().unwrap().contains("unplugged"));

        let _ = remote_command(&json!({"type":"android_action","action":"cancel","op_id":"op-1"}))
            .await;
        let cancelled = remote_command(&json!({"type":"android_action","serial":"emulator-5554","action":"logs","op_id":"op-1","dry_run":true})).await;
        assert_eq!(cancelled["cancelled"], true);
    }

    #[tokio::test]
    async fn mdns_serial_with_underscore_is_accepted() {
        let mdns_out = "List of devices attached\nadb-R5CT123-xYz._adb-tls-connect._tcp\tdevice model:Pixel_7\n";
        let r = remote_command(&json!({
            "type": "android_action",
            "serial": "adb-R5CT123-xYz._adb-tls-connect._tcp",
            "action": "tap",
            "dry_run": true,
            "mock_devices_output": mdns_out
        }))
        .await;
        assert_eq!(r["type"], "android_action_ack");
        assert_eq!(r["serial"], "adb-R5CT123-xYz._adb-tls-connect._tcp");
    }

    #[test]
    fn wifi_serial_detection_ignores_mdns_and_emulators() {
        assert!(is_wifi_serial("192.168.1.5:5555"));
        assert!(is_wifi_serial("phone.local:37000"));
        assert!(!is_wifi_serial("adb-R5CT123-xYz._adb-tls-connect._tcp"));
        assert!(!is_wifi_serial("adb-R5CT123._adb-tls-connect._tcp:5555"));
        assert!(!is_wifi_serial("emulator-5554"));
        assert!(!is_wifi_serial("R5CT123"));
        assert!(!is_wifi_serial("host:notaport"));
    }

    #[cfg(unix)]
    fn fake_adb(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let script = dir.join("adb");
        std::fs::write(&script, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        script
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn timeout_kills_the_child_process() {
        let dir = tempfile::tempdir().unwrap();
        let pidfile = dir.path().join("pid");
        let script = fake_adb(
            dir.path(),
            &format!("echo $$ > {}\nexec sleep 30", pidfile.display()),
        );
        let r = TEST_ADB_PATH
            .scope(
                script,
                run_adb_timeout(&["devices"], Duration::from_millis(500)),
            )
            .await;
        assert!(r.is_err());
        let pid: i32 = std::fs::read_to_string(&pidfile)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut dead = false;
        for _ in 0..40 {
            if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                dead = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(dead, "adb child {pid} survived its timeout");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn text_with_dash_and_percent_is_sent_safely() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("calls.log");
        let script = fake_adb(
            dir.path(),
            &format!(
                "if [ \"$1\" = \"devices\" ]; then printf 'List of devices attached\\nemulator-5554\\tdevice\\n'; exit 0; fi\necho \"$@\" >> {}",
                log.display()
            ),
        );
        TEST_ADB_PATH
            .scope(script, async {
                let r = remote_command(&json!({"type":"android_action","serial":"emulator-5554","action":"text","text":"-5%s"})).await;
                assert_eq!(r["type"], "android_action_ack");
            })
            .await;
        let calls = std::fs::read_to_string(&log).unwrap();
        assert!(calls.contains("keyevent KEYCODE_MINUS"), "{calls}");
        assert!(calls.contains("input text 5%\n"), "{calls}");
        assert!(calls.contains("input text s\n"), "{calls}");
        assert!(!calls.contains("input text -"), "{calls}");
    }

    #[test]
    fn refuses_power_key_and_outside_apk() {
        assert!(android_keycode("back").is_ok());
        assert!(android_keycode("power").is_err());
        assert!(validate_apk_in_project("/tmp/evil.apk", Some("/repo")).is_err());
    }

    /// adb and the server it starts run from adb's own folder, never the daemon's or the CLI's.
    #[cfg(unix)]
    #[tokio::test]
    async fn adb_runs_from_its_own_folder() {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = dir.path().join("cwd.log");
        let script = fake_adb(dir.path(), &format!("pwd >> '{}'", log.display()));
        for args in [&["version"][..], &["devices"][..]] {
            run_adb_with(&script, args, Duration::from_secs(10))
                .await
                .expect("adb");
        }
        let expected = dir.path().canonicalize().expect("canonical");
        let lines: Vec<_> = std::fs::read_to_string(&log)
            .expect("log")
            .lines()
            .map(|line| std::path::Path::new(line).canonicalize().expect("cwd"))
            .collect();
        // version, then start-server and devices.
        assert_eq!(lines, [expected.clone(), expected.clone(), expected]);
    }

    #[tokio::test]
    async fn device_count_comes_only_from_a_server_that_is_already_running() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = closed.local_addr().expect("addr").port();
        drop(closed);
        assert_eq!(running_server_device_count(port).await, None);
        let server = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = server.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.expect("accept");
            let mut request = [0u8; 18];
            socket.read_exact(&mut request).await.expect("request");
            assert_eq!(&request, b"000ehost:devices-l");
            let body = "emulator-5554\tdevice product:x model:Pixel_7\nR5CT\tunauthorized\n";
            socket
                .write_all(format!("OKAY{:04x}{body}", body.len()).as_bytes())
                .await
                .expect("reply");
        });
        assert_eq!(running_server_device_count(port).await, Some(2));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_started_by_adb_does_not_hold_the_output_open() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("tempdir");
        let script = dir.path().join("adb");
        // Like real adb: the first command that needs the server starts one, which keeps the
        // stdout it was given open.
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\n\
                 marker='{}'\n\
                 if [ ! -e \"$marker\" ]; then : > \"$marker\"; sleep 30 & fi\n\
                 [ \"$1\" = devices ] && printf 'List of devices attached\\n'\n\
                 exit 0\n",
                dir.path().join("server").display()
            ),
        )
        .expect("script");
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let started = std::time::Instant::now();
        let (ok, stdout, _) = run_adb_with(&script, &["devices"], Duration::from_secs(10))
            .await
            .expect("adb devices");
        assert!(ok);
        assert_eq!(
            String::from_utf8_lossy(&stdout),
            "List of devices attached\n"
        );
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "{:?}",
            started.elapsed()
        );
    }

    /// A QR pairing ends when its window runs out, and its password is dropped with it.
    #[tokio::test]
    async fn qr_pairing_expires_and_refuses_unknown_names() {
        let poll = |name: &str| json!({"type":"android_action","action":"qr_pair_poll","op_id":format!("qr-{name}"),"name":name});
        *QR_PAIRING.lock().await = Some(QrPairing {
            name: "noyce-test1".into(),
            password: Some("secret".into()),
            pair_address: None,
            host: String::new(),
            deadline: tokio::time::Instant::now(),
        });
        let other = remote_command(&poll("noyce-other")).await;
        assert!(
            other["message"]
                .as_str()
                .unwrap()
                .contains("no longer active"),
            "{other}"
        );
        let expired = remote_command(&poll("noyce-test1")).await;
        let msg = expired["message"].as_str().unwrap();
        assert!(msg.contains("did not appear within 90 seconds"), "{msg}");
        assert!(msg.contains("pairing code"), "{msg}");
        assert!(!msg.contains("secret"), "{msg}");
        assert!(QR_PAIRING.lock().await.is_none());
        let again = remote_command(&poll("noyce-test1")).await;
        assert_eq!(again["type"], "error", "{again}");
    }

    #[tokio::test]
    async fn fake_adb_end_to_end_actions_and_crash_detection() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let apk = repo.join("app-debug.apk");
        std::fs::write(&apk, b"apk").unwrap();

        #[cfg(windows)]
        let script = dir.path().join("adb.cmd");
        #[cfg(not(windows))]
        let script = dir.path().join("adb");

        #[cfg(windows)]
        {
            std::fs::write(
                &script,
                "@echo off\r\n\
                 if \"%1\"==\"devices\" (\r\n\
                   echo List of devices attached\r\n\
                   echo adb-R5CT123-xYz._adb-tls-connect._tcp\tdevice model:Pixel_7\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 if \"%3\"==\"exec-out\" if \"%4\"==\"screencap\" (\r\n\
                   echo PNGDATA\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 if \"%3\"==\"exec-out\" if \"%4\"==\"uiautomator\" (\r\n\
                   echo ^<hierarchy^>^<node resource-id=\"com.ex:id/go\" text=\"Go\" bounds=\"[10,20][110,120]\" clickable=\"true\" /^>^</hierarchy^>\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 if \"%3\"==\"shell\" if \"%4\"==\"wm\" if \"%5\"==\"size\" (\r\n\
                   echo Physical size: 1080x2340\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 if \"%3\"==\"shell\" if \"%4\"==\"pidof\" if \"%6\"==\"com.example.app\" (\r\n\
                   echo 4242\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 if \"%3\"==\"logcat\" (\r\n\
                   echo I/SystemNoise: noisy radio line\r\n\
                   echo E/AndroidRuntime: FATAL EXCEPTION: main\r\n\
                   echo java.lang.IllegalStateException: boom\r\n\
                   exit /b 0\r\n\
                 )\r\n\
                 exit /b 0\r\n",
            )
            .unwrap();
        }
        #[cfg(not(windows))]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::write(
                &script,
                "#!/bin/sh\n\
                 if [ \"$1\" = \"devices\" ]; then\n\
                   printf 'List of devices attached\\nadb-R5CT123-xYz._adb-tls-connect._tcp\\tdevice model:Pixel_7\\n'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$3\" = \"exec-out\" ] && [ \"$4\" = \"screencap\" ]; then\n\
                   printf 'PNGDATA'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$3\" = \"exec-out\" ] && [ \"$4\" = \"uiautomator\" ]; then\n\
                   printf '<hierarchy><node resource-id=\"com.ex:id/go\" text=\"Go\" bounds=\"[10,20][110,120]\" clickable=\"true\" /></hierarchy>'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"wm\" ] && [ \"$5\" = \"size\" ]; then\n\
                   printf 'Physical size: 1080x2340\\n'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$3\" = \"shell\" ] && [ \"$4\" = \"pidof\" ] && [ \"$6\" = \"com.example.app\" ]; then\n\
                   printf '4242\\n'\n\
                   exit 0\n\
                 fi\n\
                 if [ \"$3\" = \"logcat\" ]; then\n\
                   printf 'I/SystemNoise: noisy radio line\\nE/AndroidRuntime: FATAL EXCEPTION: main\\njava.lang.IllegalStateException: boom\\n'\n\
                   exit 0\n\
                 fi\n\
                 exit 0\n",
            )
            .unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        TEST_ADB_PATH
            .scope(script, async {
                let serial = "adb-R5CT123-xYz._adb-tls-connect._tcp";
                let list = remote_command(&json!({"type": "android_devices"})).await;
                assert_eq!(list["default_serial"], serial);

                let shot = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "screenshot"}),
                )
                .await;
                assert_eq!(shot["action"], "screenshot");
                assert!(shot["png_base64"].as_str().is_some_and(|s| !s.is_empty()));

                let tap_el = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "tap_element", "text": "Go"}),
                )
                .await;
                assert_eq!(tap_el["x"], 60);
                assert_eq!(tap_el["y"], 70);

                let logs = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "logs", "package": "com.example.app"}),
                )
                .await;
                assert_eq!(logs["crash_detected"], true);

                // Issue: with no app picked, logs returned the whole phone's logcat.
                let no_app = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "logs"}),
                )
                .await;
                assert_eq!(no_app["type"], "error");
                assert!(no_app["message"].as_str().unwrap().contains("Pick the app"));
                let not_running = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "logs", "package": "com.other.app"}),
                )
                .await;
                assert_eq!(not_running["lines"], json!([]));
                assert!(not_running["note"].as_str().unwrap().contains("not running"));

                let crash = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "crash_check", "package": "com.example.app"}),
                )
                .await;
                assert_eq!(crash["action"], "crash_check");
                assert_eq!(crash["crash_detected"], true);
                assert!(crash.get("lines").is_none());
                assert!(
                    crash["crash_context"]
                        .as_array()
                        .is_some_and(|lines| lines.iter().any(|l| l.as_str().is_some_and(|s| s.contains("FATAL EXCEPTION"))))
                );

                // Tall-screen tap (y=2100 on 1080x2340) must query wm size rather than clipping to 1920.
                let tall_tap = remote_command(
                    &json!({"type": "android_action", "serial": serial, "action": "tap", "x": 540, "y": 2100}),
                )
                .await;
                assert_eq!(tall_tap["type"], "android_action_ack");
                assert_eq!(tall_tap["x"], 540);
                assert_eq!(tall_tap["y"], 2100);

                let inst = remote_command(&json!({
                    "type": "android_action",
                    "serial": serial,
                    "action": "install",
                    "apk_path": apk.to_string_lossy(),
                    "repo_root": repo.to_string_lossy(),
                }))
                .await;
                assert_eq!(inst["action"], "install");
            })
            .await;
    }
}
