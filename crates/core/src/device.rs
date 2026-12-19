//! Pure device parsing, validation, coordinate mapping, UI tree compaction,
//! scrcpy framing, and readiness reducers (no I/O, no async).

use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Discovered Android device or emulator from `adb devices -l`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AndroidDevice {
    /// Device serial (USB serial, `emulator-5554`, `host:port`, or mDNS name).
    pub serial: String,
    /// ADB connection state (`device`, `unauthorized`, `offline`, etc.).
    pub state: String,
    /// Device kind (`emulator` or `device`).
    pub kind: String,
    /// Optional model name from `model:...` token.
    pub model: Option<String>,
    /// Attached over wireless debugging (`host:port` or mDNS), so `adb disconnect` applies.
    #[serde(default)]
    pub wireless: bool,
}

/// Discovered iOS Simulator from `xcrun simctl list devices -j`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IosSimulator {
    /// Simulator UDID.
    pub udid: String,
    /// Human-readable device name (e.g. `iPhone 16 Pro`).
    pub name: String,
    /// Simulator state (`Booted`, `Shutdown`, etc.).
    pub state: String,
    /// Runtime label (e.g. `iOS-18-2`).
    pub runtime: String,
    /// Whether the simulator is available on this host.
    pub is_available: bool,
}

/// Compact UI element node extracted from Android uiautomator XML or iOS idb JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiNode {
    /// Resource ID or accessibility identifier, if present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Class or element type name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Visible text or label.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Accessibility content description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content_desc: Option<String>,
    /// Screen bounds `[left, top, right, bottom]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<[i32; 4]>,
    /// Whether the node is clickable/interactive.
    #[serde(default, skip_serializing_if = "is_false")]
    pub clickable: bool,
    /// Whether the node currently holds input focus.
    #[serde(default, skip_serializing_if = "is_false")]
    pub focused: bool,
    /// Whether the node is enabled.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Whether the node is a password/secure text field.
    #[serde(default, skip_serializing_if = "is_false")]
    pub password: bool,
}

const fn is_false(v: &bool) -> bool {
    !*v
}

const fn is_true(v: &bool) -> bool {
    *v
}

const fn default_true() -> bool {
    true
}

/// Selector for locating a UI element by resource ID, text, or content description.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiSelector {
    /// Match `UiNode::id` (exact or suffix after `/`).
    pub resource_id: Option<String>,
    /// Match `UiNode::text` (exact or case-insensitive substring).
    pub text: Option<String>,
    /// Match `UiNode::content_desc` (exact or case-insensitive substring).
    pub content_desc: Option<String>,
}

/// Display geometry parsed from device dumps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// Logical/physical width in pixels.
    pub width: u32,
    /// Logical/physical height in pixels.
    pub height: u32,
    /// Current rotation in degrees (`0`, `90`, `180`, `270`).
    pub rotation_deg: u16,
}

/// Readiness state for one setup checklist item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReadinessState {
    /// Check passed.
    Ok,
    /// Required tool or target is not installed/present yet.
    Missing,
    /// Present but in a failing state (unauthorized, locked, offline, etc.).
    Failed,
    /// Not available, but a working fallback covers it; nothing for the user to fix.
    Fallback,
}

/// One item in the device setup readiness checklist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadinessItem {
    /// Stable machine identifier.
    pub id: String,
    /// Short human-readable label.
    pub label: String,
    /// Current check state.
    pub state: ReadinessState,
    /// Actionable fix message when state is not `ok`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

/// Validates an ADB serial, including mDNS wireless serials containing `_`.
///
/// Rejects empty strings, whitespace, slashes, and shell metacharacters.
pub fn validate_adb_serial(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b':' | b'.' | b'_'))
    {
        return Err("Missing or invalid ADB serial".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// True when an adb serial names a wireless debugging transport: `host:port` from
/// `adb connect`, or an mDNS `..._adb-tls-connect._tcp` name. Emulators are not wireless.
#[must_use]
pub fn is_wireless_adb_serial(serial: &str) -> bool {
    if serial.contains("._tcp") {
        return true;
    }
    !serial.starts_with("emulator-")
        && serial
            .rsplit_once(':')
            .is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
}

/// mDNS service type a phone advertises while Pair device with QR code is open.
pub const ADB_PAIRING_SERVICE: &str = "_adb-tls-pairing._tcp";
/// mDNS service type a phone advertises while wireless debugging is on.
pub const ADB_CONNECT_SERVICE: &str = "_adb-tls-connect._tcp";

/// One line of `adb mdns services`: instance name, service type and `host:port`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdbMdnsService {
    /// Instance name (the QR service name for pairing, `adb-<serial>-<id>` for connect).
    pub instance: String,
    /// Service type without a trailing dot, e.g. `_adb-tls-pairing._tcp`.
    pub service: String,
    /// `host:port` to pass to `adb pair` or `adb connect`.
    pub address: String,
}

impl AdbMdnsService {
    /// The host part of [`Self::address`].
    #[must_use]
    pub fn host(&self) -> &str {
        self.address
            .rsplit_once(':')
            .map_or(self.address.as_str(), |(h, _)| h)
    }
}

/// Parses `adb mdns services`. Skips the header, blank and malformed lines.
#[must_use]
pub fn parse_adb_mdns_services(stdout: &str) -> Vec<AdbMdnsService> {
    stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (instance, service, address) = (parts.next()?, parts.next()?, parts.next()?);
            let service = service.trim_end_matches('.');
            if !service.starts_with("_adb") || validate_adb_serial(address).is_err() {
                return None;
            }
            address.rsplit_once(':')?.1.parse::<u16>().ok()?;
            Some(AdbMdnsService {
                instance: instance.to_owned(),
                service: service.to_owned(),
                address: address.to_owned(),
            })
        })
        .collect()
}

/// The pairing service the phone advertises after scanning the QR code named `name`.
#[must_use]
pub fn find_qr_pairing_service<'a>(
    services: &'a [AdbMdnsService],
    name: &str,
) -> Option<&'a AdbMdnsService> {
    services
        .iter()
        .find(|s| s.service == ADB_PAIRING_SERVICE && s.instance == name)
}

/// The connect service the phone at `host` advertises once wireless debugging is on.
#[must_use]
pub fn find_connect_service<'a>(
    services: &'a [AdbMdnsService],
    host: &str,
) -> Option<&'a AdbMdnsService> {
    services
        .iter()
        .find(|s| s.service == ADB_CONNECT_SERVICE && s.host() == host)
}

/// The text of Android's Pair device with QR code: `WIFI:T:ADB;S:<name>;P:<password>;;`,
/// with `\`, `;`, `,`, `"` and `:` escaped by a backslash as the `WIFI:` QR format requires.
#[must_use]
pub fn adb_qr_pairing_payload(name: &str, password: &str) -> String {
    let esc = |v: &str| {
        let mut out = String::with_capacity(v.len());
        for c in v.chars() {
            if matches!(c, '\\' | ';' | ',' | '"' | ':') {
                out.push('\\');
            }
            out.push(c);
        }
        out
    };
    format!("WIFI:T:ADB;S:{};P:{};;", esc(name), esc(password))
}

/// Renders `text` as a black-on-white SVG QR code with a four-module quiet zone.
///
/// # Errors
/// Returns an error if `text` does not fit in a QR code.
pub fn render_qr_svg(text: &str) -> Result<String, String> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium)
        .map_err(|e| format!("Could not encode QR code: {e}"))?;
    let size = qr.size();
    let full = size + 8;
    let mut path = String::new();
    for y in 0..size {
        for x in 0..size {
            if qr.get_module(x, y) {
                path.push_str(&format!("M{} {}h1v1h-1z", x + 4, y + 4));
            }
        }
    }
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {full} {full}\" shape-rendering=\"crispEdges\"><rect width=\"{full}\" height=\"{full}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}

/// The focused app's package from `adb shell dumpsys window` (`mCurrentFocus` or
/// `mFocusedApp`), or `None` when no app window has focus.
#[must_use]
pub fn parse_foreground_package(dumpsys_window: &str) -> Option<String> {
    dumpsys_window
        .lines()
        .filter(|l| l.contains("mCurrentFocus") || l.contains("mFocusedApp"))
        .find_map(|line| {
            let before = &line[..line.find('/')?];
            let pkg = before.split_whitespace().last()?;
            pkg.contains('.').then(|| pkg.to_owned())
        })
}

/// False for the home screen, Settings, system UI and installer screens: offering one of those
/// as "the app to test" is never what the user means.
#[must_use]
pub fn is_suggestable_app(package: &str) -> bool {
    const SYSTEM: &[&str] = &[
        "android",
        "com.android.settings",
        "com.android.systemui",
        "com.android.packageinstaller",
        "com.google.android.packageinstaller",
        "com.android.permissioncontroller",
        "com.google.android.permissioncontroller",
        "com.miui.securitycenter",
    ];
    let p = package.to_ascii_lowercase();
    !(SYSTEM.contains(&p.as_str())
        || p.contains("launcher")
        || p.contains("systemui")
        || p.ends_with(".home"))
}

/// Validates an iOS Simulator UDID.
pub fn validate_udid(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("Invalid simulator UDID".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Validates an owned Android test package identifier and blocks system packages.
pub fn validate_package_name(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed.contains('.')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
    {
        return Err("Invalid Android package name".to_owned());
    }
    if trimmed.starts_with("com.android.") || trimmed == "android" {
        return Err(format!(
            "Refusing system package '{trimmed}'; choose a user-owned test app"
        ));
    }
    Ok(trimmed.to_owned())
}

/// Validates an owned iOS bundle identifier and rejects Apple system bundles.
pub fn validate_bundle_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed.contains('.')
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
    {
        return Err("Invalid iOS bundle identifier".to_owned());
    }
    if trimmed.starts_with("com.apple.") {
        return Err(format!(
            "Refusing system bundle '{trimmed}'; choose a user-owned test app"
        ));
    }
    Ok(trimmed.to_owned())
}

/// Parses `adb devices -l` output into structured device records.
#[must_use]
pub fn parse_adb_devices(stdout: &str) -> Vec<AndroidDevice> {
    let mut devices = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("List of devices") || trimmed.starts_with('*')
        {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(serial) = parts.next() else {
            continue;
        };
        let Some(state) = parts.next() else {
            continue;
        };
        let kind = if serial.starts_with("emulator-") {
            "emulator"
        } else {
            "device"
        };
        let model = parts
            .find_map(|p| p.strip_prefix("model:"))
            .map(|m| m.replace('_', " "));
        devices.push(AndroidDevice {
            serial: serial.to_owned(),
            state: state.to_owned(),
            kind: kind.to_owned(),
            model,
            wireless: is_wireless_adb_serial(serial),
        });
    }
    devices
}

/// Picks the default device serial, preferring a ready `emulator-*` over physical devices.
#[must_use]
pub fn default_android_serial(devices: &[AndroidDevice]) -> Option<String> {
    devices
        .iter()
        .find(|d| d.state == "device" && d.kind == "emulator")
        .or_else(|| devices.iter().find(|d| d.state == "device"))
        .map(|d| d.serial.clone())
}

/// Parses `xcrun simctl list devices -j` JSON output.
pub fn parse_simctl_devices_json(raw: &str) -> Result<Vec<IosSimulator>, String> {
    let root: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid simctl JSON: {e}"))?;
    let devices_obj = root
        .get("devices")
        .and_then(serde_json::Value::as_object)
        .ok_or_else(|| "Missing devices object in simctl output".to_owned())?;
    let mut sims = Vec::new();
    for (runtime, list) in devices_obj {
        let Some(arr) = list.as_array() else {
            continue;
        };
        for d in arr {
            let Some(udid) = d.get("udid").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let is_available = d
                .get("isAvailable")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true);
            if !is_available {
                continue;
            }
            sims.push(IosSimulator {
                udid: udid.to_owned(),
                name: d
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("iPhone")
                    .to_owned(),
                state: d
                    .get("state")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("Shutdown")
                    .to_owned(),
                runtime: runtime
                    .trim_start_matches("com.apple.CoreSimulator.SimRuntime.")
                    .to_owned(),
                is_available,
            });
        }
    }
    Ok(sims)
}

/// Picks the first booted simulator UDID, or `None` if no simulator is booted.
#[must_use]
pub fn default_booted_udid(sims: &[IosSimulator]) -> Option<String> {
    sims.iter()
        .find(|s| s.state == "Booted" && s.is_available)
        .map(|s| s.udid.clone())
}

/// Maps client `(x, y)` in a `(width, height)` frame to rotated device coordinates (`0|90|180|270`).
pub fn map_rotated_tap(
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    rotation_deg: u16,
) -> Result<(u32, u32), String> {
    if width == 0 || height == 0 || x >= width || y >= height {
        return Err("Tap coordinates are outside device bounds".to_owned());
    }
    match rotation_deg {
        0 => Ok((x, y)),
        90 => Ok((y, width - 1 - x)),
        180 => Ok((width - 1 - x, height - 1 - y)),
        270 => Ok((height - 1 - y, x)),
        _ => Err(format!("Unsupported rotation: {rotation_deg}")),
    }
}

/// Parses Android bounds string `"[left,top][right,bottom]"` into `[i32; 4]`.
#[must_use]
pub fn parse_bounds(raw: &str) -> Option<[i32; 4]> {
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    let (first, second) = inner.split_once("][")?;
    let (l, t) = first.split_once(',')?;
    let (r, b) = second.split_once(',')?;
    Some([
        l.trim().parse().ok()?,
        t.trim().parse().ok()?,
        r.trim().parse().ok()?,
        b.trim().parse().ok()?,
    ])
}

fn decode_xml_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn extract_xml_attr(tag: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    let val = decode_xml_entities(&rest[..end]);
    if val.is_empty() { None } else { Some(val) }
}

/// Parses Android `uiautomator dump` XML into a flat compact list of meaningful UI nodes.
#[must_use]
pub fn parse_uiautomator_xml(xml: &str, max_nodes: usize) -> Vec<UiNode> {
    let mut nodes = Vec::new();
    let mut rest = xml;
    while let Some(pos) = rest.find("<node ") {
        if nodes.len() >= max_nodes {
            break;
        }
        let after = &rest[pos..];
        let Some(end) = after.find('>') else {
            break;
        };
        let tag = &after[..=end];
        rest = &after[end + 1..];

        let id = extract_xml_attr(tag, "resource-id");
        let class =
            extract_xml_attr(tag, "class").map(|c| c.rsplit('.').next().unwrap_or(&c).to_owned());
        let text = extract_xml_attr(tag, "text");
        let content_desc = extract_xml_attr(tag, "content-desc");
        let bounds = extract_xml_attr(tag, "bounds").and_then(|b| parse_bounds(&b));
        let clickable = extract_xml_attr(tag, "clickable").as_deref() == Some("true");
        let focused = extract_xml_attr(tag, "focused").as_deref() == Some("true");
        let enabled = extract_xml_attr(tag, "enabled").as_deref() != Some("false");
        let password = extract_xml_attr(tag, "password").as_deref() == Some("true");

        let meaningful = clickable
            || focused
            || password
            || id.is_some()
            || text.is_some()
            || content_desc.is_some();
        if meaningful {
            nodes.push(UiNode {
                id,
                class,
                text: if password { None } else { text },
                content_desc,
                bounds,
                clickable,
                focused,
                enabled,
                password,
            });
        }
    }
    nodes
}

/// Whether a `uiautomator dump` holds a WebView with no children yet. Android builds a WebView's
/// accessibility tree on first request, so the first dump of a web app is only a skeleton.
#[must_use]
pub fn uiautomator_has_empty_webview(xml: &str) -> bool {
    xml.split("<node ").skip(1).any(|rest| {
        let tag = rest.split('>').next().unwrap_or_default();
        tag.ends_with('/')
            && extract_xml_attr(tag, "class").as_deref() == Some("android.webkit.WebView")
    })
}

/// Parses `idb ui describe-all --json` output into compact UI nodes.
pub fn parse_idb_describe_all(raw: &str, max_nodes: usize) -> Result<Vec<UiNode>, String> {
    let val: serde_json::Value =
        serde_json::from_str(raw).map_err(|e| format!("Invalid idb JSON: {e}"))?;
    let mut nodes = Vec::new();
    collect_idb_nodes(&val, max_nodes, &mut nodes);
    Ok(nodes)
}

fn collect_idb_nodes(val: &serde_json::Value, max_nodes: usize, out: &mut Vec<UiNode>) {
    if out.len() >= max_nodes {
        return;
    }
    if let Some(arr) = val.as_array() {
        for item in arr {
            collect_idb_nodes(item, max_nodes, out);
        }
        return;
    }
    let Some(obj) = val.as_object() else {
        return;
    };
    let id = obj
        .get("AXUniqueId")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let class = obj
        .get("type")
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let text = obj
        .get("AXLabel")
        .or_else(|| obj.get("AXValue"))
        .and_then(serde_json::Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let bounds = obj.get("frame").and_then(|f| {
        let x = f.get("x").and_then(serde_json::Value::as_f64)? as i32;
        let y = f.get("y").and_then(serde_json::Value::as_f64)? as i32;
        let w = f.get("width").and_then(serde_json::Value::as_f64)? as i32;
        let h = f.get("height").and_then(serde_json::Value::as_f64)? as i32;
        Some([x, y, x + w, y + h])
    });
    let enabled = obj
        .get("enabled")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(true);
    let password = class
        .as_deref()
        .is_some_and(|c| c.eq_ignore_ascii_case("SecureTextField"));

    if id.is_some() || text.is_some() || password {
        out.push(UiNode {
            id,
            class,
            text: if password { None } else { text },
            content_desc: None,
            bounds,
            clickable: enabled,
            focused: false,
            enabled,
            password,
        });
    }
    if let Some(children) = obj.get("children") {
        collect_idb_nodes(children, max_nodes, out);
    }
}

/// Finds the center `(x, y)` of the first node matching `selector`.
#[must_use]
pub fn find_element_center(nodes: &[UiNode], selector: &UiSelector) -> Option<(u32, u32)> {
    let node = nodes.iter().find(|n| node_matches(n, selector))?;
    let [l, t, r, b] = node.bounds?;
    if r <= l || b <= t {
        return None;
    }
    let cx = ((l + r) / 2).max(0) as u32;
    let cy = ((t + b) / 2).max(0) as u32;
    Some((cx, cy))
}

fn node_matches(node: &UiNode, sel: &UiSelector) -> bool {
    if let Some(ref want_id) = sel.resource_id {
        let Some(ref got_id) = node.id else {
            return false;
        };
        let suffix = got_id.rsplit('/').next().unwrap_or(got_id);
        if got_id != want_id && suffix != want_id {
            return false;
        }
    }
    if let Some(ref want_text) = sel.text {
        let Some(ref got_text) = node.text else {
            return false;
        };
        if !got_text.to_lowercase().contains(&want_text.to_lowercase()) {
            return false;
        }
    }
    if let Some(ref want_desc) = sel.content_desc {
        let Some(ref got_desc) = node.content_desc else {
            return false;
        };
        if !got_desc.to_lowercase().contains(&want_desc.to_lowercase()) {
            return false;
        }
    }
    sel.resource_id.is_some() || sel.text.is_some() || sel.content_desc.is_some()
}

/// Returns `true` if a focused node is marked as a password field.
#[must_use]
pub fn is_password_focused(nodes: &[UiNode]) -> bool {
    nodes.iter().any(|n| n.focused && n.password)
}

/// Deterministic FNV-1a hash of the UI tree for `wait_idle` comparisons.
#[must_use]
pub fn ui_tree_hash(nodes: &[UiNode]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= u64::from(b);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        hash ^= 0xff;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    };
    for n in nodes {
        if let Some(ref id) = n.id {
            mix(id.as_bytes());
        }
        if let Some(ref text) = n.text {
            mix(text.as_bytes());
        }
        if let Some(ref desc) = n.content_desc {
            mix(desc.as_bytes());
        }
        if let Some([l, t, r, b]) = n.bounds {
            mix(&l.to_le_bytes());
            mix(&t.to_le_bytes());
            mix(&r.to_le_bytes());
            mix(&b.to_le_bytes());
        }
    }
    hash
}

/// Escapes printable ASCII text for `adb shell input text`.
///
/// Returns `None` if `text` contains non-ASCII or control characters.
#[must_use]
pub fn adb_input_text_escape(text: &str) -> Option<String> {
    if text.is_empty() || !text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return None;
    }
    let mut out = String::with_capacity(text.len() * 2);
    for ch in text.chars() {
        match ch {
            ' ' => out.push_str("%s"),
            '\\' | '"' | '\'' | '(' | ')' | '<' | '>' | '|' | '&' | ';' | '$' | '`' | '*' | '?'
            | '[' | ']' | '{' | '}' | '#' | '~' | '!' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    Some(out)
}

/// One step of typing text through `adb shell input`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdbTextStep {
    /// Run `input text <escaped>` with this already escaped chunk.
    Text(String),
    /// Press `KEYCODE_MINUS` (a leading `-` would be parsed as an option by `input`).
    Minus,
}

/// Splits `text` into `adb shell input` steps.
///
/// `input text` turns `%s` into a space and has no literal-percent escape, so a chunk ends
/// right after every `%`; the next chunk is sent in a separate call. Leading `-` characters of
/// a chunk are typed as key events so they are never read as options. `None` if the text is
/// empty, non-ASCII or has control characters.
#[must_use]
pub fn adb_text_steps(text: &str) -> Option<Vec<AdbTextStep>> {
    if text.is_empty() || !text.bytes().all(|b| (0x20..=0x7e).contains(&b)) {
        return None;
    }
    let mut chunks: Vec<&str> = Vec::new();
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if ch == '%' {
            chunks.push(&text[start..=i]);
            start = i + 1;
        }
    }
    if start < text.len() {
        chunks.push(&text[start..]);
    }
    let mut steps = Vec::new();
    for chunk in chunks {
        let rest = chunk.trim_start_matches('-');
        for _ in 0..chunk.len() - rest.len() {
            steps.push(AdbTextStep::Minus);
        }
        if !rest.is_empty() {
            steps.push(AdbTextStep::Text(adb_input_text_escape(rest)?));
        }
    }
    Some(steps)
}

/// Maps a named key to an Android keycode for the scrcpy control channel (allow-list; no power).
pub fn scrcpy_keycode(name: &str) -> Result<u32, String> {
    match name.trim().to_ascii_lowercase().as_str() {
        "back" => Ok(4),
        "home" => Ok(3),
        "recents" => Ok(187),
        "enter" => Ok(66),
        "delete" | "backspace" => Ok(67),
        "tab" => Ok(61),
        "volume_up" => Ok(24),
        "volume_down" => Ok(25),
        "power" => {
            Err("Refusing power key to avoid locking or shutting down the device.".to_owned())
        }
        other => Err(format!("Unsupported key '{other}'")),
    }
}

/// Checks a scrcpy tap against its frame size and narrows it without truncation.
pub fn validate_scrcpy_tap(x: i64, y: i64, w: i64, h: i64) -> Result<(i32, i32, u16, u16), String> {
    let width = u16::try_from(w).ok().filter(|v| *v > 0);
    let height = u16::try_from(h).ok().filter(|v| *v > 0);
    let (Some(width), Some(height)) = (width, height) else {
        return Err("Invalid frame size for tap".to_owned());
    };
    if x < 0 || y < 0 || x >= i64::from(width) || y >= i64::from(height) {
        return Err("Tap coordinates are outside device bounds".to_owned());
    }
    Ok((x as i32, y as i32, width, height))
}

/// Parses Android display width, height, and rotation from `wm size` and `dumpsys input`.
#[must_use]
pub fn parse_display_info(wm_size: &str, dumpsys_input: &str) -> DisplayInfo {
    let mut width = 1080u32;
    let mut height = 1920u32;
    for line in wm_size.lines().rev() {
        if let Some((_, dims)) = line.split_once(':')
            && let Some((w, h)) = dims.trim().split_once('x')
            && let (Ok(pw), Ok(ph)) = (w.trim().parse::<u32>(), h.trim().parse::<u32>())
            && pw > 0
            && ph > 0
        {
            width = pw;
            height = ph;
            break;
        }
    }
    let mut rotation_deg = 0u16;
    for line in dumpsys_input.lines() {
        if let Some(idx) = line.find("SurfaceOrientation:")
            && let Ok(ori) = line[idx + "SurfaceOrientation:".len()..]
                .trim()
                .parse::<u16>()
        {
            rotation_deg = match ori {
                1 => 90,
                2 => 180,
                3 => 270,
                _ => 0,
            };
            break;
        }
    }
    DisplayInfo {
        width,
        height,
        rotation_deg,
    }
}

/// Detects `FATAL EXCEPTION` or `ANR in` crash markers in log lines.
#[must_use]
pub fn detect_crash_in_logs(lines: &[String]) -> Option<String> {
    lines
        .iter()
        .find(|l| l.contains("FATAL EXCEPTION") || l.contains("ANR in "))
        .cloned()
}

/// Returns `true` when an RGB/RGBA buffer is all-black (indicative of `FLAG_SECURE`).
#[must_use]
pub fn is_black_frame(pixels: &[u8], bytes_per_pixel: usize) -> bool {
    if pixels.is_empty() || bytes_per_pixel < 3 {
        return false;
    }
    let step = (pixels.len() / bytes_per_pixel / 256).max(1) * bytes_per_pixel;
    let mut idx = 0usize;
    while idx + 2 < pixels.len() {
        if pixels[idx] > 4 || pixels[idx + 1] > 4 || pixels[idx + 2] > 4 {
            return false;
        }
        idx += step;
    }
    true
}

/// Adaptive frame pacer for screenshot polling (USB 3-6 fps, Wi-Fi 1-3 fps).
#[derive(Debug, Clone, Copy)]
pub struct FramePacer {
    min_interval_ms: u64,
    max_interval_ms: u64,
    current_interval_ms: u64,
}

impl FramePacer {
    /// Creates a pacer tuned for USB (`wifi = false`) or Wi-Fi (`wifi = true`).
    #[must_use]
    pub const fn new(wifi: bool) -> Self {
        let (min_ms, max_ms) = if wifi { (333, 1000) } else { (166, 500) };
        Self {
            min_interval_ms: min_ms,
            max_interval_ms: max_ms,
            current_interval_ms: min_ms,
        }
    }

    /// Current delay in milliseconds between frame captures.
    #[must_use]
    pub const fn interval_ms(&self) -> u64 {
        self.current_interval_ms
    }

    /// Adjusts interval after observing how long the last capture took.
    pub fn record_capture(&mut self, elapsed_ms: u64) {
        if elapsed_ms > self.current_interval_ms {
            self.current_interval_ms =
                (elapsed_ms * 3 / 2).clamp(self.min_interval_ms, self.max_interval_ms);
        } else if elapsed_ms < self.current_interval_ms / 2 {
            self.current_interval_ms = (self.current_interval_ms * 4 / 5).max(self.min_interval_ms);
        }
    }
}

/// Parsed scrcpy video stream header (device name + codec + initial dimensions).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrcpyVideoHeader {
    /// Device name reported by scrcpy-server (trimmed of NUL bytes).
    pub device_name: String,
    /// Codec FourCC (e.g. `0x68323634` for `h264`).
    pub codec_id: u32,
    /// Initial video width.
    pub width: u32,
    /// Initial video height.
    pub height: u32,
}

/// Parses scrcpy v2+/v3+ video header: 64-byte device name + 12-byte codec meta (`codec_id`, `width`, `height`).
pub fn parse_scrcpy_video_header(buf: &[u8]) -> Result<ScrcpyVideoHeader, String> {
    if buf.len() < 76 {
        return Err("Truncated scrcpy video header".to_owned());
    }
    let name_bytes = &buf[..64];
    let nul_pos = name_bytes.iter().position(|&b| b == 0).unwrap_or(64);
    let device_name = String::from_utf8_lossy(&name_bytes[..nul_pos]).into_owned();
    let codec_id = u32::from_be_bytes([buf[64], buf[65], buf[66], buf[67]]);
    let width = u32::from_be_bytes([buf[68], buf[69], buf[70], buf[71]]);
    let height = u32::from_be_bytes([buf[72], buf[73], buf[74], buf[75]]);
    Ok(ScrcpyVideoHeader {
        device_name,
        codec_id,
        width,
        height,
    })
}

/// Parsed 12-byte scrcpy frame packet header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScrcpyFrameHeader {
    /// Presentation timestamp in microseconds (lower 62 bits).
    pub pts: u64,
    /// Config/SPS/PPS packet flag (bit 63).
    pub is_config: bool,
    /// Keyframe flag (bit 62).
    pub is_keyframe: bool,
    /// Payload size in bytes.
    pub size: u32,
}

/// Parses a 12-byte scrcpy frame header (`pts_flags: u64 BE`, `size: u32 BE`).
pub fn parse_scrcpy_frame_header(buf: &[u8]) -> Result<ScrcpyFrameHeader, String> {
    if buf.len() < 12 {
        return Err("Truncated scrcpy frame header".to_owned());
    }
    let pts_flags = u64::from_be_bytes([
        buf[0], buf[1], buf[2], buf[3], buf[4], buf[5], buf[6], buf[7],
    ]);
    let size = u32::from_be_bytes([buf[8], buf[9], buf[10], buf[11]]);
    Ok(ScrcpyFrameHeader {
        pts: pts_flags & 0x3FFF_FFFF_FFFF_FFFF,
        is_config: (pts_flags & (1u64 << 63)) != 0,
        is_keyframe: (pts_flags & (1u64 << 62)) != 0,
        size,
    })
}

/// Builds a scrcpy v2+/v3+ `INJECT_TOUCH_EVENT` control message (32 bytes).
#[must_use]
pub fn build_scrcpy_touch_msg(
    action: u8,
    pointer_id: u64,
    x: i32,
    y: i32,
    width: u16,
    height: u16,
) -> [u8; 32] {
    let mut msg = [0u8; 32];
    msg[0] = 2; // SC_CONTROL_MSG_TYPE_INJECT_TOUCH_EVENT
    msg[1] = action;
    msg[2..10].copy_from_slice(&pointer_id.to_be_bytes());
    msg[10..14].copy_from_slice(&x.to_be_bytes());
    msg[14..18].copy_from_slice(&y.to_be_bytes());
    msg[18..20].copy_from_slice(&width.to_be_bytes());
    msg[20..22].copy_from_slice(&height.to_be_bytes());
    msg[22..24].copy_from_slice(&0xFFFFu16.to_be_bytes()); // pressure 1.0
    msg[24..28].copy_from_slice(&1u32.to_be_bytes()); // action_button primary
    msg[28..32].copy_from_slice(&1u32.to_be_bytes()); // buttons primary
    msg
}

/// Builds a scrcpy `INJECT_TEXT` control message.
#[must_use]
pub fn build_scrcpy_text_msg(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut end = bytes.len().min(300);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut msg = Vec::with_capacity(5 + end);
    msg.push(1); // SC_CONTROL_MSG_TYPE_INJECT_TEXT
    msg.extend_from_slice(&u32::try_from(end).unwrap_or(0).to_be_bytes());
    msg.extend_from_slice(&bytes[..end]);
    msg
}

/// Builds a scrcpy `INJECT_KEYCODE` control message (14 bytes).
#[must_use]
pub fn build_scrcpy_keycode_msg(action: u8, keycode: u32, metastate: u32) -> [u8; 14] {
    let mut msg = [0u8; 14];
    msg[0] = 0; // SC_CONTROL_MSG_TYPE_INJECT_KEYCODE
    msg[1] = action;
    msg[2..6].copy_from_slice(&keycode.to_be_bytes());
    msg[6..10].copy_from_slice(&0u32.to_be_bytes()); // repeat
    msg[10..14].copy_from_slice(&metastate.to_be_bytes());
    msg
}

/// Inputs for computing Android setup readiness checklist.
#[derive(Debug, Clone, Default)]
pub struct AndroidReadinessInput {
    /// Whether `adb` was found on PATH.
    pub adb_found: bool,
    /// Whether `adb` version is compatible (34.0+).
    pub adb_version_ok: bool,
    /// Whether at least one Android device is attached.
    pub device_present: bool,
    /// Whether the target device is authorized (`device` state).
    pub device_authorized: bool,
    /// Whether the target device is attached over wireless debugging (Wi-Fi), not USB.
    pub wireless: bool,
    /// Whether the device screen is unlocked.
    pub screen_unlocked: bool,
    /// Whether a screenshot capture succeeded.
    pub capture_ok: bool,
    /// Whether the scrcpy H.264 stream handshake succeeded.
    pub stream_ok: bool,
    /// Whether the target package is installed on the device.
    pub target_installed: bool,
    /// Bound target package name, if set.
    pub target_package: Option<String>,
}

/// Reduces Android probe results into an ordered readiness checklist.
#[must_use]
pub fn android_readiness(input: &AndroidReadinessInput) -> Vec<ReadinessItem> {
    let item = |id: &str, label: &str, state: ReadinessState, fix: Option<&str>| ReadinessItem {
        id: id.to_owned(),
        label: label.to_owned(),
        state,
        fix: fix.map(str::to_owned),
    };
    vec![
        item(
            "adb_found",
            "ADB installed",
            if input.adb_found {
                ReadinessState::Ok
            } else {
                ReadinessState::Missing
            },
            (!input.adb_found)
                .then_some("Install Android SDK Platform-Tools, or set ANDROID_HOME to the SDK folder if it is already installed."),
        ),
        item(
            "adb_version_ok",
            "ADB version compatible",
            if !input.adb_found {
                ReadinessState::Missing
            } else if input.adb_version_ok {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            (input.adb_found && !input.adb_version_ok)
                .then_some("Update Android SDK Platform-Tools to 34.0+."),
        ),
        item(
            "device_present",
            "Device connected",
            if input.device_present {
                ReadinessState::Ok
            } else {
                ReadinessState::Missing
            },
            (!input.device_present)
                .then_some("Plug in via USB with USB debugging on, or pair over Wi-Fi."),
        ),
        item(
            "device_authorized",
            if input.wireless {
                "Wireless debugging authorized"
            } else {
                "USB debugging authorized"
            },
            if !input.device_present {
                ReadinessState::Missing
            } else if input.device_authorized {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            (input.device_present && !input.device_authorized).then_some(if input.wireless {
                "Tap Allow on the wireless debugging prompt on the phone, or pair it again."
            } else {
                "Tap Allow on the USB debugging prompt on the phone."
            }),
        ),
        item(
            "screen_unlocked",
            "Screen unlocked",
            if !input.device_authorized {
                ReadinessState::Missing
            } else if input.screen_unlocked {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            (input.device_authorized && !input.screen_unlocked)
                .then_some("Unlock the phone screen so capture and input can run."),
        ),
        item(
            "capture_ok",
            "Screen capture ready",
            if !input.device_authorized {
                ReadinessState::Missing
            } else if input.capture_ok {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            (input.device_authorized && !input.capture_ok)
                .then_some("Screen capture failed; unlock device or leave FLAG_SECURE screen."),
        ),
        item(
            "stream_ok",
            "Live video stream",
            if !input.device_authorized {
                ReadinessState::Missing
            } else if input.stream_ok {
                ReadinessState::Ok
            } else if input.capture_ok {
                ReadinessState::Fallback
            } else {
                ReadinessState::Failed
            },
            (input.device_authorized && !input.stream_ok).then_some(if input.capture_ok {
                "Video is not running, so the pane shows screenshots instead."
            } else {
                "Video is not running and screenshots are failing too."
            }),
        ),
        item(
            "target_installed",
            "Target app installed",
            if input.target_package.is_none() {
                ReadinessState::Missing
            } else if input.target_installed {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            if input.target_package.is_none() {
                Some("Enter the target app package name.")
            } else if !input.target_installed {
                Some("Target app is not installed on this device; build and install it first.")
            } else {
                None
            },
        ),
    ]
}

/// Inputs for computing iOS Simulator setup readiness checklist.
#[derive(Debug, Clone, Default)]
pub struct IosReadinessInput {
    /// Whether the host is macOS.
    pub macos: bool,
    /// Whether Xcode / `xcrun simctl` is available.
    pub xcode_found: bool,
    /// Whether an iOS Simulator is booted.
    pub simulator_booted: bool,
    /// Whether `idb` is installed for UI tree and input.
    pub idb_found: bool,
    /// Whether the target bundle is installed on the simulator.
    pub target_installed: bool,
    /// Bound target bundle identifier, if set.
    pub target_bundle_id: Option<String>,
}

/// Reduces iOS Simulator probe results into an ordered readiness checklist.
#[must_use]
pub fn ios_readiness(input: &IosReadinessInput) -> Vec<ReadinessItem> {
    let item = |id: &str, label: &str, state: ReadinessState, fix: Option<&str>| ReadinessItem {
        id: id.to_owned(),
        label: label.to_owned(),
        state,
        fix: fix.map(str::to_owned),
    };
    vec![
        item(
            "macos",
            "macOS host",
            if input.macos {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            (!input.macos).then_some("iOS Simulator requires macOS. Connect to a paired Mac host in Remote."),
        ),
        item(
            "xcode_found",
            "Xcode / simctl available",
            if !input.macos {
                ReadinessState::Missing
            } else if input.xcode_found {
                ReadinessState::Ok
            } else {
                ReadinessState::Missing
            },
            (input.macos && !input.xcode_found).then_some("Install Xcode and run xcode-select --install."),
        ),
        item(
            "simulator_booted",
            "Simulator booted",
            if !input.xcode_found {
                ReadinessState::Missing
            } else if input.simulator_booted {
                ReadinessState::Ok
            } else {
                ReadinessState::Missing
            },
            (input.xcode_found && !input.simulator_booted).then_some("Boot an iOS Simulator from Xcode or the Device pane."),
        ),
        item(
            "idb_found",
            "idb installed (for touch/UI tree)",
            if !input.macos {
                ReadinessState::Missing
            } else if input.idb_found {
                ReadinessState::Ok
            } else {
                ReadinessState::Missing
            },
            (input.macos && !input.idb_found)
                .then_some("brew install facebook/fb/idb-companion && pip install fb-idb (optional; view + launch + logs work without it)."),
        ),
        item(
            "target_installed",
            "Target app installed",
            if input.target_bundle_id.is_none() {
                ReadinessState::Missing
            } else if input.target_installed {
                ReadinessState::Ok
            } else {
                ReadinessState::Failed
            },
            if input.target_bundle_id.is_none() {
                Some("Enter the target app bundle ID.")
            } else if !input.target_installed {
                Some("Target app is not installed on this simulator.")
            } else {
                None
            },
        ),
    ]
}

/// Checks whether a set of UI nodes has any duplicate-free summary keys.
#[must_use]
pub fn summarize_ui_nodes(nodes: &[UiNode]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for n in nodes {
        if let Some(ref text) = n.text
            && seen.insert(text.clone())
        {
            out.push(text.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {

    #[test]
    fn scrcpy_text_msg_never_splits_a_utf8_char() {
        let text = "é".repeat(200); // 400 bytes
        let msg = build_scrcpy_text_msg(&text);
        let len = u32::from_be_bytes([msg[1], msg[2], msg[3], msg[4]]) as usize;
        assert_eq!(len, msg.len() - 5);
        assert!(len <= 300);
        assert!(std::str::from_utf8(&msg[5..]).is_ok());
    }

    #[test]
    fn scrcpy_keycode_is_an_allow_list_and_refuses_power() {
        assert_eq!(scrcpy_keycode("back"), Ok(4));
        assert_eq!(scrcpy_keycode("home"), Ok(3));
        assert!(scrcpy_keycode("power").is_err());
        assert!(scrcpy_keycode("26").is_err());
        assert!(scrcpy_keycode("sleep").is_err());
    }

    #[test]
    fn scrcpy_tap_bounds_are_checked_without_truncation() {
        assert_eq!(
            validate_scrcpy_tap(10, 20, 1080, 1920),
            Ok((10, 20, 1080, 1920))
        );
        assert!(validate_scrcpy_tap(-1, 0, 100, 100).is_err());
        assert!(validate_scrcpy_tap(100, 0, 100, 100).is_err());
        assert!(validate_scrcpy_tap(0, 0, 70_000, 100).is_err());
        assert!(validate_scrcpy_tap(0, 0, 0, 100).is_err());
        assert!(validate_scrcpy_tap(5_000_000_000, 0, 100, 100).is_err());
    }

    #[test]
    fn adb_text_steps_split_percent_and_leading_dash() {
        use AdbTextStep::{Minus, Text};
        assert_eq!(
            adb_text_steps("a%sb"),
            Some(vec![Text("a%".into()), Text("sb".into())])
        );
        assert_eq!(
            adb_text_steps("--x y"),
            Some(vec![Minus, Minus, Text("x%sy".into())])
        );
        assert_eq!(adb_text_steps("-"), Some(vec![Minus]));
        assert_eq!(adb_text_steps("100%"), Some(vec![Text("100%".into())]));
        assert_eq!(adb_text_steps("café"), None);
        assert_eq!(adb_text_steps(""), None);
    }
    use super::*;

    #[test]
    fn validates_adb_serials_including_mdns_underscores() {
        assert!(validate_adb_serial("emulator-5554").is_ok());
        assert!(validate_adb_serial("192.168.1.42:5555").is_ok());
        assert!(validate_adb_serial("adb-R5CT123-xYz._adb-tls-connect._tcp").is_ok());
        assert!(validate_adb_serial("").is_err());
        assert!(validate_adb_serial("bad serial").is_err());
        assert!(validate_adb_serial("bad;rm").is_err());
        assert!(validate_adb_serial("a/b").is_err());
    }

    #[test]
    fn parses_adb_devices_mdns_wifi_unauthorized_offline() {
        let out = "\
List of devices attached
adb-R5CT123-xYz._adb-tls-connect._tcp\tdevice product:panther model:Pixel_7
192.168.1.50:5555\tunauthorized
emulator-5554\toffline
";
        let devs = parse_adb_devices(out);
        assert_eq!(devs.len(), 3);
        assert_eq!(devs[0].serial, "adb-R5CT123-xYz._adb-tls-connect._tcp");
        assert_eq!(devs[0].model.as_deref(), Some("Pixel 7"));
        assert_eq!(devs[1].state, "unauthorized");
        assert_eq!(devs[2].state, "offline");
        let wireless: Vec<bool> = devs.iter().map(|d| d.wireless).collect();
        assert_eq!(wireless, [true, true, false]);
        assert_eq!(
            default_android_serial(&devs).as_deref(),
            Some("adb-R5CT123-xYz._adb-tls-connect._tcp")
        );
    }

    #[test]
    fn parses_uiautomator_xml_and_matches_selectors() {
        let xml = r#"<?xml version='1.0' encoding='UTF-8' standalone='yes' ?>
<hierarchy rotation="0">
  <node index="0" class="android.widget.FrameLayout" bounds="[0,0][1080,1920]">
    <node index="1" resource-id="com.example:id/login_btn" text="Sign In" class="android.widget.Button" clickable="true" enabled="true" bounds="[100,400][500,520]" />
    <node index="2" resource-id="com.example:id/pw" text="secret123" class="android.widget.EditText" password="true" focused="true" bounds="[100,200][500,300]" />
  </node>
</hierarchy>"#;
        let nodes = parse_uiautomator_xml(xml, 100);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].id.as_deref(), Some("com.example:id/login_btn"));
        assert_eq!(nodes[0].text.as_deref(), Some("Sign In"));
        assert_eq!(nodes[1].text, None, "password text must never be surfaced");
        assert!(is_password_focused(&nodes));
        assert_eq!(
            find_element_center(
                &nodes,
                &UiSelector {
                    resource_id: Some("login_btn".to_owned()),
                    ..Default::default()
                }
            ),
            Some((300, 460))
        );
        assert_eq!(
            find_element_center(
                &nodes,
                &UiSelector {
                    text: Some("sign in".to_owned()),
                    ..Default::default()
                }
            ),
            Some((300, 460))
        );
    }

    /// Issue: the first `ui_tree` of a WebView app returned 3 nodes; the WebView had no children
    /// until Android built its accessibility tree, and the next dump had all of them.
    #[test]
    fn detects_a_webview_whose_tree_is_not_built_yet() {
        let skeleton = r#"<hierarchy><node class="android.widget.FrameLayout" bounds="[0,0][1080,1920]"><node class="android.webkit.WebView" text="" bounds="[0,0][1080,1920]" /></node></hierarchy>"#;
        assert!(uiautomator_has_empty_webview(skeleton));
        let built = r#"<hierarchy><node class="android.webkit.WebView" bounds="[0,0][1080,1920]"><node class="android.widget.Button" text="Go" bounds="[0,0][10,10]" /></node></hierarchy>"#;
        assert!(!uiautomator_has_empty_webview(built));
        let native = r#"<hierarchy><node class="android.widget.Button" text="Go" bounds="[0,0][10,10]" /></hierarchy>"#;
        assert!(!uiautomator_has_empty_webview(native));
    }

    #[test]
    fn parses_empty_flutter_tree_and_idb_json() {
        let flutter = r#"<hierarchy rotation="0"><node index="0" class="io.flutter.embedding.android.FlutterView" bounds="[0,0][1080,1920]" /></hierarchy>"#;
        assert!(parse_uiautomator_xml(flutter, 100).is_empty());

        let idb = r#"[{"AXUniqueId":"submit_btn","AXLabel":"Continue","type":"Button","enabled":true,"frame":{"x":20,"y":100,"width":200,"height":44},"children":[]}]"#;
        let nodes = parse_idb_describe_all(idb, 50).unwrap();
        assert_eq!(nodes.len(), 1);
        assert_eq!(
            find_element_center(
                &nodes,
                &UiSelector {
                    resource_id: Some("submit_btn".to_owned()),
                    ..Default::default()
                }
            ),
            Some((120, 122))
        );
    }

    #[test]
    fn scrcpy_headers_and_control_packets_roundtrip() {
        let mut vhdr = [0u8; 76];
        vhdr[..7].copy_from_slice(b"Pixel_7");
        vhdr[64..68].copy_from_slice(&0x6832_3634u32.to_be_bytes());
        vhdr[68..72].copy_from_slice(&1080u32.to_be_bytes());
        vhdr[72..76].copy_from_slice(&2400u32.to_be_bytes());
        let parsed = parse_scrcpy_video_header(&vhdr).unwrap();
        assert_eq!(parsed.device_name, "Pixel_7");
        assert_eq!(parsed.width, 1080);
        assert_eq!(parsed.height, 2400);

        let mut fhdr = [0u8; 12];
        let pts_flags = (1u64 << 62) | 12345u64;
        fhdr[..8].copy_from_slice(&pts_flags.to_be_bytes());
        fhdr[8..12].copy_from_slice(&4096u32.to_be_bytes());
        let fh = parse_scrcpy_frame_header(&fhdr).unwrap();
        assert!(fh.is_keyframe);
        assert!(!fh.is_config);
        assert_eq!(fh.pts, 12345);
        assert_eq!(fh.size, 4096);

        let touch = build_scrcpy_touch_msg(0, 1, 500, 800, 1080, 2400);
        assert_eq!(touch[0], 2);
        assert_eq!(touch[1], 0);
    }

    #[test]
    fn black_frame_and_frame_pacer_and_readiness() {
        let black = vec![0u8; 400];
        assert!(is_black_frame(&black, 4));
        let mut lit = vec![0u8; 400];
        lit[4] = 128;
        assert!(!is_black_frame(&lit, 4));

        let mut pacer = FramePacer::new(false);
        assert_eq!(pacer.interval_ms(), 166);
        pacer.record_capture(300);
        assert!(pacer.interval_ms() > 166);

        let checks = android_readiness(&AndroidReadinessInput {
            adb_found: true,
            adb_version_ok: true,
            device_present: true,
            device_authorized: false,
            ..Default::default()
        });
        let auth = checks.iter().find(|c| c.id == "device_authorized").unwrap();
        assert_eq!(auth.state, ReadinessState::Failed);
        assert!(auth.fix.as_deref().unwrap().contains("Allow"));
    }

    #[test]
    fn qr_pairing_payload_escapes_special_characters() {
        assert_eq!(
            adb_qr_pairing_payload("noyce-ab12", "Xy7pQ2"),
            "WIFI:T:ADB;S:noyce-ab12;P:Xy7pQ2;;"
        );
        assert_eq!(
            adb_qr_pairing_payload("a;b,c", r#"p:"q\r"#),
            r#"WIFI:T:ADB;S:a\;b\,c;P:p\:\"q\\r;;"#
        );
        let svg = render_qr_svg("WIFI:T:ADB;S:noyce-ab12;P:Xy7pQ2;;").unwrap();
        assert!(
            svg.starts_with("<svg") && svg.contains("<path d=\"M"),
            "{svg}"
        );
    }

    #[test]
    fn mdns_services_finds_the_qr_name_and_the_same_phone_to_connect() {
        let out = "List of discovered mdns services\r\n\
            adb-R5CT123-xYz\t_adb-tls-connect._tcp\t192.168.1.5:42905\r\n\
            noyce-ab12\t_adb-tls-pairing._tcp.\t192.168.1.5:37123\r\n\
            other-phone\t_adb-tls-connect._tcp\t192.168.1.9:5555\r\n\
            noyce-zz99\t_adb-tls-pairing._tcp\t192.168.1.9:40000\r\n\
            garbage line\n\
            x\t_adb-tls-pairing._tcp\tnot-an-address\n\n";
        let services = parse_adb_mdns_services(out);
        assert_eq!(services.len(), 4, "{services:?}");
        let pairing = find_qr_pairing_service(&services, "noyce-ab12").unwrap();
        assert_eq!(pairing.address, "192.168.1.5:37123");
        assert!(find_qr_pairing_service(&services, "noyce-ab1").is_none());
        assert!(find_qr_pairing_service(&services, "adb-R5CT123-xYz").is_none());
        let connect = find_connect_service(&services, pairing.host()).unwrap();
        assert_eq!(connect.address, "192.168.1.5:42905");
        assert!(find_connect_service(&services, "192.168.1.6").is_none());
        assert!(parse_adb_mdns_services("List of discovered mdns services\r\n\r\n").is_empty());
    }

    /// Issue: the package hint offered com.android.settings, then the launcher, as the app to test.
    #[test]
    fn foreground_hint_skips_launchers_and_system_screens() {
        let dump = "  mCurrentFocus=Window{1a2b u0 NotificationShade}\r\n  mCurrentFocus=Window{3c4d u0 com.letterboxd.letterboxd/com.letterboxd.MainActivity}\n";
        assert_eq!(
            parse_foreground_package(dump).as_deref(),
            Some("com.letterboxd.letterboxd")
        );
        assert_eq!(parse_foreground_package("mCurrentFocus=null"), None);
        for pkg in [
            "com.miui.home",
            "com.android.settings",
            "com.android.systemui",
            "com.google.android.apps.nexuslauncher",
            "com.sec.android.app.launcher",
        ] {
            assert!(!is_suggestable_app(pkg), "{pkg}");
        }
        assert!(is_suggestable_app("com.letterboxd.letterboxd"));
        assert!(is_suggestable_app("com.example.homework"));
    }

    /// Issue: a phone on wireless debugging was listed as "USB debugging authorized".
    #[test]
    fn authorized_label_follows_the_connection() {
        for (serial, wireless) in [
            ("192.168.1.5:42905", true),
            ("adb-R5CT123-xYz._adb-tls-connect._tcp", true),
            ("R5CT123ABC", false),
            ("emulator-5554", false),
        ] {
            assert_eq!(is_wireless_adb_serial(serial), wireless, "{serial}");
        }
        let label = |wireless| {
            android_readiness(&AndroidReadinessInput {
                device_present: true,
                device_authorized: true,
                wireless,
                ..Default::default()
            })
            .into_iter()
            .find(|c| c.id == "device_authorized")
            .unwrap()
            .label
        };
        assert_eq!(label(true), "Wireless debugging authorized");
        assert_eq!(label(false), "USB debugging authorized");
    }

    /// Issue: Setup showed "Live video stream FAILED" in red and counted it as a problem while
    /// screenshots were working fine, so a healthy phone always looked broken.
    #[test]
    fn video_off_with_working_screenshots_is_a_fallback_not_a_failure() {
        let stream = |capture_ok| {
            android_readiness(&AndroidReadinessInput {
                adb_found: true,
                adb_version_ok: true,
                device_present: true,
                device_authorized: true,
                capture_ok,
                stream_ok: false,
                ..Default::default()
            })
            .into_iter()
            .find(|c| c.id == "stream_ok")
            .unwrap()
        };
        assert_eq!(stream(true).state, ReadinessState::Fallback);
        assert!(stream(true).fix.unwrap().contains("screenshots instead"));
        assert_eq!(stream(false).state, ReadinessState::Failed);
    }

    #[test]
    fn escapes_adb_input_text_and_detects_crashes() {
        assert_eq!(
            adb_input_text_escape("hello world!").as_deref(),
            Some("hello%sworld\\!")
        );
        assert_eq!(adb_input_text_escape("café"), None);
        let logs = vec![
            "I/ActivityManager: Start proc".to_owned(),
            "E/AndroidRuntime: FATAL EXCEPTION: main".to_owned(),
        ];
        assert!(detect_crash_in_logs(&logs).is_some());
    }
}
