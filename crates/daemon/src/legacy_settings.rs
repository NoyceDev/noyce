//! Start-up upgrade of agent settings written before Gnomcode became Noyce.
//!
//! Claude Code `settings.json` entries that Gnomcode 1.x installed (hooks, status line, MCP
//! server) are pointed at the renamed `noyce` programs. Entries Noyce does not own are
//! never touched; nothing is written when nothing changes.

use std::path::Path;

/// Rewrites Gnomcode-era entries in `<claude_config_dir>/settings.json`. Returns whether the
/// file changed. Any read, parse or write problem leaves the file as it was (the old
/// `gnomcode-hook` shim keeps those entries working).
pub fn upgrade_claude_settings(claude_config_dir: &Path) -> bool {
    let running = std::env::current_exe().ok();
    upgrade_claude_settings_with(claude_config_dir, running.as_deref().and_then(Path::parent))
}

/// [`upgrade_claude_settings`] with the folder holding the running Noyce programs, used when an
/// old entry has no renamed program beside it.
fn upgrade_claude_settings_with(claude_config_dir: &Path, noyce_dir: Option<&Path>) -> bool {
    let path = claude_config_dir.join("settings.json");
    let Ok(bytes) = std::fs::read(&path) else {
        return false;
    };
    let Ok(mut settings) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    if !noyce_core::integration::rewrite_legacy_claude_settings(
        &mut settings,
        Path::is_file,
        noyce_dir,
    ) {
        return false;
    }
    let Ok(text) = serde_json::to_vec_pretty(&settings) else {
        return false;
    };
    let partial = path.with_extension("json.noyce-tmp");
    let written = std::fs::write(&partial, text).and_then(|()| std::fs::rename(&partial, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&partial);
        tracing::warn!(%error, "could not point Gnomcode-era Claude settings at Noyce; the gnomcode-hook shim keeps them working");
        return false;
    }
    tracing::info!("pointed Gnomcode-era Claude Code hooks at Noyce");
    true
}

/// Runs [`upgrade_claude_settings`] for the Claude config folder in use.
pub fn upgrade_agent_settings() -> bool {
    upgrade_claude_settings(&crate::vendor_limits::claude_config_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_owned_hooks_once_and_leaves_others() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        std::fs::write(bin.join("noyce-hook.exe"), "").unwrap();
        let old = bin
            .join("gnomcode-hook.exe")
            .to_string_lossy()
            .replace('\\', "/");
        let settings = serde_json::json!({
            "hooks": {"PreToolUse": [{"hooks": [
                {"type": "command", "command": old, "args": ["hook"]},
                {"type": "command", "command": "other", "args": ["hook"]}
            ]}]},
            "theme": "dark"
        });
        std::fs::write(dir.path().join("settings.json"), settings.to_string()).unwrap();
        assert!(upgrade_claude_settings_with(dir.path(), None));
        let after: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap())
                .unwrap();
        let command = after["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(command.ends_with("noyce-hook.exe"), "{command}");
        assert_eq!(
            after["hooks"]["PreToolUse"][0]["hooks"][1]["command"],
            "other"
        );
        assert_eq!(after["theme"], "dark");
        assert!(
            !upgrade_claude_settings_with(dir.path(), None),
            "second run changes nothing"
        );
    }

    #[test]
    fn missing_or_invalid_settings_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!upgrade_claude_settings_with(dir.path(), None));
        std::fs::write(dir.path().join("settings.json"), "not json").unwrap();
        assert!(!upgrade_claude_settings_with(dir.path(), None));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).unwrap(),
            "not json"
        );
    }

    #[test]
    fn npm_install_without_sibling_points_at_running_noyce() {
        let dir = tempfile::tempdir().unwrap();
        let old_pkg = dir.path().join("gnomcode-cli/bin");
        let new_pkg = dir.path().join("noycedev-cli/bin");
        std::fs::create_dir_all(&old_pkg).unwrap();
        std::fs::create_dir_all(&new_pkg).unwrap();
        std::fs::write(new_pkg.join("noyce"), "").unwrap();
        let old = old_pkg.join("gnomcode").to_string_lossy().into_owned();
        let settings = serde_json::json!({
            "hooks": {"Stop": [{"hooks": [{"type": "command", "command": old, "args": ["hook"]}]}]}
        });
        std::fs::write(dir.path().join("settings.json"), settings.to_string()).unwrap();
        assert!(upgrade_claude_settings_with(dir.path(), Some(&new_pkg)));
        let after: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.path().join("settings.json")).unwrap())
                .unwrap();
        assert_eq!(
            after["hooks"]["Stop"][0]["hooks"][0]["command"],
            new_pkg.join("noyce").to_string_lossy().as_ref()
        );
    }
}
