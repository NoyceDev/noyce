//! Inbound bot requests from Slack, Discord, GitHub and Linear (`30-bots`).
//!
//! Noyce runs on loopback with no public URL, so requests arrive over Slack Socket Mode, the
//! Discord Gateway, and by polling GitHub and Linear. Every request is checked against "who can ask", rate limited,
//! deduplicated, stored as untrusted data, and staged as an agent run that waits for the
//! owner's explicit approval. Status and the final answer go back to the same thread with
//! secrets removed.

use crate::automation_runs::{AutomationRun, RunStatus};
use crate::bots::{BotConnector, BotOrigin, BotTask, BotTaskState, ConnectorKind};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const SEEN_KEY: &str = "bot_seen_events";
const MAX_SEEN: usize = 2000;
const MAX_TASKS: usize = 300;
/// How long a bot request waits for the owner before it lapses.
pub(crate) const APPROVAL_HOLD_SECS: u64 = 24 * 60 * 60;
/// Bot requests allowed to wait at once, so they never crowd out agent tool approvals.
const MAX_PENDING_BOT_APPROVALS: usize = 6;
const MAX_PER_HOUR: usize = 20;
const MAX_PER_PERSON_10_MIN: usize = 3;
const MAX_ANSWER_CHARS: usize = 2500;
const MAX_REPLY_FAILURES: u32 = 5;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const MAX_COMMAND_OUTPUT: usize = 64 * 1024;

/// Secret store names for bot credentials.
pub(crate) const SLACK_APP_TOKEN_KEY: &str = "slack_app_token";
pub(crate) const GITHUB_TOKEN_KEY: &str = "github_bot_token";
pub(crate) const LINEAR_KEY: &str = "linear_api_key";
pub(crate) const DISCORD_TOKEN_KEY: &str = "discord_bot_token";

/// One request received from Slack, GitHub or Linear.
#[derive(Debug, Clone)]
pub(crate) struct Inbound {
    pub kind: ConnectorKind,
    pub event_id: String,
    pub origin: BotOrigin,
    pub text: String,
    /// The bot whose own phrase the request used, when the source found one.
    pub bot_hint: Option<String>,
    /// When the person posted it, when the source says (GitHub, Linear, Slack catch-up).
    pub posted_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Found by reading history after Noyce was off, not delivered live.
    pub caught_up: bool,
}

/// When this daemon started listening; requests posted before it were made while it was off.
pub(crate) static LISTENING_SINCE: std::sync::OnceLock<chrono::DateTime<chrono::Utc>> =
    std::sync::OnceLock::new();
/// Catch-up runs requests made while Noyce was off only when they are younger than this.
pub(crate) const OFFLINE_RUN_HOURS: i64 = 12;

/// When a request was made while Noyce was off (closed, or the computer asleep), if it was.
pub(crate) fn missed_at(
    inbound: &Inbound,
    config: &BotConnector,
) -> Option<chrono::DateTime<chrono::Utc>> {
    let at = inbound.posted_at?;
    if inbound.caught_up {
        return Some(at);
    }
    // Polled sources: older than two checks (plus slack), or from before Noyce started.
    let gap = i64::try_from(config.poll_seconds.max(30))
        .unwrap_or(3600)
        .saturating_mul(2)
        + 120;
    let before_start = LISTENING_SINCE.get().is_some_and(|since| at < *since);
    (before_start || chrono::Utc::now().signed_duration_since(at).num_seconds() > gap).then_some(at)
}

/// What happened to an inbound request.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Intake {
    /// Queued, or waiting for approval when the bot asks first; [`notify_tick`] posts the status.
    Accepted(Box<BotTask>),
    /// Not run; the text is a polite reply for the sender.
    Refused(String),
    /// Already handled (same event ID).
    Duplicate,
    /// The bot is off, or this place is not watched.
    Ignored,
}

/// API base URLs; tests point these at local fakes.
#[derive(Debug, Clone)]
pub(crate) struct Endpoints {
    pub slack_api: String,
    pub github_api: String,
    pub linear_api: String,
    /// Discord REST API base, with the version (`https://discord.com/api/v10`).
    pub discord_api: String,
    /// Noyce relay base for the one-computer-per-bot lease (`https://relay.noyce.dev`).
    pub lease_api: String,
    /// Noyce home, where bot memory lives.
    pub home: std::path::PathBuf,
    /// Dry run: replies are recorded here instead of being posted. Only tests set it.
    pub dry_run: Option<Arc<StdMutex<Vec<String>>>>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            // A live test harness may put a local recorder in front of Slack or GitHub; only a
            // loopback address is accepted, so a token cannot be sent anywhere else.
            slack_api: std::env::var("NOYCE_TEST_SLACK_API")
                .ok()
                .filter(|url| url.starts_with("http://127.0.0.1:"))
                .unwrap_or_else(|| crate::slack::DEFAULT_SLACK_API_BASE.to_owned()),
            github_api: std::env::var("NOYCE_TEST_GITHUB_API")
                .ok()
                .filter(|url| url.starts_with("http://127.0.0.1:"))
                .unwrap_or_else(|| "https://api.github.com".to_owned()),
            linear_api: "https://api.linear.app/graphql".to_owned(),
            discord_api: std::env::var("NOYCE_TEST_DISCORD_API")
                .ok()
                .filter(|url| url.starts_with("http://127.0.0.1:"))
                .unwrap_or_else(|| crate::discord::DEFAULT_API.to_owned()),
            lease_api: crate::bot_lease::default_api(),
            home: noyce_platform::noyce_home(),
            dry_run: None,
        }
    }
}

/// Credentials used to reply. Values never leave this process except to their own service.
#[derive(Clone, Default)]
pub(crate) struct Creds {
    pub slack_bot: Option<String>,
    pub slack_app: Option<String>,
    pub github: Option<String>,
    pub linear: Option<String>,
    pub discord: Option<String>,
}

impl std::fmt::Debug for Creds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Creds")
            .field("slack_bot", &self.slack_bot.is_some())
            .field("slack_app", &self.slack_app.is_some())
            .field("github", &self.github.is_some())
            .field("linear", &self.linear.is_some())
            .field("discord", &self.discord.is_some())
            .finish()
    }
}

pub(crate) fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent("noyce-bot")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

// ---------------------------------------------------------------------------------------------
// Live status shown in Automations, Bots.

/// Plain-words status of one bot's connection.
#[derive(Debug, Clone, Default, Serialize)]
pub(crate) struct ConnectorStatus {
    /// `off`, `connecting`, `connected`, `polling` or `error`.
    pub state: String,
    pub detail: String,
    pub poll_seconds: Option<u64>,
    pub last_event_at: Option<String>,
    pub last_check_at: Option<String>,
    pub last_error: Option<String>,
    pub recovery: Option<String>,
    /// Something that works, but not fully, such as replies without the bot's name.
    pub note: Option<String>,
    /// Why Slack mentions sent while Noyce was off cannot be read (a missing history scope).
    #[serde(default)]
    pub catch_up_note: Option<String>,
    /// When the current failure began; cleared once the connection works again.
    pub error_since: Option<String>,
}

type StatusKey = (String, &'static str);

static STATUS: LazyLock<StdMutex<HashMap<StatusKey, ConnectorStatus>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

pub(crate) const fn kind_name(kind: ConnectorKind) -> &'static str {
    match kind {
        ConnectorKind::Github => "github",
        ConnectorKind::Linear => "linear",
        ConnectorKind::Slack => "slack",
        ConnectorKind::Discord => "discord",
    }
}

const fn kind_label(kind: ConnectorKind) -> &'static str {
    match kind {
        ConnectorKind::Github => "GitHub",
        ConnectorKind::Linear => "Linear",
        ConnectorKind::Slack => "Slack",
        ConnectorKind::Discord => "Discord",
    }
}

pub(crate) fn set_status_for(
    profile_id: &str,
    kind: ConnectorKind,
    update: impl FnOnce(&mut ConnectorStatus),
) {
    let mut all = STATUS.lock().unwrap_or_else(PoisonError::into_inner);
    let status = all
        .entry((profile_id.to_owned(), kind_name(kind)))
        .or_default();
    let shown = |status: &ConnectorStatus| {
        (
            status.state.clone(),
            status.detail.clone(),
            status.last_error.clone(),
            status.note.clone(),
        )
    };
    let before = shown(status);
    update(status);
    if status.state == "error" {
        status.error_since.get_or_insert_with(now_rfc3339);
    } else {
        status.error_since = None;
    }
    // Open Bots tabs reload when what they show changes (connected, an error, a note), not
    // only on their own timer.
    let changed = shown(status) != before;
    drop(all);
    if changed {
        crate::changes::notify(&["bots"], Vec::new());
    }
}

/// Drops cached status entries for a deleted profile.
pub(crate) fn clear_profile_status(profile_id: &str) {
    let mut all = STATUS.lock().unwrap_or_else(PoisonError::into_inner);
    all.retain(|(pid, _), _| pid != profile_id);
}

/// A source whose bots are listening but cannot connect, for the Activity feed's "needs you".
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LostConnection {
    pub profile_id: String,
    pub kind: &'static str,
    pub label: &'static str,
    pub bots: Vec<String>,
    pub error: String,
    pub recovery: String,
    pub since: String,
}

/// Sources with listening bots that are failing now across all profiles. Worked out from live
/// state, so an entry disappears once the connection works again or the bots are turned off.
pub(crate) fn lost_connections(db: &Database) -> Vec<LostConnection> {
    let profile_ids = crate::bots::all_profile_ids(db);
    let all = STATUS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = Vec::new();
    for profile_id in profile_ids {
        let connectors: Vec<BotConnector> =
            crate::bots::load_json_for_profile(db, &profile_id, crate::bots::CONNECTORS_KEY)
                .unwrap_or_default();
        for kind in [
            ConnectorKind::Slack,
            ConnectorKind::Discord,
            ConnectorKind::Github,
            ConnectorKind::Linear,
        ] {
            let Some(status) = all
                .get(&(profile_id.clone(), kind_name(kind)))
                .filter(|s| s.state == "error")
            else {
                continue;
            };
            let bots: Vec<String> = connectors
                .iter()
                .filter(|c| c.kind == kind && c.enabled && c.intake)
                .map(BotConnector::display_name)
                .collect();
            if bots.is_empty() {
                continue;
            }
            out.push(LostConnection {
                profile_id: profile_id.clone(),
                kind: kind_name(kind),
                label: kind_label(kind),
                bots,
                error: status.last_error.clone().unwrap_or_default(),
                recovery: status.recovery.clone().unwrap_or_default(),
                since: status.error_since.clone().unwrap_or_else(now_rfc3339),
            });
        }
    }
    out
}

/// Records a failure with what to do about it for `profile_id`.
pub(crate) fn set_error_for(profile_id: &str, kind: ConnectorKind, error: &str, recovery: &str) {
    set_status_for(profile_id, kind, |status| {
        status.state = "error".into();
        status.last_error = Some(noyce_core::redact::redact_chat_content(error));
        status.recovery = Some(recovery.to_owned());
    });
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn status_snapshot() -> Value {
    status_snapshot_for(DEFAULT_PROFILE_ID)
}

/// Live status map (`slack`, `discord`, `github`, `linear`) for a single profile.
pub(crate) fn status_snapshot_for(profile_id: &str) -> Value {
    let all = STATUS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut map = serde_json::Map::new();
    for ((pid, kind), status) in &*all {
        if pid == profile_id {
            map.insert((*kind).to_owned(), json!(status));
        }
    }
    Value::Object(map)
}

// ---------------------------------------------------------------------------------------------
// Intake.

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn minutes_since(at: Option<&str>) -> i64 {
    at.and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map_or(i64::MAX, |at| {
            chrono::Utc::now().signed_duration_since(at).num_minutes()
        })
}

fn same(a: &str, b: &str) -> bool {
    a.trim()
        .eq_ignore_ascii_case(b.trim().trim_start_matches(['@', '#']))
        || a.trim()
            .trim_start_matches(['@', '#'])
            .eq_ignore_ascii_case(b.trim())
}

/// Who can ask: Slack and Discord by person or channel; GitHub and Linear by person in a watched place.
/// Whether the sender is on the bot's list by ID or email (not only in an open channel).
pub(crate) fn listed_person(
    config: &BotConnector,
    origin: &BotOrigin,
    email: Option<&str>,
) -> bool {
    config.allowed_users.iter().any(|allowed| {
        same(allowed, &origin.user_id) || email.is_some_and(|email| same(allowed, email))
    })
}

pub(crate) fn may_ask(config: &BotConnector, origin: &BotOrigin, email: Option<&str>) -> bool {
    let person = listed_person(config, origin, email);
    match config.kind {
        ConnectorKind::Slack | ConnectorKind::Discord => {
            person
                || config
                    .authorized_targets
                    .iter()
                    .any(|place| same(place, &origin.place))
        }
        ConnectorKind::Github | ConnectorKind::Linear => person,
    }
}

fn watched(config: &BotConnector, origin: &BotOrigin) -> bool {
    config.kind.chat()
        || config
            .authorized_targets
            .iter()
            .any(|place| same(place, &origin.place))
}

/// The bots that listen where `inbound` came from.
fn listening<'a>(connectors: &'a [BotConnector], inbound: &Inbound) -> Vec<&'a BotConnector> {
    connectors
        .iter()
        .filter(|config| {
            config.kind == inbound.kind
                && config.enabled
                && config.intake
                && watched(config, &inbound.origin)
        })
        .collect()
}

/// The name a refusal is signed with: the bot the request was for, or none when it named no
/// bot among several (the Slack app's own name then shows).
fn refusal_name(db: &Database, profile_id: &str, inbound: &Inbound) -> String {
    let connectors: Vec<BotConnector> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::CONNECTORS_KEY)
            .unwrap_or_default();
    route(&listening(&connectors, inbound), inbound)
        .map(|(config, _)| config.display_name())
        .unwrap_or_default()
}

/// Accepts, refuses or ignores one request in the default profile. `email` helps match Linear people by email.
#[cfg(test)]
pub(crate) fn intake(
    db: &Database,
    inbound: &Inbound,
    email: Option<&str>,
) -> Result<Intake, String> {
    intake_for_profile(db, DEFAULT_PROFILE_ID, inbound, email)
}

/// Accepts, refuses or ignores one request scoped to `profile_id`.
pub(crate) fn intake_for_profile(
    db: &Database,
    profile_id: &str,
    inbound: &Inbound,
    email: Option<&str>,
) -> Result<Intake, String> {
    let connectors: Vec<BotConnector> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::CONNECTORS_KEY)?;
    let listening = listening(&connectors, inbound);
    if listening.is_empty() {
        return Ok(Intake::Ignored);
    }
    let mut seen: Vec<String> =
        crate::bots::load_json_for_profile(db, profile_id, SEEN_KEY).unwrap_or_default();
    if seen.iter().any(|id| id == &inbound.event_id) {
        return Ok(Intake::Duplicate);
    }
    let mut tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::INBOX_KEY)?;
    if tasks
        .iter()
        .any(|task| task.connector == inbound.kind && task.event_id == inbound.event_id)
    {
        return Ok(Intake::Duplicate);
    }
    seen.push(inbound.event_id.clone());
    if seen.len() > MAX_SEEN {
        seen.drain(0..seen.len() - MAX_SEEN);
    }
    crate::bots::save_json_for_profile(db, profile_id, SEEN_KEY, &seen)?;
    set_status_for(profile_id, inbound.kind, |status| {
        status.last_event_at = Some(now_rfc3339())
    });

    let (config, text) = match route(&listening, inbound) {
        Ok(found) => found,
        Err(refusal) => return Ok(Intake::Refused(refusal)),
    };
    if !may_ask(config, &inbound.origin, email) {
        return Ok(Intake::Refused(
            "Sorry, you are not on the list of people who can ask this bot. Ask the owner to add you in Noyce.".into(),
        ));
    }
    // Asked while Noyce was off: recent requests run (and say so); older ones, or all of them
    // when the bot always asks again, get one reply asking the person to mention it again.
    let offline = missed_at(inbound, config);
    if let Some(at) = offline
        && (config.while_off == "ask_again"
            || chrono::Utc::now().signed_duration_since(at).num_hours() >= OFFLINE_RUN_HOURS)
    {
        return Ok(Intake::Refused(format!(
            "Noyce was offline when you asked (on {}). Mention me again if you still need this.",
            at.format("%-d %B %Y at %H:%M UTC")
        )));
    }
    let recent = |minutes: i64| {
        tasks.iter().filter(move |task| {
            task.connector == inbound.kind
                && task.origin.is_some()
                && minutes_since(task.created_at.as_deref()) < minutes
        })
    };
    if recent(60).count() >= MAX_PER_HOUR {
        return Ok(Intake::Refused(
            "This bot has had a lot of requests in the last hour, so it is pausing new ones. Please try again later.".into(),
        ));
    }
    if recent(10)
        .filter(|task| {
            task.origin
                .as_ref()
                .is_some_and(|origin| origin.user_id == inbound.origin.user_id)
        })
        .count()
        >= MAX_PER_PERSON_10_MIN
    {
        return Ok(Intake::Refused(
            "You have sent several requests in the last few minutes. Please wait a little before asking again.".into(),
        ));
    }
    let ask_first = config.asks_first();
    let waiting = crate::approvals::global()
        .pending()
        .iter()
        .filter(|approval| approval.agent == "bot")
        .count();
    if ask_first && waiting >= MAX_PENDING_BOT_APPROVALS {
        return Ok(Intake::Refused(
            "Several requests are already waiting for the owner to approve them. Please try again later.".into(),
        ));
    }
    if config.repo.is_empty() {
        return Ok(Intake::Refused(
            "This bot is not fully set up yet, so it cannot take requests. The owner needs to choose a project folder in Noyce.".into(),
        ));
    }

    let runs = crate::automation_runs::load(db)?;
    let earlier = match earlier_work(&tasks, &runs, config, inbound) {
        Thread::Busy => {
            return Ok(Intake::Refused(
                "I am still working on the last request in this thread. Please ask again when it is done.".into(),
            ));
        }
        Thread::Continue(task, run) => Some((task.clone(), run.id.clone())),
        Thread::Fresh => None,
    };

    let text: String = text.trim().chars().take(8000).collect();
    let id = crate::bots::new_id();
    let host_id = crate::bot_lease::host_id(&noyce_platform::noyce_home());
    let mut task = BotTask {
        id: id.clone(),
        event_id: inbound.event_id.clone(),
        connector: inbound.kind,
        target: inbound.origin.place.clone(),
        branch: format!("bot/{id}"),
        untrusted_summary: summary_line(&text),
        untrusted_text: noyce_core::redact::redact_chat_content(&text),
        state: BotTaskState::Staged,
        spent_usd: 0.0,
        test_evidence: None,
        write_approved: false,
        last_error: None,
        session_id: None,
        run_id: None,
        origin: Some(inbound.origin.clone()),
        notified: Vec::new(),
        reply_failures: 0,
        created_at: Some(now_rfc3339()),
        answer: None,
        bot_id: config.bot_id(),
        bot_name: config.display_name(),
        plan: config.plan(),
        attempt: 0,
        fallback_notes: Vec::new(),
        status_ref: None,
        worktree: None,
        wants_pr: false,
        pr_url: None,
        pr_number: None,
        outcome: None,
        continues: None,
        channel_only: !listed_person(config, &inbound.origin, email),
        offline: offline.is_some(),
        profile_id: profile_id.to_owned(),
        host_id: Some(host_id),
    };
    task.wants_pr = match config.open_prs.as_str() {
        "never" => false,
        "always" => true,
        _ => crate::bots::asks_for_pr(&text),
    };
    // A follow-up continues the earlier run's chat, worktree and branch, and its pull request.
    let context = if let Some((before, run_id)) = &earlier {
        task.continues = Some(run_id.clone());
        task.worktree.clone_from(&before.worktree);
        task.pr_url.clone_from(&before.pr_url);
        task.pr_number.clone_from(&before.pr_number);
        task.wants_pr = config.open_prs != "never" && (task.wants_pr || before.pr_url.is_some());
        task.plan = before
            .plan
            .get(before.attempt)
            .cloned()
            .into_iter()
            .collect();
        String::new()
    } else {
        thread_context(&tasks, inbound.kind, &inbound.origin)
    };
    // People the owner listed run right away unless the bot asks first.
    let approval = if ask_first {
        create_approval(&task)
    } else {
        None
    };
    match crate::bots::stage_worker_with(db, config, &task, approval.clone(), &context) {
        Ok(mut run) => {
            if !ask_first {
                run.status = RunStatus::Queued;
                crate::automation_runs::save_one(db, &run)?;
            }
            if task.worktree.is_none() {
                task.worktree = Some(run.id.clone());
            }
            task.session_id = Some(run.session_id);
            task.run_id = Some(run.id);
        }
        Err(message) => {
            if let Some(approval) = &approval {
                crate::approvals::global().cancel(approval);
            }
            return Ok(Intake::Refused(format!(
                "Noyce could not queue this request: {message} The owner can check the bot setup in Noyce."
            )));
        }
    }
    tasks.push(task.clone());
    prune(&mut tasks);
    crate::bots::save_json_for_profile(db, profile_id, crate::bots::INBOX_KEY, &tasks)?;
    Ok(Intake::Accepted(Box::new(task)))
}

/// What a new request in a thread means for the bot's earlier work there.
enum Thread<'a> {
    /// No earlier work to continue: a new run in a new worktree.
    Fresh,
    /// The earlier request in this thread is still running.
    Busy,
    /// Continue the earlier run's chat, worktree and branch.
    Continue(&'a BotTask, &'a AutomationRun),
}

/// Finds the bot's latest request in the same Slack thread, GitHub issue or pull request (also
/// the pull request it opened), or Linear issue. Its work continues until its worktree is merged
/// or discarded; after that, or for one-shot command profiles, a request starts fresh.
fn earlier_work<'a>(
    tasks: &'a [BotTask],
    runs: &'a [AutomationRun],
    config: &BotConnector,
    inbound: &Inbound,
) -> Thread<'a> {
    let here = &inbound.origin;
    let Some(task) = tasks.iter().rev().find(|task| {
        task.connector == inbound.kind
            && task.bot_id == config.bot_id()
            && task.origin.as_ref().is_some_and(|origin| {
                origin.place == here.place
                    && (origin.thread == here.thread
                        || inbound.kind == ConnectorKind::Github
                            && task.pr_number.as_deref() == Some(here.thread.as_str()))
            })
    }) else {
        return Thread::Fresh;
    };
    let Some(run) = task
        .run_id
        .as_deref()
        .and_then(|id| runs.iter().find(|run| run.id == id))
    else {
        return Thread::Fresh;
    };
    if run.status.active() && run.status != RunStatus::AwaitingApproval {
        return Thread::Busy;
    }
    if run.status.active() || !run.launched || run.request.agent.starts_with("cli:") {
        return Thread::Fresh;
    }
    let key = crate::automation_runs::worktree_key(runs, run);
    match crate::worktree_session::load_record(&crate::worktree_session::managed_root(), &key) {
        Some(record) if !record.archived => Thread::Continue(task, run),
        _ => Thread::Fresh,
    }
}

/// Picks which bot a request is for, and the request text without the bot's name.
///
/// A request picks a bot by starting with its word ("reviewer, why does CI fail?") or by using
/// that bot's own phrase. Otherwise the only bot listening there takes it, or the one bot that
/// has no word. When several bots could answer and none was named, the sender is told the
/// names to use and nothing runs.
pub(crate) fn route<'a>(
    listening: &[&'a BotConnector],
    inbound: &Inbound,
) -> Result<(&'a BotConnector, String), String> {
    let text = inbound.text.trim();
    let first = text
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .trim_start_matches('@')
        .trim_end_matches([',', ':', '.', '!', '?'])
        .to_lowercase();
    if !first.is_empty()
        && let Some(config) = listening.iter().find(|config| config.alias == first)
    {
        let rest = text
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest)
            .trim();
        let rest = if rest.is_empty() {
            "(asked without a question)"
        } else {
            rest
        };
        return Ok((config, rest.to_owned()));
    }
    if let Some(config) = inbound
        .bot_hint
        .as_deref()
        .and_then(|hint| listening.iter().find(|config| config.bot_id() == hint))
    {
        return Ok((config, text.to_owned()));
    }
    if let [only] = listening {
        return Ok((only, text.to_owned()));
    }
    let unnamed: Vec<&&BotConnector> = listening.iter().filter(|c| c.alias.is_empty()).collect();
    if let [default] = unnamed.as_slice() {
        return Ok((default, text.to_owned()));
    }
    let names: Vec<String> = listening
        .iter()
        .filter(|config| !config.alias.is_empty())
        .map(|config| {
            format!(
                "{} (start with \"{}\")",
                config.display_name(),
                config.alias
            )
        })
        .collect();
    Err(format!(
        "Several bots answer here, so please say which one you mean: {}. Nothing was run.",
        names.join(", ")
    ))
}

fn summary_line(text: &str) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    noyce_core::redact::redact_chat_content(&flat.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Earlier questions and answers from the same thread, oldest first.
fn thread_context(tasks: &[BotTask], kind: ConnectorKind, origin: &BotOrigin) -> String {
    let earlier: Vec<String> = tasks
        .iter()
        .filter(|task| {
            task.connector == kind
                && task.origin.as_ref().is_some_and(|other| {
                    other.place == origin.place && other.thread == origin.thread
                })
        })
        .rev()
        .take(4)
        .map(|task| {
            let question: String = task.untrusted_text.chars().take(1000).collect();
            match &task.answer {
                Some(answer) => format!(
                    "Asked: {question}\nAnswered: {}",
                    answer.chars().take(1000).collect::<String>()
                ),
                None => format!("Asked: {question}"),
            }
        })
        .collect();
    earlier.into_iter().rev().collect::<Vec<_>>().join("\n\n")
}

fn prune(tasks: &mut Vec<BotTask>) {
    while tasks.len() > MAX_TASKS {
        let Some(index) = tasks.iter().position(|task| {
            matches!(
                task.state,
                BotTaskState::Completed | BotTaskState::Stopped | BotTaskState::NeedsRetry
            )
        }) else {
            break;
        };
        tasks.remove(index);
    }
}

fn approval_summary(task: &BotTask) -> String {
    let Some(origin) = &task.origin else {
        return format!("Bot request: {}", task.untrusted_summary);
    };
    let who = if origin.user_name.is_empty() {
        origin.user_id.as_str()
    } else {
        origin.user_name.as_str()
    };
    let bot = if task.bot_name.is_empty() {
        format!("{} bot", kind_label(task.connector))
    } else {
        task.bot_name.clone()
    };
    let base = format!(
        "{bot} asked by {who} in {}: {}",
        origin.place_label, task.untrusted_summary
    );
    if task.profile_id == DEFAULT_PROFILE_ID || task.profile_id.is_empty() {
        base
    } else {
        format!("[{}] {base}", task.profile_id)
    }
}

fn create_approval(task: &BotTask) -> Option<String> {
    crate::approvals::global()
        .create(
            "bot",
            &task.id,
            "Bot request",
            &approval_summary(task),
            APPROVAL_HOLD_SECS,
        )
        .ok()
        .map(|approval| approval.id)
}

/// Advances a bot run waiting for approval. Returns `true` when the run moved on.
///
/// Only an explicit allow (Approvals bar, phone, or Approve in Runs) starts it. A decline stops
/// it; a request lost when Noyce restarted is asked again rather than run.
pub(crate) fn approval_step(db: &Database, run: &mut AutomationRun) -> Result<bool, String> {
    use noyce_core::approval::State;
    let state = run
        .approval_id
        .as_deref()
        .and_then(|id| crate::approvals::global().state(id));
    match state {
        Some(State::Allowed) => {
            run.status = RunStatus::Queued;
            Ok(true)
        }
        Some(State::Pending) => Ok(false),
        Some(State::Denied) => {
            run.status = RunStatus::Stopped;
            run.error = Some("Declined in Noyce.".into());
            Ok(true)
        }
        Some(State::Expired) => {
            run.status = RunStatus::Failed;
            run.error =
                Some("Nobody approved this request within 24 hours, so it was not run.".into());
            Ok(true)
        }
        Some(State::AllowedForProviderSession | State::Cancelled) | None => {
            // Lost after a restart, or the approvals list was full: ask again.
            let profile_id = run
                .request
                .profile_id
                .as_deref()
                .unwrap_or(DEFAULT_PROFILE_ID);
            let tasks: Vec<BotTask> =
                crate::bots::load_json_for_profile(db, profile_id, crate::bots::INBOX_KEY)
                    .unwrap_or_default();
            let Some(task) = tasks.iter().find(|task| task.id == run.request.source_id) else {
                return Ok(false);
            };
            if let Some(id) = create_approval(task) {
                run.approval_id = Some(id);
                crate::automation_runs::save_one(db, run)?;
            }
            Ok(false)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// One-shot CLI profile runs ("cli:<profile id>").

enum CommandSlot {
    Running(tokio::task::AbortHandle),
    Done(Result<String, String>),
}

static COMMANDS: LazyLock<StdMutex<HashMap<String, CommandSlot>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

fn commands() -> std::sync::MutexGuard<'static, HashMap<String, CommandSlot>> {
    COMMANDS.lock().unwrap_or_else(PoisonError::into_inner)
}

fn load_profile(db: &Database, id: &str) -> Result<noyce_adapters::generic_cli::Profile, String> {
    let rows = db.generic_cli_profiles().map_err(|e| e.to_string())?;
    let row = rows
        .into_iter()
        .find(|row| row["id"].as_str() == Some(id))
        .ok_or("The CLI profile this bot uses was deleted. Choose another agent for the bot.")?;
    serde_json::from_value(row)
        .map_err(|_| "The saved CLI profile is invalid. Recreate it in Settings.".to_owned())
}

/// Starts a one-shot CLI profile run: the request goes to standard input, the output is the answer.
pub(crate) async fn start_command(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) {
    let id = run.request.agent.trim_start_matches("cli:").to_owned();
    let profile = load_profile(&*db.lock().await, &id);
    let profile = match profile {
        Ok(profile) => profile,
        Err(error) => {
            run.status = RunStatus::Failed;
            run.error = Some(error);
            return;
        }
    };
    let repo = if run.request.source == "job" {
        let folder = std::path::Path::new(&run.request.repo);
        if !folder.is_dir() {
            run.status = RunStatus::Failed;
            run.error = Some(
                "The project folder is unavailable. Edit the task and choose an existing folder."
                    .into(),
            );
            return;
        }
        run.in_folder = crate::automation_runs::works_in_folder(&run.request).await;
        match crate::worktree_api::prepare_launch(
            folder,
            &run.session_id,
            !run.in_folder,
            Some(&format!("automation/{}", run.id)),
        )
        .await
        {
            Ok(Some(tree)) => tree.cwd,
            Ok(None) => run.request.repo.clone(),
            Err(error) => {
                run.status = RunStatus::Failed;
                run.error = Some(error.to_string());
                return;
            }
        }
    } else {
        run.request.repo.clone()
    };
    let folder = std::path::Path::new(&repo);
    let ready = match (run.request.source.as_str(), run.in_folder) {
        ("job", true) => crate::automation_runs::clear_report(folder).await,
        ("job", false) => crate::automation_runs::prepare_report(folder).await,
        _ => Ok(()),
    };
    if let Err(error) = ready {
        run.status = RunStatus::Failed;
        run.error = Some(error);
        return;
    }
    if run.request.source == "job" {
        let guard = db.lock().await;
        if let Err(error) = guard
            .save_conversation_launch(&run.session_id, "generic-cli", &repo, None)
            .and_then(|()| guard.rename_chat(&run.session_id, &run.request.name))
        {
            run.status = RunStatus::Failed;
            run.error = Some(error.to_string());
            return;
        }
        run.launched = true;
    }
    let prompt = crate::api::generic_cli::automation_prompt(&profile, &run.request.prompt);
    let run_id = run.id.clone();
    let timeout = if run.request.source == "job" {
        Duration::from_secs(12 * 60 * 60)
    } else {
        COMMAND_TIMEOUT
    };
    let task = tokio::spawn({
        let run_id = run_id.clone();
        async move {
            let result = run_profile(&profile, &repo, &prompt, timeout).await;
            let mut all = commands();
            if matches!(all.get(&run_id), Some(CommandSlot::Running(_))) {
                all.insert(run_id, CommandSlot::Done(result));
            }
        }
    });
    commands().insert(run_id, CommandSlot::Running(task.abort_handle()));
    run.status = RunStatus::Running;
    run.submitted_at = Some(now_rfc3339());
    run.started_at = run.submitted_at.clone();
}

/// Applies a finished CLI run. Returns `false` while it is still running.
pub(crate) fn finish_command(run: &mut AutomationRun) -> bool {
    let mut all = commands();
    match all.get(&run.id) {
        Some(CommandSlot::Running(_)) => false,
        Some(CommandSlot::Done(_)) => {
            if let Some(CommandSlot::Done(result)) = all.remove(&run.id) {
                match result {
                    Ok(output) => {
                        run.status = RunStatus::Completed;
                        run.output = Some(output);
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error);
                    }
                }
            }
            true
        }
        None => {
            run.status = RunStatus::Failed;
            run.error = Some(
                "Noyce restarted while this command was running, so its result was lost. Ask again to retry."
                    .into(),
            );
            true
        }
    }
}

pub(crate) fn cancel_command(run_id: &str) {
    if let Some(CommandSlot::Running(handle)) = commands().remove(run_id) {
        handle.abort();
    }
}

async fn run_profile(
    profile: &noyce_adapters::generic_cli::Profile,
    repo: &str,
    prompt: &str,
    timeout: Duration,
) -> Result<String, String> {
    use tokio::io::AsyncWriteExt;
    let is_wsl = noyce_pty::wsl::target(std::path::Path::new(repo)).is_some();
    let launch_profile = profile.clone();
    let launch_repo = std::path::PathBuf::from(repo);
    let launch = tokio::task::spawn_blocking(move || {
        crate::api::generic_cli::prepare(launch_profile, &launch_repo, false)
    })
    .await
    .map_err(|_| "Could not prepare the CLI profile. Try again.".to_owned())??;
    if launch.acp.is_some() {
        return Err(crate::api::generic_cli::ACP_NEEDS_A_CHAT.to_owned());
    }
    let mut cmd = tokio::process::Command::from(noyce_platform::executables::background_command(
        &launch.command.executable,
    ));
    cmd.args(&launch.command.arguments)
        .envs(launch.env.iter().map(|(key, value)| (key, value)))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if !is_wsl {
        cmd.current_dir(&launch.cwd);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("The CLI profile's command could not start: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        // A command that ignores its input may close it early; that is not a failure.
        let _ = stdin.write_all(prompt.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }
    let output = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| {
            format!(
                "The command ran for more than {} minutes and was stopped.",
                timeout.as_secs() / 60
            )
        })?
        .map_err(|e| format!("The command could not be read: {e}"))?;
    let bounded = |bytes: &[u8]| {
        let end = bytes.len().min(MAX_COMMAND_OUTPUT);
        noyce_core::redact::redact_chat_content(String::from_utf8_lossy(&bytes[..end]).trim())
    };
    if output.status.success() {
        Ok(bounded(&output.stdout))
    } else {
        let stderr = bounded(&output.stderr);
        let tail: String = stderr
            .chars()
            .rev()
            .take(400)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if noyce_pty::claude_token::is_auth_failure(&stderr) {
            return Err(format!(
                "{} {tail}",
                crate::vendor_limits::signed_out_run(&format!("cli:{}", profile.id))
            )
            .trim_end()
            .to_owned());
        }
        Err(format!(
            "The command exited with code {}. {tail}",
            output.status.code().unwrap_or(-1)
        ))
    }
}

// ---------------------------------------------------------------------------------------------
// Replies.

/// Posts `text` back where the request came from for `profile_id`, with secrets removed, as the
/// bot `name`, and returns a reference to the new message (Slack ts or comment ID) so it can be
/// edited later.
///
/// Slack shows `name` as the sender when the app has the chat:write.customize scope; otherwise
/// the app's own name, and setup says so. GitHub and Linear replies start with the name.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn reply_for_profile(
    profile_id: &str,
    endpoints: &Endpoints,
    creds: &Creds,
    kind: ConnectorKind,
    origin: &BotOrigin,
    name: &str,
    text: &str,
    approval: Option<&str>,
) -> Result<String, String> {
    let text = noyce_core::redact::redact_chat_content(text);
    let client = http();
    let signed = signed(name, &text);
    if let Some(log) = &endpoints.dry_run {
        let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
        log.push(format!(
            "{} {} to {}: {signed}{}",
            kind_name(kind),
            origin.place_label,
            origin.user_name,
            if approval.is_some() {
                " [Approve] [Deny]"
            } else {
                ""
            }
        ));
        return Ok(format!("dry-{}", log.len()));
    }
    match kind {
        ConnectorKind::Slack => {
            let token = creds.slack_bot.as_deref().ok_or(
                "Slack replies need the bot token. Add it in Settings, Slack (bot token mode).",
            )?;
            let username = Some(name).filter(|name| !name.is_empty());
            let first = crate::slack_socket::post_reply(
                &client,
                &endpoints.slack_api,
                token,
                &origin.place,
                &origin.thread,
                &text,
                username,
            )
            .await;
            let (shown, ts) = match first {
                // An app without chat:write.customize may refuse a custom name: post as the app.
                Err(error) if error.contains(crate::slack_socket::NAME_SCOPE) => {
                    crate::slack_socket::post_reply(
                        &client,
                        &endpoints.slack_api,
                        token,
                        &origin.place,
                        &origin.thread,
                        &text,
                        None,
                    )
                    .await?
                }
                other => other?,
            };
            if username.is_some() {
                set_status_for(profile_id, ConnectorKind::Slack, |status| {
                    status.note = (!shown).then(|| format!(
                        "Slack replies show your Slack app's name, not each bot's name. To show bot names, add the {} scope to the app and reinstall it.",
                        crate::slack_socket::NAME_SCOPE
                    ));
                });
            }
            Ok(ts)
        }
        ConnectorKind::Github => {
            let token = creds
                .github
                .as_deref()
                .ok_or("GitHub replies need a sign-in. Run gh auth login, or add a token.")?;
            crate::github_bot::post_comment(
                &client,
                &endpoints.github_api,
                token,
                &origin.place,
                &origin.thread,
                &signed,
            )
            .await
            .map(|id| id.to_string())
        }
        ConnectorKind::Linear => {
            let key = creds
                .linear
                .as_deref()
                .ok_or("Linear replies need an API key. Add one in the bot's setup.")?;
            crate::linear_bot::post_comment(
                &client,
                &endpoints.linear_api,
                key,
                &origin.thread,
                &signed,
            )
            .await
        }
        ConnectorKind::Discord => {
            let token = creds
                .discord
                .as_deref()
                .ok_or("Discord replies need the bot token. Paste it in Settings, Discord.")?;
            crate::discord::post_reply(
                &client,
                &endpoints.discord_api,
                token,
                origin,
                &signed,
                approval,
            )
            .await
        }
    }
}

/// GitHub, Linear and Discord show one account for every bot, so their messages start with its name.
fn signed(name: &str, text: &str) -> String {
    if name.is_empty() {
        text.to_owned()
    } else {
        format!("**{name}** (Noyce bot): {text}")
    }
}

/// Replaces the text of the message `reference` that [`reply`] posted earlier.
#[allow(clippy::too_many_arguments)]
async fn edit(
    endpoints: &Endpoints,
    creds: &Creds,
    kind: ConnectorKind,
    origin: &BotOrigin,
    name: &str,
    reference: &str,
    text: &str,
    approval: Option<&str>,
) -> Result<(), String> {
    let text = noyce_core::redact::redact_chat_content(text);
    let client = http();
    let signed = signed(name, &text);
    if let Some(log) = &endpoints.dry_run {
        let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
        log.push(format!(
            "{} {} to {} (edit {reference}): {signed}{}",
            kind_name(kind),
            origin.place_label,
            origin.user_name,
            if approval.is_some() {
                " [Approve] [Deny]"
            } else {
                ""
            }
        ));
        return Ok(());
    }
    match kind {
        ConnectorKind::Slack => {
            let token = creds
                .slack_bot
                .as_deref()
                .ok_or("Slack replies need the bot token. Add it in Settings, Slack.")?;
            crate::slack_socket::update_message(
                &client,
                &endpoints.slack_api,
                token,
                &origin.place,
                reference,
                &text,
            )
            .await
        }
        ConnectorKind::Github => {
            let token = creds
                .github
                .as_deref()
                .ok_or("GitHub replies need a sign-in. Run gh auth login, or add a token.")?;
            crate::github_bot::update_comment(
                &client,
                &endpoints.github_api,
                token,
                &origin.place,
                reference,
                &signed,
            )
            .await
        }
        ConnectorKind::Linear => {
            let key = creds
                .linear
                .as_deref()
                .ok_or("Linear replies need an API key. Add one in the bot's setup.")?;
            crate::linear_bot::update_comment(
                &client,
                &endpoints.linear_api,
                key,
                reference,
                &signed,
            )
            .await
        }
        ConnectorKind::Discord => {
            let token = creds
                .discord
                .as_deref()
                .ok_or("Discord replies need the bot token. Paste it in Settings, Discord.")?;
            crate::discord::update_message(
                &client,
                &endpoints.discord_api,
                token,
                origin,
                reference,
                &signed,
                approval,
            )
            .await
        }
    }
}

/// The agent's answer for a finished run: a one-shot command's output, or the latest
/// assistant message of its chat.
pub(crate) fn run_answer(db: &Database, run: &AutomationRun) -> Option<String> {
    run.output
        .clone()
        .or_else(|| transcript_answer(db, run))
        .filter(|answer| !answer.trim().is_empty())
}

/// Latest assistant message of an interactive run, if the transcript has one.
fn transcript_answer(db: &Database, run: &AutomationRun) -> Option<String> {
    let events = db
        .conversation_chat(&run.session_id, Some(200), None)
        .ok()?;
    events
        .iter()
        .rev()
        .find(|event| {
            event.role == noyce_core::ChatRole::Assistant && !event.content.trim().is_empty()
        })
        .map(|event| event.content.clone())
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}\n(The answer was cut short here.)")
}

/// What a request's one status message should say now, as `(stage, text)`, plus the answer to
/// post as its own message once the run is done. `None` while nothing should change.
fn pending_reply(
    db: &Database,
    task: &BotTask,
    run: Option<&AutomationRun>,
) -> Option<(&'static str, String, Option<String>)> {
    let run = run?;
    let (stage, text, answer) = match run.status {
        RunStatus::AwaitingApproval => (
            "waiting",
            "Waiting for the owner to approve this.".to_owned(),
            None,
        ),
        RunStatus::Queued
        | RunStatus::Launching
        | RunStatus::WaitingForAgent
        | RunStatus::Delivering
        | RunStatus::Running
        | RunStatus::Stopping => ("working", "Working on it.".to_owned(), None),
        RunStatus::Failed
            if task.attempt + 1 < task.plan.len() && fallback_reason(run, "").is_some() =>
        {
            return None;
        }
        // Noyce looks at what the run changed (and opens its pull request) before answering.
        RunStatus::Completed if crate::bot_publish::due(task, run) => {
            ("working", "Working on it.".to_owned(), None)
        }
        RunStatus::Completed => {
            let mut parts = Vec::new();
            if let Some(answer) = run_answer(db, run) {
                parts.push(clip(&answer, MAX_ANSWER_CHARS));
            }
            if let Some(note) = task.fallback_notes.last() {
                parts.push(format!("({note})"));
            }
            if let Some(outcome) = &task.outcome {
                parts.push(outcome.clone());
            }
            if run_answer(db, run).is_none() && task.outcome.is_none() {
                (
                    "done",
                    "Done. The agent finished without a written answer.".to_owned(),
                    None,
                )
            } else {
                ("done", "Done.".to_owned(), Some(parts.join("\n\n")))
            }
        }
        RunStatus::Failed => (
            "failed",
            format!(
                "Could not finish: {}.",
                run.error
                    .as_deref()
                    .unwrap_or("the agent stopped unexpectedly")
                    .trim()
                    .trim_end_matches('.')
            ),
            None,
        ),
        RunStatus::Stopped if !run.launched && run.output.is_none() => (
            "declined",
            "The owner declined this request, so nothing ran.".to_owned(),
            None,
        ),
        RunStatus::Stopped => (
            "stopped",
            match run.error.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
                Some(reason) => format!("Could not finish. {}.", reason.trim_end_matches('.')),
                None => "Could not finish: it was stopped in Noyce or with /noyce stop. Ask again to start it over.".to_owned(),
            },
            None,
        ),
    };
    let posted = |item: &str| task.notified.iter().any(|done| done == item);
    // A request made while Noyce was off says so in its first status.
    let text = match stage {
        "working" if task.offline => "Noyce was offline when you asked; starting now.".to_owned(),
        "waiting" if task.offline => {
            "Noyce was offline when you asked; waiting for the owner to approve this.".to_owned()
        }
        _ => text,
    };
    let answer = answer.filter(|_| !posted("answer"));
    (!posted(stage) || answer.is_some()).then_some((stage, text, answer))
}

/// Why the agent working on a run cannot finish it, when another agent should take over:
/// usage limit reached, not installed, not signed in, or failed to start.
pub(crate) fn fallback_reason(run: &AutomationRun, label: &str) -> Option<String> {
    let active = matches!(
        run.status,
        RunStatus::WaitingForAgent | RunStatus::Delivering | RunStatus::Running
    );
    if run.limit_hit && (active || run.status == RunStatus::Failed) {
        return Some(format!("{label} reached its usage limit"));
    }
    if run.status == RunStatus::WaitingForAgent && run.needs_you.is_some() {
        return Some(format!(
            "{label} is waiting for a sign-in or setup question on this computer"
        ));
    }
    if run.status != RunStatus::Failed {
        return None;
    }
    let error = run.error.as_deref().unwrap_or_default().to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| error.contains(word));
    // Problems another agent would hit too.
    if has(&[
        "approve",
        "project folder",
        "budget",
        "more than 10 minutes",
        "time limit",
        "restarted",
    ]) {
        return None;
    }
    if has(&[
        "usage limit",
        "rate limit",
        "limit reached",
        "hit your limit",
        "quota",
        "429",
        "out of credits",
        "too many requests",
    ]) {
        return Some(format!("{label} reached its usage limit"));
    }
    if has(&[
        "not signed in",
        "not logged in",
        "log in",
        "login",
        "sign in",
        "unauthorized",
        "authentication",
        "api key",
    ]) {
        return Some(format!("{label} is not signed in on this computer"));
    }
    if has(&[
        "could not be found",
        "not found",
        "no such file",
        "not installed",
        "is not recognized",
    ]) {
        return Some(format!("{label} is not installed on this computer"));
    }
    // A launch that never reached the agent (an interactive run never started, or a one-shot
    // command that could not start).
    if (!run.launched && !run.request.agent.starts_with("cli:")) || has(&["could not start"]) {
        return Some(format!("{label} could not start"));
    }
    None
}

/// Hands requests whose agent hit a limit, is missing, or could not start to the bot's next
/// fallback. The owner already approved the request; the same prompt goes to the next agent.
pub(crate) async fn fallback_tick(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let candidates: Vec<(String, String, AutomationRun, String)> = {
        let guard = db.lock().await;
        let runs = crate::automation_runs::load(&guard)?;
        let mut out = Vec::new();
        for profile_id in crate::bots::all_profile_ids(&guard) {
            let tasks: Vec<BotTask> =
                crate::bots::load_json_for_profile(&guard, &profile_id, crate::bots::INBOX_KEY)?;
            for task in tasks
                .iter()
                .filter(|task| task.attempt + 1 < task.plan.len())
            {
                let Some(run) = runs
                    .iter()
                    .find(|run| Some(&run.id) == task.run_id.as_ref())
                else {
                    continue;
                };
                let Some(choice) = task.plan.get(task.attempt) else {
                    continue;
                };
                let label = crate::bots::agent_label(&guard, choice);
                out.push((profile_id.clone(), task.id.clone(), run.clone(), label));
            }
        }
        out
    };
    let mut moves = Vec::new();
    for (profile_id, task_id, mut run, label) in candidates {
        // An agent can show its usage limit before it ever takes the prompt; read the screen.
        if run.launched
            && matches!(
                run.status,
                RunStatus::WaitingForAgent | RunStatus::Delivering | RunStatus::Running
            )
            && let Ok(record) = noyce_pty::load_session_record(&run.session_id)
            && noyce_pty::limit_message(&record).await.is_some()
        {
            run.limit_hit = true;
        }
        if let Some(reason) = fallback_reason(&run, &label) {
            moves.push((profile_id, task_id, run, reason));
        }
    }
    for (profile_id, task_id, run, reason) in moves {
        if matches!(
            run.status,
            RunStatus::WaitingForAgent | RunStatus::Delivering | RunStatus::Running
        ) {
            let stopped = crate::automation_runs::command(
                db,
                &json!({"type":"automation_run_action", "id":run.id, "action":"stop"}),
            )
            .await;
            if stopped["type"] == "error" || stopped["run"]["status"] != "stopped" {
                continue;
            }
        }
        let guard = db.lock().await;
        let mut tasks: Vec<BotTask> =
            crate::bots::load_json_for_profile(&guard, &profile_id, crate::bots::INBOX_KEY)?;
        let Some(task) = tasks.iter_mut().find(|task| task.id == task_id) else {
            continue;
        };
        let Some(next) = task.plan.get(task.attempt + 1).cloned() else {
            continue;
        };
        let mut request = run.request.clone();
        request.agent = next.agent.clone();
        request.event_key = format!("{}:fallback-{}", task.event_id, task.attempt + 1);
        request.profile_id.get_or_insert_with(|| profile_id.clone());
        let next_label = crate::bots::agent_label(&guard, &next);
        // Same approved request, next agent: no second approval for the same question.
        let mut queued = match crate::automation_runs::enqueue(&guard, request, None) {
            Ok(queued) => queued,
            Err(error) => {
                task.last_error = Some(format!(
                    "{reason}, and {next_label} could not be queued: {error}"
                ));
                crate::bots::save_json_for_profile(
                    &guard,
                    &profile_id,
                    crate::bots::INBOX_KEY,
                    &tasks,
                )?;
                continue;
            }
        };
        queued.status = RunStatus::Queued;
        crate::automation_runs::save_one(&guard, &queued)?;
        task.attempt += 1;
        task.fallback_notes
            .push(format!("{reason}, so {next_label} answered instead."));
        task.session_id = Some(queued.session_id.clone());
        task.run_id = Some(queued.id.clone());
        task.state = BotTaskState::Staged;
        crate::bots::save_json_for_profile(&guard, &profile_id, crate::bots::INBOX_KEY, &tasks)?;
        tracing::info!("bot request moved to its fallback agent");
    }
    Ok(())
}

fn owes_replies_for_profile(db: &Database, profile_id: &str) -> bool {
    let tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::INBOX_KEY)
            .unwrap_or_default();
    let runs = crate::automation_runs::load(db).unwrap_or_default();
    tasks.iter().any(|task| {
        task.origin.is_some()
            && task.reply_failures < MAX_REPLY_FAILURES
            && task
                .run_id
                .as_deref()
                .and_then(|id| runs.iter().find(|run| run.id == id))
                .is_some_and(|run| pending_reply(db, task, Some(run)).is_some())
    })
}

/// Posts owed status replies for the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn notify_tick(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
) -> Result<(), String> {
    notify_tick_for_profile(db, DEFAULT_PROFILE_ID, endpoints, creds).await
}

/// Posts owed status replies and records them for `profile_id`. Keeps each bot's memory of finished requests.
pub(crate) async fn notify_tick_for_profile(
    db: &Arc<Mutex<Database>>,
    profile_id: &str,
    endpoints: &Endpoints,
    creds: &Creds,
) -> Result<(), String> {
    fallback_tick(db).await?;
    crate::bot_publish::publish_tick(db).await?;
    struct Owed {
        task_id: String,
        kind: ConnectorKind,
        origin: BotOrigin,
        name: String,
        status_ref: Option<String>,
        stage: &'static str,
        text: String,
        answer: Option<String>,
        /// Approve and Deny buttons, where the source has them (Discord).
        approval: Option<String>,
    }
    let owed: Vec<Owed> = {
        let guard = db.lock().await;
        let tasks: Vec<BotTask> =
            crate::bots::load_json_for_profile(&guard, profile_id, crate::bots::INBOX_KEY)?;
        let runs = crate::automation_runs::load(&guard)?;
        tasks
            .iter()
            .filter(|task| task.reply_failures < MAX_REPLY_FAILURES)
            // Only the lease-holding host posts replies for this profile and connector.
            .filter(|task| crate::bot_lease::may_reply(profile_id, task.connector))
            .filter_map(|task| {
                let origin = task.origin.clone()?;
                let run = task
                    .run_id
                    .as_deref()
                    .and_then(|id| runs.iter().find(|run| run.id == id));
                let (stage, text, answer) = pending_reply(&guard, task, run)?;
                Some(Owed {
                    task_id: task.id.clone(),
                    kind: task.connector,
                    origin,
                    name: task.bot_name.clone(),
                    status_ref: task.status_ref.clone(),
                    stage,
                    text,
                    answer,
                    approval: run
                        .filter(|_| stage == "waiting" && task.connector == ConnectorKind::Discord)
                        .and_then(|run| run.approval_id.clone()),
                })
            })
            .collect()
    };
    for mut owed in owed {
        // The answer is always its own new message, so the thread reads in order (the request,
        // "Approved by", then the answer). The status message only points down to it.
        if owed.kind == ConnectorKind::Discord && owed.status_ref.is_some() && owed.answer.is_some()
        {
            owed.text = format!("{} The answer is below.", owed.text);
        }
        // The answer is its own message; the status message changes in place.
        let answered = match &owed.answer {
            Some(answer) => Some(
                reply_for_profile(
                    profile_id,
                    endpoints,
                    creds,
                    owed.kind,
                    &owed.origin,
                    &owed.name,
                    answer,
                    None,
                )
                .await
                .map(|_| ()),
            ),
            None => None,
        };
        let status = match &owed.status_ref {
            Some(reference) => edit(
                endpoints,
                creds,
                owed.kind,
                &owed.origin,
                &owed.name,
                reference,
                &owed.text,
                owed.approval.as_deref(),
            )
            .await
            .map(|()| None),
            None => reply_for_profile(
                profile_id,
                endpoints,
                creds,
                owed.kind,
                &owed.origin,
                &owed.name,
                &owed.text,
                owed.approval.as_deref(),
            )
            .await
            .map(Some),
        };
        let guard = db.lock().await;
        let mut tasks: Vec<BotTask> =
            crate::bots::load_json_for_profile(&guard, profile_id, crate::bots::INBOX_KEY)?;
        let Some(task) = tasks.iter_mut().find(|task| task.id == owed.task_id) else {
            continue;
        };
        let mut failure = None;
        match answered {
            Some(Ok(())) => {
                task.notified.push("answer".to_owned());
                let answer = noyce_core::redact::redact_chat_content(
                    owed.answer.as_deref().unwrap_or_default(),
                );
                task.answer = Some(answer.chars().take(4000).collect());
                let note = format!(
                    "{} {} asked: {} | Outcome: {}",
                    chrono::Utc::now().format("%Y-%m-%d"),
                    owed.origin.user_name,
                    task.untrusted_summary,
                    answer
                        .chars()
                        .take(300)
                        .collect::<String>()
                        .replace('\n', " ")
                );
                let bot_id = if task.bot_id.is_empty() {
                    kind_name(owed.kind).to_owned()
                } else {
                    task.bot_id.clone()
                };
                if let Err(error) = crate::bot_memory::append_note_for_profile(
                    &endpoints.home,
                    &guard,
                    profile_id,
                    &bot_id,
                    &task.id,
                    &note,
                ) {
                    tracing::warn!("bot memory note not saved: {error}");
                }
            }
            Some(Err(error)) => failure = Some(error),
            None => {}
        }
        match status {
            Ok(reference) => {
                if let Some(reference) = reference.filter(|r| !r.is_empty()) {
                    task.status_ref = Some(reference);
                }
                if !task.notified.iter().any(|done| done == owed.stage) {
                    task.notified.push(owed.stage.to_owned());
                }
            }
            Err(error) => failure = failure.or(Some(error)),
        }
        if let Some(error) = failure {
            task.reply_failures += 1;
            task.last_error = Some(format!(
                "Could not reply in {}: {error}",
                kind_label(owed.kind)
            ));
            set_error_for(
                profile_id,
                owed.kind,
                &format!("Could not post a reply: {error}"),
                "Check the bot's connection with Test, then the reply is retried automatically.",
            );
        }
        crate::bots::save_json_for_profile(&guard, profile_id, crate::bots::INBOX_KEY, &tasks)?;
    }
    Ok(())
}

/// Handles one inbound request end to end in the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn receive(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    inbound: Inbound,
    email: Option<&str>,
) -> Result<Intake, String> {
    receive_for_profile(db, DEFAULT_PROFILE_ID, endpoints, creds, inbound, email).await
}

/// Handles one inbound request end to end for `profile_id`: intake, then an immediate refusal reply if refused.
pub(crate) async fn receive_for_profile(
    db: &Arc<Mutex<Database>>,
    profile_id: &str,
    endpoints: &Endpoints,
    creds: &Creds,
    inbound: Inbound,
    email: Option<&str>,
) -> Result<Intake, String> {
    if crate::jake::receive(db, profile_id, endpoints, creds, &inbound).await? {
        return Ok(Intake::Ignored);
    }
    let (outcome, name) = {
        let guard = db.lock().await;
        (
            intake_for_profile(&guard, profile_id, &inbound, email)?,
            refusal_name(&guard, profile_id, &inbound),
        )
    };
    if let Intake::Refused(text) = &outcome
        && refusal_allowed_for(profile_id, &inbound)
        && let Err(error) = reply_for_profile(
            profile_id,
            endpoints,
            creds,
            inbound.kind,
            &inbound.origin,
            &name,
            text,
            None,
        )
        .await
    {
        set_error_for(
            profile_id,
            inbound.kind,
            &format!("Could not post a reply: {error}"),
            "Check the bot's connection with Test.",
        );
    }
    Ok(outcome)
}

/// At most one refusal per person per hour per profile, so a refused sender cannot make the bot spam.
fn refusal_allowed_for(profile_id: &str, inbound: &Inbound) -> bool {
    static LAST: LazyLock<StdMutex<HashMap<String, Instant>>> =
        LazyLock::new(|| StdMutex::new(HashMap::new()));
    let key = format!(
        "{profile_id}:{}:{}",
        kind_name(inbound.kind),
        inbound.origin.user_id
    );
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if last
        .get(&key)
        .is_some_and(|at| now.duration_since(*at) < Duration::from_secs(3600))
    {
        return false;
    }
    last.insert(key, now);
    true
}

// ---------------------------------------------------------------------------------------------
// Background service.

pub(crate) async fn load_profile_secret_async(
    profile_id: &str,
    name: &'static str,
) -> Option<String> {
    let pid = profile_id.to_owned();
    tokio::task::spawn_blocking(move || crate::profiles::load_profile_secret(&pid, name))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
        .filter(|value| !value.trim().is_empty())
}

/// Loads bot credentials strictly scoped to `profile_id` (fail closed for non-default profiles).
pub(crate) async fn load_creds_for_profile(db: &Arc<Mutex<Database>>, profile_id: &str) -> Creds {
    let is_default = profile_id == DEFAULT_PROFILE_ID;
    let slack_bot = match db.lock().await.get_slack_settings_for_profile(profile_id) {
        Ok(settings) if settings.mode == noyce_store::SlackMode::BotToken => {
            load_profile_secret_async(profile_id, crate::slack::SLACK_SECRET_KEY).await
        }
        _ => None,
    };
    let github = match load_profile_secret_async(profile_id, GITHUB_TOKEN_KEY).await {
        Some(token) => Some(token),
        None if is_default => crate::github_bot::gh_cli_token().await,
        None => None,
    };
    let linear = match load_profile_secret_async(profile_id, LINEAR_KEY).await {
        Some(key) => Some(key),
        None if is_default => std::env::var("LINEAR_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty()),
        None => None,
    };
    Creds {
        slack_bot,
        slack_app: load_profile_secret_async(profile_id, SLACK_APP_TOKEN_KEY).await,
        github,
        linear,
        discord: load_profile_secret_async(profile_id, DISCORD_TOKEN_KEY).await,
    }
}

fn fingerprint(values: &[Option<&str>]) -> Vec<u8> {
    use sha2::Digest;
    let mut hash = sha2::Sha256::new();
    for value in values {
        hash.update(value.unwrap_or("-").as_bytes());
        hash.update([0]);
    }
    hash.finalize().to_vec()
}

type SupervisorKey = (String, ConnectorKind);
type SocketMap = HashMap<SupervisorKey, (Vec<u8>, tokio::task::JoinHandle<()>)>;

fn lease_token(kind: ConnectorKind, creds: &Creds) -> Option<&str> {
    match kind {
        ConnectorKind::Slack => creds.slack_app.as_deref().or(creds.slack_bot.as_deref()),
        ConnectorKind::Discord => creds.discord.as_deref(),
        ConnectorKind::Github => creds.github.as_deref(),
        ConnectorKind::Linear => creds.linear.as_deref(),
    }
}

fn set_standby_status(profile_id: &str, kind: ConnectorKind) {
    let lease = crate::bot_lease::snapshot(profile_id, kind);
    set_status_for(profile_id, kind, |status| {
        *status = ConnectorStatus {
            state: "standby".into(),
            detail: match lease["role"].as_str() {
                Some("switching") => "Switching to this computer".into(),
                Some("free") => {
                    "Not running on any computer. Choose Take over bots on this machine.".into()
                }
                Some("standby") => format!(
                    "Bots: Running on {} (Online)",
                    lease["other"].as_str().unwrap_or("another computer")
                ),
                _ => "Checking which computer runs these bots".into(),
            },
            last_error: lease["message"].as_str().map(str::to_owned),
            recovery: lease["recovery"].as_str().map(str::to_owned),
            ..ConnectorStatus::default()
        };
    });
}

fn abort_socket(sockets: &mut SocketMap, key: &SupervisorKey) {
    if let Some((_, handle)) = sockets.remove(key) {
        handle.abort();
    }
}

/// Keeps Slack and Discord connections open, polls GitHub and Linear, fires pull request triggers,
/// and posts status replies concurrently across every unified profile.
pub(crate) async fn serve(db: Arc<Mutex<Database>>) {
    let _ = LISTENING_SINCE.set(chrono::Utc::now());
    let endpoints = Endpoints::default();
    let mut creds_by_profile: HashMap<String, Creds> = HashMap::new();
    let mut creds_at: HashMap<String, Instant> = HashMap::new();
    let mut sockets: SocketMap = HashMap::new();
    let mut lease_at: HashMap<SupervisorKey, Instant> = HashMap::new();
    let mut next_poll: HashMap<SupervisorKey, Instant> = HashMap::new();
    let mut next_trigger_poll: HashMap<String, Instant> = HashMap::new();
    let mut ticker = tokio::time::interval(Duration::from_secs(2));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        if crate::bots::take_config_changed() {
            creds_at.clear();
        }
        let profile_ids = crate::bots::all_profile_ids(&*db.lock().await);
        // Clean up supervisors/state for deleted profiles.
        let stale: Vec<String> = creds_by_profile
            .keys()
            .filter(|pid| !profile_ids.contains(pid))
            .cloned()
            .collect();
        for pid in stale {
            creds_by_profile.remove(&pid);
            creds_at.remove(&pid);
            next_trigger_poll.remove(&pid);
            for kind in [
                ConnectorKind::Slack,
                ConnectorKind::Discord,
                ConnectorKind::Github,
                ConnectorKind::Linear,
            ] {
                let key = (pid.clone(), kind);
                abort_socket(&mut sockets, &key);
                lease_at.remove(&key);
                next_poll.remove(&key);
            }
            crate::bot_lease::reset_profile(&pid);
            clear_profile_status(&pid);
        }

        for profile_id in profile_ids {
            let (connectors, any_triggers, owes, jake) = {
                let guard = db.lock().await;
                let connectors: Vec<BotConnector> = crate::bots::load_json_for_profile(
                    &guard,
                    &profile_id,
                    crate::bots::CONNECTORS_KEY,
                )
                .unwrap_or_default();
                let jake = match profile_id.as_str() {
                    DEFAULT_PROFILE_ID => crate::jake::listens(&guard),
                    _ => Vec::new(),
                };
                let triggers =
                    crate::repo_triggers::has_pr_triggers_for_profile(&guard, &profile_id);
                let owes = owes_replies_for_profile(&guard, &profile_id);
                (connectors, triggers, owes, jake)
            };
            let any_listening =
                !jake.is_empty() || connectors.iter().any(|c| c.enabled && c.intake);
            if !any_listening && !any_triggers && !owes {
                for kind in [
                    ConnectorKind::Slack,
                    ConnectorKind::Discord,
                    ConnectorKind::Github,
                    ConnectorKind::Linear,
                ] {
                    set_status_for(&profile_id, kind, |status| {
                        *status = ConnectorStatus {
                            state: "off".into(),
                            ..ConnectorStatus::default()
                        };
                    });
                    let key = (profile_id.clone(), kind);
                    abort_socket(&mut sockets, &key);
                    lease_at.remove(&key);
                    next_poll.remove(&key);
                }
                continue;
            }

            if creds_at
                .get(&profile_id)
                .is_none_or(|at| at.elapsed() > Duration::from_secs(30))
            {
                let loaded = load_creds_for_profile(&db, &profile_id).await;
                creds_by_profile.insert(profile_id.clone(), loaded);
                creds_at.insert(profile_id.clone(), Instant::now());
            }
            let creds = creds_by_profile
                .get(&profile_id)
                .cloned()
                .unwrap_or_default();

            // Check/renew per-connector leases for listening connectors (and GitHub PR triggers).
            let mut active_by_kind = [false; 4];
            for (idx, kind) in [
                ConnectorKind::Slack,
                ConnectorKind::Discord,
                ConnectorKind::Github,
                ConnectorKind::Linear,
            ]
            .into_iter()
            .enumerate()
            {
                let listening = jake.contains(&kind)
                    || connectors
                        .iter()
                        .any(|c| c.kind == kind && c.enabled && c.intake);
                let needs_lease = listening || (kind == ConnectorKind::Github && any_triggers);
                let token = needs_lease.then(|| lease_token(kind, &creds)).flatten();
                let key = (profile_id.clone(), kind);
                if let Some(token) = token {
                    if crate::bot_lease::takeover_pending(&profile_id, kind)
                        || lease_at
                            .get(&key)
                            .is_none_or(|at| at.elapsed() >= crate::bot_lease::RENEW_EVERY)
                    {
                        lease_at.insert(key.clone(), Instant::now());
                        crate::bot_lease::tick(
                            Some(&db),
                            &http(),
                            &endpoints.lease_api,
                            &endpoints.home,
                            &profile_id,
                            kind,
                            token,
                        )
                        .await;
                    }
                    active_by_kind[idx] = crate::bot_lease::active(&profile_id, kind);
                } else {
                    active_by_kind[idx] = true;
                }
            }

            // Slack: one Socket Mode connection per listening profile holding the Slack lease.
            let slack_on = jake.contains(&ConnectorKind::Slack)
                || connectors
                    .iter()
                    .any(|c| c.kind == ConnectorKind::Slack && c.enabled && c.intake);
            let slack_key = (profile_id.clone(), ConnectorKind::Slack);
            if slack_on && creds.slack_app.is_some() && !active_by_kind[0] {
                abort_socket(&mut sockets, &slack_key);
                set_standby_status(&profile_id, ConnectorKind::Slack);
            } else if slack_on {
                let print = fingerprint(&[creds.slack_app.as_deref(), creds.slack_bot.as_deref()]);
                let restart = sockets
                    .get(&slack_key)
                    .is_none_or(|(old, handle)| *old != print || handle.is_finished());
                if restart {
                    abort_socket(&mut sockets, &slack_key);
                    match creds.slack_app.clone() {
                        Some(app) => {
                            let handle = tokio::spawn(crate::slack_socket::run_for_profile(
                                db.clone(),
                                endpoints.clone(),
                                profile_id.clone(),
                                app,
                                creds.clone(),
                            ));
                            sockets.insert(slack_key, (print, handle));
                        }
                        None => set_error_for(
                            &profile_id,
                            ConnectorKind::Slack,
                            "No app-level token is saved, so Noyce cannot listen to Slack.",
                            "Create an app-level token with the connections:write scope in your Slack app's Basic Information page, then paste it in Settings, Slack.",
                        ),
                    }
                }
            } else {
                abort_socket(&mut sockets, &slack_key);
                set_status_for(&profile_id, ConnectorKind::Slack, |status| {
                    *status = ConnectorStatus {
                        state: "off".into(),
                        ..ConnectorStatus::default()
                    }
                });
            }

            // Discord: one Gateway connection per listening profile holding the Discord lease.
            let discord_on = jake.contains(&ConnectorKind::Discord)
                || connectors
                    .iter()
                    .any(|c| c.kind == ConnectorKind::Discord && c.enabled && c.intake);
            let discord_key = (profile_id.clone(), ConnectorKind::Discord);
            if discord_on && creds.discord.is_some() && !active_by_kind[1] {
                abort_socket(&mut sockets, &discord_key);
                set_standby_status(&profile_id, ConnectorKind::Discord);
            } else if discord_on {
                let print = fingerprint(&[creds.discord.as_deref()]);
                let restart = sockets
                    .get(&discord_key)
                    .is_none_or(|(old, handle)| *old != print || handle.is_finished());
                if restart {
                    abort_socket(&mut sockets, &discord_key);
                    match creds.discord.clone() {
                        Some(token) => {
                            let handle = tokio::spawn(crate::discord_gateway::run_for_profile(
                                db.clone(),
                                endpoints.clone(),
                                profile_id.clone(),
                                token,
                                creds.clone(),
                            ));
                            sockets.insert(discord_key, (print, handle));
                        }
                        None => set_error_for(
                            &profile_id,
                            ConnectorKind::Discord,
                            "No Discord bot token is saved, so Noyce cannot listen to Discord.",
                            "Copy the bot token from the Bot page of your app in the Discord developer portal, then paste it in Settings, Discord.",
                        ),
                    }
                }
            } else {
                abort_socket(&mut sockets, &discord_key);
                set_status_for(&profile_id, ConnectorKind::Discord, |status| {
                    *status = ConnectorStatus {
                        state: "off".into(),
                        ..ConnectorStatus::default()
                    }
                });
            }

            // GitHub and Linear: poll per profile when holding the lease.
            for (idx, kind) in [(2, ConnectorKind::Github), (3, ConnectorKind::Linear)] {
                let configs: Vec<&BotConnector> = connectors
                    .iter()
                    .filter(|c| c.kind == kind && c.enabled && c.intake)
                    .collect();
                let key = (profile_id.clone(), kind);
                let Some(poll_seconds) = configs.iter().map(|c| c.poll_seconds).min() else {
                    set_status_for(&profile_id, kind, |status| {
                        *status = ConnectorStatus {
                            state: "off".into(),
                            ..ConnectorStatus::default()
                        }
                    });
                    next_poll.remove(&key);
                    continue;
                };
                if !active_by_kind[idx] && lease_token(kind, &creds).is_some() {
                    set_standby_status(&profile_id, kind);
                    continue;
                }
                if next_poll.get(&key).is_some_and(|at| Instant::now() < *at) {
                    continue;
                }
                next_poll.insert(key, Instant::now() + Duration::from_secs(poll_seconds));
                let result = match kind {
                    ConnectorKind::Github => match creds.github.as_deref() {
                        Some(token) => {
                            crate::github_bot::poll_for_profile(
                                &db,
                                &endpoints,
                                &creds,
                                &profile_id,
                                &configs,
                                token,
                            )
                            .await
                        }
                        None => Err("Noyce has no GitHub sign-in.|Run gh auth login in a terminal, or paste a token in the bot's setup, then choose Test.".to_owned()),
                    },
                    ConnectorKind::Linear => match creds.linear.as_deref() {
                        Some(key) => {
                            crate::linear_bot::poll_for_profile(
                                &db,
                                &endpoints,
                                &creds,
                                &profile_id,
                                &configs,
                                key,
                            )
                            .await
                        }
                        None => Err("Noyce has no Linear API key.|Create a personal API key in Linear, Settings, Security and access, then paste it in the bot's setup.".to_owned()),
                    },
                    ConnectorKind::Slack | ConnectorKind::Discord => Ok(()),
                };
                match result {
                    Ok(()) => set_status_for(&profile_id, kind, |status| {
                        status.state = "polling".into();
                        status.poll_seconds = Some(poll_seconds);
                        status.last_check_at = Some(now_rfc3339());
                        status.last_error = None;
                        status.recovery = None;
                        status.detail =
                            format!("Checking {} every {poll_seconds} seconds", kind_label(kind));
                    }),
                    Err(error) => {
                        let (what, fix) = error.split_once('|').unwrap_or((
                            error.as_str(),
                            "Choose Test in the bot's setup to see what is wrong.",
                        ));
                        set_error_for(&profile_id, kind, what, fix);
                        set_status_for(&profile_id, kind, |status| {
                            status.poll_seconds = Some(poll_seconds)
                        });
                    }
                }
            }

            // Pull request triggers for scheduled tasks scoped to this profile.
            if any_triggers
                && active_by_kind[2]
                && next_trigger_poll
                    .get(&profile_id)
                    .is_none_or(|at| Instant::now() >= *at)
            {
                next_trigger_poll.insert(
                    profile_id.clone(),
                    Instant::now() + Duration::from_secs(crate::github_bot::TRIGGER_POLL_SECS),
                );
                if let Some(token) = creds.github.as_deref()
                    && let Err(error) = crate::github_bot::poll_triggers_for_profile(
                        &db,
                        &endpoints,
                        &profile_id,
                        token,
                    )
                    .await
                {
                    tracing::warn!(
                        "pull request trigger check failed: {}",
                        noyce_core::redact::redact_chat_content(&error)
                    );
                }
            }

            if let Err(error) = notify_tick_for_profile(&db, &profile_id, &endpoints, &creds).await
            {
                tracing::warn!("bot replies failed: {error}");
            }
        }
    }
}

#[cfg(test)]
#[path = "bot_inbound_tests.rs"]
pub(crate) mod tests;
