//! Outside agents as workers of a lead chat (ADR 0070, SPEC "Lead chat workers").
//!
//! A worker is a normal hosted session: it is started through the same launch path as any chat
//! (own git worktree, own PTY host), so it shows up in the chat list. On top of that this module
//! refuses a start when the provider is past the user's stop threshold, tracks the worker
//! (running, stalled, finished, failed, stopped) from the real PTY, and walks a finished worker
//! through checks, pull request and merge using the PR loop forge.

use crate::pr_loop::{CreatePrRequest, ForgeProvider, GitHubForge};
use crate::worktree_session::{self as wt, WorktreeRecord};
use chrono::{DateTime, Utc};
use noyce_core::{QuotaSnapshot, QuotaWindow};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const WORKERS_KEY: &str = "agent_workers";
const SETTINGS_KEY: &str = "agent_workers_settings";
/// Where a worker finds its task and writes its report, relative to its worktree. The folder is
/// already kept out of Git status by Noyce.
const TASK_FILE: &str = ".noyce/worker/TASK.md";
pub(crate) const REPORT_FILE: &str = ".noyce/worker/REPORT.md";
/// Report path relative to the project folder, for the `.gnomcode` fallback of workers started before the rename.
const REPORT_IN_PROJECT_DIR: &str = "worker/REPORT.md";
const MAX_TASK_CHARS: usize = 4000;
const CHECK_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Read-modify-write of the stored workers is serialized so a poll and a button never overwrite
/// each other.
static STORE: Mutex<()> = Mutex::const_new(());

/// Where a worker is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WorkerState {
    /// Launched; the task is being handed to the agent.
    Starting,
    /// The agent is working.
    Running,
    /// The agent is alive but has printed nothing for longer than the stall setting.
    Stalled,
    /// The agent finished; its report is collected.
    Finished,
    /// The agent ended without finishing, or could not be started or given its task.
    Failed,
    /// Stopped from Noyce or from the chat.
    Stopped,
    /// Asked to pause: it ends its step and saves its work.
    Pausing,
    /// Its agent is closed until it is resumed; its folder and chat stay (see `pause.rs`).
    Paused,
}

impl WorkerState {
    fn active(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Running | Self::Stalled | Self::Pausing
        )
    }
}

/// Why a worker needs the user's attention right now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorkerAttention {
    /// True when the worker is waiting on approval, a question, trust, sign-in, or is stalled.
    pub(crate) needs_user: bool,
    /// Short stable kind: `approval`, `question`, `trust`, `sign_in`, `stalled`, or `attention`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) kind: Option<String>,
    /// Short plain-text reason suitable for badges and toasts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) reason: Option<String>,
}

impl WorkerAttention {
    pub(crate) fn none() -> Self {
        Self::default()
    }

    pub(crate) fn of(kind: &str, reason: &str) -> Self {
        Self {
            needs_user: true,
            kind: Some(kind.to_owned()),
            reason: Some(reason.to_owned()),
        }
    }
}

/// Returns `"question"` or `"approval"` if a pending request matches `session_id` (or its
/// mapped host / native session id).
pub(crate) fn pending_request_kind(
    db: &Database,
    pending: &[noyce_core::approval::Approval],
    session_id: &str,
) -> Option<&'static str> {
    if pending.is_empty() {
        return None;
    }
    let target = db.conversation_target(session_id).ok().flatten();
    let hit = pending.iter().find(|a| {
        a.session_id == session_id
            || target.as_ref().is_some_and(|(host, native, _)| {
                a.session_id == *host || native.as_deref() == Some(a.session_id.as_str())
            })
    })?;
    Some(if hit.questions.is_empty() {
        "approval"
    } else {
        "question"
    })
}

/// Looks up the latest session state for `session_id`, checking the mapped host or native id
/// when the hosted session id itself has no row.
pub(crate) fn lookup_session_state(
    db: &Database,
    session_id: &str,
) -> Option<noyce_core::SessionState> {
    if let Ok(Some(state)) = db.session_state(session_id) {
        return Some(state);
    }
    if let Ok(Some((host, native, _))) = db.conversation_target(session_id) {
        if host != session_id
            && let Ok(Some(state)) = db.session_state(&host)
        {
            return Some(state);
        }
        if let Some(native_id) = native
            && let Ok(Some(state)) = db.session_state(&native_id)
        {
            return Some(state);
        }
    }
    None
}

/// Pure derivation of whether an active worker needs user attention across all agents.
pub(crate) fn derive_attention(
    is_active: bool,
    is_stalled: bool,
    session_state: Option<noyce_core::SessionState>,
    pending_kind: Option<&str>,
    delivery_failed: Option<&str>,
    tail: &[String],
    agent: &str,
) -> WorkerAttention {
    if !is_active {
        return WorkerAttention::none();
    }
    match pending_kind {
        Some("question") => {
            return WorkerAttention::of("question", "Waiting for your answer");
        }
        Some("approval") => {
            return WorkerAttention::of("approval", "Waiting for approval");
        }
        _ => {}
    }
    if session_state == Some(noyce_core::SessionState::AwaitingApproval) {
        return WorkerAttention::of("approval", "Waiting for approval");
    }
    if let Some(failed) = delivery_failed {
        let lower = failed.to_ascii_lowercase();
        if lower.contains("sign-in") || lower.contains("sign in") || lower.contains("first-run") {
            return WorkerAttention::of("sign_in", "Sign-in required");
        }
        if lower.contains("trust") {
            return WorkerAttention::of("trust", "Waiting for trust confirmation");
        }
        return WorkerAttention::of("attention", "Needs attention");
    }
    let (base_agent, _) = split_environment(agent);
    if is_claude_first_run(base_agent, tail) {
        return WorkerAttention::of("sign_in", "Sign-in required");
    }
    if !tail.is_empty() {
        let lower = tail.join("\n").to_ascii_lowercase();
        if lower.contains("do you trust")
            || lower.contains("trust this folder")
            || lower.contains("trust the files in this folder")
            || lower.contains("trust this directory")
        {
            return WorkerAttention::of("trust", "Waiting for trust confirmation");
        }
        if lower.contains("please sign in")
            || lower.contains("not signed in")
            || lower.contains("select login method")
            || lower.contains("waiting for authentication")
        {
            return WorkerAttention::of("sign_in", "Sign-in required");
        }
        if lower.contains("waiting for your input")
            || lower.contains("waiting for input")
            || lower.contains("waiting for approval")
        {
            return WorkerAttention::of("attention", "Waiting for your input");
        }
    }
    if is_stalled {
        return WorkerAttention::of("stalled", "Stalled with no recent output");
    }
    WorkerAttention::none()
}

/// Emits a deduplicated notification through the existing `automation_notice_with_push`
/// pipeline when a worker needs user attention. Respects user notification settings and
/// redacts the label before storing. For a worker of a chat only what
/// the person alone can do is told. Returns whether a new notice was recorded.
pub(crate) fn emit_attention_notice(
    db: &Database,
    worker_key: &str,
    session_id: &str,
    agent: &str,
    label: &str,
    attention: &WorkerAttention,
) -> bool {
    if !attention.needs_user {
        return false;
    }
    let kind = attention.kind.as_deref().unwrap_or("attention");
    let event = match kind {
        "approval" | "question" => {
            noyce_core::notifications::NotificationEventKind::ApprovalWaiting
        }
        _ => noyce_core::notifications::NotificationEventKind::NeedsAttention,
    };
    let settings = db.get_notification_settings().unwrap_or_default();
    if !settings.is_enabled(event) {
        return false;
    }
    let has_lead = lead_of(db, session_id).is_ok_and(|lead| lead.is_some());
    // An approval or a question is announced by the watch on every chat, and a stalled worker is
    // for its lead chat to look at.
    if has_lead && matches!(kind, "approval" | "question" | "stalled") {
        return false;
    }
    let reason = attention.reason.as_deref().unwrap_or("Needs attention");
    let safe_label: String = noyce_core::redact::redact_chat_content(label)
        .chars()
        .take(64)
        .collect();
    let dedup_key = format!("worker-needs-user:{worker_key}:{session_id}:{kind}");
    let payload = noyce_core::notifications::RedactedNotificationPayload {
        event,
        agent: noyce_core::notifications::agent_display_name(agent),
        session_title: noyce_core::notifications::redact_notification_title(Some(&safe_label)),
    };
    matches!(
        db.automation_notice_with_push(&dedup_key, session_id, Some(&safe_label), reason, &payload),
        Ok(true)
    )
}

/// State of one pipeline step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StepState {
    Pending,
    Running,
    Passed,
    Failed,
    Skipped,
}

/// One visible pipeline step: checks, pull request, merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Step {
    pub(crate) name: String,
    pub(crate) state: StepState,
    /// Plain-English result, including why and what to do when it failed.
    pub(crate) detail: String,
}

/// What became of a plan worker's work, kept with it. A one-task worker has the same as fields
/// of its own ([`Worker`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Progress {
    /// Empty on workers from before plans had steps: none is taken for them unasked.
    pub(crate) steps: Vec<Step>,
    pub(crate) pr_url: Option<String>,
    pub(crate) pr_number: Option<u64>,
    pub(crate) worktree: Option<WorktreeRecord>,
    /// Its pull request is merged and its worktree is gone.
    pub(crate) merged: bool,
}

impl Progress {
    /// Its report, checks and pull request are due anew; an open pull request stays.
    pub(crate) fn due_again(&mut self) {
        self.steps = fresh_steps();
    }
}

/// The steps of a worker of either kind, as the pipeline changes them.
pub(crate) struct Steps<'a> {
    pub(crate) finished: bool,
    pub(crate) list: &'a mut Vec<Step>,
    pub(crate) pr_url: &'a mut Option<String>,
    pub(crate) pr_number: &'a mut Option<u64>,
    pub(crate) merged: &'a mut bool,
}

/// A worker of either kind, as the pipeline reads it.
#[derive(Debug, Clone)]
pub(crate) struct Job {
    pub(crate) lead_id: String,
    pub(crate) session_id: String,
    pub(crate) worktree: Option<WorktreeRecord>,
    pub(crate) finished: bool,
    /// Its plan is paused: no step starts unasked.
    pub(crate) held: bool,
    pub(crate) steps: Vec<Step>,
    pub(crate) pr_url: Option<String>,
    pub(crate) pr_number: Option<u64>,
    pub(crate) title: String,
    pub(crate) task: String,
    pub(crate) report: Option<String>,
    pub(crate) agent_name: String,
    /// "a lead chat", or the plan it belongs to.
    pub(crate) started_by: String,
}

impl Job {
    fn step(&self, name: &str) -> StepState {
        self.steps
            .get(step_index(name))
            .map_or(StepState::Pending, |step| step.state)
    }
}

impl From<Worker> for Job {
    fn from(worker: Worker) -> Self {
        Self {
            finished: worker.state == WorkerState::Finished,
            held: false,
            title: first_line(&worker.task, 72),
            lead_id: worker.lead_id,
            session_id: worker.session_id,
            worktree: Some(worker.worktree),
            steps: worker.steps,
            pr_url: worker.pr_url,
            pr_number: worker.pr_number,
            task: worker.task,
            report: worker.report,
            agent_name: worker.agent_name,
            started_by: "a lead chat".to_owned(),
        }
    }
}

/// How the pipeline names a plan's worker. IDs of one-task workers have no colon.
pub(crate) fn plan_key(plan_id: &str, worker_id: &str) -> String {
    format!("{plan_id}:{worker_id}")
}

/// Why a worker whose work went in takes no message.
pub(crate) const MERGED: &str =
    "Its pull request is merged or being merged, so its work is done. Start a new worker.";

/// Whether these steps have come to the merge.
pub(crate) fn merging(steps: &[Step]) -> bool {
    steps
        .get(step_index("merge"))
        .is_some_and(|step| matches!(step.state, StepState::Passed | StepState::Running))
}

pub(crate) fn fresh_steps() -> Vec<Step> {
    ["checks", "pr", "merge"]
        .into_iter()
        .map(|name| Step {
            name: name.to_owned(),
            state: StepState::Pending,
            detail: String::new(),
        })
        .collect()
}

fn step_index(name: &str) -> usize {
    match name {
        "checks" => 0,
        "pr" => 1,
        _ => 2,
    }
}

/// A tracked worker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Worker {
    pub(crate) id: String,
    pub(crate) lead_id: String,
    /// Agent id as launched: `claude-code`, `codex`, `antigravity` or `generic-cli:<profile>`.
    pub(crate) agent: String,
    /// Optional model ID chosen for this worker; `None` uses the agent's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    /// Display name of the agent.
    pub(crate) agent_name: String,
    /// Key its limits are read under.
    pub(crate) provider: String,
    pub(crate) task: String,
    /// The worker's own chat (hosted session) id.
    pub(crate) session_id: String,
    pub(crate) worktree: WorktreeRecord,
    pub(crate) state: WorkerState,
    pub(crate) started_at: String,
    pub(crate) finished_at: Option<String>,
    pub(crate) last_output_at: String,
    pub(crate) last_line: String,
    /// Share of the provider's tightest limit used, when Noyce has a reading.
    pub(crate) limit_used_pct: Option<f64>,
    pub(crate) report: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) steps: Vec<Step>,
    pub(crate) pr_url: Option<String>,
    pub(crate) pr_number: Option<u64>,
    /// Set when this worker was replaced by a retry.
    pub(crate) retried_as: Option<String>,
    /// True once this worker has been merged or discarded and collapsed out of the active list.
    #[serde(default)]
    pub(crate) archived: bool,
    #[serde(default)]
    digest: u64,
    #[serde(default)]
    seen_busy: bool,
    /// What it waits for the person for, when it does; a silent worker is only `Stalled`.
    #[serde(default)]
    waiting: Option<WorkerAttention>,
    /// How often its main chat was told something about it (see `lead::tell`).
    #[serde(default)]
    told: u32,
    /// A message from its main chat that is about to be handed over.
    #[serde(default)]
    next: Option<Baseline>,
    /// The last such message it took: only what came after it counts as its outcome.
    #[serde(default)]
    base: Option<Baseline>,
    /// Set while it is pausing or paused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) pause: Option<crate::pause::Pause>,
}

/// The report and screen a worker already had when a message from its main chat went in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Baseline {
    message: String,
    report: Option<u64>,
    tail: u64,
}

fn report_digest(report: Option<&str>) -> Option<u64> {
    report.map(|text| digest_of(&[text.to_owned()]))
}

/// What the main chat should know about its worker now (see `lead::tell`).
fn news(worker: &Worker) -> Option<crate::lead::News> {
    use crate::lead::News;
    match (worker.state, &worker.waiting) {
        (WorkerState::Finished, _) => Some(News::of(
            "finished",
            worker
                .report
                .as_deref()
                .and_then(|report| report.lines().find(|line| !line.trim().is_empty()))
                .map_or("Worktree ready for review.", str::trim),
        )),
        (WorkerState::Failed, _) => Some(News::of(
            "failed",
            worker.error.as_deref().unwrap_or("Worker failed."),
        )),
        (WorkerState::Paused, _) => Some(News::of(
            "paused",
            worker
                .pause
                .as_ref()
                .and_then(|pause| pause.note.as_deref())
                .unwrap_or("Paused."),
        )),
        (WorkerState::Stopped | WorkerState::Pausing, _) => None,
        (_, Some(wait)) => Some(News::waiting(wait.kind.as_deref(), wait.reason.as_deref())),
        (WorkerState::Stalled, None) => Some(News::waiting(Some("stalled"), None)),
        _ => None,
    }
}

/// A worker that got a message from its main chat is at work again, whatever it was before: its
/// report, checks and pull request are due anew.
fn take_message(worker: &mut Worker) {
    let Some(base) = worker.next.take() else {
        return;
    };
    // The message that asks for a pause sets nothing to work again.
    if worker.state == WorkerState::Pausing {
        return;
    }
    worker.base = Some(base);
    worker.pause = None;
    if worker.state != WorkerState::Running {
        worker.state = WorkerState::Running;
        worker.finished_at = None;
        worker.report = None;
        worker.error = None;
        worker.steps = fresh_steps();
    }
    worker.seen_busy = false;
    worker.last_output_at = now_string();
    // Workers from before `told` was counted may have used its first ID.
    worker.told = worker.told.max(1);
}

/// The one-task workers the chat `caller` started.
pub(crate) fn mine(db: &Database, caller: &str) -> Vec<crate::lead::Mine> {
    load_all(db)
        .into_iter()
        .filter(|worker| crate::lead::same_chat(db, &worker.lead_id, caller))
        .map(as_mine)
        .collect()
}

fn as_mine(worker: Worker) -> crate::lead::Mine {
    crate::lead::Mine {
        closed: if worker.retried_as.is_some() {
            Some("It was started again as a new worker. Write to that one.")
        } else if merging(&worker.steps) {
            Some(MERGED)
        } else if worker.archived {
            Some("It was discarded, so its worktree is gone. Start a new worker.")
        } else if worker.state == WorkerState::Stopped {
            Some("It was stopped. Retry starts it again.")
        } else if matches!(worker.state, WorkerState::Pausing | WorkerState::Paused) {
            Some(PAUSED)
        } else {
            None
        },
        plan_id: None,
        state: crate::lead::name_of(worker.state),
        model: worker.model,
        cwd: worker.worktree.cwd,
        running: worker.state.active(),
        agent: worker.agent,
        session_id: Some(worker.session_id).filter(|id| !id.is_empty()),
        id: worker.id,
    }
}

/// The one-task worker in `chat`, whoever started it.
pub(crate) fn worker_in(db: &Database, chat: &str) -> Option<crate::lead::Mine> {
    in_chat(db, chat).map(as_mine)
}

/// Why a paused worker takes no message.
pub(crate) const PAUSED: &str = "It is paused. Resume it first.";

/// The one-task worker in `chat`.
fn in_chat(db: &Database, chat: &str) -> Option<Worker> {
    load_all(db)
        .into_iter()
        .rfind(|worker| crate::lead::same_chat(db, &worker.session_id, chat))
}

/// Whether the first task of the one-task worker in `chat` is still being handed over.
pub(crate) fn task_on_its_way(db: &Database, chat: &str) -> bool {
    in_chat(db, chat).is_some_and(|worker| {
        worker.state == WorkerState::Starting || worker.pause.is_some_and(|pause| pause.unsent)
    })
}

/// The state of the one-task worker in `chat`.
pub(crate) fn state_in(db: &Database, chat: &str) -> Option<String> {
    in_chat(db, chat).map(|worker| crate::lead::name_of(worker.state))
}

/// The pause of the one-task worker in `chat`, and whether it is there already.
pub(crate) fn pause_of(db: &Database, chat: &str) -> Option<(bool, crate::pause::Pause)> {
    let worker = in_chat(db, chat)?;
    let paused = worker.state == WorkerState::Paused;
    worker
        .pause
        .filter(|_| paused || worker.state == WorkerState::Pausing)
        .map(|pause| (paused, pause))
}

/// User settings for workers; edited in Settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Settings {
    /// Per-provider stop threshold (percent of the tightest limit used).
    pub(crate) stop_pct: BTreeMap<String, f64>,
    /// Threshold for providers without their own.
    pub(crate) default_stop_pct: f64,
    /// Minutes without new output before a live worker is called stalled.
    pub(crate) stall_minutes: f64,
    /// Shell command that checks a worker's worktree; empty detects one.
    pub(crate) checks_command: String,
    /// Leads whose finished workers go all the way to merge without a click.
    pub(crate) auto_merge_leads: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            stop_pct: BTreeMap::new(),
            default_stop_pct: 90.0,
            stall_minutes: 10.0,
            checks_command: String::new(),
            auto_merge_leads: Vec::new(),
        }
    }
}

impl Settings {
    pub(crate) fn stop_for(&self, provider: &str) -> f64 {
        self.stop_pct
            .get(provider)
            .copied()
            .unwrap_or(self.default_stop_pct)
    }
}

pub(crate) fn load_settings(db: &Database) -> Settings {
    db.conn_query_pref(SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub(crate) fn save_settings(db: &Database, settings: &Settings) -> Result<(), String> {
    let raw = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    db.conn_execute_pref(SETTINGS_KEY, &raw)
        .map_err(|_| "Worker settings could not be saved because local storage did not respond. Restart Noyce and try again.".to_owned())
}

fn load_all(db: &Database) -> Vec<Worker> {
    db.conn_query_pref(WORKERS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// The pull requests workers opened, newest first, each with the worker's chat.
pub(crate) fn pull_requests(db: &Database) -> Vec<(String, String)> {
    load_all(db)
        .into_iter()
        .rev()
        .filter_map(|worker| Some((worker.pr_url?, worker.session_id)))
        .collect()
}

/// The conversations of workers at work, of either kind. They own their lifetime: idle hibernation
/// must leave them running, also when their chat runs in another host than the one it began in.
pub(crate) fn kept_awake(db: &Database) -> std::collections::HashSet<String> {
    load_all(db)
        .into_iter()
        .filter(|worker| worker.state.active())
        .map(|worker| worker.session_id)
        .chain(crate::orchestration::sessions_at_work(db))
        .map(|chat| db.conversation_id(&chat).unwrap_or(chat))
        .collect()
}

/// The chat that started the worker this chat belongs to, by any id the chat is known by. `None`
/// for a chat that is no worker, and for a worker of a plan no chat started.
pub(crate) fn lead_of(db: &Database, chat: &str) -> Result<Option<String>, noyce_store::Error> {
    let read = |key: &str| -> Result<Vec<Value>, noyce_store::Error> {
        let raw = db.conn_query_pref(key)?;
        Ok(raw
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default())
    };
    let root = db.conversation_id(chat)?;
    let is_chat = |worker: &Value| -> Result<bool, noyce_store::Error> {
        match worker["session_id"].as_str().filter(|id| !id.is_empty()) {
            Some(id) => Ok(id == chat || db.conversation_id(id)? == root),
            None => Ok(false),
        }
    };
    let lead = |it: &Value| {
        let id = it["lead_id"].as_str().unwrap_or_default().trim();
        (!id.is_empty()).then(|| id.to_owned())
    };
    for worker in read(WORKERS_KEY)? {
        if is_chat(&worker)? {
            return Ok(lead(&worker));
        }
    }
    for plan in read(crate::orchestration::PLANS_KEY)? {
        for worker in plan["workers"].as_array().into_iter().flatten() {
            if is_chat(worker)? {
                return Ok(lead(&plan));
            }
        }
    }
    Ok(None)
}

/// The chats of workers that run or are paused, and of plans that still run. `None` when that
/// cannot be read.
pub(crate) fn sessions_in_work(db: &Database) -> Option<std::collections::HashSet<String>> {
    let mut ids = crate::orchestration::sessions_in_work(db).ok()?;
    ids.extend(
        load_all(db)
            .into_iter()
            .filter(|it| it.state.active() || it.state == WorkerState::Paused)
            .map(|it| it.session_id),
    );
    Some(ids)
}

/// Maps every known worker session id (both one-task workers and orchestration plan workers) to
/// its preferred short display label.
pub(crate) fn chat_labels(db: &Database) -> std::collections::HashMap<String, String> {
    let mut labels = crate::orchestration::chat_labels(db);
    for worker in load_all(db) {
        let label = first_line(&worker.task, 64);
        if !worker.session_id.is_empty() && !label.is_empty() {
            labels.insert(worker.session_id, label);
        }
    }
    labels
}

/// Looks up a worker label matching the conversation root, session id, or any alias id.
pub(crate) fn label_for_conversation<'a>(
    labels: &'a std::collections::HashMap<String, String>,
    root: &str,
    id: &str,
    aliases: &[String],
) -> Option<&'a str> {
    labels
        .get(root)
        .or_else(|| labels.get(id))
        .or_else(|| aliases.iter().find_map(|alias| labels.get(alias)))
        .map(String::as_str)
}

/// Session counts used by the desktop tray icon badge and tooltip.
///
/// Background worker chats (both one-task workers and orchestration plan workers)
/// are excluded from `ongoing_count` and `active_count` unless they need user attention
/// (`awaiting_approval`), and are surfaced separately in `worker_count`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TraySessionCounts {
    /// Ongoing user chats plus any worker chats currently needing user attention.
    pub ongoing_count: usize,
    /// Active (non-idle) user chats plus any worker chats currently needing user attention.
    pub active_count: usize,
    /// Ongoing sessions (including workers) currently awaiting user approval.
    pub awaiting_approval_count: usize,
    /// Active background worker chats not awaiting approval.
    pub worker_count: usize,
}

#[derive(Default)]
struct WorkerSessionSets {
    all_ids: std::collections::HashSet<String>,
    active_ids: std::collections::HashSet<String>,
}

fn add_worker_session_aliases(
    db: &Database,
    hosted: &[noyce_pty::SessionRecord],
    session_id: &str,
    is_active: bool,
    sets: &mut WorkerSessionSets,
) {
    if session_id.trim().is_empty() {
        return;
    }
    let mut insert = |id: String| {
        if is_active {
            sets.active_ids.insert(id.clone());
        }
        sets.all_ids.insert(id);
    };
    insert(session_id.to_owned());
    if let Ok(members) = db.conversation_member_ids(session_id) {
        for member in members {
            insert(member);
        }
    }
    for record in hosted {
        if record.session_id == session_id
            && let Some(native) = &record.native_id
        {
            insert(native.clone());
        }
    }
}

fn collect_worker_session_sets(
    db: &Database,
    hosted: &[noyce_pty::SessionRecord],
) -> WorkerSessionSets {
    let mut sets = WorkerSessionSets::default();
    if let Some(workers) = db
        .conn_query_pref(WORKERS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
    {
        for worker in workers {
            let Some(session_id) = worker.get("session_id").and_then(Value::as_str) else {
                continue;
            };
            let is_active = !matches!(
                worker.get("state").and_then(Value::as_str),
                Some("finished" | "failed" | "stopped" | "paused")
            );
            add_worker_session_aliases(db, hosted, session_id, is_active, &mut sets);
        }
    }
    if let Some(plans) = db
        .conn_query_pref(crate::orchestration::PLANS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<Value>>(&raw).ok())
    {
        for plan in plans {
            let plan_finished = matches!(
                plan.get("state").and_then(Value::as_str),
                Some("cancelled" | "completed" | "partial_failed")
            );
            let Some(workers) = plan.get("workers").and_then(Value::as_array) else {
                continue;
            };
            for worker in workers {
                let Some(session_id) = worker.get("session_id").and_then(Value::as_str) else {
                    continue;
                };
                let is_active = !plan_finished
                    && !matches!(
                        worker.get("status").and_then(Value::as_str),
                        Some(
                            "pending" | "completed" | "failed" | "cancelled" | "skipped" | "paused"
                        )
                    );
                add_worker_session_aliases(db, hosted, session_id, is_active, &mut sets);
            }
        }
    }
    sets
}

/// Computes tray badge and tooltip counts, excluding running background worker chats
/// while keeping any worker awaiting user attention (`awaiting_approval`).
///
/// # Errors
/// Returns a store error if querying ongoing sessions fails.
pub fn tray_session_counts_with_hosts(
    db: &Database,
    live_hosted: &[String],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<TraySessionCounts, noyce_store::Error> {
    let workers = collect_worker_session_sets(db, hosted);
    let (ongoing, _) = db.list_sessions_paginated_with_hosts(
        None,
        Some("ongoing"),
        live_hosted,
        0,
        i64::MAX as usize,
    )?;
    let mut counts = TraySessionCounts::default();
    for session in ongoing {
        let needs_attention = session.state == "awaiting_approval"
            || session.subagents.iter().any(|child| {
                child.presence == noyce_core::presence::SessionPresence::AwaitingApproval
            });
        let is_worker = workers.all_ids.contains(&session.id);
        if needs_attention {
            counts.awaiting_approval_count += 1;
            counts.ongoing_count += 1;
            counts.active_count += 1;
        } else if !is_worker {
            counts.ongoing_count += 1;
            if session.is_active {
                counts.active_count += 1;
            }
        } else if workers.active_ids.contains(&session.id) {
            counts.worker_count += 1;
        }
    }
    Ok(counts)
}

/// Computes tray badge and tooltip counts using currently live local PTY hosts.
///
/// # Errors
/// Returns a store error if querying ongoing sessions fails.
pub fn tray_session_counts(db: &Database) -> Result<TraySessionCounts, noyce_store::Error> {
    let hosted = noyce_pty::try_list_active_sessions().unwrap_or_default();
    let live_hosted = crate::remote::live_hosted_native_ids(db);
    tray_session_counts_with_hosts(db, &live_hosted, &hosted)
}

fn save_all(db: &Database, workers: &[Worker]) {
    if let Ok(raw) = serde_json::to_string(workers)
        && db.conn_execute_pref(WORKERS_KEY, &raw).is_err()
    {
        tracing::warn!("Could not save worker state");
    }
}

/// Changes one stored worker and tells its main chat what is new about it. The caller holds
/// [`STORE`].
fn change_stored<R>(db: &Database, id: &str, change: impl FnOnce(&mut Worker) -> R) -> Option<R> {
    let mut all = load_all(db);
    let worker = all.iter_mut().find(|w| w.id == id)?;
    let before = news(worker);
    let result = change(worker);
    let now = news(worker);
    let (lead, who) = (
        worker.lead_id.clone(),
        format!("{} ({})", worker.id, worker.agent),
    );
    let key = worker.id.clone();
    crate::lead::tell(
        db,
        &lead,
        &key,
        &who,
        &mut worker.told,
        before.as_ref(),
        now.as_ref(),
    );
    save_all(db, &all);
    Some(result)
}

/// Runs `stop`, which closes the agent in `chat` because the person goes back there, and pauses
/// the one-task worker in it. Nobody looks at it in between: a closed agent reads as a failed or
/// finished worker. A finished one is paused too, before its automatic steps merge what the
/// person went back from.
pub(crate) async fn stopped_to_go_back(
    db: &Mutex<Database>,
    chat: &str,
    stop: impl Future<Output = Result<(), String>>,
) -> Result<(), String> {
    let _store = STORE.lock().await;
    stop.await?;
    let guard = db.lock().await;
    let due = |w: &Worker| {
        w.state.active() || w.state == WorkerState::Finished && !w.archived && !merging(&w.steps)
    };
    if let Some(worker) = in_chat(&guard, chat).filter(due) {
        change_stored(&guard, &worker.id, |w| {
            w.state = WorkerState::Paused;
            w.waiting = None;
            w.pause = Some(crate::pause::Pause::went_back());
        });
    }
    Ok(())
}

// ---- limits ---------------------------------------------------------------------------------

/// The key a launch agent's limits are stored under. Noyce's own agent ids match the stored
/// provider names except Claude's short launch alias.
pub(crate) fn provider_for(agent: &str) -> String {
    let agent = split_environment(agent).0;
    if agent == "claude" {
        "claude-code".to_owned()
    } else {
        agent.to_owned()
    }
}

/// Splits a worker's agent choice into the agent and the environment it runs in. An id carries
/// its environment after an `@`, as in `claude-code@wsl:Ubuntu`; a plain id is the Windows host,
/// whose origin is empty. An environment that is not a valid origin is ignored rather than
/// trusted, so a crafted id can never name something else.
/// The agent's plain name for a message written before the database is read.
fn agent_label_for_error(agent: &str) -> String {
    let (agent, _) = split_environment(agent);
    noyce_core::capabilities::display_name(agent).map_or_else(|| agent.to_owned(), str::to_owned)
}

pub(crate) fn split_environment(agent: &str) -> (&str, &str) {
    match agent.split_once('@') {
        Some((id, origin)) if noyce_core::wsl::valid_origin(origin) => (id, origin),
        _ => (agent, ""),
    }
}

fn window_name(window: QuotaWindow) -> &'static str {
    match window {
        QuotaWindow::FiveHour => "5-hour",
        QuotaWindow::Weekly => "weekly",
        QuotaWindow::Monthly => "monthly",
    }
}

/// The tightest live reading for a provider: `(used percent, "<pool> <window>", resets_at)`.
fn tightest(
    snapshots: &[QuotaSnapshot],
    provider: &str,
    now: DateTime<Utc>,
) -> Option<(f64, String, Option<DateTime<Utc>>)> {
    snapshots
        .iter()
        .filter(|s| s.provider == provider && s.resets_at.is_none_or(|reset| reset > now))
        .max_by(|a, b| a.used_pct.total_cmp(&b.used_pct))
        .map(|s| {
            (
                s.used_pct,
                format!("{} {}", s.limit_id, window_name(s.window)),
                s.resets_at,
            )
        })
}

/// Why `agent` cannot go on now: a limit of its provider is used up. `None` also when Noyce has
/// no reading.
pub(crate) fn used_up(db: &Database, agent: &str) -> Option<String> {
    let snapshots = db.get_latest_quota_snapshots().unwrap_or_default();
    let (used, pool, resets) = tightest(&snapshots, &provider_for(agent), Utc::now())?;
    let until = resets.map_or_else(
        || "it resets".to_owned(),
        |at| at.format("%Y-%m-%d %H:%M UTC").to_string(),
    );
    (used >= 100.0).then(|| {
        format!(
            "{} cannot go on: its {pool} limit is used up until {until}. Resume it then.",
            agent_label_for_error(agent)
        )
    })
}

/// A provider another worker could use instead.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct Alternative {
    pub(crate) agent: String,
    pub(crate) used_pct: f64,
    pub(crate) stop_pct: f64,
}

/// The outcome of the limit check made before a worker starts.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum LimitDecision {
    Allow {
        used_pct: Option<f64>,
    },
    Refuse {
        message: String,
        used_pct: f64,
        alternatives: Vec<Alternative>,
    },
}

/// Decides from Noyce's recorded limits whether `agent` may start another worker.
pub(crate) fn decide_limit(
    snapshots: &[QuotaSnapshot],
    agent: &str,
    settings: &Settings,
    now: DateTime<Utc>,
) -> LimitDecision {
    let provider = provider_for(agent);
    let Some((used, pool, resets)) = tightest(snapshots, &provider, now) else {
        return LimitDecision::Allow { used_pct: None };
    };
    let stop = settings.stop_for(&provider);
    if used < stop {
        return LimitDecision::Allow {
            used_pct: Some(used),
        };
    }
    let mut seen: Vec<&str> = Vec::new();
    let mut alternatives = Vec::new();
    for snap in snapshots {
        if snap.provider == provider || seen.contains(&snap.provider.as_str()) {
            continue;
        }
        seen.push(&snap.provider);
        if let Some((other, _, _)) = tightest(snapshots, &snap.provider, now) {
            let other_stop = settings.stop_for(&snap.provider);
            if other < other_stop {
                alternatives.push(Alternative {
                    agent: snap.provider.clone(),
                    used_pct: other,
                    stop_pct: other_stop,
                });
            }
        }
    }
    let reset = resets.map_or_else(
        || "when its limit resets".to_owned(),
        |at| format!("until it resets at {}", at.format("%Y-%m-%d %H:%M UTC")),
    );
    let hint = alternatives.first().map_or_else(String::new, |alt| {
        format!(
            " Or start this worker with {} instead ({:.0}% used).",
            alt.agent, alt.used_pct
        )
    });
    LimitDecision::Refuse {
        message: format!(
            "{provider} was not started: its {pool} limit is {used:.0}% used, past your stop threshold of {stop:.0}%. Starting another agent there would likely run out mid-task. Wait {reset}, or raise the threshold in Settings under Workers.{hint}"
        ),
        used_pct: used,
        alternatives,
    }
}

// ---- host seam ------------------------------------------------------------------------------

/// Boxed future for the object-safe host and forge seams.
pub(crate) type HostFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

/// What the supervisor asks the host to start.
pub(crate) struct LaunchRequest {
    pub(crate) agent: String,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) repo_path: String,
    pub(crate) branch: String,
}

/// A started worker session and its worktree.
pub(crate) struct Launched {
    pub(crate) session_id: String,
    pub(crate) worktree: WorktreeRecord,
}

/// What a probe of the worker's PTY found.
pub(crate) struct Probe {
    pub(crate) alive: bool,
    pub(crate) exit_code: Option<i32>,
    pub(crate) stopped: bool,
    /// Last non-empty screen lines, oldest first.
    pub(crate) tail: Vec<String>,
    /// Whether the agent says it is mid-turn; `None` when it cannot say.
    pub(crate) busy: Option<bool>,
    /// Its terminal host went away (a restart of the computer, a crash) while the agent ran.
    pub(crate) lost: bool,
}

/// Letters a report must carry before it is taken as a record of finished work. An agent cut off
/// mid-turn leaves a file holding its prompt character, a rule or a line of box drawing, none of
/// which contain a word; the shortest report a worker legitimately writes still does.
const REPORT_SUBSTANCE: usize = 3;

/// True when the worker's run ended because it was cancelled rather than completed: the person
/// pressed Stop, or the protocol host recorded the turn as cancelled.
fn worker_cancelled(probe: &Probe) -> bool {
    probe.stopped
        || probe
            .tail
            .iter()
            .rev()
            .find(|line| line.starts_with("[DONE]"))
            .is_some_and(|line| line.trim() == "[DONE] cancelled")
}

/// Whether a report says enough to stand as the record of a completed task. A worker reaching
/// `Finished` is what starts its checks, pull request and merge, so a file holding only a prompt
/// character must not count: that is the whole of the evidence those steps run on.
pub(crate) fn reported_work(report: Option<&str>) -> bool {
    report
        .is_some_and(|text| text.chars().filter(|c| c.is_alphabetic()).count() >= REPORT_SUBSTANCE)
}

/// A report or a clean idle end-of-turn with output establishes completion. Merely going
/// quiet or exiting does not establish that the worker finished its task.
fn worker_completion_evidence(probe: &Probe, reported: bool) -> bool {
    use noyce_core::worker_lifecycle::{TurnOutcome, turn_outcome};
    if probe.busy == Some(true) || worker_cancelled(probe) {
        return false;
    }
    match turn_outcome(&probe.tail) {
        TurnOutcome::Failed | TurnOutcome::Limited | TurnOutcome::Cancelled => false,
        TurnOutcome::Completed => probe.busy == Some(false),
        TurnOutcome::Unknown => reported,
    }
}

fn worker_output_line(line: &str) -> bool {
    !matches!(line.trim(), "" | ">" | "$" | "\u{276f}")
}

/// Starts, feeds, observes and stops a worker's hosted session.
pub(crate) trait Host: Send + Sync {
    /// Creates the worktree and starts the agent's PTY host in it.
    fn launch<'a>(&'a self, request: &'a LaunchRequest) -> HostFuture<'a, Launched>;
    /// Hands the task prompt to the running agent.
    fn send_task<'a>(&'a self, session_id: &'a str, text: &'a str) -> HostFuture<'a, ()>;
    /// Reads the PTY's state.
    fn probe<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, Probe>;
    /// Stops the PTY; resolves only once the agent process is gone.
    fn stop<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, ()>;
    /// Root folder holding managed worktrees created by this host.
    fn worktrees_root(&self) -> std::path::PathBuf {
        wt::managed_root()
    }
}

/// The real host: the same launch, prompt and stop paths a normal chat uses.
pub(crate) struct LiveHost {
    pub(crate) db: Arc<Mutex<Database>>,
}

const SIGNED_OUT: &str = "Claude is not signed in on this computer. Run `claude` once in a terminal to sign in, then retry.";

/// True when a Claude terminal is sitting on its first-run theme or sign-in screen, which never
/// takes a task until a person finishes it.
pub(crate) fn is_claude_first_run(agent: &str, tail: &[String]) -> bool {
    const MARKERS: [&str; 5] = [
        "choose the text style",
        "syntax theme:",
        "select login method",
        "claude account with subscription",
        "paste code here if prompted",
    ];
    matches!(agent, "claude" | "claude-code") && {
        let text = tail.join("\n").to_lowercase();
        MARKERS.iter().any(|marker| text.contains(marker))
    }
}

fn tail_of(screen: &str) -> Vec<String> {
    let lines: Vec<String> = screen
        .lines()
        .map(|line| line.trim_end().to_owned())
        .filter(|line| !line.trim().is_empty())
        .collect();
    let skip = lines.len().saturating_sub(40);
    lines.into_iter().skip(skip).collect()
}

impl Host for LiveHost {
    fn launch<'a>(&'a self, request: &'a LaunchRequest) -> HostFuture<'a, Launched> {
        Box::pin(async move {
            // The lead chat runs on an SSH target: the worker starts there, in its own worktree.
            if let Some(started) = crate::ssh_host::scoped_launch(
                &self.db,
                &request.agent,
                request.model.as_deref(),
                request.effort.as_deref(),
            )
            .await
            {
                let (session_id, worktree) = started?;
                return Ok(Launched {
                    session_id,
                    worktree,
                });
            }
            let session_id = if let Some(profile) = request.agent.strip_prefix("generic-cli:") {
                let launch = crate::api::LaunchSessionRequest {
                    agent: "generic-cli".to_owned(),
                    repo_path: request.repo_path.clone(),
                    model: request.model.clone(),
                    effort: request.effort.clone(),
                    worktree: true,
                    worktree_branch: Some(request.branch.clone()),
                    profile_id: Some(profile.to_owned()),
                    prepared: None,
                    keep_tree: false,
                };
                let response = crate::api::generic_cli::launch_with_db(self.db.clone(), launch)
                    .await
                    .map_err(|_| "Noyce could not start the CLI agent because local storage failed. Restart Noyce and try again.".to_owned())?;
                let ok = response.status().is_success();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                    .await
                    .map_err(|e| e.to_string())?;
                let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                if !ok {
                    return Err(body["message"]
                        .as_str()
                        .unwrap_or("The CLI agent could not be started. Check its profile in Settings and try again.")
                        .to_owned());
                }
                body["session_id"].as_str().unwrap_or_default().to_owned()
            } else {
                let reply = crate::remote::dispatch(
                    &self.db,
                    json!({
                        "type": "launch",
                        "agent": request.agent,
                        "model": request.model,
                        "effort": request.effort,
                        "repo_path": request.repo_path,
                        "worktree": true,
                        "worktree_branch": request.branch,
                    }),
                )
                .await;
                if reply["type"] == "error" {
                    return Err(reply["message"]
                        .as_str()
                        .unwrap_or("The agent could not be started. Check that it is installed and signed in, then try again.")
                        .to_owned());
                }
                reply["session_id"].as_str().unwrap_or_default().to_owned()
            };
            let worktree = wt::load_record(&wt::managed_root(), &session_id).ok_or_else(|| {
                "The worker started but its worktree record is missing. Stop the new chat and start the worker again.".to_owned()
            })?;
            Ok(Launched {
                session_id,
                worktree,
            })
        })
    }

    fn send_task<'a>(&'a self, session_id: &'a str, text: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async move {
            if let Some(sent) = crate::ssh_host::type_task(&self.db, session_id, text).await {
                return sent;
            }
            // Chat handoff covers Claude Code, Codex and Antigravity; OpenCode and custom CLI
            // agents get the message typed into their terminal.
            if let Ok(record) = noyce_pty::load_session_record(session_id)
                && !crate::chat_agent(&record.agent)
            {
                return type_into_terminal(session_id, text).await;
            }
            let mut last = String::new();
            for _ in 0..90 {
                match crate::project_trust::unwatched_chat(
                    &self.db,
                    session_id,
                    crate::deliver_conversation_prompt(&self.db, session_id, text),
                )
                .await
                {
                    Ok(()) => return Ok(()),
                    Err(error @ (crate::HandoffError::NotReady | crate::HandoffError::Busy)) => {
                        last = error.to_string();
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                    Err(error) => return Err(error.to_string()),
                }
            }
            Err(last)
        })
    }

    fn probe<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, Probe> {
        Box::pin(async move { Ok(probe_chat(&self.db, session_id).await) })
    }

    fn stop<'a>(&'a self, session_id: &'a str) -> HostFuture<'a, ()> {
        Box::pin(async move {
            if let Some(ended) = crate::ssh_host::end_remote(&self.db, session_id).await {
                return ended;
            }
            stop_session_fully(&host_of(&self.db, session_id).await).await
        })
    }
}

/// Types `text` and Enter into a terminal agent once it has drawn its screen and gone quiet,
/// for agents the chat handoff does not cover.
async fn type_into_terminal(session_id: &str, text: &str) -> Result<(), String> {
    const QUIET: Duration = Duration::from_millis(1500);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    let mut cursor: Option<u64> = None;
    let mut changed = tokio::time::Instant::now();
    let record = loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let record = noyce_pty::load_session_record(session_id)
            .ok()
            .filter(|record| noyce_pty::is_pid_alive(record.host_pid))
            .ok_or("The agent closed before it could take the task.")?;
        if let Ok(output) = noyce_pty::terminal_output(&record, cursor, None, None).await {
            let next = output.get("cursor").and_then(Value::as_u64);
            if next != cursor {
                cursor = next;
                changed = tokio::time::Instant::now();
            }
        }
        let now = tokio::time::Instant::now();
        if cursor.unwrap_or(0) > 0 && now.duration_since(changed) >= QUIET {
            break record;
        }
        if now >= deadline {
            return Err(
                "The agent did not show a ready screen within 90 seconds, so the task was not typed in."
                    .to_owned(),
            );
        }
    };
    let typed = text.replace(['\r', '\n', '\x1b'], " ");
    noyce_pty::send_input(&record, typed.as_bytes())
        .await
        .map_err(|e| format!("The task could not be typed into the agent ({e})."))?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    noyce_pty::send_input(&record, b"\r")
        .await
        .map_err(|e| format!("The task could not be typed into the agent ({e})."))
}

/// What to do with a first message that was still being sent when Noyce stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Unsent {
    /// It sits typed in the agent's input box: press Enter.
    Submit,
    /// The agent already has it.
    Arrived,
    /// There is no sign of it: send it once more.
    Resend,
}

/// Decides what a restart does with a first message it may have cut off. `snapshot` is the
/// agent's current screen as terminal bytes and `seen` the plain text of what it showed. Typing
/// the message again is safe only when the screen proves it was not sent already: not waiting
/// in the input box, not echoed, no turn in progress and no report written.
pub(crate) fn unsent_step(
    agent: &str,
    snapshot: &[u8],
    seen: &str,
    busy: Option<bool>,
    reported: bool,
    prompt: &str,
) -> Unsent {
    if noyce_pty::composer_has_unsubmitted_prompt(agent, snapshot, prompt) {
        return Unsent::Submit;
    }
    let squash = |text: &str| {
        text.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let needle: String = squash(prompt).chars().take(48).collect();
    if reported || busy == Some(true) || squash(seen).contains(&needle) {
        Unsent::Arrived
    } else {
        Unsent::Resend
    }
}

/// Terminal output without its escape sequences, for matching text.
fn plain_text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\x1b' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            // CSI: parameters, then one final character.
            Some('[') => {
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            // OSC: up to BEL or the string terminator.
            Some(']') => {
                while let Some(c) = chars.next() {
                    if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Finishes a first message that a restart left being sent, for a one-task or plan worker
/// whose agent runs in `cwd`. Ok once the agent has it: already, after pressing Enter on it,
/// or after sending it once more. Err with a plain reason and what to do otherwise. Call it on
/// the lead chat's host for a remote worker (`ssh_host::scoped_session`).
pub(crate) async fn resume_first_message(
    host: &dyn Host,
    session_id: &str,
    cwd: &str,
) -> Result<(), String> {
    let Some(record) = noyce_pty::load_session_record(session_id)
        .ok()
        .filter(|record| noyce_pty::is_pid_alive(record.host_pid))
    else {
        return Err("Noyce restarted before the task reached the agent, and the agent has closed since. Select Retry to start the worker again.".to_owned());
    };
    let bytes = |reply: &Value| -> Vec<u8> {
        reply
            .get("data")
            .and_then(Value::as_array)
            .map(|data| {
                data.iter()
                    .filter_map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok()))
                    .collect()
            })
            .unwrap_or_default()
    };
    let now = noyce_pty::terminal_output(&record, None, None, None)
        .await
        .unwrap_or(Value::Null);
    let early = noyce_pty::terminal_output(&record, Some(1), None, None)
        .await
        .unwrap_or(Value::Null);
    let seen = format!(
        "{}\n{}",
        now["screen"].as_str().unwrap_or_default(),
        plain_text(&bytes(&early))
    );
    let busy = noyce_pty::turn_busy(&record).await;
    let reported = read_report_in(cwd).await.is_some();
    let prompt = prompt_text();
    let cut_off = |why: String| {
        format!(
            "Noyce restarted while handing the task to the agent and could not finish: {why} Open the worker's chat to see it, then select Retry."
        )
    };
    match unsent_step(&record.agent, &bytes(&now), &seen, busy, reported, &prompt) {
        Unsent::Arrived => Ok(()),
        Unsent::Submit => noyce_pty::send_input(&record, b"\r")
            .await
            .map_err(|e| cut_off(format!("Enter could not be pressed ({e})."))),
        Unsent::Resend => host.send_task(session_id, &prompt).await.map_err(cut_off),
    }
}

/// The terminal host that runs `chat` now: its own, or the one a Resume gave it later.
async fn host_of(db: &Arc<Mutex<Database>>, chat: &str) -> String {
    let own = noyce_pty::load_session_record(chat)
        .is_ok_and(|record| noyce_pty::is_pid_alive(record.host_pid));
    let target = if own {
        None
    } else {
        db.lock().await.conversation_target(chat).ok().flatten()
    };
    target.map_or_else(|| chat.to_owned(), |(host, _, _)| host)
}

/// [`probe_session`] of the host that runs `chat` now. A chat on another machine that is only cut
/// off from it for a moment still counts as alive: its agent goes on there.
pub(crate) async fn probe_chat(db: &Arc<Mutex<Database>>, chat: &str) -> Probe {
    let mut probe = probe_session(&host_of(db, chat).await).await;
    if !probe.alive
        && crate::ssh_remote::find_session(db, chat)
            .await
            .is_some_and(|(session, _)| session.state != "ended")
    {
        probe.alive = true;
        probe.lost = false;
    }
    probe
}

/// Whether an agent runs in `chat` on this computer.
pub(crate) async fn is_live(db: &Arc<Mutex<Database>>, chat: &str) -> bool {
    noyce_pty::load_session_record(&host_of(db, chat).await)
        .is_ok_and(|record| noyce_pty::is_pid_alive(record.host_pid))
}

/// Reads a hosted session straight from the PTY host and the exit record.
pub(crate) async fn probe_session(session_id: &str) -> Probe {
    let record = noyce_pty::load_session_record(session_id).ok();
    let alive = record
        .as_ref()
        .is_some_and(|r| noyce_pty::is_pid_alive(r.host_pid));
    let gone = record.is_some();
    let (Some(record), true) = (record, alive) else {
        let exit = noyce_pty::read_exit_info(session_id);
        return Probe {
            alive: false,
            exit_code: exit
                .as_ref()
                .and_then(|e| e.exit_code)
                .and_then(|code| i32::try_from(code).ok()),
            stopped: exit
                .as_ref()
                .is_some_and(|e| e.reason == noyce_pty::ExitReason::Stopped),
            tail: Vec::new(),
            busy: None,
            // A record without its process is one Noyce has not looked at since.
            lost: gone || exit.is_some_and(|e| e.reason == noyce_pty::ExitReason::HostLost),
        };
    };
    let screen = noyce_pty::terminal_output(&record, None, None, None)
        .await
        .ok()
        .and_then(|value| value["screen"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let busy = noyce_pty::turn_busy(&record).await;
    Probe {
        alive: true,
        exit_code: None,
        stopped: false,
        tail: tail_of(&screen),
        busy,
        lost: false,
    }
}

/// Stops the session through the PTY host and confirms the agent process is gone.
pub(crate) async fn stop_session_fully(session_id: &str) -> Result<(), String> {
    let record = noyce_pty::load_session_record(session_id).ok();
    match noyce_pty::stop_session(session_id).await {
        Ok(()) | Err(noyce_pty::Error::SessionNotFound(_)) => {}
        Err(error) => {
            return Err(format!(
                "The agent was not stopped: {error}. Its terminal host did not answer. Try Stop again, or close the worker's chat."
            ));
        }
    }
    if let Some(record) = record {
        for _ in 0..40 {
            if !noyce_pty::is_pid_alive(record.child_pid) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        return Err("The agent is still running after Stop. Close the worker's chat or end its process, then try again.".to_owned());
    }
    Ok(())
}

// ---- supervisor -----------------------------------------------------------------------------

/// Timing that tests shorten.
#[derive(Clone, Copy)]
pub(crate) struct Timing {
    /// How long output must stay quiet before an agent is judged done.
    pub(crate) settle: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            settle: Duration::from_secs(20),
        }
    }
}

/// Why a start was not carried out.
#[derive(Debug)]
pub(crate) enum StartError {
    /// The request is incomplete or unusable.
    Invalid(String),
    /// A limit stop rule refused the start.
    Refused {
        message: String,
        alternatives: Vec<Alternative>,
    },
    /// Launching failed.
    Failed(String),
}

/// What the caller asks for.
pub(crate) struct StartRequest {
    pub(crate) lead_id: String,
    pub(crate) agent: String,
    pub(crate) model: Option<String>,
    pub(crate) task: String,
    pub(crate) repo_path: String,
}

/// Owns worker bookkeeping, observation and the finish pipeline.
#[derive(Clone)]
pub(crate) struct Supervisor {
    pub(crate) db: Arc<Mutex<Database>>,
    pub(crate) host: Arc<dyn Host>,
    pub(crate) forge: Arc<dyn ForgeProvider>,
    pub(crate) timing: Timing,
}

fn now_string() -> String {
    Utc::now().to_rfc3339()
}

fn parse_time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw).map_or_else(|_| Utc::now(), |t| t.to_utc())
}

pub(crate) fn digest_of(lines: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    lines.hash(&mut hasher);
    hasher.finish()
}

fn slug(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars().take(40) {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_owned();
    out.split('-').take(5).collect::<Vec<_>>().join("-")
}

pub(crate) fn first_line(text: &str, max: usize) -> String {
    text.lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("Worker task")
        .trim()
        .chars()
        .take(max)
        .collect()
}

async fn read_report(worktree: &WorktreeRecord) -> Option<String> {
    read_report_in(&worktree.cwd).await
}

/// The report a worker wrote in its folder `cwd`, redacted; plan workers write the same file.
pub(crate) async fn read_report_in(cwd: &str) -> Option<String> {
    // A worker on an SSH target has only the current folder name there.
    let path = if crate::ssh_host::scoped_folder().is_some() {
        Path::new(cwd).join(REPORT_FILE)
    } else {
        crate::project_dir::read_path(Path::new(cwd), REPORT_IN_PROJECT_DIR)
    };
    let bytes = match crate::ssh_host::read_file(&path).await {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            crate::ssh_host::read_file(&Path::new(cwd).join("REPORT.md"))
                .await
                .ok()?
        }
        Err(_) => return None,
    };
    let text = noyce_core::redact::redact_chat_content(String::from_utf8_lossy(&bytes).trim());
    (!text.is_empty()).then_some(text)
}

fn task_file(task: &str, worktree: &WorktreeRecord) -> String {
    format!(
        "# Task from the lead chat\n\n{task}\n\n## Rules\n\n- Work only inside this folder. It is a git worktree on branch `{branch}`, cut from `{base}`.\n- Do not push, open pull requests or merge. Noyce runs the checks and opens the pull request after you finish.\n- When you are done, write a short final report to `{REPORT_FILE}`: what changed, what you checked, and anything left open.\n{turns}",
        branch = worktree.branch,
        base = worktree.base_branch,
        turns = crate::turns::rule(&worktree.cwd),
    )
}

/// The first message every worker gets, plan workers too: read the task file, write the report.
pub(crate) fn prompt_text() -> String {
    format!(
        "Read {TASK_FILE} in this folder and do the task it describes. When you finish, write your final report to {REPORT_FILE}."
    )
}

impl Supervisor {
    /// The supervisor wired to the real PTY host and GitHub.
    pub(crate) fn live(db: &Arc<Mutex<Database>>) -> Self {
        Self {
            db: db.clone(),
            host: Arc::new(LiveHost { db: db.clone() }),
            forge: Arc::new(GitHubForge::default()),
            timing: Timing::default(),
        }
    }

    pub(crate) async fn get(&self, id: &str) -> Option<Worker> {
        let guard = self.db.lock().await;
        load_all(&guard).into_iter().find(|w| w.id == id)
    }

    /// Applies `change` to one stored worker under the store lock, and tells its main chat when
    /// that is news to it.
    async fn update<R>(&self, id: &str, change: impl FnOnce(&mut Worker) -> R) -> Option<R> {
        let _store = STORE.lock().await;
        change_stored(&*self.db.lock().await, id, change)
    }

    /// The worker `id` of either kind, for its steps; a plan's worker goes by [`plan_key`].
    async fn job(&self, id: &str) -> Option<Job> {
        let guard = self.db.lock().await;
        let Some((plan, worker)) = id.split_once(':') else {
            return load_all(&guard)
                .into_iter()
                .find(|w| w.id == id)
                .map(Job::from);
        };
        let root = self.host.worktrees_root();
        crate::orchestration::job(&guard, &root, plan, worker)
    }

    /// Changes the steps of the worker `id` of either kind.
    async fn steps<R>(&self, id: &str, change: impl FnOnce(Steps<'_>) -> R) -> Option<R> {
        if let Some((plan, worker)) = id.split_once(':') {
            return crate::orchestration::change_steps(&self.db, plan, worker, change).await;
        }
        self.update(id, |worker| {
            change(Steps {
                finished: worker.state == WorkerState::Finished,
                list: &mut worker.steps,
                pr_url: &mut worker.pr_url,
                pr_number: &mut worker.pr_number,
                merged: &mut worker.archived,
            })
        })
        .await
    }

    async fn insert(&self, worker: Worker) {
        let _store = STORE.lock().await;
        let guard = self.db.lock().await;
        let mut all = load_all(&guard);
        all.push(worker);
        save_all(&guard, &all);
    }

    /// Workers of one lead, newest first, with current limit readings on live ones.
    pub(crate) async fn list(&self, lead_id: &str) -> Vec<Worker> {
        let lead = lead_id.to_owned();
        let Some((snapshots, mut workers)) = crate::reads::read(&self.db, move |guard| {
            let snapshots = guard.get_latest_quota_snapshots().unwrap_or_default();
            let workers: Vec<Worker> = load_all(guard)
                .into_iter()
                .filter(|w| crate::lead::same_chat(guard, &w.lead_id, &lead))
                .collect();
            (snapshots, workers)
        })
        .await
        else {
            return Vec::new();
        };
        let now = Utc::now();
        for worker in &mut workers {
            if worker.state.active()
                && let Some((used, _, _)) = tightest(&snapshots, &worker.provider, now)
            {
                worker.limit_used_pct = Some(used);
            }
        }
        workers.sort_by(|a, b| b.started_at.cmp(&a.started_at));
        workers
    }

    /// Starts a worker: refuses on limits, then launches a real session in its own worktree.
    pub(crate) async fn start(&self, request: StartRequest) -> Result<Worker, StartError> {
        let task = request.task.trim().to_owned();
        if task.is_empty() {
            return Err(StartError::Invalid(
                "The worker has no task. Describe what it should do, then start it again."
                    .to_owned(),
            ));
        }
        if task.chars().count() > MAX_TASK_CHARS {
            return Err(StartError::Invalid(format!(
                "The task is longer than {MAX_TASK_CHARS} characters. Shorten it, or put the detail in a file in the repository and point the worker at it."
            )));
        }
        if request.agent.trim().is_empty() {
            return Err(StartError::Invalid(
                "No agent was chosen. Pick which agent should run this worker.".to_owned(),
            ));
        }
        let model = crate::model_catalog::parse_optional_model(request.model.as_deref())
            .map_err(StartError::Invalid)?;
        if request.repo_path.trim().is_empty() {
            return Err(StartError::Invalid(
                "The lead chat has no folder, so there is no repository to branch from. Open a chat in a git repository and try again."
                    .to_owned(),
            ));
        }
        // The agent and the folder have to belong to the same world. A Windows agent cannot open
        // a folder only a distro can see, and a distro cannot read another distro's files, so
        // this is refused up front with the fix rather than failing part-way through a run.
        let (_, origin) = split_environment(&request.agent);
        if let Err(why) = noyce_core::wsl::workspace_in_origin(&request.repo_path, origin) {
            return Err(StartError::Invalid(why));
        }
        // A worker runs the agent in the folder its worktree is cut from, and that folder is what
        // decides which distro the agent starts in. So a distro's agent can take a repository
        // that distro already holds, but not one on a Windows drive: the worktree would be made
        // on the Windows side and the Windows install would run it, which is not what was asked
        // for. Say so, rather than quietly running the wrong copy of the agent.
        if let Some(distro) = origin.strip_prefix("wsl:")
            && !noyce_core::wsl::distro_of(&request.repo_path)
                .is_some_and(|holder| holder.eq_ignore_ascii_case(distro))
        {
            return Err(StartError::Invalid(format!(
                "{} runs inside WSL: {distro}, and this repository is on a Windows drive. A worker builds its worktree beside the repository, so it would run the Windows copy of the agent instead. Pick the Windows agent for this repository, or open one that WSL: {distro} holds.",
                agent_label_for_error(&request.agent),
            )));
        }
        let (settings, snapshots, agent_name) = {
            let guard = self.db.lock().await;
            let name = agent_label(&guard, &request.agent);
            (
                load_settings(&guard),
                guard.get_latest_quota_snapshots().unwrap_or_default(),
                name,
            )
        };
        let used_pct = match decide_limit(&snapshots, &request.agent, &settings, Utc::now()) {
            LimitDecision::Allow { used_pct } => used_pct,
            LimitDecision::Refuse {
                message,
                alternatives,
                ..
            } => {
                return Err(StartError::Refused {
                    message,
                    alternatives,
                });
            }
        };
        let mut random = [0u8; 4];
        getrandom::fill(&mut random).map_err(|e| StartError::Failed(e.to_string()))?;
        let tag = u32::from_be_bytes(random);
        let id = format!("wkr-{:x}-{tag:08x}", Utc::now().timestamp_millis());
        let stem = slug(&task);
        let branch = format!(
            "worker/{}-{:06x}",
            if stem.is_empty() { "task" } else { &stem },
            tag & 0x00ff_ffff
        );
        let launched = self
            .host
            .launch(&LaunchRequest {
                agent: request.agent.clone(),
                model: model.clone(),
                effort: None,
                repo_path: request.repo_path.clone(),
                branch,
            })
            .await
            .map_err(|why| {
                StartError::Failed(format!(
                    "The worker could not be started. {why} Nothing was left behind; fix that and press Start again."
                ))
            })?;
        let now = now_string();
        let worker = Worker {
            id: id.clone(),
            lead_id: request.lead_id,
            agent: request.agent.clone(),
            model,
            agent_name,
            provider: provider_for(&request.agent),
            task: task.clone(),
            session_id: launched.session_id.clone(),
            worktree: launched.worktree.clone(),
            state: WorkerState::Starting,
            started_at: now.clone(),
            finished_at: None,
            last_output_at: now,
            last_line: String::new(),
            limit_used_pct: used_pct,
            report: None,
            error: None,
            steps: fresh_steps(),
            pr_url: None,
            pr_number: None,
            retried_as: None,
            archived: false,
            digest: 0,
            seen_busy: false,
            waiting: None,
            told: 0,
            next: None,
            base: None,
            pause: None,
        };
        if let Err(error) = write_task_file(&launched.worktree, &task).await {
            let _ = self.host.stop(&launched.session_id).await;
            return Err(StartError::Failed(format!(
                "The task file could not be written into the worker's worktree ({error}). The worker was stopped. Check free disk space and folder permissions, then start it again."
            )));
        }
        let label = first_line(&task, 64);
        if !label.is_empty() {
            let _ = self
                .db
                .lock()
                .await
                .rename_chat(&launched.session_id, &label);
        }
        self.insert(worker.clone()).await;
        let me = self.clone();
        tokio::spawn(async move { me.deliver_task(&id).await });
        Ok(worker)
    }

    async fn deliver_task(&self, id: &str) {
        let Some(worker) = self.get(id).await else {
            return;
        };
        let sent = self
            .host
            .send_task(&worker.session_id, &prompt_text())
            .await;
        self.update(id, |w| {
            // A pause that came meanwhile may go on.
            if let Some(pause) = &mut w.pause {
                pause.unsent = false;
            }
            if w.state != WorkerState::Starting {
                return;
            }
            match &sent {
                Ok(()) => w.state = WorkerState::Running,
                Err(why) => {
                    w.state = WorkerState::Failed;
                    w.finished_at = Some(now_string());
                    w.error = Some(format!(
                        "The task could not be handed to the agent: {why} Open the worker's chat to finish its setup (sign-in or trust prompt), then Retry."
                    ));
                }
            }
        })
        .await;
    }

    /// Settles a worker whose first message a restart cut off (still Starting): Running once the
    /// agent has it, Failed with the reason and Retry otherwise.
    pub(crate) async fn resume_task(&self, id: &str) {
        let Some(worker) = self.get(id).await else {
            return;
        };
        if worker.state != WorkerState::Starting {
            return;
        }
        let resumed = resume_first_message(&*self.host, &worker.session_id, &worker.worktree.cwd);
        let sent = self.on_host(id, resumed).await;
        self.update(id, |w| {
            if w.state != WorkerState::Starting {
                return;
            }
            match &sent {
                Ok(()) => w.state = WorkerState::Running,
                Err(why) => {
                    w.state = WorkerState::Failed;
                    w.finished_at = Some(now_string());
                    w.error = Some(why.clone());
                }
            }
        })
        .await;
    }

    /// Runs `work` for a worker whose chat runs on an SSH target on that host (see `ssh_host`).
    async fn on_host<F: Future>(&self, id: &str, work: F) -> F::Output {
        let session = self.job(id).await.map(|w| w.session_id).unwrap_or_default();
        crate::ssh_host::scoped_session(&self.db, &session, work).await
    }

    /// Looks at every live worker once.
    pub(crate) async fn tick(&self) {
        let ids: Vec<String> = {
            let guard = self.db.lock().await;
            load_all(&guard)
                .into_iter()
                .filter(|w| w.state.active() || w.state == WorkerState::Paused)
                .map(|w| w.id)
                .collect()
        };
        for id in ids {
            self.evaluate(&id).await;
        }
    }

    /// One observation of a worker: detect finish, failure, stall or recovery from stall.
    pub(crate) async fn evaluate(&self, id: &str) {
        self.on_host(id, self.evaluate_here(id)).await;
    }

    async fn evaluate_here(&self, id: &str) {
        let Some(worker) = self.get(id).await else {
            return;
        };
        if worker.state == WorkerState::Pausing {
            return self.settle_pause(&worker).await;
        }
        if !worker.state.active() && worker.state != WorkerState::Paused {
            return;
        }
        let Ok(mut probe) = self.host.probe(&worker.session_id).await else {
            return;
        };
        if worker.state == WorkerState::Paused {
            // The person wrote in its chat, or resumed it there.
            if probe.alive && probe.busy != Some(false) {
                self.expect_message(&worker.session_id, "").await;
                self.took_message(id).await;
            }
            return;
        }
        let now = Utc::now();
        let stall_after = {
            let guard = self.db.lock().await;
            let minutes = load_settings(&guard).stall_minutes.max(0.0);
            Duration::from_secs_f64(minutes * 60.0)
        };
        let digest = digest_of(&probe.tail);
        // What it said before the last message from its main chat is not its answer to it.
        let base = worker.base.as_ref();
        let report = read_report(&worker.worktree)
            .await
            .filter(|text| base.is_none_or(|it| it.report != report_digest(Some(text))));
        let reported = reported_work(report.as_deref());
        let tail = probe.tail.clone();
        if base.is_some_and(|it| it.tail == digest) {
            probe.tail.clear();
        }
        let changed = probe.alive && digest != worker.digest;
        let last_output = if changed {
            now
        } else {
            parse_time(&worker.last_output_at)
        };
        let quiet = (now - last_output).to_std().unwrap_or_default();
        let last_line = tail
            .iter()
            .rev()
            .find(|line| worker_output_line(line))
            .map_or_else(|| worker.last_line.clone(), |line| line.trim().to_owned());
        let seen_busy = worker.seen_busy || probe.busy == Some(true);
        let tail_text = tail.join("\n");
        let signed_out = worker.state == WorkerState::Starting
            && probe.alive
            && is_claude_first_run(&worker.agent, &probe.tail);
        // Claude refused the long-lived token at start: this worker ends, and one new worker on
        // the same task starts with the normal sign-in (the token is off once it fails).
        let token_refused = probe.alive
            && crate::claude_token::retry_due(
                &worker.agent,
                noyce_pty::claude_token::launched_with(&worker.session_id),
                worker.retried_as.is_some(),
                noyce_pty::claude_token::refused_on_screen(&worker.agent, &tail),
            );
        let outcome = if token_refused {
            Outcome::Failed(crate::claude_token::RUN_FALLBACK.to_owned())
        } else if signed_out {
            Outcome::Failed(SIGNED_OUT.to_owned())
        } else if probe.busy != Some(true)
            // An error from before the message stands on the screen until the agent goes on.
            && (base.is_none() || quiet >= self.timing.settle)
            && matches!(
                noyce_core::worker_lifecycle::turn_outcome(&probe.tail),
                noyce_core::worker_lifecycle::TurnOutcome::Failed
                    | noyce_core::worker_lifecycle::TurnOutcome::Limited
            )
        {
            Outcome::Failed("The worker's turn failed or reached a provider limit. Open its chat to recover, then Retry.".to_owned())
        } else if quiet >= self.timing.settle && worker_completion_evidence(&probe, reported) {
            Outcome::Finished
        } else if worker_cancelled(&probe) {
            Outcome::Stopped
        } else if !probe.alive {
            // A clean exit says the process ended, not that the task is done: without a report
            // there is nothing for the checks and the pull request to stand on.
            if matches!(probe.exit_code, Some(0) | None) && reported {
                Outcome::Finished
            } else if let Some(code) = probe.exit_code.filter(|code| *code != 0) {
                Outcome::Failed(format!(
                    "The agent exited with code {code} before it finished. Open the worker's chat to read what it printed, fix the cause, then Retry."
                ))
            } else if probe.lost {
                Outcome::Lost
            } else if probe.exit_code.is_some() {
                Outcome::Failed(
                    "The agent's session ended without leaving a report, so Noyce cannot tell whether the task is complete and will not open a pull request for it. Open the worker's chat to check, then Retry or finish it by hand.".to_owned(),
                )
            } else {
                Outcome::Failed(
                    "The agent's session ended without a report and without an exit code, so Noyce cannot tell if the work is complete. Open the worker's chat to check, then Retry or finish it by hand.".to_owned(),
                )
            }
        } else if worker.state == WorkerState::Starting {
            Outcome::Unchanged
        } else if quiet >= stall_after {
            Outcome::Stalled
        } else {
            Outcome::Running
        };
        let finished = matches!(outcome, Outcome::Finished);
        self.update(id, |w| {
            if !w.state.active() {
                return;
            }
            w.digest = if probe.alive { digest } else { w.digest };
            w.seen_busy = seen_busy;
            w.last_output_at = last_output.to_rfc3339();
            if !last_line.is_empty() && w.state != WorkerState::Starting {
                w.last_line = noyce_core::redact::redact_chat_content(&last_line)
                    .chars()
                    .take(300)
                    .collect();
            }
            match &outcome {
                Outcome::Finished => {
                    w.state = WorkerState::Finished;
                    w.finished_at = Some(now.to_rfc3339());
                    w.report = Some(report.clone().unwrap_or_else(|| {
                        let tail: Vec<&str> = tail_text.lines().rev().take(30).collect();
                        let tail: Vec<&str> = tail.into_iter().rev().collect();
                        noyce_core::redact::redact_chat_content(&tail.join("\n"))
                    }));
                }
                Outcome::Failed(why) => {
                    w.state = WorkerState::Failed;
                    w.finished_at = Some(now.to_rfc3339());
                    w.error = Some(why.clone());
                }
                Outcome::Stopped => {
                    w.state = WorkerState::Stopped;
                    w.finished_at = Some(now.to_rfc3339());
                }
                Outcome::Lost => {
                    w.state = WorkerState::Pausing;
                    w.pause = Some(crate::pause::Pause::lost());
                }
                Outcome::Stalled => w.state = WorkerState::Stalled,
                Outcome::Running => w.state = WorkerState::Running,
                Outcome::Unchanged => {}
            }
        })
        .await;
        if signed_out || token_refused {
            let _ = self.host.stop(&worker.session_id).await;
        }
        if token_refused {
            let launched_profile = noyce_pty::claude_token::launched_profile(&worker.session_id);
            let launched = noyce_pty::claude_token::launched_distro(&worker.session_id);
            noyce_pty::claude_token::forget(&worker.session_id);
            crate::claude_token::mark_failing_for_launch(
                &self.db,
                launched_profile.as_deref(),
                launched.as_deref(),
                std::path::Path::new(&worker.worktree.path),
            )
            .await;
            let me = self.clone();
            let id = id.to_owned();
            tokio::spawn(async move {
                if let Err(error) = me.retry(&id).await {
                    tracing::warn!(
                        ?error,
                        "worker could not start again without the Claude token"
                    );
                }
            });
        }
        if finished {
            self.advance(id).await;
        }
        if let Some(updated) = self.get(id).await {
            let pending = crate::approvals::global().pending();
            let guard = self.db.lock().await;
            let attention = derive_attention(
                updated.state.active(),
                updated.state == WorkerState::Stalled,
                lookup_session_state(&guard, &updated.session_id),
                pending_request_kind(&guard, &pending, &updated.session_id),
                None,
                &tail,
                &updated.agent,
            );
            if attention.needs_user {
                let _ = emit_attention_notice(
                    &guard,
                    &updated.id,
                    &updated.session_id,
                    &updated.agent,
                    &updated.agent_name,
                    &attention,
                );
            }
            drop(guard);
            let waiting =
                Some(attention).filter(|it| it.needs_user && it.kind.as_deref() != Some("stalled"));
            if updated.waiting != waiting {
                self.update(id, |w| w.waiting = waiting).await;
            }
        }
    }

    /// Notes what the worker in `chat` shows and has reported right before the message `message`
    /// from its main chat goes in, and saves it, so a restart in between is settled too. Returns
    /// the worker for [`Self::took_message`]; `None` when no one-task worker runs there.
    pub(crate) async fn expect_message(&self, chat: &str, message: &str) -> Option<String> {
        let worker = {
            let guard = self.db.lock().await;
            load_all(&guard)
                .into_iter()
                .find(|w| crate::lead::same_chat(&guard, &w.session_id, chat))?
        };
        let report = self
            .on_host(&worker.id, read_report(&worker.worktree))
            .await;
        let tail = self
            .host
            .probe(&worker.session_id)
            .await
            .map(|probe| probe.tail)
            .unwrap_or_default();
        let next = Baseline {
            message: message.to_owned(),
            report: report_digest(report.as_deref()),
            tail: digest_of(&tail),
        };
        self.update(&worker.id, |w| w.next = Some(next)).await;
        Some(worker.id)
    }

    /// The agent has the message [`Self::expect_message`] prepared for.
    pub(crate) async fn took_message(&self, id: &str) {
        self.update(id, take_message).await;
    }

    /// Sends a running worker on its way to a pause; `message` is the one that asks it.
    pub(crate) async fn pause(&self, id: &str, message: &str, now: bool) -> Result<(), String> {
        let gone = || "That worker is not running any more.".to_owned();
        let worker = self.get(id).await.ok_or_else(gone)?;
        let mut pause = self
            .on_host(
                id,
                crate::pause::Pause::ask(&worker.worktree.cwd, message, now),
            )
            .await;
        self.update(id, |w| {
            if w.state == WorkerState::Pausing
                && let Some(asked) = &mut w.pause
            {
                asked.now |= now;
            } else if w.state.active() {
                pause.unsent = w.state == WorkerState::Starting;
                w.state = WorkerState::Pausing;
                w.pause = Some(pause);
            } else {
                return Err(gone());
            }
            Ok(())
        })
        .await
        .unwrap_or_else(|| Err(gone()))
    }

    /// One look at a worker on its way to a pause.
    async fn settle_pause(&self, worker: &Worker) {
        let Some(pause) = &worker.pause else {
            return;
        };
        let (seen, paused) = crate::pause::settle(
            &*self.host,
            &worker.session_id,
            &worker.worktree.cwd,
            pause,
            Utc::now(),
        )
        .await;
        self.update(&worker.id, |w| {
            // What was asked or handed over during the look stays.
            let Some(kept) = w.pause.take().filter(|_| w.state == WorkerState::Pausing) else {
                return;
            };
            w.pause = Some(crate::pause::Pause {
                now: kept.now,
                unsent: kept.unsent,
                ..seen
            });
            if paused {
                w.state = WorkerState::Paused;
                w.waiting = None;
            }
        })
        .await;
    }

    /// Notes why a paused or failed worker could not go on.
    pub(crate) async fn note_pause(&self, id: &str, why: &str) {
        self.update(id, |w| match &mut w.pause {
            Some(pause) => pause.note = Some(why.to_owned()),
            None => w.error = Some(why.to_owned()),
        })
        .await;
    }

    /// Stops the worker's PTY. The worker only reads as stopped once the process is gone.
    pub(crate) async fn stop(&self, id: &str) -> Result<Worker, String> {
        let worker = self
            .get(id)
            .await
            .ok_or_else(|| "That worker no longer exists. Reload the Workers list.".to_owned())?;
        self.host.stop(&worker.session_id).await?;
        self.update(id, |w| {
            if w.state.active() || w.state == WorkerState::Paused {
                w.state = WorkerState::Stopped;
                w.pause = None;
                w.finished_at = Some(now_string());
            }
        })
        .await;
        self.get(id)
            .await
            .ok_or_else(|| "That worker no longer exists.".to_owned())
    }

    /// Stops (if active), safely removes the worktree, prunes empty/merged branches, and archives
    /// the worker chat row while preserving conversation history.
    pub(crate) async fn discard(&self, id: &str, force: bool) -> Result<Value, String> {
        let worker = self
            .get(id)
            .await
            .ok_or_else(|| "That worker no longer exists. Reload the Workers list.".to_owned())?;
        if worker.state.active() {
            self.host.stop(&worker.session_id).await?;
        }
        let cleanup =
            wt::cleanup_worker_worktree(&self.host.worktrees_root(), &worker.worktree, force)
                .await
                .map_err(|e| e.to_string())?;
        if (cleanup.kept_dirty || cleanup.kept_unmerged) && !force {
            return Ok(json!({
                "type": "workers_discard",
                "ok": false,
                "needs_confirm": true,
                "worker": worker_json(&worker),
                "cleanup": cleanup,
                "message": cleanup.warning.clone().unwrap_or_else(|| {
                    "This worktree has uncommitted changes. Confirm discard to remove them.".to_owned()
                }),
            }));
        }
        if let Err(error) = self.db.lock().await.archive_chat(&worker.session_id, true) {
            tracing::debug!(
                worker = id,
                session = %worker.session_id,
                %error,
                "could not archive discarded worker chat"
            );
        }
        let updated = self
            .update(id, |w| {
                if w.state.active() || w.state == WorkerState::Paused {
                    w.state = WorkerState::Stopped;
                    w.pause = None;
                    w.finished_at = Some(now_string());
                }
                w.archived = true;
                w.clone()
            })
            .await
            .ok_or_else(|| "That worker no longer exists.".to_owned())?;
        Ok(json!({
            "type": "workers_discard",
            "ok": true,
            "worker": worker_json(&updated),
            "cleanup": cleanup,
        }))
    }

    /// Replaces a failed, stopped or stalled worker with a fresh one on the same task.
    pub(crate) async fn retry(&self, id: &str) -> Result<Worker, StartError> {
        let old = self.get(id).await.ok_or_else(|| {
            StartError::Invalid("That worker no longer exists. Reload the Workers list.".to_owned())
        })?;
        if !matches!(
            old.state,
            WorkerState::Failed | WorkerState::Stopped | WorkerState::Stalled
        ) {
            return Err(StartError::Invalid(
                "Only a failed, stopped or stalled worker can be retried. Stop it first if you want to start over."
                    .to_owned(),
            ));
        }
        if old.state == WorkerState::Stalled {
            self.stop(id).await.map_err(StartError::Failed)?;
        }
        let worker = self
            .start(StartRequest {
                lead_id: old.lead_id.clone(),
                agent: old.agent.clone(),
                model: old.model.clone(),
                task: old.task.clone(),
                repo_path: old.worktree.repo.clone(),
            })
            .await?;
        let new_id = worker.id.clone();
        self.update(id, |w| w.retried_as = Some(new_id)).await;
        Ok(worker)
    }

    // ---- pipeline -----------------------------------------------------------------------

    async fn auto(&self, lead: &str) -> bool {
        let guard = self.db.lock().await;
        merges_alone(&guard, &load_settings(&guard), lead)
    }

    /// Moves a finished worker to its next pipeline step when one is due.
    pub(crate) fn advance<'a>(
        &'a self,
        id: &'a str,
    ) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
        Box::pin(async move {
            if let Some(job) = self.job(id).await {
                self.next_step(id, &job).await;
            }
        })
    }

    /// [`Self::advance`] for a worker that was just read.
    pub(crate) async fn next_step(&self, id: &str, job: &Job) {
        if !job.finished || job.held || job.steps.is_empty() {
            return;
        }
        let (me, id) = (self.clone(), id.to_owned());
        let checks = job.step("checks");
        if checks == StepState::Pending {
            tokio::spawn(async move { me.run_checks(&id).await });
            return;
        }
        let open = job.step("pr") == StepState::Pending;
        let merge = job.step("pr") == StepState::Passed && job.step("merge") == StepState::Pending;
        if !matches!(checks, StepState::Passed | StepState::Skipped)
            || !(open || merge)
            || !self.auto(&job.lead_id).await
        {
            return;
        }
        if open {
            tokio::spawn(async move { me.open_pr(&id).await });
        } else if checks == StepState::Passed {
            tokio::spawn(async move { me.merge(&id).await });
        } else {
            // Merging without a review is only allowed when checks really ran and passed:
            // skipped checks stop at the open pull request.
            tokio::spawn(async move {
                me.finish_step(
                    &id,
                    "merge",
                    StepState::Skipped,
                    "No check command ran, so this pull request was opened but not merged. Add a check command in Settings > Workers to allow automatic merging, or merge it yourself after a review.".into(),
                )
                .await;
            });
        }
    }

    /// Marks a step running if it was pending or failed. Returns whether the caller owns it.
    async fn claim(&self, id: &str, name: &str) -> bool {
        self.steps(id, |w| {
            if w.list.is_empty() {
                *w.list = fresh_steps();
            }
            let step = &mut w.list[step_index(name)];
            // A merge Noyce left alone is still the person's to make.
            let due = matches!(step.state, StepState::Pending | StepState::Failed)
                || (name == "merge" && step.state == StepState::Skipped);
            if due && w.finished {
                step.state = StepState::Running;
                step.detail = String::new();
                true
            } else {
                false
            }
        })
        .await
        .unwrap_or(false)
    }

    /// Says what a running step is at.
    async fn say(&self, id: &str, name: &str, detail: &str) {
        self.steps(id, |w| {
            if let Some(step) = w.list.get_mut(step_index(name))
                && step.state == StepState::Running
            {
                detail.clone_into(&mut step.detail);
            }
        })
        .await;
    }

    async fn finish_step(&self, id: &str, name: &str, state: StepState, detail: String) {
        self.steps(id, |w| {
            // A message from the main chat set it to work again meanwhile: this step is due anew.
            if !w.finished {
                return;
            }
            if let Some(step) = w.list.get_mut(step_index(name)) {
                step.state = state;
                step.detail = detail;
            }
        })
        .await;
        self.advance(id).await;
    }

    /// Re-runs the checks (and clears later steps that were not completed).
    pub(crate) async fn rerun_checks(&self, id: &str) -> Result<(), String> {
        let ok = self
            .steps(id, |w| {
                if !w.finished || merging(w.list) {
                    return false;
                }
                let [checks, pr, merge] = [0, 1, 2].map(|at| w.list.get(at).cloned());
                *w.list = fresh_steps();
                if let Some(checks) = checks.filter(|it| it.state == StepState::Running) {
                    w.list[0] = checks;
                }
                if let Some(pr) = pr.filter(|it| it.state == StepState::Passed) {
                    w.list[1] = pr;
                    w.list[2] = merge.unwrap_or_else(|| w.list[2].clone());
                }
                true
            })
            .await
            .unwrap_or(false);
        if !ok {
            return Err("Checks can only be re-run on a finished worker that is not merged. Reload the Workers list.".to_owned());
        }
        // Asked for, so it does not wait for a paused plan to go on.
        let (me, id) = (self.clone(), id.to_owned());
        tokio::spawn(async move { me.run_checks(&id).await });
        Ok(())
    }

    /// The worker whose step `name` was just claimed, and its worktree. Without one the step
    /// fails and says so.
    async fn claimed(&self, id: &str, name: &str) -> Option<(Job, WorktreeRecord)> {
        let job = self.job(id).await?;
        if let Some(worktree) = job.worktree.clone() {
            return Some((job, worktree));
        }
        self.finish_step(
            id,
            name,
            StepState::Failed,
            "Its worktree is gone, so there is nothing to work with. Start a new worker.".into(),
        )
        .await;
        None
    }

    /// Runs the project checks in the worker's worktree.
    pub(crate) async fn run_checks(&self, id: &str) {
        self.on_host(id, self.run_checks_here(id)).await;
    }

    async fn run_checks_here(&self, id: &str) {
        if !self.claim(id, "checks").await {
            return;
        }
        let Some((job, worktree)) = self.claimed(id, "checks").await else {
            return;
        };
        let configured = load_settings(&*self.db.lock().await).checks_command;
        let path = worktree.path;
        let command = if configured.trim().is_empty() {
            detect_checks(Path::new(&path)).await
        } else {
            Some(configured.trim().to_owned())
        };
        let Some(command) = command else {
            self.finish_step(
                id,
                "checks",
                StepState::Skipped,
                "No checks were run: no check command is set and none could be detected in this repository. Set one in Settings under Workers to check every worker automatically.".to_owned(),
            )
            .await;
            return;
        };
        // Checks on another machine do not slow this computer down.
        let turn = if crate::ssh_host::scoped().is_some() {
            None
        } else {
            if crate::turns::is_busy() {
                self.say(id, "checks", crate::turns::WAITS).await;
            }
            let place = crate::turns::place(&self.db, &job.session_id, &command).await;
            self.say(id, "checks", "").await;
            Some(place)
        };
        let started = std::time::Instant::now();
        let outcome = run_shell(&command, Path::new(&path)).await;
        drop(turn);
        let secs = started.elapsed().as_secs();
        match outcome {
            Ok((true, _)) => {
                self.finish_step(
                    id,
                    "checks",
                    StepState::Passed,
                    format!("`{command}` passed in {secs}s."),
                )
                .await;
            }
            Ok((false, output)) => {
                self.finish_step(
                    id,
                    "checks",
                    StepState::Failed,
                    format!(
                        "`{command}` failed. Why: the worker's changes do not pass the project checks. Recovery: open the worker's chat and ask it to fix them, then press Run checks again.\n{output}"
                    ),
                )
                .await;
            }
            Err(why) => {
                self.finish_step(
                    id,
                    "checks",
                    StepState::Failed,
                    format!(
                        "`{command}` could not run: {why} Check the command in Settings under Workers, then press Run checks again."
                    ),
                )
                .await;
            }
        }
    }

    /// Commits the worker's changes, pushes the branch and opens a pull request.
    pub(crate) async fn open_pr(&self, id: &str) {
        self.on_host(id, self.open_pr_here(id)).await;
    }

    async fn open_pr_here(&self, id: &str) {
        let precondition = self
            .job(id)
            .await
            .is_some_and(|w| matches!(w.step("checks"), StepState::Passed | StepState::Skipped));
        if !precondition || !self.claim(id, "pr").await {
            return;
        }
        let Some((worker, record)) = self.claimed(id, "pr").await else {
            return;
        };
        let report = match worker.report {
            Some(report) => report,
            None => read_report(&record).await.unwrap_or(worker.task),
        };
        let title = worker.title;
        let body = format!(
            "{report}\n\nStarted as a worker of {} in Noyce ({}).",
            worker.started_by, worker.agent_name
        );
        let result = async {
            wt::commit_all(&record).await.map_err(|e| e.to_string())?;
            if wt::commits_ahead(&record).await.map_err(|e| e.to_string())? == 0 {
                return Err("The worker made no changes, so there is nothing to open a pull request for. Retry the worker with a clearer task, or discard it.".to_owned());
            }
            wt::git_push(Path::new(&record.path))
                .await
                .map_err(|e| format!("The branch could not be pushed: {e} Fix the remote or sign-in, then press Open PR again."))?;
            // After a message from the main chat the pull request is there already.
            if worker.pr_url.is_some() {
                return Ok(None);
            }
            self.forge
                .create_pr(
                    Path::new(&record.path),
                    &record.branch,
                    &CreatePrRequest {
                        title,
                        body,
                        base_branch: record.base_branch.clone(),
                        draft: false,
                    },
                )
                .await
                .map(Some)
                .map_err(|e| e.message)
        }
        .await;
        match result {
            Ok(None) => {
                self.finish_step(
                    id,
                    "pr",
                    StepState::Passed,
                    "Pushed the new commits to the open pull request.".to_owned(),
                )
                .await;
            }
            Ok(Some(created)) => {
                let url = created.url.clone();
                self.steps(id, |w| {
                    *w.pr_url = Some(created.url);
                    *w.pr_number = created.number;
                })
                .await;
                self.finish_step(id, "pr", StepState::Passed, format!("Opened {url}."))
                    .await;
            }
            Err(why) => self.finish_step(id, "pr", StepState::Failed, why).await,
        }
    }

    /// Merges the worker's pull request. Only runs on a click or with auto-merge on for the lead.
    pub(crate) async fn merge(&self, id: &str) {
        self.on_host(id, self.merge_here(id)).await;
    }

    async fn merge_here(&self, id: &str) {
        let ready = self
            .job(id)
            .await
            .is_some_and(|w| w.step("pr") == StepState::Passed && w.pr_number.is_some());
        if !ready || !self.claim(id, "merge").await {
            return;
        }
        let Some((worker, worktree)) = self.claimed(id, "merge").await else {
            return;
        };
        let number = worker.pr_number.unwrap_or_default();
        match self.forge.merge_pr(Path::new(&worktree.path), number).await {
            Ok(()) => {
                // Archive the worker chat instead of deleting it so conversation history stays intact (invariant #1).
                if let Err(error) = self.db.lock().await.archive_chat(&worker.session_id, true) {
                    tracing::debug!(
                        worker = id,
                        session = %worker.session_id,
                        %error,
                        "could not archive merged worker chat"
                    );
                }
                let cleanup_note =
                    match wt::cleanup_worker_worktree(&self.host.worktrees_root(), &worktree, true)
                        .await
                    {
                        Ok(outcome) => outcome.warning,
                        Err(error) => Some(error.to_string()),
                    };
                self.steps(id, |w| *w.merged = true).await;
                let mut detail = format!(
                    "Merged pull request #{number} into {}.",
                    worktree.base_branch
                );
                if let Some(warning) = cleanup_note {
                    detail.push(' ');
                    detail.push_str(&warning);
                }
                self.finish_step(id, "merge", StepState::Passed, detail)
                    .await;
            }
            Err(error) => {
                self.finish_step(id, "merge", StepState::Failed, error.message)
                    .await;
            }
        }
    }

    /// Starts the step the user clicked, validating the order.
    pub(crate) async fn click(&self, id: &str, step: &str) -> Result<(), String> {
        let worker = self
            .job(id)
            .await
            .ok_or_else(|| "That worker no longer exists. Reload the Workers list.".to_owned())?;
        if !worker.finished {
            return Err(
                "The worker has not finished yet. Wait for it to report, then try again."
                    .to_owned(),
            );
        }
        let me = self.clone();
        let id = id.to_owned();
        match step {
            "pr" => {
                if !matches!(
                    worker.step("checks"),
                    StepState::Passed | StepState::Skipped
                ) {
                    return Err("Open the pull request after the checks pass. Run the checks first, or fix what failed.".to_owned());
                }
                tokio::spawn(async move { me.open_pr(&id).await });
            }
            "merge" => {
                if worker.step("pr") != StepState::Passed {
                    return Err(
                        "Merge after the pull request is open. Open the pull request first."
                            .to_owned(),
                    );
                }
                tokio::spawn(async move { me.merge(&id).await });
            }
            _ => return Err("Unknown pipeline step.".to_owned()),
        }
        Ok(())
    }
}

/// Said to an agent that asks for a step the person has not left to Noyce.
const PERSONS_STEP: &str = "Opening and merging the pull request is the person's step, because they have not turned on automatic merging for this chat. Tell them the work is ready: they can do both in the Workers pane. You can still run the checks.";

/// The chat that started the worker `id` of either kind (see [`plan_key`]), when there is one.
pub(crate) fn lead_of_worker(db: &Database, plan: Option<&str>, id: &str) -> Option<String> {
    let lead = match plan.map(|plan| (plan, id)).or(id.split_once(':')) {
        Some((plan, _)) => crate::orchestration::lead_of_plan(db, plan)?,
        None => load_all(db).into_iter().find(|w| w.id == id)?.lead_id,
    };
    (!lead.trim().is_empty()).then_some(lead)
}

/// Whether the person lets the finished workers of the chat `lead` go all the way to the merge.
fn merges_alone(db: &Database, settings: &Settings, lead: &str) -> bool {
    settings
        .auto_merge_leads
        .iter()
        .any(|it| crate::lead::same_chat(db, it, lead))
}

/// `workers_step`: the next step of a finished worker, named by `id`, or by `worker_id` and the
/// `plan_id` it belongs to. A request that carries `lead_id` comes from that chat's agent: it
/// reaches only its own workers, and only what the person left to Noyce.
async fn take_step(db: &Arc<Mutex<Database>>, request: &Value) -> Result<(), String> {
    use crate::lead::field;
    let supervisor = Supervisor::live(db);
    let step = field(request, "step").unwrap_or_default();
    let mut plan = field(request, "plan_id").map(str::to_owned);
    let mut id = field(request, "id")
        .or(field(request, "worker_id"))
        .ok_or("Name the worker (worker_id).")?
        .to_owned();
    if let Some(lead) = request["lead_id"].as_str() {
        let worker = crate::lead::mine(&*db.lock().await, lead.trim(), plan.as_deref(), Some(&id))?
            .remove(0);
        if step != "checks" && !supervisor.auto(lead.trim()).await {
            return Err(PERSONS_STEP.to_owned());
        }
        (plan, id) = (worker.plan_id, worker.id);
    }
    if let Some(plan) = plan {
        id = plan_key(&plan, &id);
    }
    match step {
        "checks" => supervisor.rerun_checks(&id).await,
        step => supervisor.click(&id, step).await,
    }
}

enum Outcome {
    Finished,
    Failed(String),
    Stopped,
    /// Its agent closed with Noyce or the computer, not with its work.
    Lost,
    Stalled,
    Running,
    Unchanged,
}

async fn write_task_file(worktree: &WorktreeRecord, task: &str) -> std::io::Result<()> {
    write_task_text(worktree, task_file(task, worktree)).await
}

/// Writes `content` as the worker's task file, on the host when the lead chat is remote.
pub(crate) async fn write_task_text(
    worktree: &WorktreeRecord,
    content: String,
) -> std::io::Result<()> {
    if let Some(written) =
        crate::ssh_host::scoped_write_task(&worktree.cwd, TASK_FILE, content.clone()).await
    {
        return written;
    }
    let root = Path::new(&worktree.cwd);
    crate::project_dir::migrate(root);
    let file = root.join(TASK_FILE);
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(file, content)?;
    if let Some(script) = crate::turns::wsl_script(&worktree.cwd) {
        std::fs::write(root.join(crate::turns::SCRIPT_FILE), script)?;
    }
    // Keeps the task and report out of the branch the pull request is made from.
    let _ = crate::git_exclude::ensure_noyce_excluded(root);
    Ok(())
}

/// The agent's display name: a saved CLI profile's own name, or the built-in agent's.
pub(crate) fn agent_label(db: &Database, agent: &str) -> String {
    // An id can name the environment it runs in; the label says which, so two installs of one
    // agent never read as the same thing in a list.
    let (agent, origin) = split_environment(agent);
    if let Some(distro) = origin.strip_prefix("wsl:") {
        return format!(
            "{} ({})",
            agent_label(db, agent),
            noyce_core::wsl::distro_label(distro)
        );
    }
    if let Some(profile) = agent.strip_prefix("generic-cli:")
        && let Ok(rows) = db.generic_cli_profiles()
        && let Some(row) = rows.iter().find(|r| r["id"].as_str() == Some(profile))
    {
        let name = row["name"].as_str().unwrap_or(profile);
        return name.to_owned();
    }
    noyce_core::capabilities::display_name(agent).map_or_else(|| agent.to_owned(), str::to_owned)
}

async fn detect_checks(worktree: &Path) -> Option<String> {
    if let Ok(raw) = crate::ssh_host::read_file(&worktree.join("package.json")).await
        && serde_json::from_slice::<Value>(&raw)
            .ok()
            .is_some_and(|v| v["scripts"]["test"].is_string())
    {
        return Some("npm test".to_owned());
    }
    crate::ssh_host::path_exists(&worktree.join("Cargo.toml"))
        .await
        .then(|| "cargo test".to_owned())
}

/// Runs a shell command line in `dir`; returns whether it passed and its last output lines.
async fn run_shell(command: &str, dir: &Path) -> Result<(bool, String), String> {
    // A worker on an SSH target runs its checks there.
    if let Some(ran) = crate::ssh_host::scoped_shell(command, dir, CHECK_TIMEOUT).await {
        let (passed, stdout, stderr) = ran?;
        return Ok((passed, shell_tail(&stdout, stderr.as_bytes())));
    }
    let mut cmd = if cfg!(windows) {
        let mut c = tokio::process::Command::new("cmd");
        c.args(["/C", command]);
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(dir)
        .env(crate::turns::INSIDE, "1")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let output = tokio::time::timeout(CHECK_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "it ran longer than 30 minutes and was cancelled.".to_owned())?
        .map_err(|e| e.to_string())?;
    Ok((
        output.status.success(),
        shell_tail(&output.stdout, &output.stderr),
    ))
}

/// The last 20 non-empty lines of a command's output, redacted.
fn shell_tail(stdout: &[u8], stderr: &[u8]) -> String {
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let keep = lines.len().saturating_sub(20);
    noyce_core::redact::redact_chat_content(&lines[keep..].join("\n"))
}

// ---- background loop and commands -------------------------------------------------------------

/// A step that ran when Noyce closed is due again.
pub(crate) fn interrupted(steps: &mut [Step]) {
    for step in steps {
        if step.state == StepState::Running {
            step.state = StepState::Pending;
        }
    }
}

/// Watches live workers every two seconds for the life of the daemon.
pub(crate) fn spawn(db: Arc<Mutex<Database>>) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let supervisor = Supervisor::live(&db);
        // A restart interrupts any step that was running; make it due again.
        let cut_off: Vec<String> = {
            let _store = STORE.lock().await;
            let guard = db.lock().await;
            let mut all = load_all(&guard);
            for worker in &mut all {
                interrupted(&mut worker.steps);
                // Or it came between a message from the main chat and the note that it arrived.
                if let Some(next) = &worker.next
                    && guard
                        .get_scheduled_message(&worker.session_id, &next.message)
                        .ok()
                        .flatten()
                        .is_some_and(|it| {
                            matches!(it.status.as_str(), "delivered" | "delivering" | "uncertain")
                        })
                {
                    take_message(worker);
                }
                // Nothing is handing over its first task any more.
                if let Some(pause) = &mut worker.pause {
                    pause.unsent = false;
                }
            }
            save_all(&guard, &all);
            all.into_iter()
                .filter(|w| w.state == WorkerState::Starting)
                .map(|w| w.id)
                .collect()
        };
        // It also cuts off first messages still being sent: finish or fail each one.
        for id in cut_off {
            let supervisor = supervisor.clone();
            tokio::spawn(async move { supervisor.resume_task(&id).await });
        }
        let mut ticker = tokio::time::interval(Duration::from_secs(2));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            supervisor.tick().await;
            let ids: Vec<String> = load_all(&*db.lock().await)
                .into_iter()
                .filter(|w| w.state == WorkerState::Finished)
                .map(|w| w.id)
                .collect();
            for id in ids {
                supervisor.advance(&id).await;
            }
        }
    })
}

pub(crate) fn worker_json(worker: &Worker) -> Value {
    worker_json_with_attention(worker, None)
}

fn worker_json_with_attention(worker: &Worker, attention: Option<&WorkerAttention>) -> Value {
    let mut value = serde_json::to_value(worker).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        for inner in ["digest", "seen_busy", "waiting", "told", "next", "base"] {
            object.remove(inner);
        }
        object.insert(
            "worktree_path".into(),
            json!(noyce_platform::workspaces::display_path(Path::new(
                &worker.worktree.path
            ))),
        );
        object.insert("branch".into(), json!(worker.worktree.branch));
        object.insert("base_branch".into(), json!(worker.worktree.base_branch));
        object.remove("worktree");
        let default_attention = if worker.state == WorkerState::Stalled {
            WorkerAttention::of("stalled", "Stalled with no recent output")
        } else {
            WorkerAttention::none()
        };
        let att = attention.unwrap_or(&default_attention);
        object.insert("needs_user".into(), json!(att.needs_user));
        if let Some(kind) = &att.kind {
            object.insert("needs_user_kind".into(), json!(kind));
        }
        if let Some(reason) = &att.reason {
            object.insert("needs_user_reason".into(), json!(reason));
        }
    }
    value
}

fn worker_summary_json(workers: &[Worker], attentions: &[WorkerAttention]) -> Value {
    let active = workers.iter().filter(|w| w.state.active()).count();
    let stalled = workers
        .iter()
        .filter(|w| w.state == WorkerState::Stalled)
        .count();
    let needs_user = attentions.iter().filter(|a| a.needs_user).count();
    let finished = workers
        .iter()
        .filter(|w| w.state == WorkerState::Finished)
        .count();
    let failed = workers
        .iter()
        .filter(|w| w.state == WorkerState::Failed)
        .count();
    json!({
        "active": active,
        "needs_user": needs_user,
        "stalled": stalled,
        "paused": workers.iter().filter(|w| w.state == WorkerState::Paused).count(),
        "finished": finished,
        "failed": failed,
        "total": workers.len(),
    })
}

fn error(message: &str) -> Value {
    json!({"type": "error", "message": message})
}

fn start_reply(result: Result<Worker, StartError>, kind: &str) -> Value {
    match result {
        Ok(worker) => json!({"type": kind, "ok": true, "worker": worker_json(&worker)}),
        Err(StartError::Refused {
            message,
            alternatives,
        }) => {
            json!({"type": kind, "ok": false, "refused": {"message": message, "alternatives": alternatives}})
        }
        Err(StartError::Invalid(message) | StartError::Failed(message)) => error(&message),
    }
}

/// Each of Noyce's agents, whether it is on this computer, and the running WSL distros that have
/// it. Blocking: the distro scans run a login shell each, so this runs before any database read.
type Installs = Vec<(noyce_core::AgentId, bool, Vec<String>)>;

fn agent_installs() -> Installs {
    [
        noyce_core::AgentId::ClaudeCode,
        noyce_core::AgentId::Codex,
        noyce_core::AgentId::Antigravity,
        noyce_core::AgentId::OpenCode,
    ]
    .into_iter()
    .map(|agent| {
        let (host_binary, wsl_binary) = match agent.as_str() {
            "claude-code" => ("claude", "claude"),
            "antigravity" => ("antigravity", "agy"),
            id => (id, id),
        };
        (
            agent,
            noyce_platform::executables::executable_available(host_binary),
            noyce_platform::wsl::distros_with_cli(wsl_binary),
        )
    })
    .collect()
}

async fn agent_installs_now() -> Installs {
    tokio::task::spawn_blocking(agent_installs)
        .await
        .unwrap_or_default()
}

/// Agents a worker can run: Noyce's agents and the saved CLI profiles, each with its limit
/// reading and stop threshold so the picker can show why one is unavailable.
fn agent_choices(db: &Database, installs: &Installs) -> Vec<Value> {
    let settings = load_settings(db);
    let snapshots = db.get_latest_quota_snapshots().unwrap_or_default();
    let now = Utc::now();
    let mut choices = Vec::new();
    // Each environment is offered on its own: the same agent installed on Windows and inside a
    // distro is two installs, with their own sign-in, their own limits and their own view of the
    // filesystem, and picking between them is the point.
    let mut push = |id: String, name: String, installed: bool, origin: &str| {
        let provider = provider_for(&id);
        let scoped = noyce_core::quota::prefer_origin(&snapshots, origin);
        let used = tightest(&scoped, &provider, now).map(|(used, _, _)| used);
        let stop = settings.stop_for(&provider);
        choices.push(json!({
            "id": id, "name": name, "installed": installed, "provider": provider,
            "origin": origin,
            "used_pct": used, "stop_pct": stop,
            "blocked": used.is_some_and(|u| u >= stop),
        }));
    };
    for (agent, on_host, distros) in installs {
        let id = agent.as_str();
        let label = agent_label(db, id);
        // Name the host explicitly once a distro also offers this agent, so the two are told
        // apart in the picker instead of one standing for both.
        let host_name = if distros.is_empty() {
            label.clone()
        } else {
            format!("{label} (Windows)")
        };
        push(id.to_owned(), host_name, *on_host, "");
        for distro in distros {
            push(
                format!("{id}@wsl:{distro}"),
                format!("{label} ({})", noyce_core::wsl::distro_label(distro)),
                true,
                &format!("wsl:{distro}"),
            );
        }
    }
    for row in db.generic_cli_profiles().unwrap_or_default() {
        if let Some(id) = row["id"].as_str() {
            let name = row["name"].as_str().unwrap_or(id).to_owned();
            push(format!("generic-cli:{id}"), name, true, "");
        }
    }
    choices
}

/// Handles `workers_*` commands (local and paired Remote).
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let text = |key: &str| {
        request
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
    };
    match kind {
        "workers_list" => {
            let supervisor = Supervisor::live(db);
            let lead = text("lead_id").to_owned();
            if lead.is_empty() {
                return error("Open a lead chat to see its workers.");
            }
            let workers = supervisor.list(&lead).await;
            let lead_for_read = lead.clone();
            let workers_for_read = workers.clone();
            let pending = crate::approvals::global().pending();
            let installs = agent_installs_now().await;
            let Some((agents, auto_merge, attentions, messages)) =
                crate::reads::read(db, move |guard| {
                    let settings = load_settings(guard);
                    let attentions = workers_for_read
                        .iter()
                        .map(|w| {
                            let tail = if w.last_line.is_empty() {
                                Vec::new()
                            } else {
                                vec![w.last_line.clone()]
                            };
                            derive_attention(
                                w.state.active(),
                                w.state == WorkerState::Stalled,
                                lookup_session_state(guard, &w.session_id),
                                pending_request_kind(guard, &pending, &w.session_id),
                                None,
                                &tail,
                                &w.agent,
                            )
                        })
                        .collect::<Vec<_>>();
                    (
                        agent_choices(guard, &installs),
                        merges_alone(guard, &settings, &lead_for_read),
                        attentions,
                        crate::lead::last_messages(
                            guard,
                            &workers_for_read
                                .iter()
                                .map(|w| w.session_id.as_str())
                                .collect::<Vec<_>>(),
                        ),
                    )
                })
                .await
            else {
                return error("Could not read workers right now. Try again.");
            };
            let worker_values = workers
                .iter()
                .zip(attentions.iter())
                .map(|(w, a)| {
                    let mut value = worker_json_with_attention(w, Some(a));
                    value["last_message"] = json!(messages.get(&w.session_id));
                    value
                })
                .collect::<Vec<_>>();
            let summary = worker_summary_json(&workers, &attentions);
            json!({
                "type": "workers_list",
                "workers": worker_values,
                "agents": agents,
                "auto_merge": auto_merge,
                "summary": summary,
            })
        }
        "workers_start" => {
            let lead = text("lead_id").to_owned();
            let model = request
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned);
            // A lead chat on an SSH target starts its workers on that host.
            let start = async {
                let repo = crate::workspace_files::session_workspace(db, &lead)
                    .await
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let supervisor = Supervisor::live(db);
                supervisor
                    .start(StartRequest {
                        lead_id: lead.clone(),
                        agent: text("agent").to_owned(),
                        model,
                        task: text("task").to_owned(),
                        repo_path: repo,
                    })
                    .await
            };
            start_reply(
                crate::ssh_host::scoped_session(db, &lead, start).await,
                "workers_start",
            )
        }
        "workers_retry" => {
            let supervisor = Supervisor::live(db);
            let lead = supervisor
                .get(text("id"))
                .await
                .map(|w| w.lead_id)
                .unwrap_or_default();
            start_reply(
                crate::ssh_host::scoped_session(db, &lead, supervisor.retry(text("id"))).await,
                "workers_retry",
            )
        }
        "workers_message" | "workers_read" | "workers_pause" | "workers_resume" => {
            crate::lead::command(db, request).await
        }
        "workers_stop" if request.get("lead_id").is_some() => {
            crate::lead::command(db, request).await
        }
        "workers_stop" => match Supervisor::live(db).stop(text("id")).await {
            Ok(worker) => {
                json!({"type": "workers_stop", "ok": true, "worker": worker_json(&worker)})
            }
            Err(why) => error(&why),
        },
        "workers_discard" => {
            let force = request
                .get("force")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match Supervisor::live(db).discard(text("id"), force).await {
                Ok(reply) => reply,
                Err(why) => error(&why),
            }
        }
        "workers_step" => match take_step(db, request).await {
            Ok(()) => json!({"type": "workers_step", "ok": true}),
            Err(why) => error(&why),
        },
        "workers_auto_merge" => {
            let lead = text("lead_id").to_owned();
            let on = request
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let _store = STORE.lock().await;
            let guard = db.lock().await;
            let mut settings = load_settings(&guard);
            settings
                .auto_merge_leads
                .retain(|it| it != &lead && !crate::lead::same_chat(&guard, it, &lead));
            if on && !lead.is_empty() {
                settings.auto_merge_leads.push(lead);
            }
            match save_settings(&guard, &settings) {
                Ok(()) => json!({"type": "workers_auto_merge", "ok": true, "enabled": on}),
                Err(why) => error(&why),
            }
        }
        "workers_settings" => {
            let installs = agent_installs_now().await;
            let Some((settings, agents)) = crate::reads::read(db, move |guard| {
                (load_settings(guard), agent_choices(guard, &installs))
            })
            .await
            else {
                return error("Could not read worker settings right now. Try again.");
            };
            json!({"type": "workers_settings", "settings": settings, "agents": agents})
        }
        "workers_settings_save" => {
            let Some(raw) = request.get("settings") else {
                return error("No settings were sent. Reload Settings and try again.");
            };
            let Ok(mut settings) = serde_json::from_value::<Settings>(raw.clone()) else {
                return error(
                    "The worker settings were not understood. Reload Settings and try again.",
                );
            };
            let valid_pct = |p: f64| p.is_finite() && (1.0..=100.0).contains(&p);
            if !valid_pct(settings.default_stop_pct)
                || !settings.stop_pct.values().all(|p| valid_pct(*p))
            {
                return error(
                    "A stop threshold must be between 1 and 100 percent. Enter a number in that range and save again.",
                );
            }
            if !(1.0..=1440.0).contains(&settings.stall_minutes) {
                return error(
                    "The stall time must be between 1 and 1440 minutes. Enter a number in that range and save again.",
                );
            }
            settings.checks_command = settings.checks_command.trim().to_owned();
            if settings.checks_command.chars().count() > 500
                || settings.checks_command.contains('\0')
            {
                return error(
                    "The check command is too long or invalid. Use a single command line under 500 characters.",
                );
            }
            let _store = STORE.lock().await;
            let guard = db.lock().await;
            // Per-lead auto-merge is edited from the lead chat, never from this form.
            settings.auto_merge_leads = load_settings(&guard).auto_merge_leads;
            match save_settings(&guard, &settings) {
                Ok(()) => {
                    json!({"type": "workers_settings_save", "ok": true, "settings": settings})
                }
                Err(why) => error(&why),
            }
        }
        "workers_of" => {
            let session = text("session_id");
            let guard = db.lock().await;
            let root = guard
                .conversation_id(session)
                .unwrap_or_else(|_| session.to_owned());
            let found = load_all(&guard)
                .into_iter()
                .find(|w| w.session_id == session || w.session_id == root);
            match found {
                Some(w) => json!({"type": "workers_of", "worker_of": {
                    "lead_id": w.lead_id, "worker_id": w.id, "state": w.state}}),
                None => json!({"type": "workers_of", "worker_of": null}),
            }
        }
        _ => error("Unsupported worker command."),
    }
}

#[cfg(test)]
#[path = "workers_tests.rs"]
pub(crate) mod tests;
