//! Explicit background-job observations; never inferred from turn lifecycle events.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// A log-backed background job. Missing lifecycle evidence remains unknown.
#[derive(Debug, Clone, Serialize)]
pub struct BackgroundTask {
    /// Agent-supplied job identifier, sanitized before sending.
    pub id: String,
    /// Short redacted description, never job output.
    pub label: String,
    /// Observed running, completed, failed, stopped or unknown state.
    pub state: String,
    /// First explicit launch timestamp, when present.
    pub started_at: Option<String>,
    /// Latest explicit lifecycle timestamp.
    pub updated_at: Option<String>,
    /// Seconds between observed timestamps, not proof of CPU activity.
    pub elapsed_seconds: Option<i64>,
    /// Trust of elapsed time; unknown without both timestamps.
    pub trust: &'static str,
}

/// Projects explicit agent job records without retaining tool output.
#[derive(Default)]
pub struct TaskMonitor {
    jobs: BTreeMap<String, BackgroundTask>,
}

fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.split_once(&format!("<{name}>"))?
        .1
        .split_once(&format!("</{name}>"))
        .map(|(value, _)| value.trim())
}

impl TaskMonitor {
    /// Accepts only known job lifecycle fields; turn events are deliberately ignored.
    pub fn observe(&mut self, agent: &str, row: &Value) {
        if agent != "claude-code" {
            return;
        }
        let timestamp = row
            .get("timestamp")
            .and_then(Value::as_str)
            .filter(|s| DateTime::parse_from_rfc3339(s).is_ok());
        if let Some(result) = row.get("toolUseResult")
            && result.get("isAsync").and_then(Value::as_bool) == Some(true)
            && let Some(id) = result.get("backgroundTaskId").and_then(Value::as_str)
        {
            self.record(
                id,
                result
                    .get("description")
                    .and_then(Value::as_str)
                    .unwrap_or("Background task"),
                "running",
                timestamp,
            );
        }
        // Only harness-delivered notifications count, never assistant text or arbitrary tool output.
        if row.get("type").and_then(Value::as_str) != Some("user")
            && row.get("type").and_then(Value::as_str) != Some("attachment")
        {
            return;
        }
        let content = row
            .pointer("/message/content")
            .and_then(Value::as_str)
            .or_else(|| row.pointer("/attachment/prompt").and_then(Value::as_str));
        if let Some(text) = content
            && text.trim_start().starts_with("<task-notification>")
            && let Some(id) = tag(text, "task-id")
        {
            let state = match tag(text, "status") {
                Some("completed") => "completed",
                Some("failed") => "failed",
                Some("killed" | "stopped") => "stopped",
                _ => "unknown",
            };
            self.record(
                id,
                tag(text, "summary").unwrap_or("Background task"),
                state,
                timestamp,
            );
        }
    }

    fn record(&mut self, id: &str, label: &str, state: &str, timestamp: Option<&str>) {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        {
            return;
        }
        if self.jobs.len() >= 256 && !self.jobs.contains_key(id) {
            return;
        }
        let task = self
            .jobs
            .entry(id.to_owned())
            .or_insert_with(|| BackgroundTask {
                id: id.to_owned(),
                label: String::new(),
                state: "unknown".into(),
                started_at: None,
                updated_at: None,
                elapsed_seconds: None,
                trust: "unknown",
            });
        // Terminal jobs are final: replayed launches or duplicate notices must not reset them.
        if matches!(task.state.as_str(), "completed" | "failed" | "stopped") {
            return;
        }
        task.label = crate::redact::redact_summary("", label);
        task.state = state.to_owned();
        if state == "running" && task.started_at.is_none() {
            task.started_at = timestamp.map(str::to_owned);
        }
        task.updated_at = timestamp.map(str::to_owned);
        task.elapsed_seconds = elapsed(task.started_at.as_deref(), timestamp);
        task.trust = if task.elapsed_seconds.is_some() {
            "exact"
        } else {
            "unknown"
        };
    }

    /// Current observations in stable job-id order, without applying a wall clock.
    #[must_use]
    pub fn tasks(&self) -> Vec<BackgroundTask> {
        self.jobs.values().cloned().collect()
    }

    /// Applies freshness to a snapshot. Silence never means success or a stuck process.
    #[must_use]
    pub fn at(&self, now: &str) -> Vec<BackgroundTask> {
        self.tasks()
            .into_iter()
            .filter_map(|mut task| {
                let age = elapsed(task.updated_at.as_deref(), Some(now))?;
                if age > 7 * 86400 {
                    return None;
                }
                if task.state == "running" {
                    if age > 86400 {
                        task.state = "unknown".into();
                    }
                    task.elapsed_seconds = elapsed(task.started_at.as_deref(), Some(now));
                    task.trust = if task.elapsed_seconds.is_some() {
                        "estimated"
                    } else {
                        "unknown"
                    };
                } else if age > 3600 {
                    return None;
                }
                Some(task)
            })
            .collect()
    }
}

fn elapsed(start: Option<&str>, end: Option<&str>) -> Option<i64> {
    let start = DateTime::parse_from_rfc3339(start?)
        .ok()?
        .with_timezone(&Utc);
    let end = DateTime::parse_from_rfc3339(end?).ok()?.with_timezone(&Utc);
    let seconds = end.signed_duration_since(start).num_seconds();
    (seconds >= 0).then_some(seconds)
}

impl BackgroundTask {
    /// Fresh terminal evidence eligible under existing completion/error preferences.
    #[must_use]
    pub fn notification(
        &self,
        settings: &crate::notifications::NotificationSettings,
        now: &str,
    ) -> Option<crate::notifications::NotificationEventKind> {
        use crate::notifications::NotificationEventKind as Kind;
        let updated = DateTime::parse_from_rfc3339(self.updated_at.as_deref()?).ok()?;
        let current = DateTime::parse_from_rfc3339(now).ok()?;
        let age = current.signed_duration_since(updated).num_seconds();
        if !(0..=120).contains(&age) {
            return None;
        }
        let kind = match self.state.as_str() {
            "completed" => Kind::BackgroundTaskFinished,
            "failed" => Kind::BackgroundTaskFailed,
            _ => return None,
        };
        settings.is_enabled(kind).then_some(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn explicit_jobs_finish_without_turn_events_creating_jobs() {
        let mut jobs = TaskMonitor::default();
        jobs.observe(
            "codex",
            &json!({"type":"event_msg","payload":{"type":"task_started"}}),
        );
        assert!(jobs.tasks().is_empty());
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-06T10:00:00Z","toolUseResult":{"isAsync":true,"backgroundTaskId":"job1","description":"Run checks"}}));
        assert_eq!(jobs.tasks()[0].state, "running");
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-06T10:01:00Z","type":"user","message":{"content":"<task-notification><task-id>job1</task-id><status>completed</status><summary>checks</summary><result>private output</result></task-notification>"}}));
        let task = &jobs.tasks()[0];
        assert_eq!(task.state, "completed");
        assert_eq!(task.started_at.as_deref(), Some("2026-12-06T10:00:00Z"));
        assert_eq!(task.elapsed_seconds, Some(60));
        assert!(
            !serde_json::to_string(task)
                .unwrap()
                .contains("private output")
        );
    }

    #[test]
    fn unknown_states_are_not_success_and_old_running_jobs_expire() {
        let mut jobs = TaskMonitor::default();
        jobs.observe("claude-code", &json!({"timestamp":"2026-12-01T10:00:00Z","toolUseResult":{"isAsync":true,"backgroundTaskId":"j","description":"TOKEN=secret"}}));
        let tasks = jobs.at("2026-12-06T10:00:00Z");
        assert_eq!(tasks[0].state, "unknown");
        assert!(!tasks[0].label.contains("secret"));
        jobs.observe("claude-code", &json!({"type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>surprise</status></task-notification>"}}));
        assert_eq!(jobs.tasks()[0].state, "unknown");
    }
}

#[cfg(test)]
mod notification_tests {
    use super::*;
    use crate::notifications::NotificationSettings;
    #[test]
    fn only_fresh_terminal_jobs_notify_and_preferences_apply() {
        let mut monitor = TaskMonitor::default();
        monitor.observe("claude-code", &serde_json::json!({"timestamp":"2026-12-06T10:00:00Z","type":"user","message":{"content":"<task-notification><task-id>j</task-id><status>failed</status></task-notification>"}}));
        let task = &monitor.tasks()[0];
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-06T10:01:00Z")
                .is_some()
        );
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-06T11:00:00Z")
                .is_none()
        );
        assert!(
            task.notification(&NotificationSettings::default(), "2026-12-05T10:01:00Z")
                .is_none()
        );
        let settings = NotificationSettings {
            needs_attention: false,
            ..NotificationSettings::default()
        };
        assert!(
            task.notification(&settings, "2026-12-06T10:01:00Z")
                .is_none()
        );
    }
}
