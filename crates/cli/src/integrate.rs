//! Claude Code hook entries written by `noyce integrate claude` (ADR 0032).
//!
//! Noyce only ever adds or removes its own handlers. Other handlers, including ones in
//! the same matcher group, are left exactly as they were.

use anyhow::{Context, Result};
use noyce_core::approval::HOOK_TIMEOUT_SECS;
use noyce_core::integration;
use serde_json::{Value, json};

/// Events Noyce registers a handler for.
const EVENTS: [&str; 3] = ["PreToolUse", "PermissionRequest", "Notification"];

fn is_noyce_handler(handler: &Value, exe: &str) -> bool {
    let command = handler.get("command").and_then(Value::as_str).unwrap_or("");
    integration::is_own_hook_handler(handler)
        || (command == exe && handler.get("args") == Some(&json!(["hook"])))
}

fn entry(matcher: Option<&str>, exe: &str, timeout: u64) -> Value {
    let mut group = json!({"hooks": [{"type": "command", "command": exe, "args": ["hook"], "timeout": timeout, "onFailure": "continue"}]});
    if let Some(matcher) = matcher {
        group["matcher"] = json!(matcher);
    }
    group
}

/// Adds (or, with `remove`, removes) Noyce's hook handlers in Claude `settings`.
///
/// `approvals` controls the `PermissionRequest` and `Notification` handlers; the
/// `PreToolUse` guardrail handler is always managed. Idempotent.
///
/// # Errors
/// When `hooks` or one of its events has an unexpected shape.
pub(crate) fn apply_hooks(
    settings: &mut Value,
    exe: &str,
    remove: bool,
    approvals: bool,
) -> Result<()> {
    for event in EVENTS {
        if let Some(groups) = settings.pointer_mut(&format!("/hooks/{event}")) {
            let groups = groups
                .as_array_mut()
                .with_context(|| format!("Claude {event} hooks must be an array"))?;
            for group in groups.iter_mut() {
                if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                    handlers.retain(|handler| !is_noyce_handler(handler, exe));
                }
            }
            groups.retain(|group| {
                group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|handlers| !handlers.is_empty())
            });
        }
    }
    if !remove {
        let wanted = [
            ("PreToolUse", entry(None, exe, 1), true),
            (
                "PermissionRequest",
                entry(None, exe, HOOK_TIMEOUT_SECS),
                approvals,
            ),
            (
                "Notification",
                entry(Some("permission_prompt"), exe, 2),
                approvals,
            ),
        ];
        for (event, group, enabled) in wanted {
            if !enabled {
                continue;
            }
            if settings.get("hooks").is_none() {
                settings["hooks"] = json!({});
            }
            let hooks = settings["hooks"]
                .as_object_mut()
                .context("Claude hooks must be an object")?;
            hooks
                .entry(event)
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .with_context(|| format!("Claude {event} hooks must be an array"))?
                .push(group);
        }
    }
    // Drop event arrays that Noyce emptied; never touch ones it did not.
    if let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in EVENTS {
            if hooks
                .get(event)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                hooks.remove(event);
            }
        }
    }
    Ok(())
}

/// Adds or removes Noyce's `mcpServers.noyce` entry without touching other servers.
/// A Gnomcode-era `mcpServers.gnomcode` entry that runs our own program is replaced or removed.
///
/// # Errors
/// When `mcpServers` has an unexpected non-object shape.
pub(crate) fn apply_mcp_server(settings: &mut Value, exe: &str, remove: bool) -> Result<()> {
    if let Some(servers) = settings
        .get_mut("mcpServers")
        .and_then(Value::as_object_mut)
        && servers
            .get(integration::LEGACY_MCP_KEY)
            .and_then(|server| server.get("command"))
            .and_then(Value::as_str)
            .and_then(integration::own_program_name)
            .is_some()
    {
        servers.remove(integration::LEGACY_MCP_KEY);
    }
    if remove {
        if let Some(servers) = settings
            .get_mut("mcpServers")
            .and_then(Value::as_object_mut)
        {
            servers.remove(integration::MCP_KEY);
            if servers.is_empty() {
                settings
                    .as_object_mut()
                    .map(|root| root.remove("mcpServers"));
            }
        }
        return Ok(());
    }
    if settings.get("mcpServers").is_none() {
        settings["mcpServers"] = json!({});
    }
    let servers = settings["mcpServers"]
        .as_object_mut()
        .context("Claude mcpServers must be an object")?;
    servers.insert(
        integration::MCP_KEY.to_owned(),
        json!({
            "command": exe,
            "args": ["mcp-server"],
        }),
    );
    Ok(())
}

/// What `noyce integrate claude --mcp` did to Claude Code's user MCP servers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpChange {
    /// The entry was not there and now is.
    Added,
    /// An entry was there but ran another program (or was the Gnomcode-era one); it now runs this one.
    Updated,
    /// The same entry was already there; nothing changed.
    AlreadyPresent,
    /// The entry was removed.
    Removed,
    /// There was no entry to remove.
    NotPresent,
}

impl McpChange {
    /// Whether the config has to be written back.
    pub(crate) fn changed(self) -> bool {
        matches!(self, Self::Added | Self::Updated | Self::Removed)
    }

    /// One line saying what happened to the entry in `path`.
    pub(crate) fn describe(self, path: &std::path::Path) -> String {
        let path = path.display();
        match self {
            Self::Added => format!(
                "Noyce MCP server added to Claude Code's user config ({path}). Restart Claude Code sessions started outside Noyce to get the Noyce tools."
            ),
            Self::Updated => format!(
                "Noyce MCP server in Claude Code's user config ({path}) now runs this Noyce. Restart Claude Code sessions to pick it up."
            ),
            Self::AlreadyPresent => format!(
                "Noyce MCP server was already in Claude Code's user config ({path}); nothing changed."
            ),
            Self::Removed => {
                format!("Noyce MCP server removed from Claude Code's user config ({path}).")
            }
            Self::NotPresent => format!(
                "Noyce MCP server was not in Claude Code's user config ({path}); nothing to remove."
            ),
        }
    }
}

/// [`apply_mcp_server`] on Claude Code's user config, saying what changed.
///
/// # Errors
/// When `mcpServers` has an unexpected non-object shape.
pub(crate) fn change_mcp_server(config: &mut Value, exe: &str, remove: bool) -> Result<McpChange> {
    let entry = |config: &Value| {
        config
            .pointer(&format!("/mcpServers/{}", integration::MCP_KEY))
            .cloned()
    };
    let had = integration::claude_settings_have_mcp_server(config);
    let before = entry(config);
    apply_mcp_server(config, exe, remove)?;
    Ok(match (remove, had) {
        (true, true) => McpChange::Removed,
        (true, false) => McpChange::NotPresent,
        (false, false) => McpChange::Added,
        (false, true) if before == entry(config) => McpChange::AlreadyPresent,
        (false, true) => McpChange::Updated,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = "C:/tools/noyce.exe";

    fn noyce_count(settings: &Value, event: &str) -> usize {
        settings["hooks"][event].as_array().map_or(0, |groups| {
            groups
                .iter()
                .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
                .filter(|h| is_noyce_handler(h, EXE))
                .count()
        })
    }

    #[test]
    fn adds_all_three_hooks_once_and_is_idempotent() {
        let mut settings = json!({});
        apply_hooks(&mut settings, EXE, false, true).unwrap();
        apply_hooks(&mut settings, EXE, false, true).unwrap();
        for event in EVENTS {
            assert_eq!(noyce_count(&settings, event), 1, "{event}");
        }
        let perm = &settings["hooks"]["PermissionRequest"][0]["hooks"][0];
        assert_eq!(perm["timeout"], HOOK_TIMEOUT_SECS);
        assert_eq!(perm["onFailure"], "continue");
        assert_eq!(
            settings["hooks"]["Notification"][0]["matcher"],
            "permission_prompt"
        );
    }

    #[test]
    fn existing_hooks_are_chained_not_replaced() {
        let mut settings = json!({"hooks": {
            "PermissionRequest": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "mine.sh"}]}],
            "Notification": [{"hooks": [
                {"type": "command", "command": "notify.sh"},
                {"type": "command", "command": EXE, "args": ["hook"]}
            ]}]
        }, "theme": "dark"});
        apply_hooks(&mut settings, EXE, false, true).unwrap();
        assert_eq!(
            settings["hooks"]["PermissionRequest"][0]["hooks"][0]["command"],
            "mine.sh"
        );
        assert_eq!(noyce_count(&settings, "PermissionRequest"), 1);
        // The user's handler that shared a group with an older Noyce handler survives.
        assert_eq!(
            settings["hooks"]["Notification"][0]["hooks"][0]["command"],
            "notify.sh"
        );
        apply_hooks(&mut settings, EXE, true, true).unwrap();
        assert_eq!(
            settings["hooks"]["PermissionRequest"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            settings["hooks"]["PermissionRequest"][0]["hooks"][0]["command"],
            "mine.sh"
        );
        assert_eq!(
            settings["hooks"]["Notification"][0]["hooks"][0]["command"],
            "notify.sh"
        );
        assert_eq!(settings["theme"], "dark");
        for event in EVENTS {
            assert_eq!(noyce_count(&settings, event), 0);
        }
        assert!(settings["hooks"].get("PreToolUse").is_none());
    }

    #[test]
    fn remove_leaves_other_events_and_unrelated_handlers_untouched() {
        let original = json!({"hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": "fmt.sh"}]}]}});
        let mut settings = original.clone();
        apply_hooks(&mut settings, EXE, false, true).unwrap();
        apply_hooks(&mut settings, EXE, true, true).unwrap();
        assert_eq!(settings, original);
    }

    #[test]
    fn opting_out_of_approvals_removes_only_those_hooks() {
        let mut settings = json!({});
        apply_hooks(&mut settings, EXE, false, true).unwrap();
        apply_hooks(&mut settings, EXE, false, false).unwrap();
        assert_eq!(noyce_count(&settings, "PreToolUse"), 1);
        assert_eq!(noyce_count(&settings, "PermissionRequest"), 0);
        assert_eq!(noyce_count(&settings, "Notification"), 0);
    }

    #[test]
    fn malformed_event_is_an_error_not_a_rewrite() {
        let mut settings = json!({"hooks": {"PermissionRequest": "nope"}});
        assert!(apply_hooks(&mut settings, EXE, false, true).is_err());
    }

    #[test]
    fn apply_mcp_server_installs_and_restores_without_touching_other_servers() {
        let original = json!({"mcpServers": {"other": {"command": "node", "args": ["srv.js"]}}});
        let mut settings = original.clone();
        apply_mcp_server(&mut settings, EXE, false).unwrap();
        assert_eq!(
            settings["mcpServers"]["noyce"]["args"],
            json!(["mcp-server"])
        );
        assert_eq!(
            settings["mcpServers"]["other"],
            original["mcpServers"]["other"]
        );
        apply_mcp_server(&mut settings, EXE, true).unwrap();
        assert_eq!(settings, original);
    }

    #[test]
    fn mcp_change_says_whether_the_entry_was_added_or_already_there() {
        let mut config = json!({"numStartups": 3, "mcpServers": {"other": {"command": "node"}}});
        assert_eq!(
            change_mcp_server(&mut config, EXE, false).unwrap(),
            McpChange::Added
        );
        assert_eq!(
            change_mcp_server(&mut config, EXE, false).unwrap(),
            McpChange::AlreadyPresent
        );
        assert_eq!(
            change_mcp_server(&mut config, "/other/noyce", false).unwrap(),
            McpChange::Updated
        );
        assert_eq!(config["mcpServers"]["noyce"]["command"], "/other/noyce");
        assert_eq!(config["numStartups"], 3, "the rest of the config is kept");
        assert_eq!(
            change_mcp_server(&mut config, EXE, true).unwrap(),
            McpChange::Removed
        );
        assert_eq!(
            change_mcp_server(&mut config, EXE, true).unwrap(),
            McpChange::NotPresent
        );
        assert_eq!(config["mcpServers"]["other"]["command"], "node");
        // A Gnomcode-era entry running our own program becomes the Noyce one.
        let mut legacy = json!({"mcpServers": {"gnomcode": {"command": "C:/G/gnomcode.exe", "args": ["mcp-server"]}}});
        assert_eq!(
            change_mcp_server(&mut legacy, EXE, false).unwrap(),
            McpChange::Updated
        );
        assert!(legacy["mcpServers"].get("gnomcode").is_none());
        assert!(
            McpChange::Added
                .describe(std::path::Path::new("/h/.claude.json"))
                .contains("/h/.claude.json")
        );
    }
}
