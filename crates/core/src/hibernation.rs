//! Pure session hibernation policy, state serialization, and resume command selection.
//!
//! No I/O or async here: daemon orchestration calls into these pure rules.

use crate::redact::redact_chat_content;
use serde::{Deserialize, Serialize};

/// Default idle timeout before auto-hibernation (30 minutes).
pub const DEFAULT_IDLE_MINUTES: u32 = 30;
/// Minimum allowed idle timeout (5 minutes).
pub const MIN_IDLE_MINUTES: u32 = 5;
/// Maximum allowed idle timeout (24 hours).
pub const MAX_IDLE_MINUTES: u32 = 1440;
/// Maximum persisted redacted scrollback size per hibernated session (64 KiB).
pub const MAX_SCROLLBACK_BYTES: usize = 64 * 1024;

/// User-configurable session hibernation settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HibernationSettings {
    /// Whether idle sessions are automatically hibernated.
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// Minutes of inactivity before an eligible session is hibernated.
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
}

const fn default_enabled() -> bool {
    true
}

const fn default_idle_minutes() -> u32 {
    DEFAULT_IDLE_MINUTES
}

impl Default for HibernationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            idle_minutes: DEFAULT_IDLE_MINUTES,
        }
    }
}

impl HibernationSettings {
    /// Clamps `idle_minutes` into `[MIN_IDLE_MINUTES, MAX_IDLE_MINUTES]`.
    #[must_use]
    pub const fn sanitized(self) -> Self {
        let clamped = if self.idle_minutes < MIN_IDLE_MINUTES {
            MIN_IDLE_MINUTES
        } else if self.idle_minutes > MAX_IDLE_MINUTES {
            MAX_IDLE_MINUTES
        } else {
            self.idle_minutes
        };
        Self {
            enabled: self.enabled,
            idle_minutes: clamped,
        }
    }

    /// Idle threshold in seconds.
    #[must_use]
    pub const fn idle_threshold_seconds(self) -> u64 {
        (self.sanitized().idle_minutes as u64) * 60
    }
}

/// Snapshot of a session's activity used to evaluate idle hibernation eligibility.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HibernateCandidate {
    /// True if Noyce launched/manages this session's PTY process.
    pub is_managed: bool,
    /// True if the session is already hibernated.
    pub already_hibernated: bool,
    /// True if the agent is actively executing a turn.
    pub is_working: bool,
    /// True if the session has a pending approval request.
    pub waiting_for_approval: bool,
    /// True if the user has an unsent draft or queued prompt for this session.
    pub has_unsent_input: bool,
    /// Whether `idle_seconds` was measured from real activity. False when the session's
    /// activity could not be read at all, in which case nothing below may be trusted: a
    /// session whose record is missing looks idle, unapproved and empty no matter what it is
    /// doing, and its launch time is not an idle time.
    pub activity_known: bool,
    /// Elapsed seconds since the last activity in this session.
    pub idle_seconds: u64,
}

/// Reason a session was not hibernated by the idle policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// Auto-hibernation is turned off in Settings.
    Disabled,
    /// Session is already hibernated.
    AlreadyHibernated,
    /// External/observed session is read-only and never stopped by Noyce.
    NotManaged,
    /// How long the session has been idle could not be established, so it is left alone.
    ActivityUnknown,
    /// Agent is actively working on a turn.
    Working,
    /// Session is waiting for user approval.
    WaitingForApproval,
    /// Session has unsent input (draft or queued prompt).
    UnsentInput,
    /// Session has not been idle long enough.
    BelowIdleThreshold,
}

/// Outcome of evaluating a session against the idle hibernation policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HibernateDecision {
    /// Eligible to hibernate now.
    Hibernate,
    /// Must remain running for the given reason.
    Skip(SkipReason),
}

/// Evaluates whether an idle session may be hibernated.
///
/// Guarantees that working sessions, sessions waiting for approval, sessions with unsent input,
/// unmanaged sessions, sessions whose activity cannot be read, and already-hibernated sessions
/// are never hibernated.
#[must_use]
pub const fn evaluate_idle_policy(
    candidate: &HibernateCandidate,
    settings: &HibernationSettings,
) -> HibernateDecision {
    if !settings.enabled {
        return HibernateDecision::Skip(SkipReason::Disabled);
    }
    if candidate.already_hibernated {
        return HibernateDecision::Skip(SkipReason::AlreadyHibernated);
    }
    if !candidate.is_managed {
        return HibernateDecision::Skip(SkipReason::NotManaged);
    }
    if !candidate.activity_known {
        return HibernateDecision::Skip(SkipReason::ActivityUnknown);
    }
    if candidate.is_working {
        return HibernateDecision::Skip(SkipReason::Working);
    }
    if candidate.waiting_for_approval {
        return HibernateDecision::Skip(SkipReason::WaitingForApproval);
    }
    if candidate.has_unsent_input {
        return HibernateDecision::Skip(SkipReason::UnsentInput);
    }
    if candidate.idle_seconds < settings.idle_threshold_seconds() {
        return HibernateDecision::Skip(SkipReason::BelowIdleThreshold);
    }
    HibernateDecision::Hibernate
}

/// Planned command to wake a hibernated session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumePlan {
    /// Executable name to launch.
    pub executable: String,
    /// CLI arguments (never includes permission-escalation flags).
    pub arguments: Vec<String>,
    /// True when the agent has no native resume support or no saved native session ID.
    pub fresh_start: bool,
    /// Plain-English notice shown to the user when `fresh_start` is true.
    pub notice: Option<String>,
}

/// Strips a composite `"<agent>:<id>"` prefix if present and validates safety for CLI argv.
#[must_use]
pub fn clean_native_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    let id = trimmed
        .split_once(':')
        .map_or(trimmed, |(_, suffix)| suffix);
    if id.is_empty()
        || id.starts_with('-')
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return None;
    }
    Some(id)
}

/// Selects the resume command for waking a hibernated session.
///
/// Uses each supported agent's native resume flag (`claude --resume`, `codex resume`,
/// `agy --conversation ... --mode plan`) when a valid native session ID is present.
/// Generic agents or sessions without a native ID start fresh and return an explicit notice.
#[must_use]
pub fn select_resume_plan(agent: &str, native_id: Option<&str>, model: Option<&str>) -> ResumePlan {
    let valid_id = native_id.and_then(clean_native_id);
    // `@default` is the catalog's provider-default entry, never a CLI model id.
    let safe_model = model.filter(|m| !m.is_empty() && !m.starts_with('-') && *m != "@default");

    match agent {
        "claude" | "claude-code" => {
            if let Some(id) = valid_id {
                ResumePlan {
                    executable: "claude".to_owned(),
                    arguments: vec!["--resume".to_owned(), id.to_owned()],
                    fresh_start: false,
                    notice: None,
                }
            } else {
                let mut args = Vec::new();
                if let Some(m) = safe_model {
                    args.extend(["--model".to_owned(), m.to_owned()]);
                }
                ResumePlan {
                    executable: "claude".to_owned(),
                    arguments: args,
                    fresh_start: true,
                    notice: Some(
                        "Started a fresh Claude Code session because no native session ID was recorded before hibernation."
                            .to_owned(),
                    ),
                }
            }
        }
        "codex" => {
            if let Some(id) = valid_id {
                ResumePlan {
                    executable: "codex".to_owned(),
                    arguments: vec!["resume".to_owned(), id.to_owned()],
                    fresh_start: false,
                    notice: None,
                }
            } else {
                let mut args = Vec::new();
                if let Some(m) = safe_model {
                    args.extend(["--model".to_owned(), m.to_owned()]);
                }
                ResumePlan {
                    executable: "codex".to_owned(),
                    arguments: args,
                    fresh_start: true,
                    notice: Some(
                        "Started a fresh Codex session because no native session ID was recorded before hibernation."
                            .to_owned(),
                    ),
                }
            }
        }
        "antigravity" | "agy" => {
            if let Some(id) = valid_id {
                ResumePlan {
                    executable: "agy".to_owned(),
                    arguments: vec![
                        "--conversation".to_owned(),
                        id.to_owned(),
                        "--mode".to_owned(),
                        "plan".to_owned(),
                    ],
                    fresh_start: false,
                    notice: None,
                }
            } else {
                let mut args = Vec::new();
                if let Some(m) = safe_model {
                    args.extend(["--model".to_owned(), m.to_owned()]);
                }
                ResumePlan {
                    executable: "agy".to_owned(),
                    arguments: args,
                    fresh_start: true,
                    notice: Some(
                        "Started a fresh Antigravity session because no native conversation ID was recorded before hibernation."
                            .to_owned(),
                    ),
                }
            }
        }
        other => {
            let executable = other
                .strip_prefix("generic-cli:")
                .unwrap_or(other)
                .to_owned();
            ResumePlan {
                executable,
                arguments: Vec::new(),
                fresh_start: true,
                notice: Some(format!(
                    "Started a fresh {other} session because this agent does not support native resume."
                )),
            }
        }
    }
}

/// Persisted snapshot of a hibernated session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HibernatedSessionState {
    /// Canonical session / conversation identifier.
    pub session_id: String,
    /// Agent slug (`claude-code`, `codex`, `antigravity`, etc.).
    pub agent: String,
    /// Workspace directory path.
    pub repo_path: String,
    /// Model identifier, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Native agent session identifier for resume, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    /// RFC3339 UTC timestamp when hibernated.
    pub hibernated_at: String,
    /// Redacted terminal scrollback captured before stopping the process.
    #[serde(default)]
    pub scrollback: String,
    /// Resident memory freed when the process stopped, if measurable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freed_memory_bytes: Option<u64>,
    /// True when triggered manually by the user; false when triggered by idle policy.
    #[serde(default)]
    pub manual: bool,
    /// Whether the agent was in plan mode when it stopped, when its host could say. Waking
    /// reopens it the same way instead of always in plan mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub planning: Option<bool>,
    /// The mode a terminal Antigravity chat showed when it stopped (`auto`, `plan`,
    /// `accept-edits` or `normal`). Waking reopens it in that mode when the agent has a flag for
    /// it; otherwise it reopens in plan mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_mode: Option<String>,
}

/// Redacts secrets from scrollback and caps it to [`MAX_SCROLLBACK_BYTES`], keeping the tail.
#[must_use]
pub fn prepare_scrollback(raw: &str) -> String {
    let redacted = redact_chat_content(raw);
    if redacted.len() <= MAX_SCROLLBACK_BYTES {
        return redacted;
    }
    let mut start = redacted.len() - MAX_SCROLLBACK_BYTES;
    while start < redacted.len() && !redacted.is_char_boundary(start) {
        start += 1;
    }
    redacted[start..].to_owned()
}

/// Encodes hibernated session state to JSON.
///
/// # Errors
/// Returns a serialization error if JSON encoding fails.
pub fn encode_state(state: &HibernatedSessionState) -> Result<String, serde_json::Error> {
    serde_json::to_string(state)
}

/// Decodes hibernated session state from JSON.
///
/// # Errors
/// Returns a deserialization error if the JSON is malformed.
pub fn decode_state(raw: &str) -> Result<HibernatedSessionState, serde_json::Error> {
    serde_json::from_str(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle_candidate(idle_seconds: u64) -> HibernateCandidate {
        HibernateCandidate {
            is_managed: true,
            activity_known: true,
            already_hibernated: false,
            is_working: false,
            waiting_for_approval: false,
            has_unsent_input: false,
            idle_seconds,
        }
    }

    /// A session Noyce hosts but cannot read the activity of must be left alone. Measuring it
    /// from its launch time instead stopped healthy chats exactly `idle_minutes` after they
    /// started, however busy they were, and took their tools config and approval hook with
    /// them: the chat left the app while the agent kept running in its terminal.
    #[test]
    fn a_session_whose_activity_cannot_be_read_is_never_hibernated() {
        let settings = HibernationSettings::default();
        let mut unknown = idle_candidate(settings.idle_threshold_seconds() * 10);
        unknown.activity_known = false;
        assert_eq!(
            evaluate_idle_policy(&unknown, &settings),
            HibernateDecision::Skip(SkipReason::ActivityUnknown)
        );
        // Unknown activity also makes "not working" and "no unsent input" meaningless, so it
        // is checked before them rather than after.
        unknown.is_working = false;
        unknown.has_unsent_input = false;
        unknown.waiting_for_approval = false;
        assert_eq!(
            evaluate_idle_policy(&unknown, &settings),
            HibernateDecision::Skip(SkipReason::ActivityUnknown)
        );
        unknown.activity_known = true;
        assert_eq!(
            evaluate_idle_policy(&unknown, &settings),
            HibernateDecision::Hibernate
        );
    }

    #[test]
    fn default_settings_are_enabled_at_30_minutes_and_sanitized() {
        let defaults = HibernationSettings::default();
        assert!(defaults.enabled);
        assert_eq!(defaults.idle_minutes, 30);
        assert_eq!(defaults.idle_threshold_seconds(), 1800);

        let too_low = HibernationSettings {
            enabled: true,
            idle_minutes: 1,
        }
        .sanitized();
        assert_eq!(too_low.idle_minutes, MIN_IDLE_MINUTES);

        let too_high = HibernationSettings {
            enabled: true,
            idle_minutes: 9999,
        }
        .sanitized();
        assert_eq!(too_high.idle_minutes, MAX_IDLE_MINUTES);
    }

    #[test]
    fn idle_policy_never_hibernates_working_approval_or_unsent_input() {
        let settings = HibernationSettings::default();

        let mut working = idle_candidate(3600);
        working.is_working = true;
        assert_eq!(
            evaluate_idle_policy(&working, &settings),
            HibernateDecision::Skip(SkipReason::Working)
        );

        let mut approval = idle_candidate(3600);
        approval.waiting_for_approval = true;
        assert_eq!(
            evaluate_idle_policy(&approval, &settings),
            HibernateDecision::Skip(SkipReason::WaitingForApproval)
        );

        let mut unsent = idle_candidate(3600);
        unsent.has_unsent_input = true;
        assert_eq!(
            evaluate_idle_policy(&unsent, &settings),
            HibernateDecision::Skip(SkipReason::UnsentInput)
        );
    }

    #[test]
    fn idle_policy_skips_disabled_unmanaged_already_hibernated_and_below_threshold() {
        let disabled = HibernationSettings {
            enabled: false,
            idle_minutes: 30,
        };
        assert_eq!(
            evaluate_idle_policy(&idle_candidate(3600), &disabled),
            HibernateDecision::Skip(SkipReason::Disabled)
        );

        let settings = HibernationSettings::default();
        let mut unmanaged = idle_candidate(3600);
        unmanaged.is_managed = false;
        assert_eq!(
            evaluate_idle_policy(&unmanaged, &settings),
            HibernateDecision::Skip(SkipReason::NotManaged)
        );

        let mut already = idle_candidate(3600);
        already.already_hibernated = true;
        assert_eq!(
            evaluate_idle_policy(&already, &settings),
            HibernateDecision::Skip(SkipReason::AlreadyHibernated)
        );

        assert_eq!(
            evaluate_idle_policy(&idle_candidate(1799), &settings),
            HibernateDecision::Skip(SkipReason::BelowIdleThreshold)
        );

        assert_eq!(
            evaluate_idle_policy(&idle_candidate(1800), &settings),
            HibernateDecision::Hibernate
        );
    }

    #[test]
    fn resume_command_selection_uses_native_commands_without_permission_escalation() {
        let claude = select_resume_plan("claude-code", Some("claude-code:sess_123"), None);
        assert_eq!(claude.executable, "claude");
        assert_eq!(claude.arguments, vec!["--resume", "sess_123"]);
        assert!(!claude.fresh_start);
        assert!(claude.notice.is_none());

        let codex = select_resume_plan("codex", Some("codex:thread-456"), None);
        assert_eq!(codex.executable, "codex");
        assert_eq!(codex.arguments, vec!["resume", "thread-456"]);
        assert!(!codex.fresh_start);
        assert!(codex.notice.is_none());

        let agy = select_resume_plan("antigravity", Some("conv_789"), None);
        assert_eq!(agy.executable, "agy");
        assert_eq!(
            agy.arguments,
            vec!["--conversation", "conv_789", "--mode", "plan"]
        );
        assert!(!agy.fresh_start);
        assert!(agy.notice.is_none());
    }

    #[test]
    fn resume_command_selection_starts_fresh_with_notice_for_generic_or_missing_id() {
        let generic = select_resume_plan("generic-cli:aider", Some("abc"), None);
        assert_eq!(generic.executable, "aider");
        assert!(generic.arguments.is_empty());
        assert!(generic.fresh_start);
        assert!(
            generic
                .notice
                .as_deref()
                .is_some_and(|n| n.contains("does not support native resume"))
        );

        let no_id = select_resume_plan("claude-code", None, Some("claude-sonnet-4-5"));
        assert_eq!(no_id.executable, "claude");
        assert_eq!(no_id.arguments, vec!["--model", "claude-sonnet-4-5"]);
        for agent in ["claude-code", "codex", "antigravity"] {
            let default = select_resume_plan(agent, None, Some("@default"));
            assert!(
                !default
                    .arguments
                    .iter()
                    .any(|a| a == "--model" || a == "@default")
            );
        }
        assert!(no_id.fresh_start);
        assert!(no_id.notice.is_some());

        let unsafe_id = select_resume_plan("codex", Some("--yolo"), None);
        assert!(unsafe_id.fresh_start);
        assert!(!unsafe_id.arguments.iter().any(|a| a.contains("yolo")));
    }

    #[test]
    fn state_save_restore_redacts_and_caps_scrollback() {
        let raw_with_secret = "output before sk-ant-api03-secretvalue12345678901234567890 end";
        let prepared = prepare_scrollback(raw_with_secret);
        assert!(!prepared.contains("secretvalue12345678901234567890"));

        let oversized = "a ".repeat((MAX_SCROLLBACK_BYTES + 1024) / 2);
        let capped = prepare_scrollback(&oversized);
        assert_eq!(capped.len(), MAX_SCROLLBACK_BYTES);

        let state = HibernatedSessionState {
            session_id: "claude-1".to_owned(),
            agent: "claude-code".to_owned(),
            repo_path: "/repo".to_owned(),
            model: Some("claude-sonnet-4-5".to_owned()),
            native_id: Some("claude-code:abc".to_owned()),
            hibernated_at: "2026-12-03T00:00:00Z".to_owned(),
            scrollback: prepared,
            freed_memory_bytes: Some(128 * 1024 * 1024),
            manual: true,
            planning: Some(false),
            agent_mode: None,
        };
        let encoded = encode_state(&state).expect("encode");
        let decoded = decode_state(&encoded).expect("decode");
        assert_eq!(decoded, state);
    }
}
