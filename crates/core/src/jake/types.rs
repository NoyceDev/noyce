//! Events, tasks and settings.

use super::MorningPart;
use crate::ledger::word_enum;
use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

word_enum! {
    /// Where an event came from.
    EventSource {
        /// Linear issues.
        Linear => "linear",
        /// GitHub issues and pull requests.
        Github => "github",
        /// GitLab issues and merge requests.
        Gitlab => "gitlab",
        /// Bitbucket pull requests.
        Bitbucket => "bitbucket",
        /// Jira issues.
        Jira => "jira",
        /// Checks on pull requests and branches.
        Ci => "ci",
        /// Agent limits, from readings Noyce already has.
        Quota => "quota",
        /// This computer: runs, approvals, conflicts.
        Local => "local",
    }
}

impl EventSource {
    /// Whether its events are about an issue somebody is assigned to.
    #[must_use]
    pub const fn has_tickets(self) -> bool {
        matches!(
            self,
            Self::Linear | Self::Github | Self::Gitlab | Self::Jira
        )
    }

    /// Whether repositories are there, with checks of their own.
    #[must_use]
    pub const fn has_repos(self) -> bool {
        matches!(self, Self::Github | Self::Gitlab | Self::Bitbucket)
    }
}

word_enum! {
    /// What happened.
    EventKind {
        /// A ticket was assigned to the person.
        Assigned => "assigned",
        /// A ticket is no longer theirs.
        Unassigned => "unassigned",
        /// A ticket changed.
        Updated => "updated",
        /// A ticket was closed.
        Closed => "closed",
        /// Somebody commented on a ticket.
        Commented => "commented",
        /// The person was asked for a review.
        ReviewRequested => "review_requested",
        /// A review asked of the person still waits.
        ReviewWaiting => "review_waiting",
        /// Somebody spoke to the person and waits for an answer.
        Unanswered => "unanswered",
        /// The person said they would do something and did not come back to it.
        Promised => "promised",
        /// Checks failed.
        ChecksFailed => "checks_failed",
        /// Checks passed.
        ChecksPassed => "checks_passed",
        /// An agent's limit reset.
        QuotaReset => "quota_reset",
        /// An agent is close to its limit.
        QuotaLow => "quota_low",
        /// An unattended run failed.
        RunFailed => "run_failed",
        /// A chat waits for an approval.
        ApprovalWaiting => "approval_waiting",
        /// One of Jake's branches no longer merges.
        MergeConflict => "merge_conflict",
    }
}

/// Something a watched source reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JakeEvent {
    /// Row id; 0 until stored.
    pub id: i64,
    /// Where it came from.
    pub source: EventSource,
    /// What happened.
    pub kind: EventKind,
    /// The source's id for the ticket, pull request or run.
    pub external_id: String,
    /// `owner/repo`, when the source names one.
    pub repo: Option<String>,
    /// Linear team or Jira project key.
    pub project_key: Option<String>,
    /// Redacted title.
    pub title: String,
    /// Page to open.
    pub url: Option<String>,
    /// Labels on the ticket.
    pub labels: Vec<String>,
    /// Redacted text of the ticket or comment. Untrusted.
    pub payload_redacted: String,
    /// When the source says it changed.
    pub updated_at: DateTime<Utc>,
    /// When Noyce saw it.
    pub seen_at: DateTime<Utc>,
}

word_enum! {
    /// What Jake does with a ticket.
    #[derive(Default)]
    Template {
        /// Implement, check on another agent, draft. Only when the person wants the check.
        Fix => "fix",
        /// Read and report; change nothing.
        InvestigateOnly => "investigate_only",
        /// Read a pull request and write the comment for it; change nothing.
        Review => "review",
        /// Implement and draft, without the second agent.
        #[default]
        ImplementOnly => "implement_only",
    }
}

word_enum! {
    /// One step of a task.
    #[derive(Default)]
    StepKind {
        /// Write the change.
        #[default]
        Implement => "implement",
        /// Check it and fix what is small.
        Verify => "verify",
        /// Read and report.
        Investigate => "investigate",
        /// Read a pull request and say what is wrong with it.
        Review => "review",
        /// Prepare the pull request and comments. Uses no model.
        Draft => "draft",
    }
}

impl StepKind {
    /// Whether the step's agent may only read.
    #[must_use]
    pub const fn only_reads(self) -> bool {
        matches!(self, Self::Investigate | Self::Review)
    }
}

word_enum! {
    /// Where a step is, seen from the computer Jake is on.
    #[derive(Default)]
    StepState {
        /// Its computer has not said yet that it has it.
        Sending => "sending",
        /// Its agent is at it.
        #[default]
        Running => "running",
        /// It ended, and what it made is not here yet.
        Back => "back",
        /// It is over.
        Done => "done",
    }
}

word_enum! {
    /// Where a task stands.
    TaskStatus {
        /// Offered to the person.
        Proposed => "proposed",
        /// Accepted, not started.
        Queued => "queued",
        /// A step is running.
        Running => "running",
        /// Held back; see [`WaitReason`].
        Waiting => "waiting",
        /// Finished, with drafts to approve.
        Drafted => "drafted",
        /// Drafts are being sent.
        Publishing => "publishing",
        /// Everything was sent.
        Published => "published",
        /// The person turned the result down.
        Discarded => "discarded",
        /// Stopped, or its ticket went away.
        Cancelled => "cancelled",
        /// Gave up.
        Failed => "failed",
    }
}

impl TaskStatus {
    /// Whether anything can still happen to the task on its own or with an approval.
    #[must_use]
    pub const fn is_active(self) -> bool {
        !matches!(
            self,
            Self::Published | Self::Discarded | Self::Cancelled | Self::Failed
        )
    }
}

/// Why a task is not running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum WaitReason {
    /// No agent has enough of its limit left.
    Quota {
        /// When the first one is expected back, if known.
        resumes_at: Option<DateTime<Utc>>,
    },
    /// Too little free memory.
    Memory,
    /// Too little free disk.
    Disk,
    /// As many tasks as may be open wait for the person.
    Answers,
    /// The person is using a laptop on battery.
    UserActive,
    /// Other steps are running.
    Concurrency,
    /// A token cap the person set was reached.
    Budget,
    /// Something needs their yes.
    Approval,
    /// Another computer has the task.
    Machine,
}

/// Starts matching tickets without asking. An empty field matches everything.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoStartRule {
    /// Noyce project.
    pub project_id: Option<String>,
    /// Where the ticket is.
    pub source: Option<EventSource>,
    /// Label on the ticket.
    pub label: Option<String>,
}

/// A conversation outside Noyce where Jake is reached, with the one person who is let through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkPlace {
    /// `slack` or `discord`.
    pub place: String,
    /// The person's id there.
    pub user: String,
    /// Their direct conversation with the bot.
    pub channel: String,
}

/// Says which project a team, a Jira project or a repository belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceMapping {
    /// Where the key is from.
    pub source: EventSource,
    /// Linear team key, Jira project key or `owner/repo`.
    pub key: String,
    /// Noyce project.
    pub project_id: String,
}

word_enum! {
    /// A kind of action other people can see. Each waits for approval until the person trusts
    /// Jake with that kind.
    #[derive(PartialOrd, Ord)]
    TrustedAction {
        /// Open a draft pull request before approval.
        DraftPrEarly => "draft_pr_early",
        /// Mark a pull request ready for review.
        PrReady => "pr_ready",
        /// Comment on a pull request.
        PrComment => "pr_comment",
        /// Comment on an issue.
        IssueComment => "issue_comment",
        /// Send a message.
        Message => "message",
        /// Send a mail.
        Mail => "mail",
        /// Add or change an event in the person's calendar. One with guests, and taking one
        /// out, always waits for a yes.
        Event => "event",
        /// Merge a pull request.
        Merge => "merge",
        /// Deploy.
        Deploy => "deploy",
        /// A step in a desktop app that cannot be taken back.
        DesktopStep => "desktop_step",
    }
}

impl TrustedAction {
    /// What the person can trust him with. A mail always waits for a yes, and nothing drafts a
    /// message, a merge, a deploy or a desktop step yet.
    pub const TRUSTABLE: [Self; 5] = [
        Self::DraftPrEarly,
        Self::PrReady,
        Self::PrComment,
        Self::IssueComment,
        Self::Event,
    ];
}

word_enum! {
    /// Where an action held for approval stands.
    OutboxState {
        /// Waits for approval.
        Draft => "draft",
        /// Approved, not sent yet.
        Approved => "approved",
        /// Being sent.
        Publishing => "publishing",
        /// Sent.
        Published => "published",
        /// Could not be sent.
        Failed => "failed",
        /// Turned down.
        Discarded => "discarded",
    }
}

word_enum! {
    /// What a usage alert adds up.
    AlertScope {
        /// One task.
        Task => "task",
        /// One day.
        Day => "day",
        /// One week.
        Week => "week",
    }
}

/// Tells the person when Jake's usage passes a figure. Never stops anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageAlert {
    /// What is added up.
    pub scope: AlertScope,
    /// Input tokens to alert at.
    #[serde(default)]
    pub input_tokens: Option<u64>,
    /// Estimated cost to alert at.
    #[serde(default)]
    pub cost_usd: Option<f64>,
}

/// How a task is done, as far as the person said it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Wanted {
    /// Agent slug.
    pub agent: Option<String>,
    /// Its model; the agent's own when absent.
    pub model: Option<String>,
    /// How hard it thinks; the agent's own when absent.
    pub effort: Option<String>,
    /// The project's folder to work from; the one seen last when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The agent that checks the work; any other than the one that did it when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check_by: Option<String>,
    /// What they said about it, in their words.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// The work as Jake would put it, because they asked him to. Beside their words, never instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refined: Option<String>,
    /// When he wrote that. No agent gets the work until they have looked at it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refined_at: Option<DateTime<Utc>>,
    /// The steps they asked for, in order. Without any the template says what is done.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<super::WantedStep>,
}

/// Lets Jake use Claude Code for a template, or for one step of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaudeUse {
    /// Template it applies to.
    pub template: Template,
    /// One step, or every step.
    #[serde(default)]
    pub step: Option<StepKind>,
}

const GIB: u64 = 1024 * 1024 * 1024;

/// Jake's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JakeSettings {
    /// Whether he has introduced himself.
    pub met: bool,
    /// Off until the person turns him on.
    pub enabled: bool,
    /// Stops new steps and watching.
    pub paused: bool,
    /// Whether a paired phone sees him and what he works on. Chosen at the computer.
    pub on_phone: bool,
    /// Where else he is reached. Linked with a code from the computer.
    pub talks_in: Vec<TalkPlace>,
    /// The machines he may run on, best first. Empty when it is only this one.
    pub machines: Vec<super::JakeMachine>,
    /// He runs on the first machine or not at all.
    pub stay: bool,
    /// Brings up reviews and questions that wait for the person, and what they said they would do.
    pub nudges: bool,
    /// Offers to put new work more clearly before it starts, with the project read for it. Uses
    /// extra tokens, so off until the person wants it.
    pub refines: bool,
    /// When he says good morning, in the person's own time. Without one he does not.
    pub morning_at: Option<NaiveTime>,
    /// What the person does not want in it. A part added later is in it until they say so.
    pub morning_without: Vec<MorningPart>,
    /// Writes to them each time checks fail. Off, he still knows, and his good morning has it.
    pub tells_checks: bool,
    /// The time zone the person is in, like `Asia/Karachi`, as the device they talk to him from
    /// says it. Until one did, the clock of the computer he runs on counts.
    pub time_zone: Option<String>,
    /// Deletes messages after this many days, but never important ones. Without it they stay.
    pub keep_days: Option<u32>,
    /// When the person last cleared the conversation: older news is not shown any more.
    pub cleared_at: Option<DateTime<Utc>>,
    /// Sources to watch. Only what Noyce already knows, until the person adds one.
    pub sources: Vec<EventSource>,
    /// Tickets to start without asking.
    pub auto_start: Vec<AutoStartRule>,
    /// Teams, Jira projects and repositories by project.
    pub mappings: Vec<SourceMapping>,
    /// Template per project; [`Template::ImplementOnly`] when absent.
    pub templates: BTreeMap<String, Template>,
    /// Agents in the order to try them; empty means most room left first.
    pub agent_order: Vec<String>,
    /// Where Claude Code may be used.
    pub claude_for: Vec<ClaudeUse>,
    /// The agent the person talks to him through. Without one he picks; never Claude Code.
    pub chat_agent: Option<String>,
    /// Its model; the agent's own when absent.
    pub chat_model: Option<String>,
    /// Most tickets started without asking per day.
    pub daily_auto_start_cap: u32,
    /// Stops a task at this many input tokens.
    pub task_cap_input_tokens: Option<u64>,
    /// Stops the day at this many input tokens.
    pub day_cap_input_tokens: Option<u64>,
    /// Usage alerts.
    pub alerts: Vec<UsageAlert>,
    /// Longest a step may run.
    pub step_timeout_minutes: u32,
    /// Stops a step when one command failed this many times.
    pub repeat_failure_limit: u32,
    /// Never start on an agent with less than this left.
    pub min_left_pct: f64,
    /// Steps at the same time, 1 to 3.
    pub concurrency: u8,
    /// Free memory a step needs.
    pub min_free_memory_bytes: u64,
    /// Free disk a step needs.
    pub min_free_disk_bytes: u64,
    /// Most of Jake's worktrees kept.
    pub max_worktrees: u32,
    /// How recent input counts as the person being at the computer.
    pub user_active_secs: u64,
    /// Kinds of action Jake may take without asking, and when the person confirmed each. An
    /// entry without that time is dropped on reading.
    #[serde(deserialize_with = "confirmed_only")]
    pub trusted: BTreeMap<TrustedAction, DateTime<Utc>>,
    /// Chats whose agent does everything without asking, and in which the person lets him write.
    pub writes_in: Vec<WritesIn>,
}

/// The person's yes to Jake writing in one chat with full access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WritesIn {
    /// The chat's id.
    pub chat: String,
    /// What it was called when they said yes.
    pub title: String,
    /// When they said yes.
    pub since: DateTime<Utc>,
}

fn confirmed_only<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<BTreeMap<TrustedAction, DateTime<Utc>>, D::Error> {
    let raw = BTreeMap::<String, serde_json::Value>::deserialize(from)?;
    Ok(raw
        .iter()
        .filter_map(|(action, at)| {
            let at = DateTime::parse_from_rfc3339(at.as_str()?).ok()?;
            Some((TrustedAction::parse(action)?, at.to_utc()))
        })
        .collect())
}

impl Default for JakeSettings {
    fn default() -> Self {
        Self {
            met: false,
            enabled: false,
            paused: false,
            on_phone: false,
            talks_in: Vec::new(),
            machines: Vec::new(),
            stay: false,
            nudges: true,
            refines: false,
            morning_at: None,
            morning_without: Vec::new(),
            tells_checks: true,
            time_zone: None,
            keep_days: None,
            cleared_at: None,
            sources: vec![EventSource::Quota, EventSource::Local],
            auto_start: Vec::new(),
            mappings: Vec::new(),
            templates: BTreeMap::new(),
            agent_order: Vec::new(),
            claude_for: Vec::new(),
            chat_agent: None,
            chat_model: None,
            daily_auto_start_cap: 5,
            task_cap_input_tokens: None,
            day_cap_input_tokens: None,
            alerts: Vec::new(),
            step_timeout_minutes: 45,
            repeat_failure_limit: 3,
            min_left_pct: 15.0,
            concurrency: 1,
            min_free_memory_bytes: 2 * GIB,
            min_free_disk_bytes: 5 * GIB,
            max_worktrees: 5,
            user_active_secs: 120,
            trusted: BTreeMap::new(),
            writes_in: Vec::new(),
        }
    }
}

impl JakeSettings {
    /// The settings with every number inside its range.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.concurrency = self.concurrency.clamp(1, 3);
        self.max_worktrees = self.max_worktrees.max(1);
        self.step_timeout_minutes = self.step_timeout_minutes.max(1);
        self.repeat_failure_limit = self.repeat_failure_limit.max(1);
        self.keep_days = self.keep_days.map(|days| days.clamp(1, 3650));
        self.task_cap_input_tokens = self.task_cap_input_tokens.map(|cap| cap.max(1));
        self.day_cap_input_tokens = self.day_cap_input_tokens.map(|cap| cap.max(1));
        self.min_left_pct = if self.min_left_pct.is_finite() {
            self.min_left_pct.clamp(0.0, 100.0)
        } else {
            Self::default().min_left_pct
        };
        self
    }

    /// What was said before this is gone, if anything is.
    #[must_use]
    pub fn gone_before(&self, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let old = |days| now - chrono::Duration::days(i64::from(days));
        self.cleared_at.max(self.keep_days.map(old))
    }

    /// What to do with a ticket of `project_id`.
    #[must_use]
    pub fn template_for(&self, project_id: &str) -> Template {
        self.templates.get(project_id).copied().unwrap_or_default()
    }

    /// Whether the person let Jake use Claude Code for this step.
    #[must_use]
    pub fn claude_allowed(&self, template: Template, step: StepKind) -> bool {
        self.claude_for
            .iter()
            .any(|it| it.template == template && it.step.is_none_or(|only| only == step))
    }

    /// Whether Jake may take this kind of action without asking.
    #[must_use]
    pub fn trusts(&self, action: TrustedAction) -> bool {
        self.trusted.contains_key(&action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_design() {
        let settings = JakeSettings::default();
        assert!(!settings.enabled && !settings.paused);
        assert_eq!(settings.daily_auto_start_cap, 5);
        assert_eq!(settings.task_cap_input_tokens, None);
        assert_eq!(settings.day_cap_input_tokens, None);
        assert!(settings.alerts.is_empty() && settings.trusted.is_empty());
        assert_eq!(settings.step_timeout_minutes, 45);
        assert_eq!(settings.repeat_failure_limit, 3);
        assert!((settings.min_left_pct - 15.0).abs() < f64::EPSILON);
        assert_eq!(settings.concurrency, 1);
        assert_eq!(settings.min_free_memory_bytes, 2 * GIB);
        assert_eq!(settings.min_free_disk_bytes, 5 * GIB);
        assert_eq!(settings.max_worktrees, 5);
        assert_eq!(settings.user_active_secs, 120);
        assert_eq!(settings.template_for("any"), Template::ImplementOnly);
        assert!(
            !settings.sources.iter().any(|source| source.has_tickets()),
            "no online source is watched until the person adds it"
        );
        for step in StepKind::ALL {
            assert!(!settings.claude_allowed(Template::Fix, *step));
        }
    }

    #[test]
    fn numbers_outside_their_range_are_brought_in() {
        let wild = JakeSettings {
            concurrency: 9,
            task_cap_input_tokens: Some(0),
            repeat_failure_limit: 0,
            min_left_pct: f64::NAN,
            ..JakeSettings::default()
        }
        .clamped();
        assert_eq!(wild.concurrency, 3);
        assert_eq!(wild.task_cap_input_tokens, Some(1));
        assert_eq!(wild.day_cap_input_tokens, None, "no cap stays no cap");
        assert_eq!(wild.repeat_failure_limit, 1);
        assert!((wild.min_left_pct - 15.0).abs() < f64::EPSILON);
        let none = JakeSettings {
            concurrency: 0,
            ..JakeSettings::default()
        }
        .clamped();
        assert_eq!(none.concurrency, 1);
    }

    #[test]
    fn settings_survive_unknown_and_missing_fields() {
        let read: JakeSettings =
            serde_json::from_str(r#"{"enabled":true,"from_a_later_version":1}"#).unwrap();
        assert_eq!(
            read,
            JakeSettings {
                enabled: true,
                ..JakeSettings::default()
            }
        );
        let text = serde_json::to_string(&read).unwrap();
        assert_eq!(serde_json::from_str::<JakeSettings>(&text).unwrap(), read);
    }

    #[test]
    fn trust_counts_only_with_the_time_it_was_confirmed() {
        let read: JakeSettings = serde_json::from_str(
            r#"{"trusted":{"merge":null,"deploy":true,"message":"soon","later":"2026-12-22T09:00:00Z","pr_ready":"2026-12-22T09:00:00Z"}}"#,
        )
        .unwrap();
        assert_eq!(
            read.trusted.keys().copied().collect::<Vec<_>>(),
            [TrustedAction::PrReady]
        );
        assert!(read.trusts(TrustedAction::PrReady) && !read.trusts(TrustedAction::Merge));
        let text = serde_json::to_string(&read).unwrap();
        assert_eq!(serde_json::from_str::<JakeSettings>(&text).unwrap(), read);
    }

    #[test]
    fn stored_words_match_the_wire() {
        macro_rules! same {
            ($($name:ident),+) => {$(
                for value in $name::ALL {
                    assert_eq!($name::parse(value.as_str()), Some(*value));
                    assert_eq!(serde_json::to_value(value).unwrap(), value.as_str());
                }
            )+};
        }
        use super::super::BriefKind;
        same!(
            BriefKind,
            MorningPart,
            OutboxState,
            EventSource,
            EventKind,
            Template,
            StepKind,
            StepState,
            TaskStatus,
            TrustedAction,
            AlertScope
        );
    }

    #[test]
    fn claude_can_be_allowed_for_one_step() {
        let settings = JakeSettings {
            claude_for: vec![ClaudeUse {
                template: Template::Fix,
                step: Some(StepKind::Verify),
            }],
            ..JakeSettings::default()
        };
        assert!(settings.claude_allowed(Template::Fix, StepKind::Verify));
        assert!(!settings.claude_allowed(Template::Fix, StepKind::Implement));
        assert!(!settings.claude_allowed(Template::ImplementOnly, StepKind::Verify));
    }
}
