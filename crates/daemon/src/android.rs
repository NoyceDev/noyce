//! Android ADB device discovery and scoped test automation (IDE Step 18).

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;
use tokio::sync::Mutex;

static CANCELLED_OPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AndroidDevice {
    pub serial: String,
    pub state: String,
    pub kind: String,
    pub model: Option<String>,
}

/// Parses `adb devices -l` output into structured device records.
#[must_use]
pub(crate) fn parse_adb_devices(stdout: &str) -> Vec<AndroidDevice> {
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
        });
    }
    devices
}

/// Picks the default device serial, preferring a ready `emulator-*` over physical devices.
#[must_use]
pub(crate) fn default_android_serial(devices: &[AndroidDevice]) -> Option<String> {
    devices
        .iter()
        .find(|d| d.state == "device" && d.kind == "emulator")
        .or_else(|| devices.iter().find(|d| d.state == "device"))
        .map(|d| d.serial.clone())
}

/// Validates an owned Android test package identifier and blocks system packages.
pub(crate) fn validate_package_name(raw: &str) -> Result<String, String> {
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

/// Maps client `(x, y)` in a `(width, height)` frame to rotated device coordinates (`0|90|180|270`).
pub(crate) fn map_rotated_tap(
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

/// Formats bounded `adb logcat` lines safely.
#[must_use]
pub(crate) fn bounded_logcat(raw: &str, max_lines: usize) -> Vec<String> {
    let lines: Vec<String> = raw
        .lines()
        .map(|l| crate::tasks::sanitize_task_text(l, 300))
        .filter(|l| !l.is_empty())
        .collect();
    let skip = lines.len().saturating_sub(max_lines);
    lines.into_iter().skip(skip).collect()
}

async fn run_adb(args: &[&str]) -> Result<(bool, String, String), String> {
    let out = tokio::process::Command::new("adb")
        .args(args)
        .output()
        .await
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "adb not found on PATH. Install Android SDK platform-tools.".to_owned()
            } else {
                format!("Could not run adb: {e}")
            }
        })?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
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
            "Device '{serial}' is unauthorized. Accept the USB debugging prompt on the device."
        )),
        other => Err(format!("Device '{serial}' is {other}.")),
    }
}

/// Handles `android_devices` and `android_action` remote commands.
pub(crate) async fn remote_command(request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("android_devices") => match run_adb(&["devices", "-l"]).await {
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
            let Some(serial) = request.get("serial").and_then(Value::as_str).filter(|s| {
                !s.trim().is_empty()
                    && s.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b':' || b == b'.')
            }) else {
                return json!({"type":"error","message":"Missing or invalid ADB serial"});
            };
            if let Some(pkg) = request.get("package").and_then(Value::as_str)
                && let Err(msg) = validate_package_name(pkg)
            {
                return json!({"type":"error","message":msg});
            }
            if request.get("dry_run").and_then(Value::as_bool) == Some(true) {
                if let Some(devices_raw) =
                    request.get("mock_devices_output").and_then(Value::as_str)
                {
                    let devices = parse_adb_devices(devices_raw);
                    if let Err(msg) = validate_device_ready(&devices, serial) {
                        return json!({"type":"error","message":msg});
                    }
                }
                return json!({"type":"android_action_ack","serial":serial,"action":action,"dry_run":true});
            }

            let devices = match run_adb(&["devices", "-l"]).await {
                Ok((true, stdout, _)) => parse_adb_devices(&stdout),
                Ok((false, _, stderr)) => return json!({"type":"error","message":stderr.trim()}),
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            if let Err(msg) = validate_device_ready(&devices, serial) {
                return json!({"type":"error","message":msg});
            }

            match action {
                "tap" => {
                    let x = request.get("x").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let y = request.get("y").and_then(Value::as_u64).unwrap_or(0) as u32;
                    let w = request.get("width").and_then(Value::as_u64).unwrap_or(1080) as u32;
                    let h = request
                        .get("height")
                        .and_then(Value::as_u64)
                        .unwrap_or(1920) as u32;
                    let rot = request.get("rotation").and_then(Value::as_u64).unwrap_or(0) as u16;
                    let (tx, ty) = match map_rotated_tap(x, y, w, h, rot) {
                        Ok(pt) => pt,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let xs = tx.to_string();
                    let ys = ty.to_string();
                    match run_adb(&["-s", serial, "shell", "input", "tap", &xs, &ys]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"tap","x":tx,"y":ty})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "logs" => match run_adb(&["-s", serial, "logcat", "-d", "-t", "80"]).await {
                    Ok((true, stdout, _)) => {
                        json!({"type":"android_action_ack","serial":serial,"action":"logs","lines":bounded_logcat(&stdout, 80)})
                    }
                    Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                "ui_tree" => {
                    match run_adb(&["-s", serial, "exec-out", "uiautomator", "dump", "/dev/tty"])
                        .await
                    {
                        Ok((true, stdout, _)) => {
                            json!({"type":"android_action_ack","serial":serial,"action":"ui_tree","xml":crate::tasks::sanitize_task_text(&stdout, 4000)})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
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
    fn parses_two_devices_defaults_to_emulator_and_rejects_system_apk() {
        let out = "List of devices attached\nR5CT12345\tdevice model:Pixel_7\nemulator-5554\tdevice model:sdk_gphone64_x86_64\n";
        let devs = parse_adb_devices(out);
        assert_eq!(devs.len(), 2);
        assert_eq!(
            default_android_serial(&devs).as_deref(),
            Some("emulator-5554")
        );

        assert!(validate_package_name("dev.gnomcode.app").is_ok());
        assert!(validate_package_name("com.android.settings").is_err());
    }

    #[test]
    fn rotated_coordinates_map_across_orientations() {
        assert_eq!(map_rotated_tap(10, 20, 100, 200, 0).unwrap(), (10, 20));
        assert_eq!(map_rotated_tap(10, 20, 100, 200, 90).unwrap(), (20, 89));
        assert_eq!(map_rotated_tap(10, 20, 100, 200, 180).unwrap(), (89, 179));
        assert_eq!(map_rotated_tap(10, 20, 100, 200, 270).unwrap(), (179, 10));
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
}
