//! Recognises and upgrades the agent-settings entries Noyce owns.
//!
//! Noyce writes hook, status-line and MCP entries into Claude Code's `settings.json`.
//! Entries written by Gnomcode 1.x name the `gnomcode` / `gnomcode-hook` programs; they still
//! count as ours, and [`rewrite_legacy_claude_settings`] points them at the renamed programs.
//! Entries that do not name one of our programs are never touched.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// Program file names Noyce installs, current names first, then the Gnomcode-era names.
pub const OWN_PROGRAMS: [&str; 8] = [
    "noyce",
    "noyce.exe",
    "noyce-hook",
    "noyce-hook.exe",
    "gnomcode",
    "gnomcode.exe",
    "gnomcode-hook",
    "gnomcode-hook.exe",
];

/// Settings key of Noyce's MCP server entry.
pub const MCP_KEY: &str = "noyce";
/// Settings key Gnomcode 1.x used for its MCP server entry.
pub const LEGACY_MCP_KEY: &str = "gnomcode";

/// File name of `path` when it is one of Noyce's (or Gnomcode's) programs.
#[must_use]
pub fn own_program_name(path: &str) -> Option<&'static str> {
    let name = path.rsplit(['/', '\\']).next()?;
    OWN_PROGRAMS
        .iter()
        .copied()
        .find(|own| own.eq_ignore_ascii_case(name))
}

/// The renamed equivalent of a Gnomcode-era program name (`gnomcode-hook.exe` -> `noyce-hook.exe`).
#[must_use]
pub fn renamed_program(name: &str) -> Option<String> {
    let rest = name.strip_prefix("gnomcode")?;
    Some(format!("noyce{rest}"))
}

/// Whether a hook handler object is one Noyce (or Gnomcode) installed.
#[must_use]
pub fn is_own_hook_handler(handler: &Value) -> bool {
    handler
        .get("command")
        .and_then(Value::as_str)
        .and_then(own_program_name)
        .is_some()
        && handler.get("args") == Some(&json!(["hook"]))
}

/// Whether a Claude config object lists Noyce's MCP server under `mcpServers` (written by
/// `noyce integrate claude --mcp`, or a Gnomcode-era entry that runs our own program).
#[must_use]
pub fn claude_settings_have_mcp_server(settings: &Value) -> bool {
    let Some(servers) = settings.get("mcpServers").and_then(Value::as_object) else {
        return false;
    };
    servers.contains_key(MCP_KEY)
        || servers
            .get(LEGACY_MCP_KEY)
            .and_then(|server| server.get("command"))
            .and_then(Value::as_str)
            .and_then(own_program_name)
            .is_some()
}

/// Claude Code's user config file, where it reads user-scope MCP servers (the ones
/// `claude mcp add --scope user` writes): `.claude.json` in `CLAUDE_CONFIG_DIR` when that is
/// set (`config_dir`), else in the home folder. Claude Code does not read MCP servers from
/// `settings.json`, so whether Noyce's server is already registered (and a per-launch copy would
/// only duplicate it) is [`claude_settings_have_mcp_server`] on this file's contents.
#[must_use]
pub fn claude_user_config_path(config_dir: Option<&Path>, home: &Path) -> PathBuf {
    config_dir.unwrap_or(home).join(".claude.json")
}

/// Executable part of a status-line command such as `"C:\x\noyce.exe" statusline --origin wsl:U`.
fn status_line_program(command: &str) -> Option<(&str, &str)> {
    let (program, rest) = if let Some(quoted) = command.strip_prefix('"') {
        let end = quoted.find('"')?;
        (&quoted[..end], &quoted[end + 1..])
    } else {
        command.split_at(command.find(' ')?)
    };
    (rest == " statusline" || rest.starts_with(" statusline --origin ")).then_some((program, rest))
}

/// Whether a Claude status-line command is the one Noyce (or Gnomcode) installed.
#[must_use]
pub fn is_own_status_line(command: &str) -> bool {
    status_line_program(command).is_some_and(|(program, _)| own_program_name(program).is_some())
}

/// Program paths Noyce's own hook handlers and status line in Claude `settings` run, as written.
/// A path that no longer exists means Noyce moved since it was set up.
#[must_use]
pub fn own_program_paths(settings: &Value) -> Vec<&str> {
    let mut paths: Vec<&str> = settings
        .get("hooks")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|hooks| hooks.values())
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|group| group.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter(|handler| is_own_hook_handler(handler))
        .filter_map(|handler| handler.get("command").and_then(Value::as_str))
        .collect();
    if let Some((program, _)) = settings
        .pointer("/statusLine/command")
        .and_then(Value::as_str)
        .and_then(status_line_program)
        .filter(|(program, _)| own_program_name(program).is_some())
    {
        paths.push(program);
    }
    paths.sort_unstable();
    paths.dedup();
    paths
}

/// Noyce's status-line command running `program`, for one Claude launch whose settings (user and
/// project, in `settings`) set no status line of their own; `origin` tags a WSL distro's readings.
/// `None` when the person has their own, so it is never hidden. Noyce's own line, which may have
/// moved, does not count as theirs.
#[must_use]
pub fn launch_status_line(
    settings: &[Value],
    program: &str,
    origin: Option<&str>,
) -> Option<String> {
    let custom = settings.iter().any(|settings| {
        settings.get("statusLine").is_some_and(|line| {
            !line
                .get("command")
                .and_then(Value::as_str)
                .is_some_and(is_own_status_line)
        })
    });
    let origin = origin.map(|o| format!(" --origin {o}")).unwrap_or_default();
    (!custom).then(|| format!("\"{program}\" statusline{origin}"))
}

/// Whether a program path is in a folder that goes away: a macOS app run from where it was
/// downloaded (App Translocation), an AppImage mount, or the npx cache. Hooks written with such
/// a path stop working once it is gone.
#[must_use]
pub fn is_transient_program(path: &str) -> bool {
    let path = path.replace('\\', "/");
    ["/AppTranslocation/", "/tmp/.mount_", "/_npx/"]
        .iter()
        .any(|part| path.contains(part))
}

/// Swaps a Gnomcode-era program path for its renamed sibling when `exists` says it is there.
/// When there is no sibling (an npm install puts Noyce in a different package folder), the renamed
/// program in `fallback_dir`, the folder of the running Noyce, is used instead.
///
/// A Noyce program path is only replaced when it is absolute and gone, which happens when an install
/// moved (the Windows setup wizard replaces a Squirrel install under a different folder); it then
/// points at the same program in `fallback_dir`.
fn renamed_path(
    path: &str,
    exists: &impl Fn(&Path) -> bool,
    fallback_dir: Option<&Path>,
) -> Option<String> {
    let name = own_program_name(path)?;
    let Some(new_name) = renamed_program(name) else {
        if !Path::new(path).is_absolute() || exists(Path::new(path)) {
            return None;
        }
        let fallback = fallback_dir?.join(name);
        let fallback = fallback.to_string_lossy().into_owned();
        return (fallback != path && exists(Path::new(&fallback))).then_some(fallback);
    };
    let dir = &path[..path.len() - name.len()];
    let candidate = format!("{dir}{new_name}");
    if exists(Path::new(&candidate)) {
        return Some(candidate);
    }
    let fallback = fallback_dir?.join(&new_name);
    exists(&fallback).then(|| fallback.to_string_lossy().into_owned())
}

/// Points Gnomcode-era hook, status-line and MCP entries in Claude `settings` at the renamed
/// programs in the same folder, or in `fallback_dir` when the same folder has none. Only entries
/// naming our own programs are changed, and only when the renamed program exists (checked with
/// `exists`). Idempotent. Returns whether anything changed.
pub fn rewrite_legacy_claude_settings(
    settings: &mut Value,
    exists: impl Fn(&Path) -> bool,
    fallback_dir: Option<&Path>,
) -> bool {
    let mut changed = false;
    if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        for groups in hooks.values_mut().filter_map(Value::as_array_mut) {
            for group in groups.iter_mut() {
                let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) else {
                    continue;
                };
                for handler in handlers.iter_mut().filter(|h| is_own_hook_handler(h)) {
                    let new = handler
                        .get("command")
                        .and_then(Value::as_str)
                        .and_then(|command| renamed_path(command, &exists, fallback_dir));
                    if let Some(new) = new {
                        handler["command"] = json!(new);
                        changed = true;
                    }
                }
            }
        }
    }
    let status = settings
        .pointer("/statusLine/command")
        .and_then(Value::as_str)
        .and_then(|command| {
            let (program, rest) = status_line_program(command)?;
            renamed_path(program, &exists, fallback_dir).map(|new| format!("\"{new}\"{rest}"))
        });
    if let Some(status) = status {
        settings["statusLine"]["command"] = json!(status);
        changed = true;
    }
    if let Some(servers) = settings
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
    {
        let legacy_is_ours = servers.get(LEGACY_MCP_KEY).is_some_and(|server| {
            server.get("args") == Some(&json!(["mcp-server"]))
                && server
                    .get("command")
                    .and_then(Value::as_str)
                    .and_then(own_program_name)
                    .is_some()
        });
        if legacy_is_ours && let Some(mut server) = servers.remove(LEGACY_MCP_KEY) {
            if let Some(new) = server
                .get("command")
                .and_then(Value::as_str)
                .and_then(|command| renamed_path(command, &exists, fallback_dir))
            {
                server["command"] = json!(new);
            }
            servers.entry(MCP_KEY).or_insert(server);
            changed = true;
        }
    }
    if let Some(permissions) = settings
        .get_mut("permissions")
        .and_then(Value::as_object_mut)
    {
        for list in ["allow", "ask", "deny"] {
            let Some(rules) = permissions.get_mut(list).and_then(Value::as_array_mut) else {
                continue;
            };
            let renamed: Vec<Value> = rules
                .iter()
                .filter_map(Value::as_str)
                .filter_map(renamed_mcp_rule)
                .map(Value::from)
                .filter(|rule| !rules.contains(rule))
                .collect();
            if !renamed.is_empty() {
                rules.extend(renamed);
                changed = true;
            }
        }
    }
    changed
}

/// The Noyce form of a Claude permission rule for Gnomcode's MCP server
/// (`mcp__gnomcode__gnomcode_browser` -> `mcp__noyce__noyce_browser`), so a tool the user allowed
/// or denied keeps that choice after the rename.
fn renamed_mcp_rule(rule: &str) -> Option<String> {
    let rest = rule.strip_prefix("mcp__gnomcode")?;
    if rest.is_empty() {
        return Some("mcp__noyce".into());
    }
    let tool = rest.strip_prefix("__")?;
    let tool = tool
        .strip_prefix("gnomcode_")
        .map_or_else(|| tool.to_string(), |name| format!("noyce_{name}"));
    Some(format!("mcp__noyce__{tool}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_settings() -> Value {
        json!({
            "hooks": {
                "PreToolUse": [{"hooks": [
                    {"type": "command", "command": "C:/G/gnomcode-hook.exe", "args": ["hook"]},
                    {"type": "command", "command": "C:/other/gnomcode-hook.exe", "args": ["lint"]},
                    {"type": "command", "command": "my-tool", "args": ["hook"]}
                ]}],
                "Notification": [{"matcher": "permission_prompt", "hooks": [
                    {"type": "command", "command": "/usr/bin/gnomcode", "args": ["hook"]}
                ]}]
            },
            "statusLine": {"type": "command", "command": "\"C:/G/gnomcode-hook.exe\" statusline --origin wsl:Ubuntu"},
            "mcpServers": {
                "gnomcode": {"command": "C:/G/gnomcode-hook.exe", "args": ["mcp-server"]},
                "other": {"command": "gnomcode-helper", "args": []}
            }
        })
    }

    #[test]
    fn rewrites_owned_entries_only_and_is_idempotent() {
        let mut settings = legacy_settings();
        assert!(rewrite_legacy_claude_settings(
            &mut settings,
            |_| true,
            None
        ));
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "C:/G/noyce-hook.exe"
        );
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][1]["command"], "C:/other/gnomcode-hook.exe",
            "not a hook entry of ours"
        );
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][2]["command"],
            "my-tool"
        );
        assert_eq!(
            settings["hooks"]["Notification"][0]["hooks"][0]["command"],
            "/usr/bin/noyce"
        );
        assert_eq!(
            settings["statusLine"]["command"],
            "\"C:/G/noyce-hook.exe\" statusline --origin wsl:Ubuntu"
        );
        assert!(settings["mcpServers"].get("gnomcode").is_none());
        assert_eq!(
            settings["mcpServers"]["noyce"]["command"],
            "C:/G/noyce-hook.exe"
        );
        assert_eq!(
            settings["mcpServers"]["other"]["command"],
            "gnomcode-helper"
        );
        let once = settings.clone();
        assert!(!rewrite_legacy_claude_settings(
            &mut settings,
            |_| true,
            None
        ));
        assert_eq!(settings, once);
    }

    #[test]
    fn keeps_old_path_when_renamed_program_is_missing() {
        let mut settings = legacy_settings();
        rewrite_legacy_claude_settings(&mut settings, |_| false, None);
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            "C:/G/gnomcode-hook.exe"
        );
        assert!(is_own_status_line(
            settings["statusLine"]["command"].as_str().unwrap()
        ));
    }

    #[test]
    fn points_a_moved_noyce_install_at_the_running_one() {
        let gone = std::env::temp_dir()
            .join("noyce-old-install")
            .join("noyce-hook.exe");
        let running = std::env::temp_dir().join("noyce-new-install");
        let current = running.join("noyce-hook.exe");
        let gone = gone.to_string_lossy().into_owned();
        let mut settings = json!({
            "hooks": {"PreToolUse": [{"hooks": [
                {"type": "command", "command": gone, "args": ["hook"]},
                {"type": "command", "command": "noyce-hook", "args": ["hook"]}
            ]}]},
            "statusLine": {"type": "command", "command": format!("\"{gone}\" statusline")}
        });
        let exists = |p: &Path| p == current.as_path();
        assert!(rewrite_legacy_claude_settings(
            &mut settings,
            exists,
            Some(&running)
        ));
        let current = current.to_string_lossy().into_owned();
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            current.as_str()
        );
        assert_eq!(
            settings["hooks"]["PreToolUse"][0]["hooks"][1]["command"], "noyce-hook",
            "a program found on PATH is left alone"
        );
        assert_eq!(
            settings["statusLine"]["command"],
            format!("\"{current}\" statusline")
        );
        let exists = |p: &Path| p == Path::new(&current);
        assert!(!rewrite_legacy_claude_settings(
            &mut settings,
            exists,
            Some(&running)
        ));
    }

    #[test]
    fn own_program_paths_lists_hook_and_status_line_programs_only() {
        let old = "/mnt/c/Users/u/AppData/Local/Gnomcode/desktop/resources/bin/noyce.exe";
        let settings = json!({
            "hooks": {
                "PreToolUse": [{"hooks": [
                    {"type": "command", "command": old, "args": ["hook"]},
                    {"type": "command", "command": "/usr/bin/other", "args": ["hook"]}
                ]}],
                "Notification": [{"matcher": "permission_prompt", "hooks": [
                    {"type": "command", "command": old, "args": ["hook"]}
                ]}]
            },
            "statusLine": {"type": "command", "command": "\"C:\\N\\noyce-hook.exe\" statusline --origin wsl:U"}
        });
        assert_eq!(own_program_paths(&settings), [old, "C:\\N\\noyce-hook.exe"]);
        let custom = json!({"statusLine": {"command": "my-line"}, "hooks": "bad"});
        assert!(own_program_paths(&custom).is_empty());
    }

    #[test]
    fn launch_status_line_only_when_no_custom_one_is_set() {
        let none = [json!({}), json!({"theme": "dark"})];
        assert_eq!(
            launch_status_line(&none, "/n/noyce", None).as_deref(),
            Some("\"/n/noyce\" statusline")
        );
        assert_eq!(
            launch_status_line(&none, "/mnt/c/N/noyce.exe", Some("wsl:Ubuntu")).as_deref(),
            Some("\"/mnt/c/N/noyce.exe\" statusline --origin wsl:Ubuntu")
        );
        let custom = [
            json!({}),
            json!({"statusLine": {"type": "command", "command": "my-line"}}),
        ];
        assert_eq!(launch_status_line(&custom, "/n/noyce", None), None);
        // Noyce's own (perhaps moved) line is not the person's: this run gets a working one.
        let own = [json!({"statusLine": {"command": "\"/gone/noyce\" statusline"}})];
        assert!(launch_status_line(&own, "/n/noyce", None).is_some());
    }

    #[test]
    fn transient_program_folders_are_recognised() {
        for path in [
            "/private/var/folders/x/T/AppTranslocation/ABC/d/Noyce.app/Contents/Resources/bin/noyce",
            "/tmp/.mount_NoyceX1/resources/bin/noyce",
            "/home/u/.npm/_npx/1a2b/node_modules/@noycedev/cli-linux-x64/bin/noyce",
            "C:\\Users\\u\\AppData\\Local\\npm-cache\\_npx\\1a2b\\noyce.exe",
        ] {
            assert!(is_transient_program(path), "{path}");
        }
        for path in [
            "/Applications/Noyce.app/Contents/Resources/bin/noyce",
            "C:\\Users\\u\\AppData\\Local\\Programs\\Noyce\\resources\\bin\\noyce-hook.exe",
            "/mnt/c/Users/u/AppData/Local/Programs/Noyce/resources/bin/noyce.exe",
        ] {
            assert!(!is_transient_program(path), "{path}");
        }
    }

    #[test]
    fn claude_user_config_follows_claude_config_dir() {
        let home = Path::new("/home/me");
        assert_eq!(
            claude_user_config_path(None, home),
            Path::new("/home/me/.claude.json")
        );
        assert_eq!(
            claude_user_config_path(Some(Path::new("/cfg")), home),
            Path::new("/cfg/.claude.json")
        );
    }

    #[test]
    fn finds_noyce_mcp_server_in_claude_settings() {
        assert!(claude_settings_have_mcp_server(
            &json!({"mcpServers": {"noyce": {"command": "C:/N/noyce-hook.exe", "args": ["mcp-server"]}}})
        ));
        assert!(claude_settings_have_mcp_server(&legacy_settings()));
        assert!(!claude_settings_have_mcp_server(
            &json!({"mcpServers": {"gnomcode": {"command": "node"}, "other": {}}})
        ));
        assert!(!claude_settings_have_mcp_server(&json!({"theme": "dark"})));
    }

    #[test]
    fn recognises_both_names() {
        assert!(is_own_status_line("\"/x/noyce\" statusline"));
        assert!(is_own_status_line("/x/gnomcode statusline"));
        assert!(!is_own_status_line("my-line"));
        assert!(!is_own_status_line("\"/x/noyce\" other"));
        assert_eq!(own_program_name(r"C:\G\GnomCode.EXE"), Some("gnomcode.exe"));
    }

    #[test]
    fn mcp_permission_rules_gain_renamed_twins() {
        let mut settings = json!({"permissions": {
            "allow": ["mcp__gnomcode__gnomcode_browser", "mcp__gnomcode", "Bash(ls)"],
            "deny": ["mcp__gnomcode__*"]
        }});
        assert!(rewrite_legacy_claude_settings(
            &mut settings,
            |_| false,
            None
        ));
        assert_eq!(
            settings["permissions"]["allow"],
            json!([
                "mcp__gnomcode__gnomcode_browser",
                "mcp__gnomcode",
                "Bash(ls)",
                "mcp__noyce__noyce_browser",
                "mcp__noyce"
            ])
        );
        assert_eq!(
            settings["permissions"]["deny"],
            json!(["mcp__gnomcode__*", "mcp__noyce__*"])
        );
        assert!(!rewrite_legacy_claude_settings(
            &mut settings,
            |_| false,
            None
        ));
    }
}
