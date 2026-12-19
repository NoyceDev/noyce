//! Device setup readiness probing for Android and iOS Simulator.

use noyce_core::device::{
    AndroidReadinessInput, IosReadinessInput, ReadinessItem, android_readiness, ios_readiness,
    is_wireless_adb_serial, parse_adb_devices, parse_simctl_devices_json, validate_adb_serial,
    validate_bundle_id, validate_package_name, validate_udid,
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
    input.wireless = is_wireless_adb_serial(&dev.serial);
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
    let stream_failure = (!input.stream_ok)
        .then(|| super::scrcpy::last_failure(ser))
        .flatten();
    let foreground_app = super::android::query_foreground_package(ser)
        .await
        .filter(|p| noyce_core::device::is_suggestable_app(p));

    if let Some(pkg) = target_package.and_then(|p| validate_package_name(p).ok())
        && let Ok((true, pm_out, _)) = super::android::run_adb_timeout(
            &["-s", ser, "shell", "pm", "path", &pkg],
            Duration::from_secs(5),
        )
        .await
    {
        input.target_installed = !String::from_utf8_lossy(&pm_out).trim().is_empty();
    }

    let mut items = android_readiness(&input);
    explain_stream_failure(&mut items, stream_failure.as_deref());
    (items, foreground_app)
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

/// Puts the last recorded reason live video failed into the `stream_ok` item's fix text.
fn explain_stream_failure(items: &mut [ReadinessItem], reason: Option<&str>) {
    let Some(reason) = reason else { return };
    if let Some(item) = items.iter_mut().find(|i| i.id == "stream_ok")
        && let Some(fix) = item.fix.as_mut()
    {
        *fix = format!("{fix} Last failure: {}", reason.trim());
    }
}

pub(crate) async fn remote_readiness(request: &Value) -> Value {
    let kind = request
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("android");
    let device_id = request.get("device_id").and_then(Value::as_str);
    let target_app = request.get("target_app").and_then(Value::as_str);
    // The console reports why it could not show live video (blocked socket, decoder error), so
    // the daemon log and the checklist carry the reason the daemon itself cannot see.
    if kind != "ios"
        && let (Some(serial), Some(reason)) = (
            device_id.and_then(|d| validate_adb_serial(d).ok()),
            request
                .get("stream_error")
                .and_then(Value::as_str)
                .filter(|r| !r.trim().is_empty()),
        )
    {
        super::scrcpy::record_failure(&serial, "console", reason);
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::device::AndroidReadinessInput;

    #[test]
    fn stream_item_names_the_last_failure() {
        let input = AndroidReadinessInput {
            adb_found: true,
            adb_version_ok: true,
            device_present: true,
            device_authorized: true,
            screen_unlocked: true,
            capture_ok: true,
            ..Default::default()
        };
        let mut items = android_readiness(&input);
        explain_stream_failure(
            &mut items,
            Some("The connection to the video stream failed. "),
        );
        let fix = items
            .iter()
            .find(|i| i.id == "stream_ok")
            .and_then(|i| i.fix.clone())
            .unwrap_or_default();
        assert_eq!(
            fix,
            "Video is not running, so the pane shows screenshots instead. Last failure: The connection to the video stream failed."
        );

        let mut ok = android_readiness(&AndroidReadinessInput {
            stream_ok: true,
            ..input
        });
        explain_stream_failure(&mut ok, Some("old"));
        assert!(
            ok.iter()
                .all(|i| i.fix.as_deref().is_none_or(|f| !f.contains("old")))
        );
    }
}
