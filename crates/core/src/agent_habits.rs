//! Agent-independent instructions selected by the user. These are requests, not enforcement.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Local preference key; never written into an agent or project configuration.
pub const PREF_KEY: &str = "agent_habits";

/// The instructions requested for every agent, independent of its provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Habits {
    /// Ask the agent to check provider limits before long work.
    pub check_limits: bool,
    /// Ask the agent to attach evidence before opening a pull request.
    pub attach_proof: bool,
}

impl Default for Habits {
    fn default() -> Self {
        Self {
            check_limits: true,
            attach_proof: true,
        }
    }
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
            .copied()
            .unwrap_or(self.defaults)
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
}
