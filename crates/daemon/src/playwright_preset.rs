//! Opt-in Playwright MCP preset for owned project previews and mobile-web QA (IDE Step 17).
//!
//! Only the scoped settings exist so far: nothing hands the preset to agents and no page check
//! runs, so `playwright_run` answers with a plain "not available" error and the app shows no
//! control for it.

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock};
use tokio::sync::Mutex;

const PRESET_KEY: &str = "playwright_mcp_preset";
const PINNED_MCP_PACKAGE: &str = "@playwright/mcp@0.0.28";
/// What `playwright_run` answers: this version has no automatic page check.
const PAGE_CHECK_UNAVAILABLE: &str = "Automatic page checks are not available in this version. Open the page in the Browser pane and open its developer tools to see console errors.";

static CANCELLED_RUNS: LazyLock<Mutex<HashSet<String>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum DevicePreset {
    Desktop,
    Mobile,
    Tablet,
}

impl DevicePreset {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "desktop" => Some(Self::Desktop),
            "mobile" => Some(Self::Mobile),
            "tablet" => Some(Self::Tablet),
            _ => None,
        }
    }

    pub(crate) fn dimensions(self) -> (u32, u32) {
        match self {
            Self::Desktop => (1280, 800),
            Self::Mobile => (390, 844),
            Self::Tablet => (768, 1024),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlaywrightPresetConfig {
    pub enabled: bool,
    pub device_preset: DevicePreset,
    pub approved_origin: String,
    pub pinned_package: String,
}

impl Default for PlaywrightPresetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            device_preset: DevicePreset::Desktop,
            approved_origin: "http://localhost:3000".to_owned(),
            pinned_package: PINNED_MCP_PACKAGE.to_owned(),
        }
    }
}

fn load_config(db: &Database) -> PlaywrightPresetConfig {
    db.conn_query_pref(PRESET_KEY)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_config(db: &Database, cfg: &PlaywrightPresetConfig) -> Result<(), String> {
    let encoded = serde_json::to_string(cfg).map_err(|e| e.to_string())?;
    db.conn_execute_pref(PRESET_KEY, &encoded)
        .map_err(|e| e.to_string())
}

fn remove_config(db: &Database) -> Result<(), String> {
    db.conn_delete_pref(PRESET_KEY).map_err(|e| e.to_string())
}

/// Checks whether a Playwright browser cache is present on this machine (or overridden for tests).
pub(crate) fn browser_install_status() -> (bool, &'static str) {
    if std::env::var_os("NOYCE_TEST_NO_PLAYWRIGHT_BROWSERS").is_some() {
        return (
            false,
            "Playwright Chromium is not installed. Run `npx playwright install chromium` in your workspace.",
        );
    }
    let home = noyce_platform::user_home_dir();
    let cache_candidates = [
        home.join("AppData").join("Local").join("ms-playwright"),
        home.join(".cache").join("ms-playwright"),
        home.join("Library").join("Caches").join("ms-playwright"),
    ];
    let found = cache_candidates.iter().any(|p| p.is_dir());
    if found {
        (true, "")
    } else {
        (
            false,
            "Playwright Chromium is not installed. Run `npx playwright install chromium` in your workspace.",
        )
    }
}

/// Handles `playwright_*` remote commands.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("playwright_status") => {
            let cfg = {
                let guard = db.lock().await;
                load_config(&guard)
            };
            let (installed, install_hint) = browser_install_status();
            let (w, h) = cfg.device_preset.dimensions();
            json!({
                "type": "playwright_status",
                "enabled": cfg.enabled,
                "device_preset": cfg.device_preset,
                "viewport": { "width": w, "height": h },
                "approved_origin": cfg.approved_origin,
                "pinned_package": cfg.pinned_package,
                "browser_installed": installed,
                "install_hint": install_hint,
            })
        }
        Some("playwright_configure") => {
            let enabled = request
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            if !enabled {
                let guard = db.lock().await;
                return match remove_config(&guard) {
                    Ok(()) => {
                        json!({"type":"playwright_configure_ack","enabled":false,"removed":true})
                    }
                    Err(msg) => json!({"type":"error","message":msg}),
                };
            }
            let Some(raw_origin) = request.get("approved_origin").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing approved_origin"});
            };
            let (origin, _) = match crate::remote_design::validate_approved_preview_url(raw_origin)
            {
                Ok(v) => v,
                Err(msg) => return json!({"type":"error","message":msg}),
            };
            let preset = request
                .get("device_preset")
                .and_then(Value::as_str)
                .and_then(DevicePreset::parse)
                .unwrap_or(DevicePreset::Desktop);
            let cfg = PlaywrightPresetConfig {
                enabled: true,
                device_preset: preset,
                approved_origin: origin,
                pinned_package: PINNED_MCP_PACKAGE.to_owned(),
            };
            let guard = db.lock().await;
            match save_config(&guard, &cfg) {
                Ok(()) => json!({"type":"playwright_configure_ack","config":cfg}),
                Err(msg) => json!({"type":"error","message":msg}),
            }
        }
        Some("playwright_cancel") => {
            let run_id = request
                .get("run_id")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_owned();
            CANCELLED_RUNS.lock().await.insert(run_id.clone());
            json!({"type":"playwright_cancel_ack","run_id":run_id,"cancelled":true})
        }
        Some("playwright_run") => {
            let run_id = request
                .get("run_id")
                .and_then(Value::as_str)
                .unwrap_or("default")
                .to_owned();
            if CANCELLED_RUNS.lock().await.remove(&run_id) {
                return json!({"type":"playwright_run_ack","run_id":run_id,"cancelled":true,"status":"cancelled"});
            }
            let cfg = {
                let guard = db.lock().await;
                load_config(&guard)
            };
            if !cfg.enabled {
                return json!({"type":"error","message":"Playwright MCP preset is disabled. Enable it for this workspace first."});
            }
            let target_url = request
                .get("target_url")
                .and_then(Value::as_str)
                .unwrap_or(&cfg.approved_origin);
            let (origin, normalized) =
                match crate::remote_design::validate_approved_preview_url(target_url) {
                    Ok(v) => v,
                    Err(msg) => return json!({"type":"error","message":msg}),
                };
            if origin != cfg.approved_origin {
                return json!({"type":"error","message":format!("Forbidden target '{origin}': preset is scoped to {}", cfg.approved_origin)});
            }
            // No browser run exists behind this command yet. Report that plainly instead of a
            // result, so nothing shows a check that never loaded the page.
            json!({"type":"error","message":PAGE_CHECK_UNAVAILABLE,"target_url":normalized})
        }
        _ => json!({"type": "error", "message": "Unsupported playwright command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(
            Database::open(&tempfile::tempdir().unwrap().path().join("pw.db")).unwrap(),
        ))
    }

    #[tokio::test]
    async fn configure_forbidden_scope_selector_drift_cancel_and_remove() {
        let db = test_db();

        // Forbidden external target rejected
        let bad = remote_command(
            &db,
            &json!({"type":"playwright_configure","enabled":true,"approved_origin":"https://evil.com"}),
        )
        .await;
        assert_eq!(bad["type"], "error");

        // Valid mobile preset configure
        let ok = remote_command(
            &db,
            &json!({"type":"playwright_configure","enabled":true,"device_preset":"mobile","approved_origin":"http://localhost:3000"}),
        )
        .await;
        assert_eq!(ok["config"]["pinned_package"], PINNED_MCP_PACKAGE);
        assert_eq!(ok["config"]["device_preset"], "mobile");

        // Forbidden out-of-scope target rejected on run
        let oos = remote_command(
            &db,
            &json!({"type":"playwright_run","target_url":"http://localhost:9999/","dry_run":true}),
        )
        .await;
        assert_eq!(oos["type"], "error");
        assert!(
            oos["message"]
                .as_str()
                .unwrap()
                .contains("Forbidden target")
        );

        // An in-scope run says plainly that no check ran, instead of reporting a result.
        let run = remote_command(
            &db,
            &json!({"type":"playwright_run","target_url":"http://localhost:3000/","dry_run":true}),
        )
        .await;
        assert_eq!(run["type"], "error");
        assert_eq!(run["message"], PAGE_CHECK_UNAVAILABLE);
        assert!(run.get("console_errors").is_none());

        // Cancelled run
        let _ = remote_command(
            &db,
            &json!({"type":"playwright_cancel","run_id":"r-cancel"}),
        )
        .await;
        let cancelled = remote_command(
            &db,
            &json!({"type":"playwright_run","run_id":"r-cancel","dry_run":true}),
        )
        .await;
        assert_eq!(cancelled["status"], "cancelled");

        // Config removal
        let removed =
            remote_command(&db, &json!({"type":"playwright_configure","enabled":false})).await;
        assert_eq!(removed["removed"], true);
        let after_remove =
            remote_command(&db, &json!({"type":"playwright_run","dry_run":true})).await;
        assert_eq!(after_remove["type"], "error");
    }
}
