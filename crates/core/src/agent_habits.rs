//! Agent-independent instructions selected by the user, plus opt-in post-turn enforcement.

use crate::{ChatEvent, ChatRole};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Local preference key; never written into an agent or project configuration.
pub const PREF_KEY: &str = "agent_habits";

/// The instructions and opt-in enforcement rules requested for every agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Habits {
    /// Ask the agent to check provider limits before long work.
    pub check_limits: bool,
    /// Ask the agent to hand work to Noyce workers instead of subagents of its own.
    pub use_workers: bool,
    /// Flag a chat note if a long turn runs without checking limits (opt-in).
    pub enforce_check_limits: bool,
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
            use_workers: true,
            enforce_check_limits: false,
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
        return false;
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "bash"
            | "shell"
            | "shell_command"
            | "exec_command"
            | "run_command"
            | "exec"
            | "run"
            | "command"
            | "terminal"
            | "powershell"
            | "pwsh"
            | "sh"
            | "zsh"
            | "cmd"
    )
}

fn is_file_edit_tool(tool: Option<&str>) -> bool {
    let Some(name) = tool else {
        return false;
    };
    matches!(
        name.to_ascii_lowercase().as_str(),
        "edit"
            | "write"
            | "multiedit"
            | "notebookedit"
            | "apply_patch"
            | "patch"
            | "write_file"
            | "edit_file"
            | "patch_file"
            | "create_file"
            | "delete_file"
            | "write_to_file"
            | "replace_file_content"
            | "multi_replace_file_content"
    )
}

/// Tokenizes unquoted shell command text on whitespace and shell command separators.
fn unquoted_shell_tokens(input: &str) -> Vec<String> {
    let mut unquoted = String::with_capacity(input.len());
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in input.chars() {
        match quote {
            Some('\'') => {
                if ch == '\'' {
                    quote = None;
                }
            }
            Some('"') => {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    quote = None;
                }
            }
            _ => {
                if escaped {
                    escaped = false;
                    unquoted.push(ch);
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '\'' || ch == '"' {
                    quote = Some(ch);
                    unquoted.push(' ');
                } else {
                    unquoted.push(ch);
                }
            }
        }
    }
    unquoted
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')'))
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn shell_command_matches(content: &str, pattern: &str) -> bool {
    let pat_tokens: Vec<String> = pattern
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')'))
        .filter(|s| !s.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    if pat_tokens.is_empty() {
        return false;
    }
    let cmd_tokens = unquoted_shell_tokens(content);
    cmd_tokens
        .windows(pat_tokens.len())
        .any(|window| window == pat_tokens.as_slice())
}

fn glob_match(pattern: &str, text: &str, star_crosses_slash: bool) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0, 0);
    let (mut star_p, mut star_t) = (None, 0);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_p = Some(pi);
            star_t = ti;
            pi += 1;
        } else if let Some(sp) = star_p
            && (star_crosses_slash || t[star_t] != '/')
        {
            star_t += 1;
            ti = star_t;
            pi = sp + 1;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

fn protected_path_matches(content: &str, pattern: &str) -> bool {
    let pat_norm = pattern.trim().replace('\\', "/").to_ascii_lowercase();
    if pat_norm.is_empty() {
        return false;
    }
    let has_glob = pat_norm.contains('*') || pat_norm.contains('?');
    let pat_has_slash = pat_norm.contains('/');
    let pat_comps: Vec<&str> = pat_norm.split('/').filter(|c| !c.is_empty()).collect();
    if pat_comps.is_empty() {
        return false;
    }
    let content_norm = content.replace('\\', "/").to_ascii_lowercase();
    for raw_tok in content_norm.split_whitespace() {
        let tok = raw_tok.trim_matches(|c: char| {
            matches!(
                c,
                '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '[' | ']' | ':'
            )
        });
        if tok.is_empty() {
            continue;
        }
        let comps: Vec<&str> = tok.split('/').filter(|c| !c.is_empty()).collect();
        if comps.is_empty() {
            continue;
        }
        if has_glob {
            if pat_has_slash {
                for start in 0..comps.len() {
                    let suffix = comps[start..].join("/");
                    if glob_match(&pat_norm, &suffix, false) {
                        return true;
                    }
                }
            } else if comps.iter().any(|c| glob_match(&pat_norm, c, true)) {
                return true;
            }
        } else if comps
            .windows(pat_comps.len())
            .any(|window| window == pat_comps.as_slice())
        {
            return true;
        }
    }
    false
}

/// Deterministically checks one completed agent turn's events against opted-in habits.
/// Never blocks or escalates the agent; returns notes to show in the chat.
#[must_use]
pub fn check_turn_habits(
    habits: &Habits,
    turn_events: &[ChatEvent],
    has_session_limits_check: bool,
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
            let matched = tool_events.iter().any(|e| {
                is_shell_tool(e.tool_name.as_deref()) && shell_command_matches(&e.content, pat)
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
            let matched = tool_events.iter().any(|e| {
                is_file_edit_tool(e.tool_name.as_deref()) && protected_path_matches(&e.content, pat)
            });
            if matched && seen.insert(format!("protected_file:{pat}")) {
                violations.push(HabitViolation {
                    kind: format!("protected_file:{pat}"),
                    message: format!("Habit note: turn touched protected path matching `{pat}`."),
                });
            }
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
        if tool_events.len() >= 3
            && !has_session_limits_check
            && !checked_limits
            && seen.insert("check_limits".into())
        {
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
#[serde(default)]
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

    /// Guidance delivered through Noyce's MCP server to any connected agent. `worker`: the chat
    /// is a worker itself, which hands nothing off.
    #[must_use]
    pub fn instructions(&self, project: Option<&str>, tools_enabled: bool, worker: bool) -> String {
        if !tools_enabled {
            return String::new();
        }
        let habits = self.effective(project);
        let mut text = String::new();
        if habits.check_limits {
            text.push_str(" Before long work, check limits with noyce_quota_status. Treat unknown limits as unknown; if capacity is low, propose a handoff for the user to approve.");
        }
        if habits.use_workers && !worker {
            text.push_str(" When you split up or hand off work, use noyce_worker instead of your own subagents, without being asked: the user can see, open and steer those workers. Choose agent, model and effort by need. Quick lookups may stay with your own helpers.");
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
        settings.defaults.check_limits = false;
        settings.defaults.use_workers = false;
        assert!(!settings.effective(Some("project-a")).check_limits);
        settings.projects.insert(
            "project-a".into(),
            Habits {
                check_limits: true,
                ..Habits::default()
            },
        );
        assert!(
            settings
                .instructions(Some("project-a"), true, false)
                .contains("Before long work")
        );
        assert!(settings.instructions(None, true, false).is_empty());
        assert!(
            settings
                .instructions(Some("project-a"), false, false)
                .is_empty()
        );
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
        let text = settings.instructions(None, true, false);
        assert!(!text.contains("noyce_quota_status"));
        assert!(text.contains("noyce_worker"), "on for older settings");
    }

    #[test]
    fn work_goes_to_noyce_workers_unless_it_is_off_or_the_chat_is_a_worker() {
        let mut settings = HabitSettings::default();
        assert!(settings.effective(None).use_workers);
        let says = |settings: &HabitSettings, project, tools, worker| {
            settings
                .instructions(project, tools, worker)
                .contains("noyce_worker")
        };
        assert!(says(&settings, None, true, false));
        assert!(!says(&settings, None, true, true), "a worker is not told");
        assert!(!says(&settings, None, false, false), "Noyce tools are off");
        settings.projects.insert(
            "quiet".into(),
            Habits {
                use_workers: false,
                ..Habits::default()
            },
        );
        assert!(!says(&settings, Some("quiet"), true, false));
        assert!(says(&settings, Some("other"), true, false));
        settings.defaults.use_workers = false;
        assert!(!says(&settings, None, true, false));
        // An override saved before this habit existed gets its default too.
        let old: HabitSettings =
            serde_json::from_str(r#"{"projects":{"a":{"check_limits":true}}}"#).expect("old");
        assert!(says(&old, Some("a"), true, false));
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

        // Opt-in per habit: flags forbidden command, protected file and missing limits check.
        let enforced = Habits {
            check_limits: true,
            use_workers: true,
            enforce_check_limits: true,
            enforce_forbidden_commands: true,
            forbidden_commands: vec!["rm -rf".into()],
            enforce_protected_files: true,
            protected_files: vec![".env".into()],
        };
        assert!(enforced.any_enforced());
        let violations = check_turn_habits(&enforced, &events, false);
        assert_eq!(violations.len(), 3);
        assert!(
            violations
                .iter()
                .any(|v| v.kind == "forbidden_command:rm -rf")
        );
        assert!(violations.iter().any(|v| v.kind == "protected_file:.env"));
        assert!(violations.iter().any(|v| v.kind == "check_limits"));

        // When the quota check is present, it is not flagged.
        let ok_events = vec![
            tool_event(2, "noyce_quota_status", "{}"),
            tool_event(2, "Read", "README.md"),
            tool_event(2, "Bash", "gh pr create --title ok"),
        ];
        assert!(check_turn_habits(&enforced, &ok_events, false).is_empty());

        // Session-level limits check suppresses check_limits on later turns.
        let later_turn = vec![
            tool_event(3, "Read", "a.rs"),
            tool_event(3, "Read", "b.rs"),
            tool_event(3, "Read", "c.rs"),
        ];
        assert!(check_turn_habits(&enforced, &later_turn, true).is_empty());
    }

    #[test]
    fn false_positives_are_rejected_for_tools_commands_and_paths() {
        let enforced = Habits {
            enforce_forbidden_commands: true,
            forbidden_commands: vec!["rm -rf".into(), "git push --force".into()],
            enforce_protected_files: true,
            protected_files: vec![".env".into(), "secrets/*.json".into()],
            ..Habits::default()
        };

        let mut none_tool = tool_event(1, "Bash", "rm -rf /tmp/demo");
        none_tool.tool_name = None;

        let events = vec![
            none_tool,
            tool_event(1, "create_command_doc", "rm -rf /tmp/demo"),
            tool_event(1, "shell_completion_helper", "git push --force"),
            tool_event(1, "Bash", r#"echo "rm -rf /tmp/demo""#),
            tool_event(
                1,
                "Bash",
                "git commit -m 'avoid rm -rf and git push --force'",
            ),
            tool_event(1, "Bash", "charm -rf /tmp/demo"),
            tool_event(1, "Bash", "git push --force-with-lease origin main"),
            tool_event(1, "gh_delete_branch", "src/.env"),
            tool_event(1, "create_issue", "src/.env"),
            tool_event(1, "remove_label", "src/.env"),
            tool_event(1, "Edit", "src/.environment/config.json"),
            tool_event(1, "Write", "foo.env.example"),
            tool_event(1, "Edit", ".env.local"),
            tool_event(1, "Edit", "secrets/key.txt"),
        ];
        let violations = check_turn_habits(&enforced, &events, false);
        assert!(
            violations.is_empty(),
            "expected no false positives, got: {violations:?}"
        );

        // True positives with globs and known agent tools still match.
        let real = vec![
            tool_event(2, "run_command", "rm -rf /tmp/demo"),
            tool_event(2, "write_to_file", "a/secrets/key.json"),
        ];
        let hits = check_turn_habits(&enforced, &real, false);
        assert_eq!(hits.len(), 2, "expected 2 hits, got: {hits:?}");
    }

    #[test]
    fn unknown_fields_in_habit_settings_are_ignored_for_forward_compatibility() {
        let json = r#"{
            "future_top_field": {"nested": [1, 2]},
            "defaults": {
                "check_limits": false,
                "enforce_forbidden_commands": true,
                "forbidden_commands": ["rm -rf"],
                "future_habit_flag": true
            },
            "projects": {
                "/work/a": {
                    "attach_proof": false,
                    "future_project_flag": "v2"
                }
            }
        }"#;
        let parsed: HabitSettings = serde_json::from_str(json).expect("forward-compatible parse");
        assert!(!parsed.defaults.check_limits);
        assert!(parsed.defaults.enforce_forbidden_commands);
        assert_eq!(parsed.defaults.forbidden_commands, vec!["rm -rf"]);
        assert!(parsed.projects.contains_key("/work/a"));
    }

    #[test]
    fn per_project_enforce_overrides_stay_scoped_to_project() {
        let mut settings = HabitSettings::default();
        assert!(!settings.defaults.any_enforced());
        settings.projects.insert(
            "/work/strict".into(),
            Habits {
                enforce_forbidden_commands: true,
                forbidden_commands: vec!["rm -rf".into()],
                ..Habits::default()
            },
        );
        let events = vec![tool_event(1, "Bash", "rm -rf /tmp/demo")];
        assert!(check_turn_habits(&settings.effective(None), &events, false).is_empty());
        assert!(
            check_turn_habits(&settings.effective(Some("/work/other")), &events, false).is_empty()
        );
        let strict_hits =
            check_turn_habits(&settings.effective(Some("/work/strict")), &events, false);
        assert_eq!(strict_hits.len(), 1);
        assert_eq!(strict_hits[0].kind, "forbidden_command:rm -rf");
    }
}
