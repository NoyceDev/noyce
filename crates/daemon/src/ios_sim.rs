//! iOS Simulator discovery and constrained test actions (IDE Step 19).
//!
//! Executes `xcrun simctl` on macOS only; on Windows and Linux reports explicit
//! non-macOS capability and paired Mac host fallback guidance.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::LazyLock;
use tokio::sync::Mutex;

static CANCELLED_IOS_OPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct IosSimulator {
    pub udid: String,
    pub name: String,
    pub state: String,
    pub runtime: String,
    pub is_available: bool,
}

/// Parses `xcrun simctl list devices -j` JSON output.
pub(crate) fn parse_simctl_devices_json(raw: &str) -> Result<Vec<IosSimulator>, String> {
    let root: Value = serde_json::from_str(raw).map_err(|e| format!("Invalid simctl JSON: {e}"))?;
    let devices_obj = root
        .get("devices")
        .and_then(Value::as_object)
        .ok_or_else(|| "Missing devices object in simctl output".to_owned())?;
    let mut sims = Vec::new();
    for (runtime, list) in devices_obj {
        let Some(arr) = list.as_array() else {
            continue;
        };
        for d in arr {
            let Some(udid) = d.get("udid").and_then(Value::as_str) else {
                continue;
            };
            let is_available = d
                .get("isAvailable")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !is_available {
                continue;
            }
            sims.push(IosSimulator {
                udid: udid.to_owned(),
                name: d
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("iPhone")
                    .to_owned(),
                state: d
                    .get("state")
                    .and_then(Value::as_str)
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
pub(crate) fn default_booted_udid(sims: &[IosSimulator]) -> Option<String> {
    sims.iter()
        .find(|s| s.state == "Booted" && s.is_available)
        .map(|s| s.udid.clone())
}

/// Validates an owned iOS bundle identifier and rejects Apple system bundles.
pub(crate) fn validate_bundle_id(raw: &str) -> Result<String, String> {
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

fn validate_udid(raw: &str) -> Result<String, String> {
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

#[cfg(target_os = "macos")]
async fn run_simctl(args: &[&str]) -> Result<(bool, String, String), String> {
    let out = tokio::process::Command::new("xcrun")
        .arg("simctl")
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Could not run xcrun simctl: {e}"))?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

#[cfg(not(target_os = "macos"))]
async fn run_simctl(_args: &[&str]) -> Result<(bool, String, String), String> {
    Err(format!(
        "iOS Simulator is unavailable on {}; connect to a paired Mac host in Remote to run iOS checks.",
        std::env::consts::OS
    ))
}

/// Handles `ios_simulators` and `ios_action` remote commands.
pub(crate) async fn remote_command(request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("ios_simulators") => {
            if !cfg!(target_os = "macos") {
                return json!({
                    "type": "ios_simulators",
                    "supported": false,
                    "platform": std::env::consts::OS,
                    "paired_mac_fallback": true,
                    "simulators": [],
                    "default_udid": null,
                    "unavailable": format!("iOS Simulator requires macOS with Xcode (running on {}). Switch to a paired Mac host in Remote as fallback.", std::env::consts::OS),
                });
            }
            match run_simctl(&["list", "devices", "-j"]).await {
                Ok((true, stdout, _)) => match parse_simctl_devices_json(&stdout) {
                    Ok(sims) => {
                        let booted = default_booted_udid(&sims);
                        json!({
                            "type": "ios_simulators",
                            "supported": true,
                            "platform": "macos",
                            "paired_mac_fallback": false,
                            "simulators": sims,
                            "default_udid": booted,
                        })
                    }
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                Err(msg) => json!({
                    "type": "ios_simulators",
                    "supported": false,
                    "platform": std::env::consts::OS,
                    "paired_mac_fallback": true,
                    "simulators": [],
                    "default_udid": null,
                    "unavailable": msg,
                }),
            }
        }
        Some("ios_action") => {
            let action = request.get("action").and_then(Value::as_str).unwrap_or("");
            let op_id = request
                .get("op_id")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_owned();
            if action == "cancel" {
                CANCELLED_IOS_OPS.lock().await.insert(op_id.clone());
                return json!({"type":"ios_action_ack","action":"cancel","op_id":op_id,"cancelled":true});
            }
            if CANCELLED_IOS_OPS.lock().await.remove(&op_id) {
                return json!({"type":"ios_action_ack","action":action,"op_id":op_id,"cancelled":true});
            }
            let udid = match request
                .get("udid")
                .and_then(Value::as_str)
                .ok_or_else(|| "Missing simulator udid".to_owned())
                .and_then(validate_udid)
            {
                Ok(u) => u,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            let bundle_id = if let Some(b) = request.get("bundle_id").and_then(Value::as_str) {
                match validate_bundle_id(b) {
                    Ok(valid) => Some(valid),
                    Err(msg) => return json!({"type":"error","message":msg}),
                }
            } else {
                None
            };

            if request.get("dry_run").and_then(Value::as_bool) == Some(true) {
                if let Some(raw) = request.get("mock_devices_json").and_then(Value::as_str) {
                    let sims = match parse_simctl_devices_json(raw) {
                        Ok(s) => s,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let Some(sim) = sims.iter().find(|s| s.udid == udid) else {
                        return json!({"type":"error","message":format!("Simulator '{udid}' not found")});
                    };
                    if sim.state != "Booted" {
                        return json!({"type":"error","message":format!("Simulator '{}' is not booted ({})", sim.name, sim.state)});
                    }
                }
                return json!({"type":"ios_action_ack","udid":udid,"action":action,"bundle_id":bundle_id,"dry_run":true});
            }

            match action {
                "launch" => {
                    let Some(bundle) = bundle_id.as_deref() else {
                        return json!({"type":"error","message":"Missing bundle_id for launch"});
                    };
                    match run_simctl(&["launch", &udid, bundle]).await {
                        Ok((true, stdout, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"launch","output":stdout.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "logs" => {
                    let pred = bundle_id.as_deref().map_or_else(
                        || "processImagePath CONTAINS 'gnomcode'".to_owned(),
                        |b| format!("subsystem == '{b}'"),
                    );
                    match run_simctl(&[
                        "spawn",
                        &udid,
                        "log",
                        "show",
                        "--last",
                        "1m",
                        "--predicate",
                        &pred,
                    ])
                    .await
                    {
                        Ok((true, stdout, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"logs","lines":crate::android::bounded_logcat(&stdout, 80)})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                _ => {
                    json!({"type":"error","message":format!("Unsupported iOS Simulator action: {action}")})
                }
            }
        }
        _ => json!({"type": "error", "message": "Unsupported ios command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_SIMS: &str = r#"{
      "devices": {
        "com.apple.CoreSimulator.SimRuntime.iOS-18-2": [
          {"udid": "11111111-1111-1111-1111-111111111111", "name": "iPhone 16", "state": "Shutdown", "isAvailable": true},
          {"udid": "22222222-2222-2222-2222-222222222222", "name": "iPhone 16 Pro", "state": "Booted", "isAvailable": true}
        ]
      }
    }"#;

    #[test]
    fn parses_two_simulators_handles_no_booted_and_app_scope() {
        let sims = parse_simctl_devices_json(TWO_SIMS).unwrap();
        assert_eq!(sims.len(), 2);
        assert_eq!(
            default_booted_udid(&sims).as_deref(),
            Some("22222222-2222-2222-2222-222222222222")
        );

        let none_booted = TWO_SIMS.replace("Booted", "Shutdown");
        let sims2 = parse_simctl_devices_json(&none_booted).unwrap();
        assert!(default_booted_udid(&sims2).is_none());

        assert!(validate_bundle_id("dev.gnomcode.app").is_ok());
        assert!(validate_bundle_id("com.apple.mobilesafari").is_err());
    }

    #[tokio::test]
    async fn handles_unbooted_refusal_cancellation_and_platform_capability() {
        let r1 = remote_command(&json!({
            "type": "ios_action",
            "udid": "11111111-1111-1111-1111-111111111111",
            "bundle_id": "dev.gnomcode.app",
            "action": "launch",
            "dry_run": true,
            "mock_devices_json": TWO_SIMS
        }))
        .await;
        assert_eq!(r1["type"], "error");
        assert!(r1["message"].as_str().unwrap().contains("not booted"));

        let _ =
            remote_command(&json!({"type":"ios_action","action":"cancel","op_id":"ios-1"})).await;
        let cancelled = remote_command(&json!({"type":"ios_action","udid":"22222222-2222-2222-2222-222222222222","action":"launch","op_id":"ios-1","dry_run":true})).await;
        assert_eq!(cancelled["cancelled"], true);

        #[cfg(not(target_os = "macos"))]
        {
            let cap = remote_command(&json!({"type": "ios_simulators"})).await;
            assert_eq!(cap["supported"], false);
            assert_eq!(cap["paired_mac_fallback"], true);
        }
    }
}
