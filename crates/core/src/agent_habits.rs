//! Agent-independent instructions selected by the user, plus opt-in post-turn enforcement.

use crate::{ChatEvent, ChatRole};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Local preference key; never written into an agent or project configuration.
pub const PREF_KEY: &str = "agent_habits";

/// The instructions and opt-in enforcement rules requested for every agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Habits {
    /// Ask the agent to check provider limits before long work.
    pub check_limits: bool,
    /// Flag a chat note if a long turn runs without checking limits (opt-in).
    pub enforce_check_limits: bool,
    /// Ask the agent to attach evidence before opening a pull request.
    pub attach_proof: bool,
    /// Flag a chat note if a pull request is created without proof (opt-in).
    pub enforce_attach_proof: bool,
    /// Flag a chat note if a turn runs a command matching `forbidden_commands` (opt-in).
    pub enforce_forbidden_commands: bool,
    /// Command substrings flagged when `enforce_forbidden_commands` is enabled.
    pub forbidden_commands: Vec<String>,
    /// Flag a chat note if a turn touches a path matching `protected_files` (opt-in).
    pub enforce_protected_files: bool,
    /// Path substrings flagged when `enforce_protected_files` is enabled.
    pub protected_files: Vec<String>,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            check_limits: true,
            enforce_check_limits: false,
            attach_proof: true,
            enforce_attach_proof: false,
            enforce_forbidden_commands: false,
            forbidden_commands: Vec::new(),
            enforce_protected_files: false,
            protected_files: Vec::new(),
        }
    }
}

impl Habits {
    /// Returns true if at least one post-turn enforcement rule is opted in.
    #[must_use]
    pub fn any_enforced(&self) -> bool {
        (self.check_limits && self.enforce_check_limits)
            || (self.attach_proof && self.enforce_attach_proof)
            || (self.enforce_forbidden_commands
                && self.forbidden_commands.iter().any(|s| !s.trim().is_empty()))
            || (self.enforce_protected_files
                && self.protected_files.iter().any(|s| !s.trim().is_empty()))
    }
}

/// One deterministic habit violation detected after an agent turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HabitViolation {
    /// Stable rule identifier for deduplication and dismissal.
    pub kind: String,
    /// Plain-English note shown in the chat.
    pub message: String,
}

fn is_shell_tool(tool: Option<&str>) -> bool {
    let Some(name) = tool else {
        return true;
    };
    let lower = name.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "bash"
            | "shell"
            | "exec"
            | "run"
            | "command"
            | "terminal"
            | "powershell"
            | "sh"
            | "zsh"
            | "cmd"
    ) || lower.contains("bash")
        || lower.contains("shell")
        || lower.contains("command")
}

fn is_file_edit_tool(tool: Option<&str>) -> bool {
    let Some(name) = tool else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    lower.contains("edit")
        || lower.contains("write")
        || lower.contains("patch")
        || lower.contains("create")
        || lower.contains("delete")
        || lower.contains("remove")
}

/// Deterministically checks one completed agent turn's events against opted-in habits.
/// Never blocks or escalates the agent; returns notes to show in the chat.
#[must_use]
pub fn check_turn_habits(
    habits: &Habits,
    turn_events: &[ChatEvent],
    has_session_proof: bool,
) -> Vec<HabitViolation> {
    if !habits.any_enforced() {
        return Vec::new();
    }
    let mut violations = Vec::new();
    let mut seen = BTreeSet::new();
    let tool_events: Vec<&ChatEvent> = turn_events
        .iter()
        .filter(|e| e.role == ChatRole::Tool)
        .collect();

    if habits.enforce_forbidden_commands {
        for raw in &habits.forbidden_commands {
            let pat = raw.trim();
            if pat.is_empty() {
                continue;
            }
            let pat_lower = pat.to_ascii_lowercase();
            let matched = tool_events.iter().any(|e| {
                is_shell_tool(e.tool_name.as_deref())
                    && e.content.to_ascii_lowercase().contains(&pat_lower)
            });
            if matched && seen.insert(format!("forbidden_command:{pat}")) {
                violations.push(HabitViolation {
                    kind: format!("forbidden_command:{pat}"),
                    message: format!("Habit note: turn ran forbidden command matching `{pat}`."),
                });
            }
        }
    }

    if habits.enforce_protected_files {
        for raw in &habits.protected_files {
            let pat = raw.trim();
            if pat.is_empty() {
                continue;
            }
            let pat_norm = pat.replace('\\', "/").to_ascii_lowercase();
            let matched = tool_events.iter().any(|e| {
                is_file_edit_tool(e.tool_name.as_deref())
                    && e.content
                        .replace('\\', "/")
                        .to_ascii_lowercase()
                        .contains(&pat_norm)
            });
            if matched && seen.insert(format!("protected_file:{pat}")) {
                violations.push(HabitViolation {
                    kind: format!("protected_file:{pat}"),
                    message: format!("Habit note: turn touched protected path matching `{pat}`."),
                });
            }
        }
    }

    if habits.attach_proof && habits.enforce_attach_proof {
        let opened_pr = tool_events.iter().any(|e| {
            let c = e.content.to_ascii_lowercase();
            is_shell_tool(e.tool_name.as_deref())
                && (c.contains("gh pr create")
                    || c.contains("glab mr create")
                    || c.contains("hub pull-request"))
        });
        let added_proof = tool_events.iter().any(|e| {
            e.tool_name
                .as_deref()
                .is_some_and(|t| t.contains("noyce_proof_add"))
                || e.content.to_ascii_lowercase().contains("noyce proof add")
        });
        if opened_pr && !has_session_proof && !added_proof && seen.insert("attach_proof".into()) {
            violations.push(HabitViolation {
                kind: "attach_proof".into(),
                message: "Habit note: a pull request was opened without attached proof (noyce_proof_add).".into(),
            });
        }
    }

    if habits.check_limits && habits.enforce_check_limits {
        let checked_limits = tool_events.iter().any(|e| {
            e.tool_name
                .as_deref()
                .is_some_and(|t| t.contains("noyce_quota_status"))
                || e.content
                    .to_ascii_lowercase()
                    .contains("noyce_quota_status")
        });
        if tool_events.len() >= 3 && !checked_limits && seen.insert("check_limits".into()) {
            violations.push(HabitViolation {
                kind: "check_limits".into(),
                message: "Habit note: long turn ran without checking provider limits (noyce_quota_status).".into(),
            });
        }
    }

    violations
}

/// Defaults and exact-folder overrides stored only by Noyce.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HabitSettings {
    /// Values inherited by projects without an override.
    pub defaults: Habits,
    /// Complete overrides; removing an entry restores inheritance.
    pub projects: BTreeMap<String, Habits>,
}

impl HabitSettings {
    /// Resolves an exact project folder, otherwise using the defaults.
    #[must_use]
    pub fn effective(&self, project: Option<&str>) -> Habits {
        project
            .and_then(|path| self.projects.get(path))
            .cloned()
            .unwrap_or_else(|| self.defaults.clone())
    }

    /// Guidance delivered through Noyce's MCP server to any connected agent.
    #[must_use]
    pub fn instructions(&self, project: Option<&str>, tools_enabled: bool) -> String {
        if !tools_enabled {
            return String::new();
        }
        let habits = self.effective(project);
        let mut text = String::new();
        if habits.check_limits {
            text.push_str(" Before long work, check limits with noyce_quota_status. Treat unknown limits as unknown; if capacity is low, propose a handoff for the user to approve.");
        }
        if habits.attach_proof {
            text.push_str(" Before opening a pull request, attach relevant test output, screenshots, logs or traces with noyce_proof_add (or noyce proof add), then check noyce_proof_list so the user can review the evidence.");
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_inheritance_overrides_and_tools_gate() {
        let mut settings = HabitSettings::default();
        assert!(settings.effective(None).check_limits);
        assert!(settings.effective(None).attach_proof);
        settings.defaults.check_limits = false;
        assert!(!settings.effective(Some("project-a")).check_limits);
        settings.projects.insert(
            "project-a".into(),
            Habits {
                check_limits: true,
                attach_proof: false,
                ..Habits::default()
            },
        );
        assert!(
            settings
                .instructions(Some("project-a"), true)
                .contains("Before long work")
        );
        assert!(
            !settings
                .instructions(Some("project-a"), true)
                .contains("Before opening a pull request")
        );
        assert!(
            settings
                .instructions(None, true)
                .contains("Before opening a pull request")
        );
        assert!(settings.instructions(Some("project-a"), false).is_empty());
        settings.projects.remove("project-a");
        assert!(!settings.effective(Some("project-a")).check_limits);
    }

    #[test]
    fn older_settings_default_and_explicit_false_survives() {
        let settings: HabitSettings = serde_json::from_str("{}").expect("old settings");
        assert_eq!(settings, HabitSettings::default());
        let settings: HabitSettings =
            serde_json::from_str(r#"{"defaults":{"check_limits":false,"attach_proof":false}}"#)
                .expect("settings");
        assert!(settings.instructions(None, true).is_empty());
    }

    fn tool_event(turn_index: i64, tool: &str, content: &str) -> crate::ChatEvent {
        crate::ChatEvent {
            event_id: format!("ev-{turn_index}-{tool}"),
            session_id: "s1".into(),
            turn_index,
            role: crate::ChatRole::Tool,
            content: content.into(),
            tool_name: Some(tool.into()),
            status: Some("success".into()),
            created_at: chrono::Utc::now(),
        }
    }

    #[test]
    fn enforcement_is_opt_in_and_flags_deterministic_violations() {
        let defaults = Habits::default();
        assert!(!defaults.any_enforced());
        let events = vec![
            tool_event(1, "Bash", "rm -rf /tmp/demo"),
            tool_event(1, "Edit", "src/.env"),
            tool_event(1, "Bash", "gh pr create --title test"),
        ];
        // Off by default: no violations flagged.
        assert!(check_turn_habits(&defaults, &events, false).is_empty());

        // Opt-in per habit: flags forbidden command, protected file, missing proof, and missing limits check.
        let enforced = Habits {
            check_limits: true,
            enforce_check_limits: true,
            attach_proof: true,
            enforce_attach_proof: true,
            enforce_forbidden_commands: true,
            forbidden_commands: vec!["rm -rf".into()],
            enforce_protected_files: true,
            protected_files: vec![".env".into()],
        };
        assert!(enforced.any_enforced());
        let violations = check_turn_habits(&enforced, &events, false);
        assert_eq!(violations.len(), 4);
        assert!(
            violations
                .iter()
                .any(|v| v.kind == "forbidden_command:rm -rf")
        );
        assert!(violations.iter().any(|v| v.kind == "protected_file:.env"));
        assert!(violations.iter().any(|v| v.kind == "attach_proof"));
        assert!(violations.iter().any(|v| v.kind == "check_limits"));

        // When proof and quota check are present, those two are not flagged.
        let ok_events = vec![
            tool_event(2, "noyce_quota_status", "{}"),
            tool_event(2, "Read", "README.md"),
            tool_event(2, "Bash", "gh pr create --title ok"),
        ];
        assert!(check_turn_habits(&enforced, &ok_events, true).is_empty());
    }
}
