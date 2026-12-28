//! Pure notification decision engine and payload redaction (`SPEC §3.14.3`).
//!
//! Decides when to notify for the four Needs-you / lifecycle events, applies
//! deduplication, 5-minute per-(session, event) rate limiting, burst grouping,
//! and strict payload redaction (only session title, agent, and event; never chat).

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, NaiveTime, Utc};
use serde::{Deserialize, Serialize};

use crate::presence::{SessionPresence, classify_presence};
use crate::quota::{QuotaState, quota_pace, quota_state, reset_passed};

/// Warn this many minutes before a quota is projected to run out (SPEC 3.9).
pub const RUN_OUT_WARNING_MINUTES: i64 = 30;
use crate::redact::redact_chat_content;
use crate::{AgentId, QuotaSnapshot, QuotaWindow, Session, SessionState, TrustLevel};

/// Minimum seconds between two notifications for the same `(subject, event)`.
pub const RATE_LIMIT_WINDOW_SECS: i64 = 300;
/// Maximum character length of a redacted session title in notifications.
pub const MAX_TITLE_CHARS: usize = 64;
/// Longest text of a notification: what a phone shows when it is opened up.
pub const MAX_BODY_CHARS: usize = 240;
/// Stands in for a chat without a title.
const UNTITLED: &str = "Untitled session";
/// Seconds a session must remain `Idle` after busy work before triggering turn-finished.
const TURN_SETTLE_SECS: i64 = 8;
/// Maximum age of an observation on first transition before suppressing stale startup alerts.
const MAX_FRESH_EVENT_SECS: i64 = 300;
/// Cap in-memory dedup history size to keep daemon memory bounded.
const MAX_DEDUP_IDS: usize = 2048;
/// Readings older than this cannot count as evidence that a quota window has reset.
const MAX_RESET_EVIDENCE_AGE_SECS: i64 = 6 * 3600;

/// Supported notification event types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotificationEventKind {
    /// Agent is waiting on user approval or permission.
    ApprovalWaiting,
    /// Agent completed a turn lasting longer than the configured threshold.
    TurnFinished,
    /// An explicitly reported background job completed.
    BackgroundTaskFinished,
    /// An explicitly reported background job failed.
    BackgroundTaskFailed,
    /// Provider quota entered the `Low` state (`< 20%` remaining).
    LimitLow,
    /// Provider quota reset (`reset_passed` followed by a fresh reading).
    LimitReset,
    /// At the current pace a provider quota runs out within [`RUN_OUT_WARNING_MINUTES`], before it
    /// resets.
    LimitRunningOut,
    /// A working or waiting session's process exited or the session ended.
    SessionStopped,
    /// A session hit an error that needs the user.
    NeedsAttention,
    /// An orchestration or session budget is nearing its limit.
    BudgetWarning,
    /// An orchestration or session budget reached its limit.
    BudgetExceeded,
}

impl NotificationEventKind {
    /// Stable identifier used in API payloads and settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ApprovalWaiting => "approval_waiting",
            Self::TurnFinished => "turn_finished",
            Self::BackgroundTaskFinished => "background_task_finished",
            Self::BackgroundTaskFailed => "background_task_failed",
            Self::LimitLow => "limit_low",
            Self::LimitReset => "limit_reset",
            Self::LimitRunningOut => "limit_running_out",
            Self::SessionStopped => "session_stopped",
            Self::NeedsAttention => "needs_attention",
            Self::BudgetWarning => "budget_warning",
            Self::BudgetExceeded => "budget_exceeded",
        }
    }

    /// Short plain-text event label without emojis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ApprovalWaiting => "Needs approval",
            Self::TurnFinished => "Turn finished",
            Self::BackgroundTaskFinished => "Background task finished",
            Self::BackgroundTaskFailed => "Background task failed",
            Self::LimitLow => "Limit low",
            Self::LimitReset => "Limit reset",
            Self::LimitRunningOut => "Runs out soon",
            Self::SessionStopped => "Agent stopped",
            Self::NeedsAttention => "Needs attention",
            Self::BudgetWarning => "Budget warning",
            Self::BudgetExceeded => "Budget limit reached",
        }
    }
}

/// Persisted notification preferences (`SPEC §3.14.3`, `§3.16`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationSettings {
    /// Notify when a session needs user approval.
    pub approval_waiting: bool,
    /// Notify when a turn finishes after more than `turn_finished_min_minutes`.
    pub turn_finished: bool,
    /// Minimum turn duration (minutes, strictly exceeded) before notifying.
    pub turn_finished_min_minutes: u32,
    /// Notify when a provider quota window enters `QuotaState::Low`.
    pub limit_low: bool,
    /// Notify when a provider quota window passes reset and receives a fresh reading.
    pub limit_reset: bool,
    /// Notify when a provider quota runs out soon at the current pace.
    pub limit_running_out: bool,
    /// Notify when a background task an agent started is done.
    pub background_finished: bool,
    /// Notify when a background task an agent started failed.
    pub background_failed: bool,
    /// Say what the agent said or asks in the notification, not only that it did.
    pub preview: bool,
    /// Notify when a session stops.
    pub session_stopped: bool,
    /// Notify when a session reports an error.
    pub needs_attention: bool,
    /// Notify when an orchestration or session budget nears or hits its limit.
    pub budget_alert: bool,
    /// Restrict conversation alerts to Noyce-managed conversations; quota alerts stay separate.
    pub managed_only: bool,
    /// Notify when Jake writes and the person is not looking.
    pub jake: bool,
    /// Start and end of the hours in which only the person's own reminders are shown.
    pub quiet: Option<(NaiveTime, NaiveTime)>,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            approval_waiting: true,
            turn_finished: true,
            turn_finished_min_minutes: 2,
            limit_low: true,
            limit_reset: true,
            limit_running_out: true,
            background_finished: true,
            background_failed: true,
            preview: true,
            session_stopped: true,
            needs_attention: true,
            budget_alert: true,
            managed_only: false,
            jake: true,
            quiet: None,
        }
    }
}

impl NotificationSettings {
    /// Whether `now`, on the person's clock, is in their quiet hours. They can go past midnight.
    #[must_use]
    pub fn is_quiet(&self, now: NaiveTime) -> bool {
        self.quiet.is_some_and(|(from, to)| {
            if from <= to {
                from <= now && now < to
            } else {
                now >= from || now < to
            }
        })
    }

    /// Returns whether notifications for `kind` are enabled.
    #[must_use]
    pub const fn is_enabled(&self, kind: NotificationEventKind) -> bool {
        match kind {
            NotificationEventKind::ApprovalWaiting => self.approval_waiting,
            NotificationEventKind::TurnFinished => self.turn_finished,
            NotificationEventKind::BackgroundTaskFinished => self.background_finished,
            NotificationEventKind::BackgroundTaskFailed => self.background_failed,
            NotificationEventKind::LimitLow => self.limit_low,
            NotificationEventKind::LimitRunningOut => self.limit_running_out,
            NotificationEventKind::LimitReset => self.limit_reset,
            NotificationEventKind::SessionStopped => self.session_stopped,
            NotificationEventKind::NeedsAttention => self.needs_attention,
            NotificationEventKind::BudgetWarning | NotificationEventKind::BudgetExceeded => {
                self.budget_alert
            }
        }
    }

    /// Clamps user-editable numeric settings to safe bounds.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.turn_finished_min_minutes = self.turn_finished_min_minutes.min(1440);
        self
    }
}

/// Strictly redacted notification payload containing zero chat content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactedNotificationPayload {
    /// Triggered event kind.
    pub event: NotificationEventKind,
    /// Human-readable agent or provider name.
    pub agent: String,
    /// Redacted session title (or short quota window label; empty if unavailable).
    pub session_title: String,
}

/// A single notification decision emitted by [`NotificationEngine`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationDecision {
    /// Stable deduplication key for storage/push idempotency.
    pub dedup_id: String,
    /// Session or conversation ID (`""` for provider-level quota events).
    pub conversation_id: String,
    /// Redacted payload (`event`, `agent`, `session_title`).
    pub payload: RedactedNotificationPayload,
    /// What is known about a limit, in words.
    pub detail: Option<String>,
}

/// What one evaluation tick found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationBatch {
    /// Individual decisions included in this tick (1 or more).
    pub decisions: Vec<NotificationDecision>,
}

/// Returns human-readable provider/agent name without emojis.
#[must_use]
pub fn agent_display_name(raw: &str) -> String {
    let id = raw.trim().to_ascii_lowercase();
    if let Some(name) = crate::capabilities::display_name(&id) {
        return name.to_owned();
    }
    match id.as_str() {
        "anthropic" => "Claude Code".to_owned(),
        "openai" => "Codex".to_owned(),
        "" | "acp" => "Agent".to_owned(),
        other => sanitize_plain_text(other, 32),
    }
}

const fn agent_id_display(agent: AgentId) -> &'static str {
    match agent {
        AgentId::ClaudeCode => "Claude Code",
        AgentId::Codex => "Codex",
        AgentId::Antigravity => "Antigravity",
        AgentId::OpenCode => "OpenCode",
        AgentId::GenericCli => "Generic CLI",
        AgentId::Acp => "Agent",
    }
}

/// A limit by the words people use: `weekly limit`, or `weekly limit for Gemini` when the provider
/// has one for each group of models.
fn quota_label(quota: &QuotaSnapshot) -> String {
    let window = match quota.window {
        QuotaWindow::FiveHour => "5-hour limit",
        QuotaWindow::Weekly => "weekly limit",
        QuotaWindow::Monthly => "monthly limit",
    };
    // Other ids are the provider's own code names.
    match quota.limit_id.to_ascii_lowercase().strip_suffix(" models") {
        Some(group) => format!("{window} for {}", &quota.limit_id[..group.len()]),
        None => window.to_owned(),
    }
}

/// What one notification shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    /// The chat or limit it is about, or who writes.
    pub title: String,
    /// What happened, or what was said.
    pub body: String,
}

/// The start of what somebody wrote, on one line and without Markdown, cut after a whole word.
#[must_use]
pub fn excerpt(text: &str) -> String {
    let mut code = false;
    let mut words = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("```") {
            code = !code;
        } else if !code {
            let line = line.trim_start_matches(['#', '>', '-', '*', ' ']);
            words.extend(line.split_whitespace());
        }
    }
    let line = redact_chat_content(&words.join(" "))
        .replace("**", "")
        .replace('`', "");
    let line: String = line.chars().filter(|it| !it.is_control()).collect();
    if line.chars().count() <= MAX_BODY_CHARS {
        return line;
    }
    let cut: String = line.chars().take(MAX_BODY_CHARS - 1).collect();
    let whole = cut.rsplit_once(' ').map_or(cut.as_str(), |it| it.0);
    format!("{}\u{2026}", whole.trim_end_matches([',', ';', ':', ' ']))
}

/// The words of one notification. `said` is what the agent wrote last or asks for.
#[must_use]
pub fn notice(payload: &RedactedNotificationPayload, said: Option<&str>) -> Notice {
    use NotificationEventKind as Kind;
    let (agent, about) = (&payload.agent, &payload.session_title);
    let said = said.map(excerpt).filter(|it| !it.is_empty());
    let named = !about.is_empty() && about != UNTITLED;
    let limit = |what: &str, body: &str| Notice {
        title: format!("{agent}\u{2019}s {about} {what}"),
        body: said.clone().unwrap_or_else(|| body.to_owned()),
    };
    let what = match payload.event {
        Kind::LimitReset => return limit("has reset", "You can use it again."),
        Kind::LimitLow => return limit("is running low", "Open Noyce to see what is left."),
        Kind::LimitRunningOut => {
            return limit(
                "runs out soon",
                "You can go on with another agent in Noyce.",
            );
        }
        Kind::ApprovalWaiting => match said {
            Some(asks) if asks.ends_with('?') => format!("{agent} asks: {asks}"),
            Some(asks) => format!("{agent} needs your approval: {asks}"),
            None => format!("{agent} needs your approval."),
        },
        Kind::TurnFinished => said.unwrap_or_else(|| format!("{agent} is done.")),
        Kind::BackgroundTaskFinished => "A background job is done.".to_owned(),
        Kind::BackgroundTaskFailed => "A background job failed.".to_owned(),
        Kind::SessionStopped => format!("{agent} stopped before it was done."),
        Kind::NeedsAttention => format!("{agent} ran into a problem."),
        Kind::BudgetWarning => "Its budget is nearly used up.".to_owned(),
        Kind::BudgetExceeded => "Its budget is used up.".to_owned(),
    };
    Notice {
        title: if named { about } else { agent }.clone(),
        body: what,
    }
}

/// Several at once as one, so a burst does not fill the screen.
#[must_use]
pub fn together(notices: &[Notice]) -> Notice {
    let titles: Vec<&str> = notices.iter().map(|it| it.title.as_str()).collect();
    Notice {
        title: format!("{} things in Noyce", notices.len()),
        body: excerpt(&titles.join(", ")),
    }
}

fn sanitize_plain_text(raw: &str, max_chars: usize) -> String {
    let redacted = redact_chat_content(raw);
    let cleaned: String = redacted
        .chars()
        .map(|ch| {
            if ch.is_control() {
                ' '
            } else if ch.is_ascii() || ch.is_alphanumeric() || is_punctuation(ch) {
                ch
            } else {
                ' '
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate_chars(&collapsed, max_chars)
}

/// Quotes, dashes and dots outside ASCII, which are no emojis.
const fn is_punctuation(ch: char) -> bool {
    matches!(ch, '\u{2010}'..='\u{2027}' | '\u{a1}'..='\u{bf}')
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let keep = max_chars.saturating_sub(3);
    let prefix: String = text.chars().take(keep).collect();
    format!("{}...", prefix.trim_end())
}

/// Redacts a session title for notification delivery (`<= 64` chars, single line, no secrets/emojis).
#[must_use]
pub fn redact_notification_title(raw: Option<&str>) -> String {
    let cleaned = crate::chat_title::clean_title(raw)
        .map(|value| sanitize_plain_text(&value, MAX_TITLE_CHARS))
        .unwrap_or_default();
    if cleaned.is_empty() {
        UNTITLED.to_owned()
    } else {
        cleaned
    }
}

#[derive(Debug, Clone)]
struct SessionWatchState {
    last_state: SessionState,
    busy_since: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QuotaWatchState {
    saw_reset_passed: bool,
    last_resets_at: Option<DateTime<Utc>>,
    last_observed_at: DateTime<Utc>,
    last_low_cycle: Option<String>,
    /// Reset time of the window already warned about running out; older checkpoints lack it.
    #[serde(default)]
    warned_run_out: Option<DateTime<Utc>>,
}

/// Pure stateful notification coordinator.
#[derive(Debug, Default, Clone)]
pub struct NotificationEngine {
    sessions: HashMap<String, SessionWatchState>,
    quotas: HashMap<String, QuotaWatchState>,
    last_sent: HashMap<(String, NotificationEventKind), DateTime<Utc>>,
    seen_dedup_ids: HashSet<String>,
}

impl NotificationEngine {
    /// Creates an empty notification engine.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Metadata-only quota warning state for preserving warning episodes across daemon restarts.
    #[must_use]
    pub fn quota_checkpoint(&self) -> serde_json::Value {
        serde_json::to_value(&self.quotas).unwrap_or_default()
    }

    /// Restores quota warning metadata; malformed checkpoints leave the engine empty.
    pub fn restore_quota_checkpoint(&mut self, value: serde_json::Value) {
        self.quotas = serde_json::from_value(value).unwrap_or_default();
    }

    /// Evaluates active sessions and latest quota snapshots at `now`.
    ///
    /// Returns one [`NotificationBatch`] when at least one non-duplicate,
    /// non-rate-limited event qualifies; bursts in the same tick are grouped.
    pub fn evaluate(
        &mut self,
        sessions: &[Session],
        quotas: &[QuotaSnapshot],
        settings: &NotificationSettings,
        now: DateTime<Utc>,
    ) -> Option<NotificationBatch> {
        let mut decisions = Vec::new();
        self.evaluate_sessions(sessions, settings, now, &mut decisions);
        self.evaluate_quotas(quotas, settings, now, &mut decisions);
        build_batch(decisions)
    }

    /// Hook point for live approval events (e.g., `PermissionRequest` / phone approvals).
    ///
    /// External approval hooks can call this immediately before database polling catches up.
    /// Recording state here also deduplicates the subsequent `evaluate()` poll.
    pub fn record_approval_waiting_hint(
        &mut self,
        session: &Session,
        settings: &NotificationSettings,
        now: DateTime<Utc>,
    ) -> Option<NotificationBatch> {
        if session.parent_session_id.is_some() {
            return None;
        }
        let existing_busy = self.sessions.get(&session.id).and_then(|s| s.busy_since);
        self.sessions.insert(
            session.id.clone(),
            SessionWatchState {
                last_state: SessionState::AwaitingApproval,
                busy_since: existing_busy,
            },
        );
        if !settings.is_enabled(NotificationEventKind::ApprovalWaiting) {
            return None;
        }
        let dedup_id = format!(
            "approval:{}:{}",
            session.id,
            session.last_event_at.to_rfc3339()
        );
        let decision = self.try_accept_decision(
            &session.id,
            &session.id,
            dedup_id,
            RedactedNotificationPayload {
                event: NotificationEventKind::ApprovalWaiting,
                agent: agent_id_display(session.agent).to_owned(),
                session_title: redact_notification_title(session.title.as_deref()),
            },
            now,
        )?;
        build_batch(vec![decision])
    }

    fn evaluate_sessions(
        &mut self,
        sessions: &[Session],
        settings: &NotificationSettings,
        now: DateTime<Utc>,
        out: &mut Vec<NotificationDecision>,
    ) {
        let mut next_sessions = HashMap::with_capacity(sessions.len());
        let settle = Duration::seconds(TURN_SETTLE_SECS);
        let fresh = Duration::seconds(MAX_FRESH_EVENT_SECS);
        let min_turn = Duration::minutes(i64::from(settings.turn_finished_min_minutes.min(1440)));

        for session in sessions.iter().filter(|s| s.parent_session_id.is_none()) {
            let prev = self.sessions.get(&session.id).cloned();

            if matches!(session.state, SessionState::Thinking | SessionState::Tool) {
                let busy_since = prev
                    .as_ref()
                    .and_then(|p| p.busy_since)
                    .unwrap_or_else(|| session.last_event_at.min(now));
                next_sessions.insert(
                    session.id.clone(),
                    SessionWatchState {
                        last_state: session.state,
                        busy_since: Some(busy_since),
                    },
                );
                continue;
            }

            if session.state == SessionState::Idle {
                let was_busy = prev.as_ref().is_some_and(|p| {
                    matches!(p.last_state, SessionState::Thinking | SessionState::Tool)
                });
                if was_busy {
                    if now.signed_duration_since(session.last_event_at) < settle {
                        if let Some(p) = prev {
                            next_sessions.insert(session.id.clone(), p);
                        }
                        continue;
                    }
                    if let Some(busy_since) = prev.as_ref().and_then(|p| p.busy_since) {
                        let elapsed = if session.last_event_at >= busy_since {
                            session.last_event_at.signed_duration_since(busy_since)
                        } else {
                            now.signed_duration_since(busy_since)
                        };
                        if elapsed > min_turn
                            && settings.is_enabled(NotificationEventKind::TurnFinished)
                        {
                            let dedup_id = format!(
                                "completed:{}:{}",
                                session.id,
                                session.last_event_at.to_rfc3339()
                            );
                            if let Some(decision) = self.try_accept_decision(
                                &session.id,
                                &session.id,
                                dedup_id,
                                RedactedNotificationPayload {
                                    event: NotificationEventKind::TurnFinished,
                                    agent: agent_id_display(session.agent).to_owned(),
                                    session_title: redact_notification_title(
                                        session.title.as_deref(),
                                    ),
                                },
                                now,
                            ) {
                                out.push(decision);
                            }
                        }
                    }
                }
                next_sessions.insert(
                    session.id.clone(),
                    SessionWatchState {
                        last_state: SessionState::Idle,
                        busy_since: None,
                    },
                );
                continue;
            }

            // One notification per stop: only a session that was working or waiting reports its
            // exit. A turn that already finished (Idle) and then exits stays silent, so a turn end
            // and a process exit in the same moment never notify twice.
            let fresh_event = now.signed_duration_since(session.last_event_at) <= fresh;
            let prev_state = prev.as_ref().map(|p| p.last_state);
            let stop_kind = match session.state {
                SessionState::Ended
                    if matches!(
                        prev_state,
                        Some(
                            SessionState::Thinking
                                | SessionState::Tool
                                | SessionState::AwaitingApproval
                        )
                    ) =>
                {
                    Some((NotificationEventKind::SessionStopped, "stopped"))
                }
                SessionState::Error if prev_state.is_some_and(|p| p != SessionState::Error) => {
                    Some((NotificationEventKind::NeedsAttention, "error"))
                }
                _ => None,
            };
            if let Some((kind, label)) = stop_kind
                && fresh_event
                && settings.is_enabled(kind)
            {
                let dedup_id = format!(
                    "{label}:{}:{}",
                    session.id,
                    session.last_event_at.to_rfc3339()
                );
                if let Some(decision) = self.try_accept_decision(
                    &session.id,
                    &session.id,
                    dedup_id,
                    RedactedNotificationPayload {
                        event: kind,
                        agent: agent_id_display(session.agent).to_owned(),
                        session_title: redact_notification_title(session.title.as_deref()),
                    },
                    now,
                ) {
                    out.push(decision);
                }
            }

            let age_ms = now
                .signed_duration_since(session.last_event_at)
                .num_milliseconds();
            let presence = classify_presence(session.state.as_str(), Some(age_ms), false);
            if presence == SessionPresence::AwaitingApproval {
                let transitioned = prev
                    .as_ref()
                    .is_none_or(|p| p.last_state != SessionState::AwaitingApproval);
                if transitioned
                    && now.signed_duration_since(session.last_event_at) <= fresh
                    && settings.is_enabled(NotificationEventKind::ApprovalWaiting)
                {
                    let dedup_id = format!(
                        "approval:{}:{}",
                        session.id,
                        session.last_event_at.to_rfc3339()
                    );
                    if let Some(decision) = self.try_accept_decision(
                        &session.id,
                        &session.id,
                        dedup_id,
                        RedactedNotificationPayload {
                            event: NotificationEventKind::ApprovalWaiting,
                            agent: agent_id_display(session.agent).to_owned(),
                            session_title: redact_notification_title(session.title.as_deref()),
                        },
                        now,
                    ) {
                        out.push(decision);
                    }
                }
            }

            next_sessions.insert(
                session.id.clone(),
                SessionWatchState {
                    last_state: session.state,
                    busy_since: prev.and_then(|p| p.busy_since),
                },
            );
        }

        self.sessions = next_sessions;
    }

    fn evaluate_quotas(
        &mut self,
        quotas: &[QuotaSnapshot],
        settings: &NotificationSettings,
        now: DateTime<Utc>,
        out: &mut Vec<NotificationDecision>,
    ) {
        let fresh = Duration::seconds(MAX_FRESH_EVENT_SECS);
        let mut next_quotas = self.quotas.clone();

        for quota in quotas.iter().filter(|q| {
            q.basis != TrustLevel::Unknown
                && q.observed_at <= now
                && (0.0..=100.0).contains(&q.used_pct)
        }) {
            // Each origin (host, every WSL distro) has its own account and limits; keying without it
            // let a stale reading from one origin mark a reset that a fresh reading from another
            // then "confirmed", repeatedly. Host readings keep the old key so saved state carries over.
            let key = if quota.origin.is_empty() {
                format!("{}:{}:{:?}", quota.provider, quota.limit_id, quota.window)
            } else {
                format!(
                    "{}:{}:{:?}@{}",
                    quota.provider, quota.limit_id, quota.window, quota.origin
                )
            };
            // Poll times and machine names differ across computers. Keep evidence local
            // but let the account claim the same provider window only once.
            let window_id = |reset: Option<DateTime<Utc>>| match reset {
                Some(at) => format!(
                    "{}:{}:{:?}:{}",
                    quota.provider,
                    quota.limit_id,
                    quota.window,
                    at.timestamp().div_euclid(60)
                ),
                None => format!("{key}:{}", quota.observed_at.to_rfc3339()),
            };
            let prev = self.quotas.get(&key).cloned();
            // A long-stale reading whose reset time has passed says nothing about the window now.
            let passed_now = reset_passed(quota, now)
                && now.signed_duration_since(quota.observed_at)
                    <= Duration::seconds(MAX_RESET_EVIDENCE_AGE_SECS);
            let passed_since_prev = prev.as_ref().is_some_and(|p| {
                p.last_resets_at
                    .is_some_and(|r| r <= now && quota.observed_at > r)
            });
            let mut saw_reset_passed = prev.as_ref().is_some_and(|p| p.saw_reset_passed)
                || passed_now
                || passed_since_prev;

            let qstate = quota_state(quota, now);
            let fresh_reading = now.signed_duration_since(quota.observed_at) <= fresh
                && prev
                    .as_ref()
                    .is_some_and(|p| quota.observed_at > p.last_observed_at);

            if saw_reset_passed
                && !passed_now
                && matches!(qstate, QuotaState::Ok | QuotaState::Low)
                && fresh_reading
            {
                saw_reset_passed = false;
                if settings.is_enabled(NotificationEventKind::LimitReset) {
                    let dedup_id = format!(
                        "quota-reset:{}",
                        window_id(prev.as_ref().and_then(|p| p.last_resets_at))
                    );
                    if let Some(decision) = self.try_accept_decision(
                        &key,
                        "",
                        dedup_id,
                        RedactedNotificationPayload {
                            event: NotificationEventKind::LimitReset,
                            agent: agent_display_name(&quota.provider),
                            session_title: quota_label(quota),
                        },
                        now,
                    ) {
                        out.push(decision);
                    }
                }
            }

            let mut low_cycle = prev.as_ref().and_then(|p| p.last_low_cycle.clone());
            if passed_since_prev && fresh_reading {
                low_cycle = None;
            }
            if qstate == QuotaState::Low && now.signed_duration_since(quota.observed_at) <= fresh {
                if low_cycle.is_none() {
                    low_cycle = Some(quota.observed_at.to_rfc3339());
                    if settings.is_enabled(NotificationEventKind::LimitLow) {
                        let dedup_id = format!("quota-low:{}", window_id(quota.resets_at));
                        if let Some(mut decision) = self.try_accept_decision(
                            &key,
                            "",
                            dedup_id,
                            RedactedNotificationPayload {
                                event: NotificationEventKind::LimitLow,
                                agent: agent_display_name(&quota.provider),
                                session_title: quota_label(quota),
                            },
                            now,
                        ) {
                            let about = if quota.basis == TrustLevel::Exact {
                                ""
                            } else {
                                "About "
                            };
                            let left = (100.0 - quota.used_pct).max(0.0);
                            decision.detail = Some(format!("{about}{left:.0}% is left."));
                            out.push(decision);
                        }
                    }
                }
            } else if qstate == QuotaState::Ok && fresh_reading {
                low_cycle = None;
            }

            // One warning per window: the projection only exists for fresh exact or API readings.
            let mut warned_run_out = prev.as_ref().and_then(|p| p.warned_run_out);
            if let (Some(eta), Some(resets_at)) = (
                quota_pace(quota, now).and_then(|pace| pace.runs_out_at),
                quota.resets_at,
            ) && eta <= now + Duration::minutes(RUN_OUT_WARNING_MINUTES)
                // Providers jitter the reset time between readings; minutes apart is the same window.
                && !warned_run_out.is_some_and(|warned| (warned - resets_at).num_minutes().abs() < 15)
            {
                warned_run_out = Some(resets_at);
                if settings.is_enabled(NotificationEventKind::LimitRunningOut) {
                    let dedup_id = format!("quota-run-out:{}", window_id(Some(resets_at)));
                    if let Some(mut decision) = self.try_accept_decision(
                        &key,
                        "",
                        dedup_id,
                        RedactedNotificationPayload {
                            event: NotificationEventKind::LimitRunningOut,
                            agent: agent_display_name(&quota.provider),
                            session_title: quota_label(quota),
                        },
                        now,
                    ) {
                        let minutes = (eta - now).num_minutes().max(1);
                        decision.detail = Some(format!(
                            "At this pace it is used up in about {minutes} min."
                        ));
                        out.push(decision);
                    }
                }
            }

            next_quotas.insert(
                key,
                QuotaWatchState {
                    saw_reset_passed,
                    last_resets_at: quota.resets_at,
                    last_observed_at: quota.observed_at,
                    last_low_cycle: low_cycle,
                    warned_run_out,
                },
            );
        }

        self.quotas = next_quotas;
    }

    fn try_accept_decision(
        &mut self,
        subject_key: &str,
        conversation_id: &str,
        dedup_id: String,
        payload: RedactedNotificationPayload,
        now: DateTime<Utc>,
    ) -> Option<NotificationDecision> {
        if self.seen_dedup_ids.contains(&dedup_id) {
            return None;
        }
        let rate_key = (subject_key.to_owned(), payload.event);
        if self.last_sent.get(&rate_key).is_some_and(|prev| {
            now.signed_duration_since(*prev) < Duration::seconds(RATE_LIMIT_WINDOW_SECS)
        }) {
            return None;
        }
        if self.seen_dedup_ids.len() >= MAX_DEDUP_IDS {
            self.seen_dedup_ids.clear();
        }
        self.seen_dedup_ids.insert(dedup_id.clone());
        self.last_sent.insert(rate_key, now);
        Some(NotificationDecision {
            dedup_id,
            conversation_id: conversation_id.to_owned(),
            payload,
            detail: None,
        })
    }
}

fn build_batch(decisions: Vec<NotificationDecision>) -> Option<NotificationBatch> {
    (!decisions.is_empty()).then_some(NotificationBatch { decisions })
}

/// An id every part of the delivery accepts.
#[must_use]
pub fn sanitize_push_id(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, ':' | '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .take(256)
        .collect();
    if cleaned.is_empty() {
        "notice".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{QuotaWindow, Surface};

    fn base_time() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-11-13T10:00:00Z")
            .expect("valid time")
            .with_timezone(&Utc)
    }

    fn make_session(
        id: &str,
        agent: AgentId,
        title: Option<&str>,
        state: SessionState,
        last_event_at: DateTime<Utc>,
    ) -> Session {
        Session {
            id: id.to_owned(),
            agent,
            surface: Surface::Cli,
            project_id: "proj-1".to_owned(),
            parent_session_id: None,
            model: Some("claude-sonnet-4".to_owned()),
            title: title.map(str::to_owned),
            state,
            pid: Some(4242),
            started_at: last_event_at - Duration::minutes(10),
            last_event_at,
        }
    }

    fn make_quota(
        provider: &str,
        used_pct: f64,
        observed_at: DateTime<Utc>,
        resets_at: Option<DateTime<Utc>>,
    ) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: provider.to_owned(),
            limit_id: "primary".to_owned(),
            window: QuotaWindow::FiveHour,
            used_pct,
            resets_at,
            plan: None,
            basis: TrustLevel::Api,
            observed_at,
            origin: String::new(),
        }
    }

    fn at(state: SessionState, t: DateTime<Utc>) -> Session {
        make_session(
            "claude-code:stop",
            AgentId::ClaudeCode,
            Some("Secret task"),
            state,
            t,
        )
    }

    #[test]
    fn notification_titles_never_show_ide_or_pasted_markup() {
        assert_eq!(
            redact_notification_title(Some(
                "<ide_selection>The user selected the lines 1 to 2 from a.ts:\nlet x = 1;\n</ide_selection>\nwhy is x unused?"
            )),
            "why is x unused?"
        );
        assert_eq!(
            redact_notification_title(Some(
                "<pasted_content id=\"p1\">\nTypeError: x is undefined\n</pasted_content>"
            )),
            "TypeError: x is undefined"
        );
        assert_eq!(
            redact_notification_title(Some("<system-reminder>only context</system-reminder>")),
            "Untitled session"
        );
    }

    #[test]
    fn no_notification_while_working_or_on_tool_steps() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        for (i, state) in [
            SessionState::Thinking,
            SessionState::Tool,
            SessionState::Thinking,
            SessionState::Tool,
        ]
        .into_iter()
        .enumerate()
        {
            let t = t0 + Duration::minutes(i as i64 * 3);
            assert!(
                engine
                    .evaluate(&[at(state, t)], &[], &settings, t)
                    .is_none()
            );
        }
    }

    #[test]
    fn process_exit_while_working_notifies_once() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        assert!(
            engine
                .evaluate(&[at(SessionState::Tool, t0)], &[], &settings, t0)
                .is_none()
        );
        let t1 = t0 + Duration::seconds(30);
        let batch = engine
            .evaluate(&[at(SessionState::Ended, t1)], &[], &settings, t1)
            .expect("exit while working notifies");
        assert_eq!(batch.decisions.len(), 1);
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::SessionStopped
        );
        let t2 = t1 + Duration::seconds(10);
        assert!(
            engine
                .evaluate(&[at(SessionState::Ended, t1)], &[], &settings, t2)
                .is_none()
        );
    }

    #[test]
    fn turn_end_then_exit_together_notifies_once() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        engine.evaluate(&[at(SessionState::Thinking, t0)], &[], &settings, t0);
        let done = t0 + Duration::minutes(5);
        let first = engine
            .evaluate(
                &[at(SessionState::Idle, done)],
                &[],
                &settings,
                done + Duration::seconds(10),
            )
            .expect("turn finished");
        assert_eq!(
            first.decisions[0].payload.event,
            NotificationEventKind::TurnFinished
        );
        let exit = done + Duration::seconds(11);
        assert!(
            engine
                .evaluate(&[at(SessionState::Ended, exit)], &[], &settings, exit)
                .is_none(),
            "exit right after a reported turn end must not notify again"
        );
    }

    #[test]
    fn exit_during_turn_settle_reports_only_the_stop() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        engine.evaluate(&[at(SessionState::Thinking, t0)], &[], &settings, t0);
        let done = t0 + Duration::minutes(5);
        assert!(
            engine
                .evaluate(&[at(SessionState::Idle, done)], &[], &settings, done)
                .is_none()
        );
        let exit = done + Duration::seconds(2);
        let batch = engine
            .evaluate(&[at(SessionState::Ended, exit)], &[], &settings, exit)
            .expect("one stop");
        assert_eq!(batch.decisions.len(), 1);
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::SessionStopped
        );
        let later = exit + Duration::seconds(30);
        assert!(
            engine
                .evaluate(&[at(SessionState::Ended, exit)], &[], &settings, later)
                .is_none()
        );
    }

    #[test]
    fn error_needs_attention_and_respects_preference() {
        let t0 = base_time();
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        engine.evaluate(&[at(SessionState::Tool, t0)], &[], &settings, t0);
        let t1 = t0 + Duration::seconds(5);
        let batch = engine
            .evaluate(&[at(SessionState::Error, t1)], &[], &settings, t1)
            .expect("error notifies");
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::NeedsAttention
        );

        let mut quiet = NotificationEngine::new();
        let off = NotificationSettings {
            approval_waiting: false,
            needs_attention: false,
            ..NotificationSettings::default()
        };
        quiet.evaluate(&[at(SessionState::Tool, t0)], &[], &off, t0);
        assert!(
            quiet
                .evaluate(&[at(SessionState::Error, t1)], &[], &off, t1)
                .is_none()
        );
    }

    #[test]
    fn idle_session_that_exits_stays_silent_and_stale_exit_is_ignored() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        engine.evaluate(&[at(SessionState::Idle, t0)], &[], &settings, t0);
        let t1 = t0 + Duration::minutes(1);
        assert!(
            engine
                .evaluate(&[at(SessionState::Ended, t1)], &[], &settings, t1)
                .is_none()
        );

        let mut late = NotificationEngine::new();
        late.evaluate(&[at(SessionState::Tool, t0)], &[], &settings, t0);
        let t2 = t0 + Duration::hours(1);
        assert!(
            late.evaluate(&[at(SessionState::Ended, t0)], &[], &settings, t2)
                .is_none()
        );
    }

    #[test]
    fn turn_finished_requires_duration_strictly_above_threshold_and_settle() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default(); // default 2 minutes
        let t0 = base_time();

        let thinking = make_session(
            "claude-code:s1",
            AgentId::ClaudeCode,
            Some("Fix auth bug"),
            SessionState::Thinking,
            t0,
        );
        assert!(engine.evaluate(&[thinking], &[], &settings, t0).is_none());

        // Turn lasting exactly 120 seconds (not > 2 minutes) must not notify.
        let idle_short = make_session(
            "claude-code:s1",
            AgentId::ClaudeCode,
            Some("Fix auth bug"),
            SessionState::Idle,
            t0 + Duration::seconds(120),
        );
        assert!(
            engine
                .evaluate(&[idle_short], &[], &settings, t0 + Duration::seconds(130))
                .is_none()
        );

        // Turn 2: > 2 minutes (150s), wait 8s settle before firing.
        let t1 = t0 + Duration::minutes(10);
        let thinking2 = make_session(
            "claude-code:s1",
            AgentId::ClaudeCode,
            Some("Fix auth bug"),
            SessionState::Thinking,
            t1,
        );
        assert!(engine.evaluate(&[thinking2], &[], &settings, t1).is_none());

        let idle_long = make_session(
            "claude-code:s1",
            AgentId::ClaudeCode,
            Some("Fix auth bug"),
            SessionState::Idle,
            t1 + Duration::seconds(150),
        );
        // Before 8s settle -> suppressed.
        assert!(
            engine
                .evaluate(
                    std::slice::from_ref(&idle_long),
                    &[],
                    &settings,
                    t1 + Duration::seconds(152),
                )
                .is_none()
        );
        // After 8s settle -> fires!
        let batch = engine
            .evaluate(&[idle_long], &[], &settings, t1 + Duration::seconds(160))
            .expect("long turn must notify");
        assert_eq!(batch.decisions.len(), 1);
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::TurnFinished
        );
        assert_eq!(batch.decisions[0].payload.session_title, "Fix auth bug");
        assert_eq!(batch.decisions[0].payload.agent, "Claude Code");
    }

    #[test]
    fn approval_waiting_triggers_and_hook_dedupes_subsequent_poll() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        let waiting = make_session(
            "codex:s2",
            AgentId::Codex,
            Some("Run migration"),
            SessionState::AwaitingApproval,
            t0,
        );

        // Phone-approval / PermissionRequest hook fires first.
        let hook_batch = engine
            .record_approval_waiting_hint(&waiting, &settings, t0 + Duration::seconds(1))
            .expect("hook should notify immediately");
        assert_eq!(
            hook_batch.decisions[0].payload.event,
            NotificationEventKind::ApprovalWaiting
        );

        // Subsequent daemon poll seeing the same AwaitingApproval state must not duplicate.
        assert!(
            engine
                .evaluate(&[waiting], &[], &settings, t0 + Duration::seconds(10))
                .is_none()
        );
    }

    #[test]
    fn background_tasks_and_running_out_have_their_own_switches() {
        use NotificationEventKind as Kind;
        let off = NotificationSettings {
            limit_running_out: false,
            background_finished: false,
            background_failed: false,
            ..Default::default()
        };
        for (still_on, off_now) in [
            (Kind::TurnFinished, Kind::BackgroundTaskFinished),
            (Kind::NeedsAttention, Kind::BackgroundTaskFailed),
            (Kind::LimitLow, Kind::LimitRunningOut),
        ] {
            assert!(off.is_enabled(still_on) && !off.is_enabled(off_now));
        }
    }

    #[test]
    fn error_and_stop_preferences_are_independent_of_approval_and_finish() {
        let settings = NotificationSettings {
            approval_waiting: true,
            turn_finished: false,
            needs_attention: false,
            session_stopped: true,
            ..Default::default()
        };
        assert!(settings.is_enabled(NotificationEventKind::ApprovalWaiting));
        assert!(!settings.is_enabled(NotificationEventKind::NeedsAttention));
        assert!(settings.is_enabled(NotificationEventKind::SessionStopped));
        assert!(!settings.is_enabled(NotificationEventKind::TurnFinished));
    }

    #[test]
    fn low_warning_survives_stale_polls_reset_jitter_and_restart() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        let first = make_quota("claude-code", 90.0, t0, Some(t0 + Duration::hours(2)));
        assert!(
            engine
                .evaluate(&[], std::slice::from_ref(&first), &settings, t0)
                .is_some()
        );
        assert!(
            engine
                .evaluate(&[], &[first], &settings, t0 + Duration::minutes(4))
                .is_none()
        );
        let repeated = make_quota(
            "claude-code",
            91.0,
            t0 + Duration::minutes(5),
            Some(t0 + Duration::hours(2) + Duration::seconds(3)),
        );
        assert!(
            engine
                .evaluate(
                    &[],
                    std::slice::from_ref(&repeated),
                    &settings,
                    t0 + Duration::minutes(5)
                )
                .is_none()
        );
        let checkpoint = engine.quota_checkpoint();
        let mut restarted = NotificationEngine::new();
        restarted.restore_quota_checkpoint(checkpoint);
        assert!(
            restarted
                .evaluate(&[], &[repeated], &settings, t0 + Duration::minutes(5))
                .is_none()
        );
        let healthy = make_quota(
            "claude-code",
            10.0,
            t0 + Duration::minutes(11),
            Some(t0 + Duration::hours(2)),
        );
        assert!(
            restarted
                .evaluate(&[], &[healthy], &settings, t0 + Duration::minutes(11))
                .is_none()
        );
        let low_again = make_quota(
            "claude-code",
            90.0,
            t0 + Duration::minutes(17),
            Some(t0 + Duration::hours(2)),
        );
        assert!(
            restarted
                .evaluate(&[], &[low_again], &settings, t0 + Duration::minutes(17))
                .is_some()
        );
    }

    #[test]
    fn limit_low_triggers_only_on_quota_state_low() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        let reset = t0 + Duration::hours(2);

        let ok = make_quota("claude-code", 50.0, t0, Some(reset));
        assert!(engine.evaluate(&[], &[ok], &settings, t0).is_none());

        // 85% used => 15% remaining => QuotaState::Low (< 20%)
        let low = make_quota("claude-code", 85.0, t0 + Duration::seconds(30), Some(reset));
        let batch = engine
            .evaluate(&[], &[low], &settings, t0 + Duration::seconds(35))
            .expect("low quota notifies");
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::LimitLow
        );
        assert_eq!(batch.decisions[0].payload.agent, "Claude Code");
    }

    #[test]
    fn running_out_warns_once_per_window_before_reset() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        let reset = t0 + Duration::hours(2);
        // 3 h into a 5 h window at 40%: in reserve, no warning.
        let calm = make_quota("codex", 40.0, t0, Some(reset));
        assert!(engine.evaluate(&[], &[calm], &settings, t0).is_none());
        // At 90% the remaining 10% lasts about 20 minutes: well before the reset.
        let hot = make_quota("codex", 90.0, t0 + Duration::seconds(30), Some(reset));
        let batch = engine
            .evaluate(&[], &[hot], &settings, t0 + Duration::seconds(35))
            .expect("running out warns");
        assert!(
            batch
                .decisions
                .iter()
                .any(|d| d.payload.event == NotificationEventKind::LimitRunningOut)
        );
        // Same window, reset time jittered by a few seconds, after a restart: still no repeat.
        let checkpoint = engine.quota_checkpoint();
        let mut engine = NotificationEngine::new();
        engine.restore_quota_checkpoint(checkpoint);
        let again = make_quota(
            "codex",
            93.0,
            t0 + Duration::seconds(90),
            Some(reset + Duration::seconds(4)),
        );
        let repeat = engine.evaluate(&[], &[again], &settings, t0 + Duration::seconds(95));
        assert!(repeat.is_none_or(|b| {
            b.decisions
                .iter()
                .all(|d| d.payload.event != NotificationEventKind::LimitRunningOut)
        }));
    }

    #[test]
    fn quota_warning_types_are_once_per_window_across_host_and_wsl() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let now = base_time();
        let reset = now + Duration::hours(2);
        let reading = |at, pct| {
            let host = make_quota("codex", pct, at, Some(reset));
            let mut wsl = host.clone();
            wsl.origin = "wsl:Ubuntu".into();
            vec![host, wsl]
        };
        let batch = engine
            .evaluate(&[], &reading(now, 95.), &settings, now)
            .unwrap();
        for kind in [
            NotificationEventKind::LimitLow,
            NotificationEventKind::LimitRunningOut,
        ] {
            assert_eq!(
                batch
                    .decisions
                    .iter()
                    .filter(|d| d.payload.event == kind)
                    .count(),
                1
            );
        }
        let checkpoint = engine.quota_checkpoint();
        let mut engine = NotificationEngine::new();
        engine.restore_quota_checkpoint(checkpoint);
        let later = now + Duration::minutes(6);
        assert!(
            engine
                .evaluate(&[], &reading(later, 96.), &settings, later)
                .is_none()
        );
    }

    #[test]
    fn limit_reset_requires_reset_passed_then_fresh_reading() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings {
            limit_low: false,
            ..NotificationSettings::default()
        };
        let t0 = base_time();
        let reset_at = t0 + Duration::minutes(5);

        // Initial reading drop without reset_passed must NOT fire limit_reset.
        let high = make_quota("codex", 90.0, t0, Some(reset_at));
        assert!(engine.evaluate(&[], &[high], &settings, t0).is_none());
        let dropped_without_reset =
            make_quota("codex", 10.0, t0 + Duration::minutes(1), Some(reset_at));
        assert!(
            engine
                .evaluate(
                    &[],
                    &[dropped_without_reset],
                    &settings,
                    t0 + Duration::minutes(1),
                )
                .is_none()
        );

        // Now reset_at passes -> QuotaState::ResetUnconfirmed observed.
        let awaiting = make_quota("codex", 95.0, t0 + Duration::minutes(2), Some(reset_at));
        assert!(
            engine
                .evaluate(
                    &[],
                    &[awaiting],
                    &settings,
                    reset_at + Duration::seconds(10)
                )
                .is_none()
        );

        // Fresh reading arrives after reset_at with new window reset timestamp.
        let fresh = make_quota(
            "codex",
            5.0,
            reset_at + Duration::seconds(20),
            Some(reset_at + Duration::hours(5)),
        );
        let batch = engine
            .evaluate(&[], &[fresh], &settings, reset_at + Duration::seconds(25))
            .expect("reset_passed followed by fresh reading notifies");
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::LimitReset
        );
    }

    #[test]
    fn stale_reading_from_other_origin_never_reports_a_reset() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        // WSL reading observed two days ago; its reset time passed long ago.
        let mut stale = make_quota(
            "claude-code",
            40.0,
            t0 - Duration::days(2),
            Some(t0 - Duration::days(1)),
        );
        stale.origin = "wsl:Ubuntu-22.04".to_owned();
        let next_reset = Some(t0 + Duration::days(3));
        for minutes in [0, 10, 20, 40, 80, 160] {
            let now = t0 + Duration::minutes(minutes);
            let host = make_quota("claude-code", 30.0, now, next_reset);
            let batch = engine.evaluate(&[], &[stale.clone(), host], &settings, now);
            assert!(
                batch.is_none_or(|b| b
                    .decisions
                    .iter()
                    .all(|d| d.payload.event != NotificationEventKind::LimitReset)),
                "no reset at +{minutes}m"
            );
        }
    }

    #[test]
    fn same_window_has_one_push_id_across_machines() {
        let t = base_time();
        let read = |delay, origin: &str, reset_minute| {
            let mut engine = NotificationEngine::new();
            let settings = NotificationSettings::default();
            let reset = t + Duration::minutes(reset_minute);
            let mut observe = |pct, now, end| {
                let mut q = make_quota("codex", pct, now, Some(end));
                q.origin = origin.into();
                engine
                    .evaluate(&[], &[q], &settings, now)
                    .unwrap()
                    .decisions[0]
                    .dedup_id
                    .clone()
            };
            let lag = Duration::seconds(delay);
            let low = observe(95., t + lag, reset);
            let back = observe(5., reset + lag, reset + Duration::hours(5));
            (low, back)
        };
        assert_eq!(read(10, "", 5), read(40, "wsl:Ubuntu", 5));
        assert_ne!(read(10, "", 5), read(10, "", 15));
    }

    #[test]
    fn reset_is_tracked_per_origin() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();
        let no_reset = |b: Option<NotificationBatch>| {
            b.is_none_or(|b| {
                b.decisions
                    .iter()
                    .all(|d| d.payload.event != NotificationEventKind::LimitReset)
            })
        };
        let reset_at = t0 + Duration::minutes(5);
        let wsl = |pct: f64, obs: DateTime<Utc>, r: DateTime<Utc>| {
            let mut q = make_quota("codex", pct, obs, Some(r));
            q.origin = "wsl:Ubuntu".to_owned();
            q
        };
        assert!(no_reset(engine.evaluate(
            &[],
            &[wsl(95.0, t0, reset_at)],
            &settings,
            t0
        )));
        let now = reset_at + Duration::seconds(10);
        assert!(no_reset(engine.evaluate(
            &[],
            &[wsl(95.0, t0 + Duration::minutes(1), reset_at)],
            &settings,
            now
        )));
        let now = reset_at + Duration::seconds(30);
        let batch = engine
            .evaluate(
                &[],
                &[wsl(
                    5.0,
                    reset_at + Duration::seconds(20),
                    reset_at + Duration::hours(5),
                )],
                &settings,
                now,
            )
            .expect("same-origin reset still notifies");
        assert_eq!(
            batch.decisions[0].payload.event,
            NotificationEventKind::LimitReset
        );
    }

    #[test]
    fn rate_limits_same_session_and_event_to_five_minutes() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();

        let waiting1 = make_session(
            "claude-code:r1",
            AgentId::ClaudeCode,
            Some("Deploy app"),
            SessionState::AwaitingApproval,
            t0,
        );
        assert!(engine.evaluate(&[waiting1], &[], &settings, t0).is_some());

        // Transition back to Thinking, then back to AwaitingApproval within 5 min -> suppressed.
        let busy = make_session(
            "claude-code:r1",
            AgentId::ClaudeCode,
            Some("Deploy app"),
            SessionState::Thinking,
            t0 + Duration::seconds(60),
        );
        assert!(
            engine
                .evaluate(&[busy], &[], &settings, t0 + Duration::seconds(60))
                .is_none()
        );

        let waiting2 = make_session(
            "claude-code:r1",
            AgentId::ClaudeCode,
            Some("Deploy app"),
            SessionState::AwaitingApproval,
            t0 + Duration::seconds(120),
        );
        assert!(
            engine
                .evaluate(&[waiting2], &[], &settings, t0 + Duration::seconds(120))
                .is_none(),
            "second notification within 5 minutes must be rate-limited"
        );

        // Clear back to Thinking, then enter AwaitingApproval after 5 minutes -> allowed.
        let busy2 = make_session(
            "claude-code:r1",
            AgentId::ClaudeCode,
            Some("Deploy app"),
            SessionState::Thinking,
            t0 + Duration::seconds(290),
        );
        assert!(
            engine
                .evaluate(&[busy2], &[], &settings, t0 + Duration::seconds(290))
                .is_none()
        );

        let waiting3 = make_session(
            "claude-code:r1",
            AgentId::ClaudeCode,
            Some("Deploy app"),
            SessionState::AwaitingApproval,
            t0 + Duration::seconds(301),
        );
        assert!(
            engine
                .evaluate(&[waiting3], &[], &settings, t0 + Duration::seconds(301))
                .is_some(),
            "notification after 5 minutes must pass rate limit"
        );
    }

    #[test]
    fn groups_bursts_and_redacts_secrets_without_chat_content() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings::default();
        let t0 = base_time();

        let s1 = make_session(
            "claude-code:b1",
            AgentId::ClaudeCode,
            Some("Use API_KEY=super-secret-value\nwith assistant output"),
            SessionState::AwaitingApproval,
            t0,
        );
        let s2 = make_session(
            "codex:b2",
            AgentId::Codex,
            Some("Bearer tok_live_1234567890abcdef"),
            SessionState::AwaitingApproval,
            t0,
        );

        let batch = engine
            .evaluate(&[s1, s2], &[], &settings, t0 + Duration::seconds(2))
            .expect("burst notifies");
        assert_eq!(batch.decisions.len(), 2);
        let all: Vec<Notice> = batch
            .decisions
            .iter()
            .map(|it| notice(&it.payload, None))
            .collect();
        let one = together(&all);
        assert_eq!(one.title, "2 things in Noyce");
        for text in all
            .iter()
            .chain([&one])
            .flat_map(|it| [&it.title, &it.body])
        {
            assert!(text.chars().count() <= MAX_BODY_CHARS, "{text}");
            assert!(!text.contains("super-secret-value"), "{text}");
            assert!(!text.contains("tok_live_1234567890abcdef"), "{text}");
            assert!(!text.contains(['\n', '[']), "{text}");
        }
    }

    #[test]
    fn a_notification_names_the_chat_and_says_what_happened() {
        use NotificationEventKind as Kind;
        let of = |event, title: &str| RedactedNotificationPayload {
            event,
            agent: "Codex".into(),
            session_title: title.into(),
        };
        let words = |event, title, said| {
            let it = notice(&of(event, title), said);
            (it.title, it.body)
        };
        let answer = "## Done\n\nThe **cart** keeps its items. I added a test:\n```rust\nfn t() {}\n```\n- `npm test` passes";
        assert_eq!(
            words(Kind::TurnFinished, "Empty carts", Some(answer)),
            (
                "Empty carts".into(),
                "Done The cart keeps its items. I added a test: npm test passes".into()
            )
        );
        assert_eq!(
            redact_notification_title(Some("Don\u{2019}t lose the cart \u{2013} \u{1f680}")),
            "Don\u{2019}t lose the cart \u{2013}"
        );
        assert_eq!(
            words(Kind::TurnFinished, UNTITLED, None),
            ("Codex".into(), "Codex is done.".into())
        );
        assert_eq!(
            words(Kind::ApprovalWaiting, "Empty carts", Some("npm test")).1,
            "Codex needs your approval: npm test"
        );
        assert_eq!(
            words(Kind::LimitReset, "weekly limit for Gemini", None),
            (
                "Codex\u{2019}s weekly limit for Gemini has reset".into(),
                "You can use it again.".into()
            )
        );
        let long = excerpt(&"word ".repeat(100));
        assert!(long.chars().count() <= MAX_BODY_CHARS && long.ends_with("word\u{2026}"));
    }

    #[test]
    fn a_limit_is_called_by_its_group_and_window() {
        let mut quota = make_quota("antigravity", 50.0, base_time(), None);
        quota.window = QuotaWindow::Weekly;
        assert_eq!(quota_label(&quota), "weekly limit");
        quota.limit_id = "Gemini Models".into();
        assert_eq!(quota_label(&quota), "weekly limit for Gemini");
    }

    #[test]
    fn quiet_hours_can_go_past_midnight() {
        let at = |hour| NaiveTime::from_hms_opt(hour, 0, 0).unwrap();
        let mut settings = NotificationSettings::default();
        assert!(!settings.is_quiet(at(3)));
        settings.quiet = Some((at(22), at(7)));
        let quiet: Vec<u32> = (0..24).filter(|it| settings.is_quiet(at(*it))).collect();
        assert_eq!(quiet, [0, 1, 2, 3, 4, 5, 6, 22, 23]);
        settings.quiet = Some((at(1), at(3)));
        assert!(settings.is_quiet(at(1)) && !settings.is_quiet(at(3)));
    }

    #[test]
    fn disabled_events_are_suppressed() {
        let mut engine = NotificationEngine::new();
        let settings = NotificationSettings {
            approval_waiting: false,
            turn_finished: false,
            turn_finished_min_minutes: 2,
            limit_low: false,
            limit_reset: false,
            limit_running_out: false,
            ..Default::default()
        };
        let t0 = base_time();
        let waiting = make_session(
            "codex:off",
            AgentId::Codex,
            Some("Secret title"),
            SessionState::AwaitingApproval,
            t0,
        );
        let low = make_quota("claude-code", 90.0, t0, Some(t0 + Duration::hours(1)));
        assert!(
            engine
                .evaluate(&[waiting], &[low], &settings, t0 + Duration::seconds(2))
                .is_none()
        );
    }

    #[test]
    fn budget_event_kinds_have_redacted_labels_and_opt_in_setting() {
        let mut settings = NotificationSettings::default();
        assert!(settings.is_enabled(NotificationEventKind::BudgetWarning));
        assert!(settings.is_enabled(NotificationEventKind::BudgetExceeded));
        assert_eq!(
            NotificationEventKind::BudgetWarning.as_str(),
            "budget_warning"
        );
        assert_eq!(
            NotificationEventKind::BudgetExceeded.as_str(),
            "budget_exceeded"
        );
        settings.budget_alert = false;
        assert!(!settings.is_enabled(NotificationEventKind::BudgetWarning));
        assert!(!settings.is_enabled(NotificationEventKind::BudgetExceeded));
    }
}
