//! HTTP and E2EE Remote surface for worktree sessions (roadmap F1, ADR 0051).
//!
//! Local: `POST /api/v1/sessions/{id}/worktree/{merge,discard,open-pr}`; launch accepts
//! `worktree` and `worktree_branch`. Remote: `worktree_merge`, `worktree_discard`,
//! `worktree_open_pr` (reply `worktree_action_ack`) and `session_changes`.

use crate::api::{AppState, validate_auth};
use crate::worktree_recipe::{self as recipe, ConsentDecision};
use crate::worktree_session::{self as wt, WorktreeError, WorktreeRecord};
use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use noyce_store::Database;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Merge, discard and pull-request actions change the same repository; run one at a time.
static ACTIONS: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Merge,
    Discard,
    OpenPr,
    Archive,
    Recover,
}

impl Action {
    fn name(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Discard => "discard",
            Self::OpenPr => "open_pr",
            Self::Archive => "archive",
            Self::Recover => "recover",
        }
    }
}

/// What an action did.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) message: String,
    pub(crate) url: Option<String>,
    pub(crate) merged_commit: Option<String>,
    /// Original repository, set when a pull request was opened (for notifications).
    pub(crate) repo: Option<String>,
}

impl Outcome {
    fn body(&self) -> Value {
        let mut body = json!({"ok":true,"message":self.message});
        if let Some(url) = &self.url {
            body["url"] = json!(url);
        }
        if let Some(commit) = &self.merged_commit {
            body["merged_commit"] = json!(commit);
        }
        body
    }
}

/// Finds the worktree record for a session id, a conversation id or its current host.
pub(crate) async fn find(
    db: &Mutex<Database>,
    root: &Path,
    id: &str,
) -> Result<WorktreeRecord, WorktreeError> {
    if id.is_empty() || id.len() > 128 {
        return Err(WorktreeError::NotFound);
    }
    // A chat on an SSH target: its worktree is on that host.
    if let Some(found) = crate::ssh_host::scoped_record(id) {
        return found;
    }
    let mut candidates = vec![id.to_owned()];
    {
        let guard = db.lock().await;
        if let Ok(conversation) = guard.conversation_id(id) {
            candidates.push(conversation);
        }
        if let Ok(Some((host, _, _))) = guard.conversation_target(id) {
            candidates.push(host);
        }
    }
    candidates
        .iter()
        .find_map(|candidate| wt::load_record(root, candidate))
        .ok_or(WorktreeError::NotFound)
}

/// Points the conversation back at the original repository once the worktree is gone, so a
/// later resume does not look for a folder that no longer exists.
async fn restore_launch_repo(db: &Mutex<Database>, id: &str, record: &WorktreeRecord) {
    crate::ssh_host::forget_worktree(db, id).await;
    let guard = db.lock().await;
    if let (Ok(Some((host, _, _))), Ok(Some(launch))) =
        (guard.conversation_target(id), guard.conversation_launch(id))
    {
        let _ = guard.save_conversation_launch(
            &host,
            &launch.agent,
            &record.repo,
            launch.model.as_deref(),
        );
    }
}

/// A Jira update to send once the repository lock is released.
struct JiraPending {
    event: crate::jira::PrEvent,
    branch: String,
    url: Option<String>,
}

/// Runs one action. `busy` reports whether an agent is still inside the worktree.
///
/// The linked Jira issue is updated after the repository lock is released, so a slow Jira
/// site can never block other merge, discard or pull-request actions.
pub(crate) async fn perform(
    db: &Arc<Mutex<Database>>,
    root: &Path,
    id: &str,
    action: Action,
    gh: &str,
    busy: fn(&WorktreeRecord) -> bool,
) -> Result<Outcome, WorktreeError> {
    let (mut outcome, pending) = perform_locked(db, root, id, action, gh, busy).await?;
    if let Some(JiraPending { event, branch, url }) = pending
        && let Some(note) =
            crate::jira::notify_pr_event(db, id, event, &branch, url.as_deref()).await
    {
        if outcome.message.ends_with(':') {
            outcome.message.pop();
            outcome.message.push('.');
        }
        outcome.message.push_str(&format!(" {note}"));
    }
    Ok(outcome)
}

async fn perform_locked(
    db: &Mutex<Database>,
    root: &Path,
    id: &str,
    action: Action,
    gh: &str,
    busy: fn(&WorktreeRecord) -> bool,
) -> Result<(Outcome, Option<JiraPending>), WorktreeError> {
    let _one_at_a_time = ACTIONS.lock().await;
    let mut pending = None;
    let record = find(db, root, id).await?;
    if matches!(action, Action::Merge | Action::Discard) && busy(&record) {
        return Err(WorktreeError::InUse);
    }
    let outcome = match action {
        Action::Merge => {
            let merged = wt::merge(root, &record).await?;
            restore_launch_repo(db, id, &record).await;
            let mut message = match &merged.commit {
                Some(_) => format!(
                    "Merged {} into {} and removed the worktree.",
                    record.branch, merged.base_branch
                ),
                None => "No changes were made in this worktree; it was removed.".to_owned(),
            };
            if let Some(warning) = merged.cleanup_warning {
                message.push_str(&format!(" {warning}"));
            }
            pending = Some(JiraPending {
                event: crate::jira::PrEvent::Merged,
                branch: record.branch.clone(),
                url: None,
            });
            Outcome {
                message,
                merged_commit: merged.commit,
                ..Outcome::default()
            }
        }
        Action::Discard => {
            wt::discard(root, &record).await?;
            restore_launch_repo(db, id, &record).await;
            Outcome {
                message: format!("Discarded {} and removed the worktree.", record.branch),
                ..Outcome::default()
            }
        }
        Action::OpenPr => {
            let (profile_id, profile_name) = {
                let guard = db.lock().await;
                crate::profiles::session_or_workspace_profile(
                    &guard,
                    Some(id),
                    Some(Path::new(&record.repo)),
                )
            };
            let url = wt::open_pr_for_profile(&record, gh, &profile_id, &profile_name).await?;
            pending = Some(JiraPending {
                event: crate::jira::PrEvent::Opened,
                branch: record.branch.clone(),
                url: Some(url.clone()),
            });
            Outcome {
                message: "Pull request ready:".to_owned(),
                url: Some(url),
                repo: Some(record.repo.clone()),
                ..Outcome::default()
            }
        }
        Action::Archive => {
            wt::archive(root, &record)?;
            Outcome {
                message: format!("Archived worktree {}.", record.branch),
                ..Outcome::default()
            }
        }
        Action::Recover => match wt::recover(root, &record).await? {
            Some(updated) => Outcome {
                message: format!("Recovered worktree on branch {}.", updated.branch),
                ..Outcome::default()
            },
            None => Outcome {
                message: format!("Cleaned up missing worktree {}.", record.branch),
                ..Outcome::default()
            },
        },
    };
    Ok((outcome, pending))
}

/// Removes a worktree whose work is all merged, and keeps the chat. Refuses anything else, however
/// it was when it was offered. Returns the branch.
pub(crate) async fn remove_spent(
    db: &Mutex<Database>,
    root: &Path,
    id: &str,
    busy: fn(&WorktreeRecord) -> bool,
) -> Result<String, WorktreeError> {
    let _one_at_a_time = ACTIONS.lock().await;
    let record = find(db, root, id).await?;
    if busy(&record) {
        return Err(WorktreeError::InUse);
    }
    let kept = || {
        WorktreeError::Kept(format!(
            "Kept {}: it has work that is not merged, or that could not be checked.",
            record.branch
        ))
    };
    if !crate::tidy::spent(&record).await {
        return Err(kept());
    }
    let done = wt::cleanup_worker_worktree(root, &record, false).await?;
    if !done.worktree_removed {
        return Err(done.warning.map_or_else(kept, WorktreeError::Kept));
    }
    restore_launch_repo(db, id, &record).await;
    Ok(record.branch)
}

/// Deletes a worktree with everything in it, and keeps the chat. `seen` is what the person was
/// shown and confirmed: when anything in it is different now, it stays. Returns the branch and its
/// last commit.
pub(crate) async fn remove_seen(
    db: &Mutex<Database>,
    root: &Path,
    seen: &crate::tidy_review::Seen,
    busy: fn(&WorktreeRecord) -> bool,
) -> Result<(String, String), WorktreeError> {
    let _one_at_a_time = ACTIONS.lock().await;
    let record = find(db, root, &seen.session_id).await?;
    let kept = |why: &str| {
        Err(WorktreeError::Kept(format!(
            "Kept {}: {why}",
            record.branch
        )))
    };
    if !crate::tidy::awake(Path::new(&record.repo)) {
        return kept("its WSL distribution is not running.");
    }
    let found = crate::tidy_review::look(&record).await;
    if !found.loss.known() {
        return kept("what is in it could not be checked.");
    }
    if !found.matches(seen) {
        return kept(
            "it changed after you looked at it. Review it again to see what is in it now.",
        );
    }
    // Asked last, so an agent that started meanwhile is seen.
    let at_work = crate::workers::sessions_in_work(&*db.lock().await);
    if at_work.is_none_or(|ids| ids.contains(&record.session_id)) || busy(&record) {
        return Err(WorktreeError::InUse);
    }
    let done = wt::cleanup_worker_worktree(root, &record, true).await?;
    if wt::load_record(root, &record.session_id).is_some() {
        return Err(WorktreeError::Kept(done.warning.unwrap_or_else(|| {
            format!("{} could not be removed. Try again.", record.branch)
        })));
    }
    restore_launch_repo(db, &seen.session_id, &record).await;
    Ok((record.branch, found.commit))
}

async fn http_action(
    headers: HeaderMap,
    state: AppState,
    id: String,
    action: Action,
) -> Result<Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(
        match perform(
            &state.db,
            &wt::managed_root(),
            &id,
            action,
            "gh",
            wt::in_use,
        )
        .await
        {
            Ok(outcome) => {
                if matches!(action, Action::OpenPr) {
                    notify_pr_opened(&state.db, &id, outcome.repo.as_deref(), outcome.url.clone())
                        .await;
                }
                Json(outcome.body()).into_response()
            }
            Err(error) => (
                error.status(),
                Json(json!({"ok":false,"message":error.to_string()})),
            )
                .into_response(),
        },
    )
}

/// `POST /api/v1/sessions/{id}/worktree/merge`.
pub(crate) async fn merge_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    http_action(headers, state, id, Action::Merge).await
}

/// `POST /api/v1/sessions/{id}/worktree/discard`.
pub(crate) async fn discard_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    http_action(headers, state, id, Action::Discard).await
}

/// `POST /api/v1/sessions/{id}/worktree/open-pr`.
pub(crate) async fn open_pr_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    http_action(headers, state, id, Action::OpenPr).await
}

/// `POST /api/v1/sessions/{id}/worktree/archive`.
pub(crate) async fn archive_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    http_action(headers, state, id, Action::Archive).await
}

/// `POST /api/v1/sessions/{id}/worktree/recover`.
pub(crate) async fn recover_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    http_action(headers, state, id, Action::Recover).await
}

/// `GET /api/v1/sessions/{id}/worktree`.
pub(crate) async fn status_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match find(&state.db, &wt::managed_root(), &id).await {
        Ok(record) => {
            Json(json!({"ok": true, "worktree": wt::inspect(&record).await})).into_response()
        }
        Err(error) => (
            error.status(),
            Json(json!({"ok": false, "message": error.to_string()})),
        )
            .into_response(),
    })
}

/// Request body for `POST /api/v1/sessions/{id}/worktree/setup/consent`.
#[derive(Debug, serde::Deserialize)]
pub(crate) struct SetupConsentBody {
    decision: ConsentDecision,
    #[serde(default)]
    overwrite: bool,
}

/// Request body for `POST /api/v1/sessions/{id}/worktree/setup/retry`.
#[derive(Debug, Default, serde::Deserialize)]
pub(crate) struct SetupRetryBody {
    #[serde(default)]
    overwrite: bool,
}

/// `GET /api/v1/sessions/{id}/worktree/setup`.
pub(crate) async fn setup_status_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let root = wt::managed_root();
    Ok(match find(&state.db, &root, &id).await {
        Ok(record) => {
            let setup = recipe::load_state(&root, &record.session_id);
            Json(json!({"ok": true, "setup": setup})).into_response()
        }
        Err(error) => (
            error.status(),
            Json(json!({"ok": false, "message": error.to_string()})),
        )
            .into_response(),
    })
}

/// `POST /api/v1/sessions/{id}/worktree/setup/consent`.
pub(crate) async fn setup_consent_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
    Json(body): Json<SetupConsentBody>,
) -> Result<Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let root = wt::managed_root();
    Ok(match find(&state.db, &root, &id).await {
        Ok(record) => {
            let setup = recipe::apply_consent(&root, &record, body.decision, body.overwrite);
            Json(json!({"ok": true, "setup": setup})).into_response()
        }
        Err(error) => (
            error.status(),
            Json(json!({"ok": false, "message": error.to_string()})),
        )
            .into_response(),
    })
}

/// `POST /api/v1/sessions/{id}/worktree/setup/retry`.
pub(crate) async fn setup_retry_handler(
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    State(state): State<AppState>,
    body: Option<Json<SetupRetryBody>>,
) -> Result<Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let root = wt::managed_root();
    let overwrite = body.is_some_and(|Json(b)| b.overwrite);
    Ok(match find(&state.db, &root, &id).await {
        Ok(record) => {
            let setup = recipe::retry_setup(&root, &record, overwrite);
            Json(json!({"ok": true, "setup": setup})).into_response()
        }
        Err(error) => (
            error.status(),
            Json(json!({"ok": false, "message": error.to_string()})),
        )
            .into_response(),
    })
}

/// E2EE Remote worktree requests and the `session_changes` alias.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type":"error","message":"Choose a session first."});
    };
    // A chat on an SSH target: git runs on that host (see `ssh_host`).
    crate::ssh_host::scoped_for(db, id, chat_command(db, request, id)).await
}

async fn chat_command(db: &Arc<Mutex<Database>>, request: &Value, id: &str) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if crate::ssh_host::scoped_folder().is_some()
        && matches!(
            kind,
            "worktree_move"
                | "worktree_ports"
                | "worktree_archive"
                | "worktree_recover"
                | "worktree_setup_consent"
                | "worktree_setup_retry"
        )
    {
        return json!({"type": "error", "code": "remote", "message": "This chat runs on another machine, and this worktree action works only for worktrees on this computer. Merge, discard or open a pull request from Actions instead; Devices lists the machine's worktrees."});
    }
    if kind == "worktree_ports" {
        let root = wt::managed_root();
        let record = match find(db, &root, id).await {
            Ok(record) => Some(record),
            Err(_) => {
                let workspace = crate::workspace_files::session_workspace(db, id).await;
                workspace
                    .ok()
                    .and_then(|workspace| noyce_pty::worktree_lane(&root, &workspace))
                    .and_then(|lane| wt::load_record(&root, &lane))
            }
        };
        let mut reply = match record {
            Some(record) => crate::worktree_ports::inspect(root, record).await,
            None => json!({"type":"worktree_ports","range":null,"previews":[],"busy":[]}),
        };
        reply["session_id"] = json!(id);
        return reply;
    }
    if kind == "worktree_status" {
        return match find(db, &wt::managed_root(), id).await {
            Ok(record) => {
                json!({"type": "worktree_status", "session_id": id, "worktree": wt::inspect(&record).await})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "worktree_setup_status" {
        let root = wt::managed_root();
        return match find(db, &root, id).await {
            Ok(record) => {
                let setup = recipe::load_state(&root, &record.session_id);
                json!({"type": "worktree_setup_status", "session_id": id, "setup": setup})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "worktree_setup_consent" {
        let root = wt::managed_root();
        let decision = match request.get("decision").and_then(Value::as_str) {
            Some("allow_once") => ConsentDecision::AllowOnce,
            Some("always") => ConsentDecision::Always,
            Some("skip") => ConsentDecision::Skip,
            _ => {
                return json!({"type": "error", "message": "Choose allow_once, always, or skip."});
            }
        };
        let overwrite = request
            .get("overwrite")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return match find(db, &root, id).await {
            Ok(record) => {
                let setup = recipe::apply_consent(&root, &record, decision, overwrite);
                json!({"type": "worktree_setup_status", "session_id": id, "setup": setup})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "worktree_setup_retry" {
        let root = wt::managed_root();
        let overwrite = request
            .get("overwrite")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        return match find(db, &root, id).await {
            Ok(record) => {
                let setup = recipe::retry_setup(&root, &record, overwrite);
                json!({"type": "worktree_setup_status", "session_id": id, "setup": setup})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if crate::git_actions::KINDS.contains(&kind) || kind == "git_write_commit_message" {
        return git_pane_command(db, request, kind, id).await;
    }
    if matches!(
        kind,
        "git_pr_status"
            | "git_branches"
            | "git_stage"
            | "git_unstage"
            | "git_commit"
            | "git_push"
            | "git_sync"
            | "git_switch_branch"
            | "git_open_pr"
            | "git_merge_pr"
            | "git_approve_pr"
            | "git_ready_pr"
            | "git_unapprove_pr"
            | "git_stashes"
            | "git_stash_apply"
            | "git_stash_pop"
            | "git_stash_drop"
            | "git_log"
            | "git_commit_diff"
            | "worktree_move"
    ) {
        return git_remote_command(db, request, kind, id).await;
    }
    let action = match kind {
        "worktree_merge" => Action::Merge,
        "worktree_discard" => Action::Discard,
        "worktree_open_pr" => Action::OpenPr,
        "worktree_archive" => Action::Archive,
        "worktree_recover" => Action::Recover,
        "session_changes" => return session_changes(db, request, id).await,
        _ => return json!({"type":"error","message":"Unknown worktree request."}),
    };
    match perform(db, &wt::managed_root(), id, action, "gh", wt::in_use).await {
        Ok(outcome) => {
            if matches!(action, Action::OpenPr) {
                notify_pr_opened(db, id, outcome.repo.as_deref(), outcome.url.clone()).await;
            }
            let mut reply = outcome.body();
            reply["type"] = json!("worktree_action_ack");
            reply["session_id"] = json!(id);
            reply["action"] = json!(action.name());
            reply
        }
        Err(error) => crate::git_actions::error_from_worktree(&error).reply(),
    }
}

/// The repository a Git pane request acts on: the chat's folder, or with `"target": "base"`
/// the original repository of the chat's worktree (where a worktree merge runs). The path
/// always comes from Noyce's own records, never from the request.
async fn git_pane_workspace(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    id: &str,
) -> Result<(std::path::PathBuf, Option<WorktreeRecord>), String> {
    if request.get("target").and_then(Value::as_str) == Some("base") {
        let record = find(db, &wt::managed_root(), id)
            .await
            .map_err(|error| error.to_string())?;
        return Ok((std::path::PathBuf::from(&record.repo), Some(record)));
    }
    let folder = match request.get("type").and_then(Value::as_str) {
        Some(
            "git_repo_state" | "git_file_diff" | "git_conflict_details" | "git_force_push_preview",
        ) => crate::working_folder::shown(db, id).await,
        _ => crate::working_folder::acted_on(db, id).await,
    };
    folder.map(|path| (path, None)).map_err(str::to_owned)
}

/// Partial staging, discard, pull, amend, force push, conflicts and agent-written messages.
async fn git_pane_command(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    kind: &str,
    id: &str,
) -> Value {
    let (workspace, record) = match git_pane_workspace(db, request, id).await {
        Ok(found) => found,
        Err(message) => return json!({"type": "error", "message": message}),
    };
    if kind == "git_write_commit_message" {
        return match crate::commit_writer::commit_message(db, Some(id), &workspace).await {
            Ok((message, written, staged)) => json!({
                "type": "git_commit_message",
                "session_id": id,
                "message": message,
                "written": written,
                "staged": staged,
            }),
            Err(message) => json!({"type": "error", "message": message}),
        };
    }
    let mut reply = crate::git_actions::command(&workspace, id, kind, request).await;
    // A worktree merge that was continued to the end still needs its worktree cleaned up, the
    // same way a merge without conflicts does.
    if kind == "git_continue"
        && record.is_some()
        && reply["type"] == "git_action_ack"
        && crate::git_actions::repo_state(&workspace)
            .await
            .is_ok_and(|state| state.operation.is_none())
    {
        match perform(db, &wt::managed_root(), id, Action::Merge, "gh", wt::in_use).await {
            Ok(outcome) => reply["message"] = json!(outcome.message),
            Err(error) => {
                let done = reply["message"]
                    .as_str()
                    .unwrap_or("Merge finished.")
                    .to_owned();
                reply["message"] = json!(format!(
                    "{done} Noyce could not remove the worktree yet: {error} Use Merge into the project again to finish."
                ));
            }
        }
    }
    reply
}

/// Notes which chat opened the pull request, and sends a metadata-only Slack event naming the real
/// project and agent.
async fn notify_pr_opened(
    db: &Arc<Mutex<Database>>,
    id: &str,
    repo: Option<&str>,
    url: Option<String>,
) {
    if let Some(url) = &url {
        crate::pull_requests::remember_chat(&*db.lock().await, url, id);
    }
    let (mut project_name, mut project_key, agent) = crate::slack::session_project(db, id).await;
    if let Some(repo) = repo {
        (project_name, project_key) = crate::slack::project_from_repo(repo);
    }
    crate::slack::dispatch(
        db.clone(),
        crate::slack::SlackEvent {
            kind: crate::slack::SlackEventKind::PrOpened,
            project_name,
            project_key,
            agent_name: agent.unwrap_or_else(|| "Agent".to_owned()),
            summary: None,
            link_url: url,
        },
    );
}

async fn git_remote_command(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    kind: &str,
    id: &str,
) -> Value {
    let requested_profile_id = request
        .get("profile_id")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let folder = match kind {
        "git_pr_status" | "git_branches" | "git_stashes" | "git_log" | "git_commit_diff" => {
            crate::working_folder::shown(db, id).await
        }
        // Moves the work of the folder the chat was opened in to a worktree of its own.
        "worktree_move" => crate::workspace_files::session_workspace(db, id).await,
        _ => crate::working_folder::acted_on(db, id).await,
    };
    let (workspace, (profile_id, profile_name)) = {
        let guard = db.lock().await;
        match folder {
            Ok(path) => {
                let prof = requested_profile_id
                    .and_then(|pid| {
                        guard
                            .get_profile(pid)
                            .ok()
                            .flatten()
                            .map(|p| (p.id, p.name))
                    })
                    .unwrap_or_else(|| {
                        crate::profiles::session_or_workspace_profile(&guard, Some(id), Some(&path))
                    });
                (path, prof)
            }
            Err(message) => return json!({"type": "error", "message": message}),
        }
    };
    if kind == "git_branches" {
        return match wt::git_branches(&workspace).await {
            Ok((branches, dirty)) => {
                let details = wt::git_branch_details(&workspace).await.unwrap_or_default();
                json!({"type": "git_branches", "branches": branches, "dirty": dirty, "details": details})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "git_stashes" {
        return match wt::git_stashes(&workspace).await {
            Ok(stashes) => json!({"type": "git_stashes", "session_id": id, "stashes": stashes}),
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "git_log" {
        let limit = request.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
        return match wt::git_log(&workspace, limit).await {
            Ok(commits) => json!({"type": "git_log", "session_id": id, "commits": commits}),
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "git_commit_diff" {
        let sha = request.get("sha").and_then(Value::as_str).unwrap_or("");
        return match wt::git_commit_diff(&workspace, sha).await {
            Ok(diff) => {
                json!({"type": "git_commit_diff", "session_id": id, "sha": sha, "diff": diff})
            }
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    if kind == "git_pr_status" {
        return match wt::git_pr_status_for_profile(&workspace, "gh", &profile_id, &profile_name)
            .await
        {
            Ok(pr) => json!({"type": "git_pr_status", "session_id": id, "pr": pr}),
            Err(error) => json!({"type": "error", "message": error.to_string()}),
        };
    }
    let result: Result<(String, Option<String>), WorktreeError> = match kind {
        "git_stage" => {
            let path = request.get("path").and_then(Value::as_str).unwrap_or("");
            wt::git_stage(&workspace, path).await.map(|msg| (msg, None))
        }
        "git_unstage" => {
            let path = request.get("path").and_then(Value::as_str).unwrap_or("");
            wt::git_unstage(&workspace, path)
                .await
                .map(|msg| (msg, None))
        }
        "git_commit" => {
            let msg = request.get("message").and_then(Value::as_str).unwrap_or("");
            let staged_only = request
                .get("staged_only")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let push = request
                .get("push")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            wt::git_commit_options(&workspace, msg, staged_only, push)
                .await
                .map(|sha| {
                    let text = if push {
                        format!("Committed {sha} and pushed.")
                    } else {
                        format!("Committed {sha}.")
                    };
                    (text, None)
                })
        }
        "git_stash_apply" => {
            let reference = request
                .get("reference")
                .and_then(Value::as_str)
                .unwrap_or("");
            let sha = request.get("sha").and_then(Value::as_str);
            wt::git_stash_apply_checked(&workspace, reference, false, sha)
                .await
                .map(|msg| (msg, None))
        }
        "git_stash_pop" => {
            let reference = request
                .get("reference")
                .and_then(Value::as_str)
                .unwrap_or("");
            let sha = request.get("sha").and_then(Value::as_str);
            wt::git_stash_apply_checked(&workspace, reference, true, sha)
                .await
                .map(|msg| (msg, None))
        }
        "git_stash_drop" => {
            let reference = request
                .get("reference")
                .and_then(Value::as_str)
                .unwrap_or("");
            let sha = request.get("sha").and_then(Value::as_str);
            wt::git_stash_drop_checked(&workspace, reference, sha)
                .await
                .map(|msg| (msg, None))
        }
        "git_push" => wt::git_push(&workspace)
            .await
            .map(|branch| (format!("Pushed {branch} to origin."), None)),
        "git_sync" => wt::git_sync(&workspace)
            .await
            .map(|message| (message, None)),
        "git_switch_branch" => {
            let branch = request.get("branch").and_then(Value::as_str).unwrap_or("");
            let create = request
                .get("create")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let stash = request
                .get("stash")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            wt::git_switch_branch(&workspace, branch, create, stash)
                .await
                .map(|b| (format!("Switched to branch {b}."), None))
        }
        "git_open_pr" => {
            let title = request.get("title").and_then(Value::as_str);
            let body = request.get("body").and_then(Value::as_str);
            let base = request.get("base").and_then(Value::as_str);
            let as_draft = request
                .get("draft")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match wt::git_open_pr_as_for_profile(
                &workspace,
                "gh",
                title,
                body,
                base,
                as_draft,
                &profile_id,
                &profile_name,
            )
            .await
            {
                Ok(url) => {
                    notify_pr_opened(
                        db,
                        id,
                        Some(&workspace.to_string_lossy()),
                        Some(url.clone()),
                    )
                    .await;
                    let label = if url.contains("/merge_requests/") {
                        "Merge request ready:"
                    } else {
                        "Pull request ready:"
                    };
                    Ok((label.to_owned(), Some(url)))
                }
                Err(error) => Err(error),
            }
        }
        "git_approve_pr" | "git_unapprove_pr" => {
            let pr_number = request.get("pr_number").and_then(Value::as_u64);
            wt::git_approve_pr_for_profile(
                &workspace,
                "gh",
                pr_number,
                kind == "git_unapprove_pr",
                &profile_id,
                &profile_name,
            )
            .await
            .map(|msg| (msg, None))
        }
        "git_ready_pr" => {
            let pr_number = request.get("pr_number").and_then(Value::as_u64);
            let draft = request
                .get("draft")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            wt::git_ready_pr_for_profile(
                &workspace,
                "gh",
                pr_number,
                draft,
                &profile_id,
                &profile_name,
            )
            .await
            .map(|msg| (msg, None))
        }
        "git_merge_pr" => {
            let pr_number = request.get("pr_number").and_then(Value::as_u64);
            let message = request.get("message").and_then(Value::as_str);
            wt::git_merge_pr_for_profile(
                &workspace,
                "gh",
                pr_number,
                message,
                &profile_id,
                &profile_name,
            )
            .await
            .map(|msg| (msg, None))
        }
        "worktree_move" => {
            let branch = request.get("branch").and_then(Value::as_str);
            let root = wt::managed_root();
            let move_changes = request
                .get("move_changes")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let created = if move_changes {
                wt::move_changes_to_worktree(&root, &workspace, id).await
            } else {
                wt::create(&root, &workspace, id, branch).await
            };
            match created {
                Ok(record) => {
                    let guard = db.lock().await;
                    if let (Ok(Some((host, _, _))), Ok(Some(launch))) =
                        (guard.conversation_target(id), guard.conversation_launch(id))
                    {
                        let _ = guard.save_conversation_launch(
                            &host,
                            &launch.agent,
                            &record.cwd,
                            launch.model.as_deref(),
                        );
                    }
                    Ok((
                        format!(
                            "Moved session to worktree branch {}. Resume to continue in the worktree.",
                            record.branch
                        ),
                        None,
                    ))
                }
                Err(error) => Err(error),
            }
        }
        _ => Err(WorktreeError::Git("Unknown git action".into())),
    };
    match result {
        Ok((message, url)) => {
            let mut body = json!({
                "type": "git_action_ack",
                "session_id": id,
                "action": kind,
                "ok": true,
                "message": message,
            });
            if let Some(url) = url {
                body["url"] = json!(url);
            }
            body
        }
        Err(error) => crate::git_actions::error_from_worktree(&error).reply(),
    }
}

/// `session_changes` is the name the worktree review UI uses for the `changes` request.
async fn session_changes(db: &Arc<Mutex<Database>>, request: &Value, id: &str) -> Value {
    let mut reply = crate::session_changes::remote_command(db, request).await;
    if reply["type"] == "changes" {
        reply["type"] = json!("session_changes");
        // The folder those changes were just read from.
        if let Ok(ws) = crate::working_folder::acted_on(db, id).await {
            let has_origin = wt::run("git", &ws, &["remote", "get-url", "origin"])
                .await
                .is_ok_and(|output| output.ok);
            reply["has_origin"] = json!(has_origin);
        }
    }
    // The agent works in a worktree it made itself: that one's branch is in `git_branch`.
    if !reply["works_in"].is_null() {
        return reply;
    }
    if let Ok(record) = find(db, &wt::managed_root(), id).await {
        reply["branch"] = json!(record.branch);
        // On the host for a chat on an SSH target.
        reply["worktree_exists"] = json!(crate::ssh_host::is_dir(Path::new(&record.path)).await);
    }
    reply
}

/// Creates the worktree for a launch, or `None` when the request did not ask for one.
pub(crate) async fn prepare_launch(
    repo: &Path,
    session_id: &str,
    wanted: bool,
    branch: Option<&str>,
) -> Result<Option<WorktreeRecord>, WorktreeError> {
    if !wanted {
        return Ok(None);
    }
    let root = wt::managed_root();
    let record = wt::create(&root, repo, session_id, branch).await?;
    let _ = recipe::initialize_for_worktree(&root, &record);
    Ok(Some(record))
}

/// Removes a worktree whose agent failed to start.
pub(crate) async fn abort_launch(record: &WorktreeRecord) {
    wt::abort_launch(&wt::managed_root(), record).await;
}

/// Worktree fields merged into launch replies and session rows.
pub(crate) fn fields(record: &WorktreeRecord) -> Value {
    json!({
        "worktree": true,
        "worktree_branch": record.branch,
        "worktree_path": noyce_platform::workspaces::display_path(Path::new(&record.path)),
    })
}

/// Stored worktree records by session id, for decorating session lists.
pub(crate) fn index() -> std::collections::HashMap<String, WorktreeRecord> {
    wt::record_index(&wt::managed_root())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("repo");
        sh(dir.path(), &["init", "-q", "-b", "main"]);
        sh(dir.path(), &["config", "user.email", "t@example.com"]);
        sh(dir.path(), &["config", "user.name", "Test"]);
        sh(dir.path(), &["config", "commit.gpgsign", "false"]);
        std::fs::write(dir.path().join("a.txt"), "one\n").expect("a");
        sh(dir.path(), &["add", "-A"]);
        sh(dir.path(), &["commit", "-q", "-m", "init"]);
        dir
    }

    fn db() -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(Database::open_in_memory().expect("database")))
    }

    #[tokio::test]
    async fn actions_refuse_while_an_agent_is_inside_and_unknown_sessions_are_404() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let db = db();
        let record = wt::create(root.path(), repo.path(), "claude-9", None)
            .await
            .expect("create");
        std::fs::write(Path::new(&record.path).join("w.txt"), "x").expect("w");
        for action in [Action::Merge, Action::Discard] {
            let error = perform(&db, root.path(), "claude-9", action, "gh", |_| true)
                .await
                .expect_err("busy");
            assert!(matches!(error, WorktreeError::InUse));
        }
        assert!(Path::new(&record.path).is_dir(), "nothing was removed");
        let missing = perform(&db, root.path(), "nope", Action::Merge, "gh", |_| false).await;
        assert!(matches!(missing, Err(WorktreeError::NotFound)));
        assert_eq!(WorktreeError::NotFound.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn merge_reports_the_commit_and_discard_reports_the_branch() {
        let repo = repo();
        let root = tempfile::tempdir().expect("root");
        let db = db();
        let one = wt::create(root.path(), repo.path(), "codex-9", None)
            .await
            .expect("create");
        std::fs::write(Path::new(&one.path).join("w.txt"), "x").expect("w");
        let merged = perform(&db, root.path(), "codex-9", Action::Merge, "gh", |_| false)
            .await
            .expect("merge");
        assert!(merged.message.contains("Merged noyce/codex-9 into main"));
        assert_eq!(
            merged.merged_commit,
            Some(sh(repo.path(), &["rev-parse", "HEAD"]))
        );
        assert_eq!(merged.body()["ok"], true);
        let two = wt::create(root.path(), repo.path(), "codex-10", None)
            .await
            .expect("create");
        let discarded = perform(&db, root.path(), "codex-10", Action::Discard, "gh", |_| {
            false
        })
        .await
        .expect("discard");
        assert!(discarded.message.contains(&two.branch));
        assert!(!Path::new(&two.path).exists());
    }

    #[tokio::test]
    async fn remote_replies_use_the_ack_shape_the_phone_expects() {
        let db = db();
        let reply = remote_command(&db, &json!({"type":"worktree_merge"})).await;
        assert_eq!(reply["type"], "error");
        let reply =
            remote_command(&db, &json!({"type":"worktree_discard","session_id":"nope"})).await;
        assert_eq!(reply["type"], "error");
        assert!(
            reply["message"]
                .as_str()
                .is_some_and(|m| m.contains("no worktree"))
        );
        let reply =
            remote_command(&db, &json!({"type":"worktree_open_pr","session_id":"nope"})).await;
        assert_eq!(reply["type"], "error");
    }

    #[tokio::test]
    async fn http_requires_auth() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;
        let app = crate::api::build_router(AppState {
            db: db(),
            bearer_token: "wt-token".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for action in ["merge", "discard", "open-pr"] {
            let request = Request::builder()
                .method("POST")
                .uri(format!("/api/v1/sessions/s1/worktree/{action}"))
                .header("Host", "127.0.0.1")
                .body(Body::empty())
                .expect("request");
            let response = app.clone().oneshot(request).await.expect("response");
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{action}");
        }
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/s1/worktree/merge")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer wt-token")
            .body(Body::empty())
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn launch_with_worktree_refuses_non_git_folders_without_starting_an_agent() {
        use axum::body::Body;
        use axum::http::Request;
        use tower::ServiceExt as _;
        let plain = tempfile::tempdir().expect("plain");
        let body = json!({"agent":"claude","repo_path":plain.path(),"worktree":true}).to_string();
        let app = crate::api::build_router(AppState {
            db: db(),
            bearer_token: "wt-token".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/launch")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer wt-token")
            .header("Content-Type", "application/json")
            .body(Body::from(body))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        let reply: Value = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(reply["ok"], false);
        assert!(
            reply["message"]
                .as_str()
                .is_some_and(|m| m.contains("not inside a git repository"))
        );
        let reply = crate::remote::dispatch(
            &db(),
            json!({"type":"launch","agent":"claude","repo_path":plain.path(),"worktree":true}),
        )
        .await;
        assert_eq!(reply["type"], "error");
        assert!(
            reply["message"]
                .as_str()
                .is_some_and(|m| m.contains("not inside a git repository"))
        );
    }

    #[test]
    fn launch_fields_expose_branch_and_display_path() {
        let record = WorktreeRecord {
            session_id: "s".into(),
            repo: "r".into(),
            path: "p".into(),
            cwd: "p".into(),
            branch: "noyce/s".into(),
            base_branch: "main".into(),
            base_commit: "abc".into(),
            created_at: String::new(),
            owner_kind: None,
            archived: false,
        };
        let fields = fields(&record);
        assert_eq!(fields["worktree"], true);
        assert_eq!(fields["worktree_branch"], "noyce/s");
        assert_eq!(fields["worktree_path"], "p");
    }
}
