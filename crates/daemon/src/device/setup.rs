//! Device setup readiness probing for Android and iOS Simulator.

use noyce_core::device::{
    AndroidReadinessInput, IosReadinessInput, ReadinessItem, android_readiness, ios_readiness,
    parse_adb_devices, parse_simctl_devices_json, validate_adb_serial, validate_bundle_id,
    validate_package_name, validate_udid,
};
use serde_json::{Value, json};
use std::time::Duration;

fn parse_adb_major_version(version_out: &str) -> bool {
    // e.g. "Android Debug Bridge version 1.0.41\nVersion 35.0.2-12147458"
    for line in version_out.lines() {
        if let Some(rest) = line.trim().strip_prefix("Version ")
            && let Some(major) = rest.split('.').next().and_then(|s| s.parse::<u32>().ok())
        {
            return major >= 34;
        }
    }
    // Older adb builds that do not print "Version XX" still work for basic actions; treat as ok if 1.0.41+.
    version_out.contains("1.0.4")
}

/// Probes Android readiness for an optional serial and target package.
pub(crate) async fn probe_android(
    serial: Option<&str>,
    target_package: Option<&str>,
) -> Vec<ReadinessItem> {
    probe_android_with_foreground(serial, target_package)
        .await
        .0
}

async fn probe_android_with_foreground(
    serial: Option<&str>,
    target_package: Option<&str>,
) -> (Vec<ReadinessItem>, Option<String>) {
    let mut input = AndroidReadinessInput {
        target_package: target_package.map(str::to_owned),
        ..Default::default()
    };

    let Ok((ok, ver_out, _)) =
        super::android::run_adb_timeout(&["version"], Duration::from_secs(3)).await
    else {
        return (android_readiness(&input), None);
    };
    if !ok {
        return (android_readiness(&input), None);
    }
    let ver_str = String::from_utf8_lossy(&ver_out);
    input.adb_found = true;
    input.adb_version_ok = parse_adb_major_version(&ver_str);

    let Ok((true, devs_out, _)) =
        super::android::run_adb_timeout(&["devices", "-l"], Duration::from_secs(5)).await
    else {
        return (android_readiness(&input), None);
    };
    let devs = parse_adb_devices(&String::from_utf8_lossy(&devs_out));
    let target_dev = match serial.and_then(|s| validate_adb_serial(s).ok()) {
        Some(s) => devs.iter().find(|d| d.serial == s),
        None => devs
            .iter()
            .find(|d| d.state == "device")
            .or_else(|| devs.first()),
    };
    let Some(dev) = target_dev else {
        return (android_readiness(&input), None);
    };
    input.device_present = true;
    if dev.state != "device" {
        return (android_readiness(&input), None);
    }
    input.device_authorized = true;
    let ser = dev.serial.as_str();

    if let Ok((true, win_out, _)) = super::android::run_adb_timeout(
        &["-s", ser, "shell", "dumpsys", "window"],
        Duration::from_secs(5),
    )
    .await
    {
        let win = String::from_utf8_lossy(&win_out);
        let locked =
            win.contains("mShowingLockscreen=true") || win.contains("isKeyguardShowing=true");
        input.screen_unlocked = !locked;
    }

    if let Ok((true, png, _)) = super::android::run_adb_timeout(
        &["-s", ser, "exec-out", "screencap", "-p"],
        Duration::from_secs(8),
    )
    .await
    {
        input.capture_ok = !png.is_empty();
    }

    input.stream_ok = super::scrcpy::is_active(ser).await;
    let foreground_app = super::android::query_foreground_package(ser).await;

    if let Some(pkg) = target_package.and_then(|p| validate_package_name(p).ok())
        && let Ok((true, pm_out, _)) = super::android::run_adb_timeout(
            &["-s", ser, "shell", "pm", "path", &pkg],
            Duration::from_secs(5),
        )
        .await
    {
        input.target_installed = !String::from_utf8_lossy(&pm_out).trim().is_empty();
    }

    (android_readiness(&input), foreground_app)
}

/// Probes iOS Simulator readiness for an optional UDID and target bundle ID.
pub(crate) async fn probe_ios(
    udid: Option<&str>,
    target_bundle_id: Option<&str>,
) -> Vec<ReadinessItem> {
    let mut input = IosReadinessInput {
        macos: cfg!(target_os = "macos"),
        target_bundle_id: target_bundle_id.map(str::to_owned),
        ..Default::default()
    };
    if !input.macos {
        return ios_readiness(&input);
    }

    if let Ok((true, out, _)) = super::ios::run_simctl(&["list", "devices", "-j"]).await {
        input.xcode_found = true;
        if let Ok(sims) = parse_simctl_devices_json(&String::from_utf8_lossy(&out)) {
            let chosen = match udid.and_then(|u| validate_udid(u).ok()) {
                Some(u) => sims.iter().find(|s| s.udid == u),
                None => sims.iter().find(|s| s.state == "Booted"),
            };
            input.simulator_booted = chosen.is_some_and(|s| s.state == "Booted");
            if input.simulator_booted
                && let (Some(sim), Some(bundle)) = (
                    chosen,
                    target_bundle_id.and_then(|b| validate_bundle_id(b).ok()),
                )
                && let Ok((true, _, _)) =
                    super::ios::run_simctl(&["get_app_container", &sim.udid, &bundle]).await
            {
                input.target_installed = true;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::process::Command::new("idb").arg("--help").output(),
        )
        .await
            && let Ok(o) = out
        {
            input.idb_found = o.status.success();
        }
    }

    ios_readiness(&input)
}

pub(crate) async fn remote_readiness(request: &Value) -> Value {
    let kind = request
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("android");
    let device_id = request.get("device_id").and_then(Value::as_str);
    let target_app = request.get("target_app").and_then(Value::as_str);
    let (items, foreground_app) = if kind == "ios" {
        (probe_ios(device_id, target_app).await, None)
    } else {
        probe_android_with_foreground(device_id, target_app).await
    };
    json!({
        "type": "device_readiness",
        "kind": kind,
        "items": items,
        "foreground_app": foreground_app,
    })
}
