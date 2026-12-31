//! Change notices. Every successful change to Noyce data (a chat deleted, a project archived,
//! a task saved) is announced once, here, to every open view: the desktop windows through
//! `GET /api/v1/changes` and paired phones and browsers through their encrypted Remote link.
//! Views reload what they show when a notice names their data, so nothing waits for a timer
//! or an app restart. A notice says what kind of data changed, never the data itself.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::{
    body::{Body, Bytes},
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::api::AppState;

/// Chats: the sidebar, Home, search, Overview, Activity and the agent graph read these.
pub(crate) const CHATS: &[&str] = &["chats", "activity"];
const DELETED_CHAT: &[&str] = &["chats", "activity", "graph"];
const WORKTREES: &[&str] = &["chats", "worktrees", "activity", "git"];
const PROJECTS: &[&str] = &["projects", "chats"];
pub(crate) const APPROVALS: &[&str] = &["approvals", "activity", "chats"];
const ACTIVITY: &[&str] = &["activity"];
const SETTINGS: &[&str] = &["settings"];
const MCP: &[&str] = &["settings", "mcp"];
pub(crate) const DEVICES: &[&str] = &["devices"];
const BOTS: &[&str] = &["bots", "automations"];
const AUTOMATIONS: &[&str] = &["automations"];
const PLUGINS: &[&str] = &["plugins", "settings"];
const SSH: &[&str] = &["ssh", "settings"];
const SSH_CHATS: &[&str] = &["ssh", "chats", "activity"];
const PROFILES: &[&str] = &["profiles", "settings"];
const CLOUD: &[&str] = &["cloud", "settings"];
const WORKERS: &[&str] = &["workers", "orchestration", "chats"];
const TASKS: &[&str] = &["tasks", "chats", "worktrees"];
const GIT: &[&str] = &["git"];
const JAKE: &[&str] = &["jake"];
const NOTHING: &[&str] = &[];

/// One announced change.
#[derive(Clone, Debug)]
pub(crate) struct Change {
    /// Rises by one for every change since the daemon started.
    pub revision: u64,
    /// What kind of data changed, such as `chats` or `settings`.
    pub topics: Vec<&'static str>,
    /// Chats deleted by this change, so open panes can say so instead of waiting for a list.
    pub deleted: Vec<String>,
    /// Chats with new messages (topic `messages`), so only their open panes reload.
    pub chats: Vec<String>,
}

impl Change {
    /// The notice as views receive it.
    pub(crate) fn notice(&self) -> Value {
        let mut notice = json!({
            "type": "changed",
            "revision": self.revision,
            "cursor": cursor_for(self.revision),
            "topics": self.topics,
            "deleted": self.deleted,
        });
        if !self.chats.is_empty() {
            notice["chats"] = json!(self.chats);
        }
        notice
    }
}

const CHANGE_LOG_CAP: usize = 500;

#[derive(Default)]
struct ChangeLog {
    evicted_before_rev: u64,
    full_list_rev: u64,
    deleted: VecDeque<(u64, String)>,
    message_chats: VecDeque<(u64, String, Option<u64>)>,
}

static BOOT_ID: LazyLock<u64> = LazyLock::new(|| {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis(),
    )
    .unwrap_or(1)
});
static REVISION: AtomicU64 = AtomicU64::new(0);
static BUS: LazyLock<broadcast::Sender<Change>> = LazyLock::new(|| broadcast::channel(256).0);
static CHANGE_LOG: LazyLock<Mutex<ChangeLog>> = LazyLock::new(|| Mutex::new(ChangeLog::default()));

/// Current monotonic revision number for this daemon process.
pub(crate) fn current_revision() -> u64 {
    REVISION.load(Ordering::Acquire)
}

/// Formats a process-scoped cursor string for `revision`.
pub(crate) fn cursor_for(revision: u64) -> String {
    format!("{}:{revision}", *BOOT_ID)
}

/// Current process-scoped cursor string.
pub(crate) fn current_cursor() -> String {
    cursor_for(current_revision())
}

/// Parses a cursor string; returns `None` if malformed or from an earlier daemon run.
pub(crate) fn parse_cursor(raw: &str) -> Option<u64> {
    let (boot, rev) = raw.split_once(':')?;
    if boot.parse::<u64>().ok()? != *BOOT_ID {
        return None;
    }
    rev.parse::<u64>().ok()
}

/// Returns `(changed_chat_ids, deleted_ids)` since `since` when a delta is safe, or `None` for a full read.
pub(crate) fn sessions_delta_since(since: &str) -> Option<(Vec<String>, Vec<String>)> {
    let since_rev = parse_cursor(since)?;
    let log = CHANGE_LOG.lock().ok()?;
    if since_rev < log.evicted_before_rev || log.full_list_rev > since_rev {
        return None;
    }
    let mut changed = Vec::new();
    for (rev, id, _) in &log.message_chats {
        // "*" names every chat (a burst too big to list): only the whole list is up to date.
        if *rev > since_rev && id == "*" {
            return None;
        }
        if *rev > since_rev && !changed.contains(id) {
            changed.push(id.clone());
        }
    }
    let mut deleted = Vec::new();
    for (rev, id) in &log.deleted {
        if *rev > since_rev && !deleted.contains(id) {
            deleted.push(id.clone());
        }
    }
    Some((changed, deleted))
}

/// Returns `true` when no older turn (`< after_turn`) was edited for `chat_id` since `since_rev`
/// and the log has not evicted entries since `since_rev`.
pub(crate) fn chat_allows_delta(chat_id: &str, since_rev: u64, after_turn: u64) -> bool {
    let Ok(log) = CHANGE_LOG.lock() else {
        return false;
    };
    if since_rev < log.evicted_before_rev {
        return false;
    }
    for (rev, id, min_turn) in &log.message_chats {
        if *rev <= since_rev {
            continue;
        }
        if id == "*" || (id == chat_id && min_turn.is_some_and(|t| t < after_turn)) {
            return false;
        }
    }
    true
}

fn push_capped<T>(queue: &mut VecDeque<(u64, T)>, evicted_before: &mut u64, rev: u64, item: T) {
    queue.push_back((rev, item));
    while queue.len() > CHANGE_LOG_CAP {
        if let Some((old_rev, _)) = queue.pop_front() {
            *evicted_before = (*evicted_before).max(old_rev);
        }
    }
}

fn push_capped_msg(
    queue: &mut VecDeque<(u64, String, Option<u64>)>,
    evicted_before: &mut u64,
    rev: u64,
    id: String,
    min_turn: Option<u64>,
) {
    queue.push_back((rev, id, min_turn));
    while queue.len() > CHANGE_LOG_CAP {
        if let Some((old_rev, _, _)) = queue.pop_front() {
            *evicted_before = (*evicted_before).max(old_rev);
        }
    }
}

/// Announces that agents wrote new messages to `chats` (ingested from their logs).
pub(crate) fn notify_messages(chats: Vec<String>) {
    notify_messages_turns(chats.into_iter().map(|id| (id, None)).collect());
}

/// Announces new messages with optional earliest edited `turn_index` per chat.
pub(crate) fn notify_messages_turns(chats: Vec<(String, Option<u64>)>) {
    if chats.is_empty() {
        return;
    }
    let revision = {
        let mut log = CHANGE_LOG
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let revision = REVISION.fetch_add(1, Ordering::AcqRel) + 1;
        let mut evicted = log.evicted_before_rev;
        for (id, min_turn) in &chats {
            push_capped_msg(
                &mut log.message_chats,
                &mut evicted,
                revision,
                id.clone(),
                *min_turn,
            );
        }
        log.evicted_before_rev = evicted;
        revision
    };
    let _ = BUS.send(Change {
        revision,
        topics: vec!["messages"],
        deleted: Vec::new(),
        chats: chats.into_iter().map(|(id, _)| id).collect(),
    });
}

/// Announces a change to every open view. Nothing is sent when `topics` is empty.
pub(crate) fn notify(topics: &[&'static str], deleted: Vec<String>) {
    if topics.is_empty() {
        return;
    }
    let revision = {
        let mut log = CHANGE_LOG
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let revision = REVISION.fetch_add(1, Ordering::AcqRel) + 1;
        let mut evicted = log.evicted_before_rev;
        for id in &deleted {
            push_capped(&mut log.deleted, &mut evicted, revision, id.clone());
        }
        log.evicted_before_rev = evicted;
        let list_topic = topics.iter().any(|t| {
            matches!(
                *t,
                "chats" | "projects" | "worktrees" | "workers" | "tasks" | "ssh" | "*"
            )
        });
        #[cfg(test)]
        let list_topic = list_topic && tests::counts_here();
        if list_topic {
            log.full_list_rev = log.full_list_rev.max(revision);
        }
        revision
    };
    let _ = BUS.send(Change {
        revision,
        topics: topics.to_vec(),
        deleted,
        chats: Vec::new(),
    });
}

/// Receives every change announced from now on.
pub(crate) fn subscribe() -> broadcast::Receiver<Change> {
    BUS.subscribe()
}

/// How long a burst of changes is gathered before one notice goes to a phone.
pub(crate) const NOTICE_DEBOUNCE: Duration = Duration::from_millis(250);

/// Gathers the changes of one burst into a single notice for a Remote link: topics, deleted chats
/// and changed chat ids are merged, so a burst costs the phone one refetch, not one per change.
/// A missed broadcast (lagged receiver) turns into one reload-everything notice, not a storm.
#[derive(Default)]
pub(crate) struct NoticeBatcher {
    due: Option<tokio::time::Instant>,
    revision: u64,
    topics: std::collections::BTreeSet<&'static str>,
    deleted: std::collections::BTreeSet<String>,
    chats: std::collections::BTreeSet<String>,
    reload_all: bool,
}

impl NoticeBatcher {
    pub(crate) fn push(&mut self, change: Change, now: tokio::time::Instant) {
        // Only a desktop window has a browser pane: phones need not hear of every action in it.
        if change.topics == ["browser"] {
            return;
        }
        self.due.get_or_insert(now + NOTICE_DEBOUNCE);
        self.revision = self.revision.max(change.revision);
        self.topics.extend(change.topics);
        self.deleted.extend(change.deleted);
        self.chats.extend(change.chats);
    }

    pub(crate) fn lagged(&mut self, now: tokio::time::Instant) {
        self.due.get_or_insert(now + NOTICE_DEBOUNCE);
        self.reload_all = true;
    }

    /// When the pending notice may go out, or `None` when nothing waits.
    pub(crate) fn due(&self) -> Option<tokio::time::Instant> {
        self.due
    }

    /// The merged notice, leaving the batcher empty.
    pub(crate) fn take(&mut self) -> Option<Value> {
        self.due.take()?;
        let this = std::mem::take(self);
        let rev = if this.reload_all {
            this.revision.max(REVISION.load(Ordering::Acquire))
        } else {
            this.revision
        };
        let mut notice = json!({
            "type": "changed",
            "revision": rev,
            "cursor": cursor_for(rev),
            "topics": if this.reload_all { vec!["*"] } else { this.topics.into_iter().collect() },
            "deleted": this.deleted,
        });
        if !this.chats.is_empty() {
            notice["chats"] = json!(this.chats);
        }
        Some(notice)
    }
}

/// The notice sent when a view missed changes (it fell behind): reload everything.
pub(crate) fn reload_all_notice() -> Value {
    let rev = REVISION.load(Ordering::Acquire);
    json!({
        "type": "changed",
        "revision": rev,
        "cursor": cursor_for(rev),
        "topics": ["*"],
        "deleted": [],
    })
}

/// What a command changes, for commands whose kind alone does not say (one kind both reads and
/// writes, such as `quick_actions`).
pub(crate) fn request_topics(kind: &str, request: &Value) -> &'static [&'static str] {
    match kind {
        "quick_actions" if request.get("action").and_then(Value::as_str) == Some("set") => SETTINGS,
        // Home's setup list reads them.
        "notification_settings" if request.get("settings").is_none() => NOTHING,
        "jake"
            if !matches!(
                request.get("op").and_then(Value::as_str),
                None | Some("state" | "thread" | "search" | "projects" | "step_chat")
            ) =>
        {
            JAKE
        }
        _ => command_topics(kind),
    }
}

/// What a command of the shared protocol (desktop console and Remote) changes when it
/// succeeds. Reads change nothing.
pub(crate) fn command_topics(kind: &str) -> &'static [&'static str] {
    match kind {
        "chat_presentation" => DELETED_CHAT,
        "launch"
        | "prompt"
        | "switch"
        | "resume_session"
        | "reopen_chats"
        | "reopen_dismiss"
        | "resume"
        | "interrupt"
        | "end_approval_session"
        | "continue_here"
        | "chat_effort"
        | "chat_compact"
        | "spending_limit_resume"
        | "restart_agent"
        | "send_now"
        | "send_all"
        | "schedule"
        | "cancel_schedule"
        | "requeue_message"
        | "dismiss_message"
        | "update_schedule"
        | "resume_on_reset"
        | "side_chat_link"
        | "chat_state_mark"
        | "go_back"
        | "go_back_undo"
        | "chat_queue_add"
        | "chat_queue_update"
        | "chat_queue_delete" => CHATS,
        "approval" => APPROVALS,
        "trust_folder" | "set_project_trust" => PROJECTS,
        "activity_dismiss" | "activity_undo" => ACTIVITY,
        "running"
        | "remote_toggle_get"
        | "worktree_status"
        | "worktree_ports"
        | "worktree_setup_status" => NOTHING,
        "remote_toggle_set" => DEVICES,
        "set_chat_remote" => CHATS,
        kind if kind.starts_with("worktree_") => WORKTREES,
        "task_start_worktree" => TASKS,
        "orchestration_add"
        | "orchestration_budget"
        | "orchestration_create"
        | "orchestration_run"
        | "orchestration_cancel"
        | "orchestration_cleanup"
        | "orchestration_worker_update"
        | "workers_message"
        | "workers_pause"
        | "workers_resume"
        | "workers_start"
        | "workers_stop"
        | "workers_discard"
        | "workers_step"
        | "workers_retry"
        | "workers_auto_merge"
        | "workers_settings_save" => WORKERS,
        "automation_job_create"
        | "automation_job_update"
        | "automation_job_pause"
        | "automation_job_cancel"
        | "automation_job_trigger"
        | "automation_job_run"
        | "automation_run_action" => AUTOMATIONS,
        "bot_connector_save"
        | "bot_connector_delete"
        | "bot_defaults_save"
        | "bot_task_action"
        | "bot_memory_save"
        | "bot_memory_clear"
        | "bot_memory_delete"
        | "bot_ingest_event" => BOTS,
        "plugin_install" | "plugin_toggle" | "plugin_enable" | "plugin_remove"
        | "plugin_rollback" | "plugin_update" | "plugin_stage" | "plugin_cancel" => PLUGINS,
        "ssh_target_save"
        | "ssh_target_delete"
        | "ssh_worktree_remove"
        | "ssh_always_on_setup"
        | "ssh_always_on_finish_signin"
        | "ssh_always_on_teardown" => SSH,
        "ssh_launch" | "ssh_end" | "ssh_reattach" => SSH_CHATS,
        "save_profile"
        | "delete_profile"
        | "unified_profile_save"
        | "unified_profile_delete"
        | "unified_profile_activate" => PROFILES,
        "cloud_env_provision" | "cloud_env_teardown" | "cloud_env_reconcile" => CLOUD,
        "dictation_configure" | "playwright_configure" | "notification_settings" => SETTINGS,
        "remove_device" => DEVICES,
        "git_stage"
        | "git_unstage"
        | "git_commit"
        | "git_push"
        | "git_sync"
        | "git_switch_branch"
        | "git_open_pr"
        | "git_stash_apply"
        | "git_stash_pop"
        | "git_stash_drop"
        | "git_apply_selection"
        | "git_discard_file"
        | "git_pull"
        | "git_amend"
        | "git_force_push"
        | "git_continue"
        | "git_abort"
        | "git_merge_pr"
        | "git_approve_pr"
        | "git_ready_pr"
        | "git_unapprove_pr"
        | "pr_review_action"
        | "pr_review_reply"
        | "pr_review_resolve" => GIT,
        _ => NOTHING,
    }
}

/// Chats a command deletes, so views close them at once.
pub(crate) fn command_deleted(request: &Value) -> Vec<String> {
    let deleting = request.get("type").and_then(Value::as_str) == Some("chat_presentation")
        && request.get("action").and_then(Value::as_str) == Some("delete");
    request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|_| deleting)
        .map(|id| vec![id.to_owned()])
        .unwrap_or_default()
}

/// What a successful local API request (not a read) changes.
pub(crate) fn http_topics(method: &Method, path: &str) -> &'static [&'static str] {
    if method == Method::GET || method == Method::HEAD || method == Method::OPTIONS {
        return NOTHING;
    }
    let Some(rest) = path.strip_prefix("/api/v1/") else {
        return NOTHING;
    };
    let parts: Vec<&str> = rest.split('/').filter(|part| !part.is_empty()).collect();
    match parts.as_slice() {
        // The shared command protocol announces its own changes (see `command_topics`).
        ["command"] => NOTHING,
        ["sessions", "launch"] => CHATS,
        ["sessions", _] if method == Method::DELETE => DELETED_CHAT,
        ["sessions", _, "worktree", ..] | ["tidy", "worktrees"] => WORKTREES,
        [
            "sessions",
            _,
            "stop" | "hibernate" | "wake" | "resume" | "switch" | "continue" | "continue-here"
            | "interrupt" | "prompt" | "queue" | "jira" | "trust-folder" | "trust-project"
            | "setup" | "permissions",
            ..,
        ] => CHATS,
        ["projects", _, "archive"] | ["workspaces"] => PROJECTS,
        ["activity", "dismiss" | "undo"] => ACTIVITY,
        ["approvals", _, "wait"] => NOTHING,
        ["approvals", ..] | ["handoff-proposals", ..] => APPROVALS,
        ["resume-queue", ..] => CHATS,
        ["settings", "mcp-servers", "test"] => NOTHING,
        ["settings", "mcp-servers", ..] => MCP,
        [
            "settings",
            _,
            "test" | "test-connection" | "test-message" | "channels",
        ] => NOTHING,
        ["settings", ..]
        | ["generic-cli", ..]
        | ["rules", ..]
        | ["routing", ..]
        | ["quick-actions"]
        | ["pricing", "custom"]
        | ["limits", ..]
        | ["user"]
        | ["jira", "config"]
        | ["onboarding", ..] => SETTINGS,
        ["bots", "test"] => NOTHING,
        ["bots", ..] => BOTS,
        ["automation"] => AUTOMATIONS,
        ["remote", "devices" | "revoke"] => DEVICES,
        ["profiles", "resolve"] => NOTHING,
        ["profiles", ..] => PROFILES,
        _ => NOTHING,
    }
}

/// Chats a local API request deletes.
fn http_deleted(method: &Method, path: &str) -> Vec<String> {
    if method != Method::DELETE {
        return Vec::new();
    }
    match path
        .strip_prefix("/api/v1/sessions/")
        .filter(|id| !id.is_empty() && !id.contains('/'))
    {
        Some(id) => vec![percent_decode(id).unwrap_or_else(|| id.to_owned())],
        None => Vec::new(),
    }
}

fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = value.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

tokio::task_local! {
    /// Whether whoever made the request that is answered here has left.
    static GONE: Arc<AtomicBool>;
}

struct LeftOnDrop(Arc<AtomicBool>);

impl Drop for LeftOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Whether nobody waits for the answer to this request any more. What was begun is finished, but
/// nothing more is asked for it.
pub(crate) fn caller_left() -> bool {
    GONE.try_with(|gone| gone.load(Ordering::Relaxed))
        .unwrap_or(false)
}

/// Announces every successful local API change once its answer is ready. A change runs in its
/// own task, so a window that reloads or closes while the save waits for the database does not
/// cancel the write.
pub(crate) async fn track(request: Request, next: Next) -> Response {
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    if matches!(method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(request).await;
    }
    let gone = Arc::new(AtomicBool::new(false));
    let _left = LeftOnDrop(Arc::clone(&gone));
    let work = async move {
        let response = next.run(request).await;
        if response.status().is_success() {
            notify(http_topics(&method, &path), http_deleted(&method, &path));
        }
        response
    };
    tokio::spawn(GONE.scope(gone, work))
        .await
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// How often an idle stream sends a comment, so a link that died is noticed and reopened.
const KEEP_ALIVE: Duration = Duration::from_secs(20);

/// `GET /api/v1/changes`: a server-sent event stream of change notices for desktop windows.
/// The first event carries the current revision; a view that fell behind gets one notice
/// telling it to reload everything.
pub(crate) async fn stream_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    crate::api::validate_auth(&headers, &state.bearer_token)?;
    let receiver = subscribe();
    let hello = json!({
        "type": "hello",
        "revision": REVISION.load(Ordering::Acquire),
    });
    let stream = futures_util::stream::unfold(
        (receiver, Some(hello)),
        |(mut receiver, first)| async move {
            if let Some(first) = first {
                return Some((
                    Ok::<Bytes, std::convert::Infallible>(event(&first)),
                    (receiver, None),
                ));
            }
            let chunk = match tokio::time::timeout(KEEP_ALIVE, receiver.recv()).await {
                Err(_) => Bytes::from_static(b": keep-alive\n\n"),
                Ok(Ok(change)) => event(&change.notice()),
                Ok(Err(broadcast::error::RecvError::Lagged(_))) => event(&reload_all_notice()),
                Ok(Err(broadcast::error::RecvError::Closed)) => return None,
            };
            Some((Ok(chunk), (receiver, None)))
        },
    );
    Ok((
        [
            (header::CONTENT_TYPE, "text/event-stream"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        Body::from_stream(stream),
    )
        .into_response())
}

fn event(value: &Value) -> Bytes {
    Bytes::from(format!("data: {value}\n\n"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    static OWNER: Mutex<Option<std::thread::ThreadId>> = Mutex::new(None);

    /// Held by a test of what changed since a cursor. The changes are counted for the whole
    /// program, so until it ends a list that changes in a test beside it does not count.
    pub(crate) struct Alone(#[allow(dead_code)] tokio::sync::MutexGuard<'static, ()>);

    pub(crate) async fn alone() -> Alone {
        let one = ONE.lock().await;
        set_owner(Some(std::thread::current().id()));
        Alone(one)
    }

    fn set_owner(id: Option<std::thread::ThreadId>) {
        *OWNER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = id;
    }

    pub(super) fn counts_here() -> bool {
        OWNER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_none_or(|it| it == std::thread::current().id())
    }

    impl Drop for Alone {
        fn drop(&mut self) {
            set_owner(None);
        }
    }

    #[test]
    fn deleting_a_chat_names_it_and_its_lists() {
        let path = "/api/v1/sessions/claude%3Aabc";
        assert_eq!(http_topics(&Method::DELETE, path), DELETED_CHAT);
        assert_eq!(
            http_deleted(&Method::DELETE, path),
            vec!["claude:abc".to_owned()]
        );
        let request = json!({"type":"chat_presentation","session_id":"s1","action":"delete"});
        assert_eq!(command_deleted(&request), vec!["s1".to_owned()]);
        let rename = json!({"type":"chat_presentation","session_id":"s1","action":"rename"});
        assert!(command_deleted(&rename).is_empty());
        assert_eq!(command_topics("chat_presentation"), DELETED_CHAT);
    }

    #[test]
    fn reads_and_tests_announce_nothing() {
        assert!(http_topics(&Method::GET, "/api/v1/sessions").is_empty());
        assert!(http_topics(&Method::POST, "/api/v1/command").is_empty());
        assert!(http_topics(&Method::POST, "/api/v1/settings/slack/test-connection").is_empty());
        assert!(http_topics(&Method::POST, "/api/v1/approvals/a1/wait").is_empty());
        assert!(command_topics("worktree_status").is_empty());
        assert!(command_topics("plugin_list").is_empty());
        assert!(command_topics("sessions").is_empty());
        // A page that hears of a change reads again: a read that counted as one would never end.
        for op in ["state", "thread", "search", "projects", "step_chat"] {
            assert!(
                request_topics("jake", &json!({"type":"jake","op":op})).is_empty(),
                "{op}"
            );
        }
        assert_eq!(
            request_topics("jake", &json!({"type":"jake","op":"say"})),
            JAKE
        );
        let read = json!({"type":"quick_actions","action":"get"});
        assert!(request_topics("quick_actions", &read).is_empty());
        let saved = json!({"type":"quick_actions","action":"set","actions":[]});
        assert_eq!(request_topics("quick_actions", &saved), SETTINGS);
        let read = json!({"type":"notification_settings"});
        assert!(request_topics("notification_settings", &read).is_empty());
        let saved = json!({"type":"notification_settings","settings":{}});
        assert_eq!(request_topics("notification_settings", &saved), SETTINGS);
    }

    /// Phones come and go by themselves: with `settings` named, every view would read again.
    #[test]
    fn a_device_that_connects_is_no_changed_setting() {
        assert_eq!(DEVICES, ["devices"]);
    }

    #[test]
    fn mutations_name_what_they_change() {
        assert_eq!(
            http_topics(&Method::POST, "/api/v1/projects/p1/archive"),
            PROJECTS
        );
        assert_eq!(
            http_topics(&Method::POST, "/api/v1/sessions/s1/worktree/merge"),
            WORKTREES
        );
        assert_eq!(
            http_topics(&Method::POST, "/api/v1/activity/dismiss"),
            ACTIVITY
        );
        assert_eq!(
            http_topics(&Method::PUT, "/api/v1/settings/mcp-servers"),
            MCP
        );
        assert_eq!(
            http_topics(&Method::POST, "/api/v1/sessions/s1/hibernate"),
            CHATS
        );
        assert_eq!(command_topics("worktree_merge"), WORKTREES);
        assert_eq!(command_topics("automation_job_pause"), AUTOMATIONS);
        assert_eq!(command_topics("plugin_remove"), PLUGINS);
    }

    #[tokio::test]
    async fn subscribers_hear_each_change_in_order() {
        // Other tests share the bus, so look for this test's own changes only.
        let mut receiver = subscribe();
        notify(NOTHING, vec!["changes-test-skipped".to_owned()]);
        notify(CHATS, vec!["changes-test-a".to_owned()]);
        notify(SETTINGS, vec!["changes-test-b".to_owned()]);
        let mut seen = Vec::new();
        while seen.len() < 2 {
            let change = receiver.recv().await.expect("change");
            assert_ne!(change.deleted, vec!["changes-test-skipped".to_owned()]);
            if change
                .deleted
                .first()
                .is_some_and(|id| id.starts_with("changes-test-"))
            {
                seen.push(change);
            }
        }
        assert_eq!(seen[0].topics, CHATS);
        assert_eq!(seen[1].topics, SETTINGS);
        assert!(seen[1].revision > seen[0].revision);
        assert_eq!(seen[0].notice()["type"], "changed");
        assert_eq!(seen[0].notice()["deleted"][0], "changes-test-a");
    }

    #[test]
    fn notify_list_topic_with_deleted_forces_full_list() {
        let cursor = current_cursor();
        notify(DELETED_CHAT, vec!["changes-test-deleted".to_owned()]);
        assert!(sessions_delta_since(&cursor).is_none());
    }
}

#[cfg(test)]
mod batcher_tests {
    use super::*;
    use tokio::time::Instant;

    fn change(revision: u64, topics: &[&'static str], chats: &[&str]) -> Change {
        Change {
            revision,
            topics: topics.to_vec(),
            deleted: Vec::new(),
            chats: chats.iter().map(|c| (*c).to_owned()).collect(),
        }
    }

    #[test]
    fn a_burst_becomes_one_notice_with_the_chat_ids() {
        let now = Instant::now();
        let mut batch = NoticeBatcher::default();
        assert!(batch.due().is_none());
        batch.push(change(7, &["messages"], &["a"]), now);
        batch.push(
            change(8, &["chats", "activity"], &[]),
            now + Duration::from_millis(100),
        );
        batch.push(
            change(9, &["messages"], &["b", "a"]),
            now + Duration::from_millis(200),
        );
        // The window runs from the first change; later ones do not push it back.
        assert_eq!(batch.due(), Some(now + NOTICE_DEBOUNCE));
        let notice = batch.take().expect("one notice");
        assert_eq!(notice["revision"], 9);
        assert_eq!(notice["topics"], json!(["activity", "chats", "messages"]));
        assert_eq!(notice["chats"], json!(["a", "b"]));
        assert!(batch.take().is_none());
        assert!(batch.due().is_none());
    }

    #[test]
    fn a_lagged_receiver_costs_one_reload_not_a_storm() {
        let now = Instant::now();
        let mut batch = NoticeBatcher::default();
        batch.lagged(now);
        batch.lagged(now);
        batch.push(change(3, &["chats"], &["a"]), now);
        let notice = batch.take().unwrap();
        assert_eq!(notice["topics"], json!(["*"]));
        assert_eq!(notice["chats"], json!(["a"]));
        assert!(batch.take().is_none());
    }
}
