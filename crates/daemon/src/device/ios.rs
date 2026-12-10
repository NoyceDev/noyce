//! iOS Simulator discovery and actions via `xcrun simctl` and optional `idb`.

use noyce_core::device::{
    IosSimulator, UiSelector, default_booted_udid, find_element_center, parse_idb_describe_all,
    parse_simctl_devices_json, ui_tree_hash, validate_bundle_id, validate_udid,
};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::Mutex;

static CANCELLED_IOS_OPS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[cfg(target_os = "macos")]
const IOS_TIMEOUT: Duration = Duration::from_secs(15);
/// A screenshot of a simulator that has just booted can take 15 s or more while iOS finishes
/// its first-boot migration (seen on CI: 14 s for one `simctl io screenshot`). It stays under
/// the 35 s the MCP server waits for the daemon.
#[cfg(target_os = "macos")]
const IOS_SCREENSHOT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_UI_NODES: usize = 150;

#[cfg(target_os = "macos")]
pub(crate) async fn run_simctl(args: &[&str]) -> Result<(bool, Vec<u8>, String), String> {
    let limit = if args.first() == Some(&"io") && args.get(2) == Some(&"screenshot") {
        IOS_SCREENSHOT_TIMEOUT
    } else {
        IOS_TIMEOUT
    };
    let fut = tokio::process::Command::new("xcrun")
        .arg("simctl")
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(limit, fut)
        .await
        .map_err(|_| "xcrun simctl timed out".to_owned())?
        .map_err(|e| format!("Could not run xcrun simctl: {e}"))?;
    Ok((
        out.status.success(),
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

#[cfg(not(target_os = "macos"))]
pub(crate) async fn run_simctl(_args: &[&str]) -> Result<(bool, Vec<u8>, String), String> {
    Err(format!(
        "iOS Simulator is unavailable on {}; connect to a paired Mac host in Remote to run iOS checks.",
        std::env::consts::OS
    ))
}

#[cfg(target_os = "macos")]
async fn run_idb(args: &[&str]) -> Result<(bool, String, String), String> {
    let fut = tokio::process::Command::new("idb")
        .args(args)
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(IOS_TIMEOUT, fut)
        .await
        .map_err(|_| "idb timed out".to_owned())?
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "idb is not installed. Run: brew install facebook/fb/idb-companion && pip install fb-idb".to_owned()
            } else {
                format!("Could not run idb: {e}")
            }
        })?;
    Ok((
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    ))
}

#[cfg(not(target_os = "macos"))]
async fn run_idb(_args: &[&str]) -> Result<(bool, String, String), String> {
    Err("idb is only available on macOS.".to_owned())
}

async fn run_simctl_text(args: &[&str]) -> Result<(bool, String, String), String> {
    let (ok, stdout, stderr) = run_simctl(args).await?;
    Ok((ok, String::from_utf8_lossy(&stdout).into_owned(), stderr))
}

fn validate_app_in_project(app_path: &str, repo_root: Option<&str>) -> Result<String, String> {
    let Some(root) = repo_root.filter(|r| !r.trim().is_empty()) else {
        return Err("No project folder bound to this chat for .app install.".to_owned());
    };
    let app = Path::new(app_path);
    if app.extension().and_then(|e| e.to_str()) != Some("app") {
        return Err("Only .app bundles can be installed on iOS Simulator.".to_owned());
    }
    let canon_root = std::fs::canonicalize(root)
        .map_err(|e| format!("Could not resolve project folder '{root}': {e}"))?;
    let canon_app = std::fs::canonicalize(app)
        .map_err(|e| format!(".app bundle not found at '{app_path}': {e}"))?;
    if !canon_app.starts_with(&canon_root) {
        return Err("Refusing .app outside the chat's project folder.".to_owned());
    }
    Ok(canon_app.to_string_lossy().into_owned())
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

/// `idb ui text` argv; `--` keeps text starting with `-` from being read as an option.
fn idb_text_args<'a>(udid: &'a str, text: &'a str) -> [&'a str; 6] {
    ["ui", "text", "--udid", udid, "--", text]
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
            match run_simctl_text(&["list", "devices", "-j"]).await {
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
                    let sims: Vec<IosSimulator> = match parse_simctl_devices_json(raw) {
                        Ok(s) => s,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let Some(sim) = sims.iter().find(|s| s.udid == udid) else {
                        return json!({"type":"error","message":format!("Simulator '{udid}' not found")});
                    };
                    if action != "boot" && sim.state != "Booted" {
                        return json!({"type":"error","message":format!("Simulator '{}' is not booted ({})", sim.name, sim.state)});
                    }
                }
                return json!({"type":"ios_action_ack","udid":udid,"action":action,"bundle_id":bundle_id,"dry_run":true});
            }

            match action {
                "boot" => match run_simctl_text(&["boot", &udid]).await {
                    Ok((true, _, _)) => {
                        json!({"type":"ios_action_ack","udid":udid,"action":"boot"})
                    }
                    Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                "shutdown" => match run_simctl_text(&["shutdown", &udid]).await {
                    Ok((true, _, _)) => {
                        json!({"type":"ios_action_ack","udid":udid,"action":"shutdown"})
                    }
                    Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                "screenshot" => match run_simctl(&["io", &udid, "screenshot", "-"]).await {
                    Ok((true, bytes, _)) if !bytes.is_empty() => {
                        let b64 = super::encode_base64(&bytes);
                        json!({
                            "type": "ios_action_ack",
                            "udid": udid,
                            "action": "screenshot",
                            "png_base64": b64,
                        })
                    }
                    Ok((true, _, _)) => {
                        json!({"type":"error","message":"simctl screenshot returned empty output"})
                    }
                    Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                    Err(msg) => json!({"type":"error","message":msg}),
                },
                "install" => {
                    let app_path = request
                        .get("app_path")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let repo_root = request.get("repo_root").and_then(Value::as_str);
                    let valid_app = match validate_app_in_project(app_path, repo_root) {
                        Ok(p) => p,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    match run_simctl_text(&["install", &udid, &valid_app]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"install"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "launch" => {
                    let Some(bundle) = bundle_id.as_deref() else {
                        return json!({"type":"error","message":"Missing bundle_id for launch"});
                    };
                    match run_simctl_text(&["launch", &udid, bundle]).await {
                        Ok((true, stdout, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"launch","output":stdout.trim()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "terminate" | "stop" => {
                    let Some(bundle) = bundle_id.as_deref() else {
                        return json!({"type":"error","message":"Missing bundle_id for terminate"});
                    };
                    match run_simctl_text(&["terminate", &udid, bundle]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"stop"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "logs" => {
                    let pred = bundle_id.as_deref().map_or_else(
                        || "processImagePath CONTAINS 'noyce'".to_owned(),
                        |b| format!("subsystem == '{b}'"),
                    );
                    match run_simctl_text(&[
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
                            json!({"type":"ios_action_ack","udid":udid,"action":"logs","lines":super::bounded_logcat(&stdout, 80)})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "ui_tree" => {
                    match run_idb(&["ui", "describe-all", "--udid", &udid, "--json"]).await {
                        Ok((true, out, _)) => match parse_idb_describe_all(&out, MAX_UI_NODES) {
                            Ok(nodes) => {
                                json!({"type":"ios_action_ack","udid":udid,"action":"ui_tree","nodes":nodes,"count":nodes.len()})
                            }
                            Err(msg) => json!({"type":"error","message":msg}),
                        },
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "tap" => {
                    let x = request
                        .get("x")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    let y = request
                        .get("y")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    match run_idb(&["ui", "tap", "--udid", &udid, &x, &y]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"tap"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "tap_element" => {
                    let selector = parse_selector(request);
                    let out = match run_idb(&["ui", "describe-all", "--udid", &udid, "--json"])
                        .await
                    {
                        Ok((true, out, _)) => out,
                        Ok((false, _, err)) => return json!({"type":"error","message":err.trim()}),
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let nodes = match parse_idb_describe_all(&out, MAX_UI_NODES) {
                        Ok(n) => n,
                        Err(msg) => return json!({"type":"error","message":msg}),
                    };
                    let Some((tx, ty)) = find_element_center(&nodes, &selector) else {
                        return json!({"type":"error","message":"No iOS UI element matched selector."});
                    };
                    let (xs, ys) = (tx.to_string(), ty.to_string());
                    match run_idb(&["ui", "tap", "--udid", &udid, &xs, &ys]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"tap_element","x":tx,"y":ty})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "swipe" => {
                    let x1 = request
                        .get("x1")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    let y1 = request
                        .get("y1")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    let x2 = request
                        .get("x2")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    let y2 = request
                        .get("y2")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .to_string();
                    match run_idb(&["ui", "swipe", "--udid", &udid, &x1, &y1, &x2, &y2]).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"swipe"})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "text" => {
                    let txt = request.get("text").and_then(Value::as_str).unwrap_or("");
                    if txt.is_empty() {
                        return json!({"type":"error","message":"Missing text for iOS input"});
                    }
                    match run_idb(&idb_text_args(&udid, txt)).await {
                        Ok((true, _, _)) => {
                            json!({"type":"ios_action_ack","udid":udid,"action":"text","length":txt.chars().count()})
                        }
                        Ok((false, _, err)) => json!({"type":"error","message":err.trim()}),
                        Err(msg) => json!({"type":"error","message":msg}),
                    }
                }
                "wait_idle" => {
                    let mut prev_hash: Option<u64> = None;
                    for _ in 0..10 {
                        match run_idb(&["ui", "describe-all", "--udid", &udid, "--json"]).await {
                            Ok((true, out, _)) => {
                                if let Ok(nodes) = parse_idb_describe_all(&out, MAX_UI_NODES) {
                                    let h = ui_tree_hash(&nodes);
                                    if prev_hash == Some(h) {
                                        return json!({"type":"ios_action_ack","udid":udid,"action":"wait_idle","idle":true});
                                    }
                                    prev_hash = Some(h);
                                }
                            }
                            Ok((false, _, err)) => {
                                return json!({"type":"error","message":err.trim()});
                            }
                            Err(msg) => return json!({"type":"error","message":msg}),
                        }
                        tokio::time::sleep(Duration::from_millis(300)).await;
                    }
                    json!({"type":"error","message":"Timed out waiting for iOS UI to settle."})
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
                        match run_idb(&["ui", "describe-all", "--udid", &udid, "--json"]).await {
                            Ok((true, out, _)) => {
                                if let Ok(nodes) = parse_idb_describe_all(&out, MAX_UI_NODES)
                                    && let Some((x, y)) = find_element_center(&nodes, &selector)
                                {
                                    return json!({"type":"ios_action_ack","udid":udid,"action":"wait_for","found":true,"x":x,"y":y});
                                }
                            }
                            Ok((false, _, err)) => {
                                return json!({"type":"error","message":err.trim()});
                            }
                            Err(msg) => return json!({"type":"error","message":msg}),
                        }
                        if tokio::time::Instant::now() >= deadline {
                            return json!({"type":"error","message":"Timed out waiting for iOS element."});
                        }
                        tokio::time::sleep(Duration::from_millis(350)).await;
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
    fn idb_text_puts_double_dash_before_user_text() {
        let args = idb_text_args("U", "--udid evil");
        let dd = args.iter().position(|a| *a == "--").unwrap();
        assert_eq!(args[dd + 1], "--udid evil");
        assert_eq!(dd, args.len() - 2);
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
