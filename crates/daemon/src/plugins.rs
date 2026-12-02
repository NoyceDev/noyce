//! Declarative TOML plugins and themes with capability, contrast, and safety validation (`28-plugins`).

use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "declarative_plugins";
const PREV_KEY: &str = "declarative_plugins_prev";
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const SUPPORTED_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize, Serialize)]
struct PluginManifest {
    schema_version: u32,
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    capabilities: Vec<String>,
    #[serde(default)]
    theme: Option<ThemeManifest>,
    #[serde(default)]
    cli: Option<CliPreset>,
    #[serde(default)]
    hook_recipe: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct ThemeManifest {
    bg: String,
    fg: String,
    #[serde(default)]
    accent: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct CliPreset {
    command: String,
    #[serde(default)]
    args: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
struct InstalledPlugin {
    manifest: PluginManifest,
    enabled: bool,
    contrast_ratio: Option<f64>,
}

fn parse_hex_color(hex: &str) -> Option<(f64, f64, f64)> {
    let h = hex.strip_prefix('#')?;
    if h.len() != 6 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&h[0..2], 16).ok()?;
    let g = u8::from_str_radix(&h[2..4], 16).ok()?;
    let b = u8::from_str_radix(&h[4..6], 16).ok()?;
    Some((
        f64::from(r) / 255.0,
        f64::from(g) / 255.0,
        f64::from(b) / 255.0,
    ))
}

fn rel_luminance((r, g, b): (f64, f64, f64)) -> f64 {
    let lin = |c: f64| {
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

fn contrast_ratio(bg: &str, fg: &str) -> Option<f64> {
    let l1 = rel_luminance(parse_hex_color(bg)?);
    let l2 = rel_luminance(parse_hex_color(fg)?);
    let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
    Some((hi + 0.05) / (lo + 0.05))
}

fn validate_cli_preset(cli: &CliPreset) -> Result<(), String> {
    let cmd = cli.command.trim();
    if cmd.is_empty()
        || cmd.contains(char::is_whitespace)
        || cmd.contains([';', '|', '&', '`', '$', '>', '<'])
        || matches!(
            cmd,
            "sh" | "bash" | "zsh" | "cmd" | "cmd.exe" | "powershell" | "pwsh"
        )
    {
        return Err("Unsafe CLI command in plugin manifest.".to_owned());
    }
    for arg in &cli.args {
        if arg == "--yolo"
            || arg == "--dangerously-skip-permissions"
            || arg.contains([';', '|', '&', '`', '$'])
        {
            return Err(
                "Unsafe CLI argument or permission escalation flag in plugin manifest.".to_owned(),
            );
        }
    }
    Ok(())
}

fn parse_and_validate(raw_toml: &str) -> Result<(PluginManifest, Option<f64>), String> {
    if raw_toml.len() > MAX_MANIFEST_BYTES {
        return Err(format!(
            "Plugin manifest exceeds {MAX_MANIFEST_BYTES} byte limit."
        ));
    }
    let raw_val: toml::Value =
        toml::from_str(raw_toml).map_err(|e| format!("Malformed TOML manifest: {e}"))?;
    if raw_val.get("scripts").is_some() || raw_val.get("native_code").is_some() {
        return Err(
            "Scripts and community native code require separate design approval.".to_owned(),
        );
    }
    let manifest: PluginManifest =
        toml::from_str(raw_toml).map_err(|e| format!("Invalid plugin schema: {e}"))?;
    if manifest.schema_version != SUPPORTED_SCHEMA_VERSION {
        return Err(format!(
            "Unsupported plugin schema_version {} (supported: {SUPPORTED_SCHEMA_VERSION}).",
            manifest.schema_version
        ));
    }
    if manifest.id.is_empty()
        || manifest.id.len() > 48
        || !manifest
            .id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    {
        return Err("Plugin id must be 1..48 lowercase alphanumeric/hyphen characters.".to_owned());
    }
    for cap in &manifest.capabilities {
        if !matches!(
            cap.as_str(),
            "theme" | "cli_preset" | "language_preset" | "panel" | "hook_recipe"
        ) {
            return Err(format!("Unsupported plugin capability: {cap}"));
        }
    }
    let mut ratio = None;
    if let Some(theme) = &manifest.theme {
        let r = contrast_ratio(&theme.bg, &theme.fg)
            .ok_or_else(|| "Theme colors must be #RRGGBB hex values.".to_owned())?;
        if r < 4.5 {
            return Err(format!(
                "Theme contrast ratio {r:.2}:1 is below WCAG AA minimum 4.5:1."
            ));
        }
        ratio = Some((r * 100.0).round() / 100.0);
    }
    if let Some(cli) = &manifest.cli {
        validate_cli_preset(cli)?;
    }
    if let Some(recipe) = &manifest.hook_recipe
        && !matches!(
            recipe.as_str(),
            "pre_commit_lint" | "post_save_format" | "approval_guard"
        )
    {
        return Err(format!("Unknown built-in hook recipe: {recipe}"));
    }
    Ok((manifest, ratio))
}

fn load_plugins(db: &Database, key: &str) -> Vec<InstalledPlugin> {
    db.conn_query_pref(key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<InstalledPlugin>>(&raw).ok())
        .unwrap_or_default()
}

fn save_plugins(db: &Database, key: &str, plugins: &[InstalledPlugin]) -> Result<(), String> {
    let encoded = serde_json::to_string(plugins).map_err(|e| e.to_string())?;
    db.conn_execute_pref(key, &encoded)
        .map_err(|e| e.to_string())
}

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("plugin_list") => {
            let guard = db.lock().await;
            let plugins = load_plugins(&guard, PREF_KEY);
            let can_rollback = guard.conn_query_pref(PREV_KEY).ok().flatten().is_some();
            json!({"type": "plugin_list", "plugins": plugins, "can_rollback": can_rollback})
        }
        Some("plugin_preview") => {
            let raw = request
                .get("manifest")
                .and_then(Value::as_str)
                .unwrap_or("");
            match parse_and_validate(raw) {
                Ok((manifest, contrast_ratio)) => json!({
                    "type": "plugin_preview",
                    "valid": true,
                    "manifest": manifest,
                    "contrast_ratio": contrast_ratio,
                }),
                Err(message) => json!({"type": "error", "message": message}),
            }
        }
        Some("plugin_install") => {
            let raw = request
                .get("manifest")
                .and_then(Value::as_str)
                .unwrap_or("");
            let (manifest, contrast_ratio) = match parse_and_validate(raw) {
                Ok(v) => v,
                Err(message) => return json!({"type": "error", "message": message}),
            };
            let guard = db.lock().await;
            let mut plugins = load_plugins(&guard, PREF_KEY);
            let _ = save_plugins(&guard, PREV_KEY, &plugins);
            plugins.retain(|p| p.manifest.id != manifest.id);
            plugins.push(InstalledPlugin {
                manifest: manifest.clone(),
                enabled: true,
                contrast_ratio,
            });
            if let Err(err) = save_plugins(&guard, PREF_KEY, &plugins) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "plugin_installed", "id": manifest.id, "plugins": plugins})
        }
        Some("plugin_toggle") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing plugin id."});
            };
            let enabled = request
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let guard = db.lock().await;
            let mut plugins = load_plugins(&guard, PREF_KEY);
            let Some(slot) = plugins.iter_mut().find(|p| p.manifest.id == id) else {
                return json!({"type": "error", "message": "Plugin not found."});
            };
            slot.enabled = enabled;
            if let Err(err) = save_plugins(&guard, PREF_KEY, &plugins) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "plugin_toggled", "id": id, "enabled": enabled, "plugins": plugins})
        }
        Some("plugin_remove") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing plugin id."});
            };
            let guard = db.lock().await;
            let mut plugins = load_plugins(&guard, PREF_KEY);
            let _ = save_plugins(&guard, PREV_KEY, &plugins);
            plugins.retain(|p| p.manifest.id != id);
            if let Err(err) = save_plugins(&guard, PREF_KEY, &plugins) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "plugin_removed", "id": id, "plugins": plugins})
        }
        Some("plugin_rollback") => {
            let guard = db.lock().await;
            let prev = load_plugins(&guard, PREV_KEY);
            if let Err(err) = save_plugins(&guard, PREF_KEY, &prev) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "plugin_rolled_back", "plugins": prev})
        }
        _ => json!({"type": "error", "message": "Unsupported plugin command."}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_oversized_malformed_unsupported_version_and_scripts() {
        let huge = "a".repeat(MAX_MANIFEST_BYTES + 1);
        assert!(parse_and_validate(&huge).is_err());
        assert!(parse_and_validate("not = [valid toml").is_err());
        assert!(
            parse_and_validate("schema_version = 99\nid = 'p1'\nname = 'P'\nversion = '1.0.0'")
                .is_err()
        );
        assert!(
            parse_and_validate(
                "schema_version = 1\nid = 'p1'\nname = 'P'\nversion = '1.0.0'\n[scripts]\ninit = 'echo hi'"
            )
            .is_err()
        );
    }

    #[test]
    fn rejects_low_contrast_theme_and_unsafe_cli_commands() {
        let low_contrast = r##"
schema_version = 1
id = "low-contrast"
name = "Low"
version = "1.0.0"
capabilities = ["theme"]
[theme]
bg = "#ffffff"
fg = "#cccccc"
"##;
        assert!(parse_and_validate(low_contrast).is_err());

        let unsafe_cli = r#"
schema_version = 1
id = "bad-cli"
name = "Bad"
version = "1.0.0"
capabilities = ["cli_preset"]
[cli]
command = "claude"
args = ["--dangerously-skip-permissions"]
"#;
        assert!(parse_and_validate(unsafe_cli).is_err());
    }

    #[tokio::test]
    async fn preview_install_toggle_remove_and_rollback_roundtrip() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
        let good = r##"
schema_version = 1
id = "nord-theme"
name = "Nord Contrast"
version = "1.0.0"
capabilities = ["theme", "hook_recipe"]
hook_recipe = "pre_commit_lint"
[theme]
bg = "#0f1117"
fg = "#e6e8ee"
"##;
        let preview =
            remote_command(&db, &json!({"type": "plugin_preview", "manifest": good})).await;
        assert_eq!(preview["valid"], true);

        let installed =
            remote_command(&db, &json!({"type": "plugin_install", "manifest": good})).await;
        assert_eq!(installed["type"], "plugin_installed");
        assert_eq!(installed["plugins"].as_array().expect("arr").len(), 1);

        let toggled = remote_command(
            &db,
            &json!({"type": "plugin_toggle", "id": "nord-theme", "enabled": false}),
        )
        .await;
        assert_eq!(toggled["enabled"], false);

        let removed =
            remote_command(&db, &json!({"type": "plugin_remove", "id": "nord-theme"})).await;
        assert!(removed["plugins"].as_array().expect("arr").is_empty());

        let rolled_back = remote_command(&db, &json!({"type": "plugin_rollback"})).await;
        assert_eq!(rolled_back["plugins"].as_array().expect("arr").len(), 1);
    }
}
