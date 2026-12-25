//! Keeps the chat list tidy: brings snoozed chats back, archives finished ones when the person
//! asked for that, and finds worktrees they can remove. The rules are in [`noyce_core::tidy`].

use crate::api::{AppState, validate_auth};
use crate::worktree_session::{self as wt, WorktreeRecord};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use chrono::{DateTime, Utc};
use noyce_core::tidy::{Holds, Snooze, TidySettings, WorktreeFacts};
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const SETTINGS_KEY: &str = "tidy_settings";
/// Chats whose worktree the person chose to keep, so it is not offered again.
const KEPT_KEY: &str = "tidy_worktrees_kept";
const PASS_EVERY: Duration = Duration::from_secs(60 * 60);
const RETURN_EVERY: Duration = Duration::from_secs(60);

/// A worktree that is merged and clean.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Offer {
    session_id: String,
    title: Option<String>,
    branch: String,
    base_branch: String,
    path: String,
}

struct Pace {
    pass: Option<Instant>,
    back: Option<Instant>,
    running: bool,
    offers: Vec<Offer>,
}

static PACE: std::sync::Mutex<Pace> = std::sync::Mutex::new(Pace {
    pass: None,
    back: None,
    running: false,
    offers: Vec::new(),
});

fn pace() -> std::sync::MutexGuard<'static, Pace> {
    PACE.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn load<T: serde::de::DeserializeOwned + Default>(db: &Database, key: &str) -> T {
    db.conn_query_pref(key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn settings(db: &Database) -> TidySettings {
    load::<TidySettings>(db, SETTINGS_KEY).sanitized()
}

/// Adds where a chat stands to its row in a list.
pub(crate) fn describe(db: &Database, root: &str, row: &mut Value) {
    let place = db.chat_place(root, Utc::now()).unwrap_or_default();
    row["archived"] = json!(place.archived);
    row["pinned"] = json!(place.pinned);
    row["snoozed_until"] = json!(place.snoozed_until);
}

/// Whether the chat needs the person: an approval, a question, or a screen of its agent.
fn needs_person(db: &Database, root: &str, now: DateTime<Utc>) -> bool {
    let ids = db
        .conversation_member_ids(root)
        .unwrap_or_else(|_| vec![root.to_owned()]);
    let limit = chrono::Duration::milliseconds(noyce_core::presence::APPROVAL_WAIT_LIMIT_MS);
    ids.iter()
        .any(|id| crate::host_watch::waiting(id).is_some())
        || crate::approvals::global()
            .pending()
            .iter()
            .any(|it| ids.contains(&it.session_id))
        || db.awaits_approval(&ids, now - limit).unwrap_or(false)
}

/// Pins, unpins, snoozes or wakes a chat. `None` when `action` is something else.
pub(crate) fn act(db: &Database, id: &str, request: &Value) -> Option<Result<(), String>> {
    const FAILED: &str = "Could not update this chat. Try again.";
    let now = Utc::now();
    let done = match request["action"].as_str()? {
        "pin" => db.pin_chat(id, true, now),
        "unpin" => db.pin_chat(id, false, now),
        "unsnooze" => db.snooze_chat(id, None, false, now),
        "snooze" => {
            let asked = request["until"].as_str().unwrap_or_default();
            match noyce_core::tidy::snooze_until(asked, now) {
                Ok(until) => {
                    let root = db.conversation_id(id).unwrap_or_else(|_| id.to_owned());
                    db.snooze_chat(id, Some(until), needs_person(db, &root, now), now)
                }
                Err(why) => return Some(Err(why.to_owned())),
            }
        }
        _ => return None,
    };
    Some(done.map_err(|_| FAILED.to_owned()))
}

/// Brings back every snoozed chat whose time has come or that needs the person anew. Returns
/// whether the list changed.
fn wake_due(db: &Database, now: DateTime<Utc>) -> Result<bool, noyce_store::Error> {
    let mut woke = false;
    for chat in db.snoozed_chats()? {
        let waits = needs_person(db, &chat.id, now);
        match noyce_core::tidy::snooze(chat.until, chat.waited, waits, now) {
            Snooze::Sleep => {}
            Snooze::Settled => db.settle_snoozed_chat(&chat.id)?,
            Snooze::Wake => {
                db.snooze_chat(&chat.id, None, false, now)?;
                woke = true;
            }
        }
    }
    Ok(woke)
}

/// Called every second from the automation loop. What takes long runs beside it.
pub(crate) async fn tick(db: &Arc<Mutex<Database>>) {
    let (back, pass) = {
        let mut pace = pace();
        let due = |last: Option<Instant>, every| last.is_none_or(|at| at.elapsed() >= every);
        let back = due(pace.back, RETURN_EVERY);
        if back {
            pace.back = Some(Instant::now());
        }
        let pass = !pace.running && due(pace.pass, PASS_EVERY);
        if pass {
            pace.pass = Some(Instant::now());
            pace.running = true;
        }
        (back, pass)
    };
    let changed = crate::automation::store(db, move |db| {
        let woke = wake_due(db, Utc::now())?;
        Ok(back && db.restore_chats_used_again()? > 0 || woke)
    })
    .await;
    if changed == Ok(true) {
        crate::changes::notify(crate::changes::CHATS, Vec::new());
    }
    if pass {
        let db = Arc::clone(db);
        tokio::spawn(async move {
            let run = {
                let db = Arc::clone(&db);
                tokio::spawn(async move { run(&db, &wt::managed_root(), Utc::now()).await })
            };
            if run.await.is_err() {
                tracing::warn!("tidying the chat list stopped; it tries again in an hour");
            }
            pace().running = false;
        });
    }
}

/// One pass: archives what the rule says, then looks for worktrees to offer.
async fn run(db: &Arc<Mutex<Database>>, root: &Path, now: DateTime<Utc>) {
    let settings = settings(&*db.lock().await);
    if let Some(before) = settings.archive_before(now) {
        let archived = archive_finished(db, root, before, now).await;
        if archived > 0 {
            tracing::info!("archived {archived} finished chats");
            crate::changes::notify(crate::changes::CHATS, Vec::new());
        }
    }
    let offers = if settings.offer_worktrees {
        find_offers(db, root).await
    } else {
        Vec::new()
    };
    let changed = {
        let mut pace = pace();
        let changed = pace.offers != offers;
        pace.offers = offers;
        changed
    };
    if changed {
        crate::changes::notify(&["worktrees"], Vec::new());
    }
}

/// A chat old enough to archive, with what the database and the processes say about it.
struct Old {
    root: String,
    ids: Vec<String>,
    folder: Option<String>,
    holds: Holds,
}

fn old_chats(
    db: &Database,
    before: DateTime<Utc>,
    now: DateTime<Utc>,
    live: &[noyce_pty::SessionRecord],
) -> Result<Vec<Old>, noyce_store::Error> {
    let unused = db.chats_unused_since(before)?;
    if unused.is_empty() {
        return Ok(Vec::new());
    }
    let unsent = db.chats_with_unsent_messages()?;
    let workers = crate::workers::chat_labels(db);
    let his = db.jake_sessions()?;
    let live: HashSet<&str> = live
        .iter()
        .flat_map(|it| [Some(it.session_id.as_str()), it.native_id.as_deref()])
        .flatten()
        .collect();
    // The worktree of a chat on an SSH machine is not looked at from here.
    let elsewhere: HashSet<String> = crate::ssh_remote::load_sessions(db)
        .into_iter()
        .filter(|it| it.worktree.is_some())
        .map(|it| it.session_id)
        .collect();
    let mut old = Vec::new();
    for root in unused {
        let ids = db.conversation_member_ids(&root)?;
        let any = |test: &dyn Fn(&str) -> bool| ids.iter().any(|id| test(id));
        if any(&|id| his.contains(id)) {
            continue;
        }
        let folder = match db.conversation_launch(&root)? {
            Some(launch) => Some(launch.repo),
            None => db
                .get_session_focus_target(&root)?
                .and_then(|target| target.repo_root),
        };
        old.push(Old {
            holds: Holds {
                running: any(&|id| live.contains(id)),
                waiting: needs_person(db, &root, now),
                queued: any(&|id| unsent.contains(id)),
                worker: any(&|id| workers.contains_key(id)),
                unfinished: any(&|id| elsewhere.contains(id)),
            },
            root,
            ids,
            folder,
        });
    }
    Ok(old)
}

async fn archive_finished(
    db: &Arc<Mutex<Database>>,
    root: &Path,
    before: DateTime<Utc>,
    now: DateTime<Utc>,
) -> usize {
    // Without the list of running agents nothing can be called finished.
    let Ok(Ok(live)) = tokio::task::spawn_blocking(noyce_pty::try_list_active_sessions).await
    else {
        return 0;
    };
    let Ok(old) = crate::automation::store(db, move |db| old_chats(db, before, now, &live)).await
    else {
        return 0;
    };
    let mut archived = 0;
    for mut chat in old {
        if !chat.holds.none() {
            continue;
        }
        let record = chat.ids.iter().find_map(|id| wt::load_record(root, id));
        chat.holds.unfinished = match record {
            Some(record) => !awake(Path::new(&record.repo)) || facts(&record).await.unfinished(),
            None => {
                let folder = chat.folder.take();
                tokio::task::spawn_blocking(move || folder.is_some_and(|it| own_worktree(&it)))
                    .await
                    .unwrap_or(true)
            }
        };
        if !chat.holds.none() {
            continue;
        }
        let id = chat.root;
        if crate::automation::store(db, move |db| db.archive_chat_by_rule(&id, now)).await
            == Ok(true)
        {
            archived += 1;
        }
    }
    archived
}

/// The folder can be read without starting a WSL distribution that is stopped.
pub(crate) fn awake(folder: &Path) -> bool {
    let text = folder.to_string_lossy().replace('/', "\\").to_lowercase();
    let Some(distro) = ["\\\\wsl.localhost\\", "\\\\wsl$\\"]
        .iter()
        .find_map(|share| text.strip_prefix(share))
        .and_then(|rest| rest.split('\\').next())
    else {
        return true;
    };
    noyce_platform::wsl::running_distros_recent()
        .iter()
        .any(|it| it.eq_ignore_ascii_case(distro))
}

/// A worktree the person or an agent made without Noyce. Noyce does not know what it was cut
/// from, so it counts as unfinished for as long as it is there.
fn own_worktree(folder: &str) -> bool {
    let folder = Path::new(folder);
    if !awake(folder) {
        return true;
    }
    // In a linked worktree `.git` is a file that names its entry in the repository.
    folder.ancestors().find_map(|it| {
        let git = it.join(".git");
        git.exists().then(|| {
            std::fs::read_to_string(git)
                .is_ok_and(|text| text.replace('\\', "/").contains("/worktrees/"))
        })
    }) == Some(true)
}

/// Asks Git what is in a worktree Noyce made. A question Git cannot answer stays open.
async fn facts(record: &WorktreeRecord) -> WorktreeFacts {
    let path = Path::new(&record.path);
    let base = if record.base_branch.is_empty() {
        &record.base_commit
    } else {
        &record.base_branch
    };
    let unmerged = wt::branch_unmerged_commits(Path::new(&record.repo), &record.branch, base).await;
    if !path.is_dir() {
        return WorktreeFacts {
            unmerged,
            ..WorktreeFacts::default()
        };
    }
    let made = format!("{}..HEAD", record.base_commit);
    WorktreeFacts {
        exists: true,
        own_branch: wt::git(path, &["symbolic-ref", "--short", "-q", "HEAD"])
            .await
            .is_ok_and(|branch| branch.trim() == record.branch),
        clean: wt::git(path, &["status", "--porcelain", "--untracked-files=normal"])
            .await
            .ok()
            .map(|changes| changes.trim().is_empty()),
        commits: wt::git(path, &["rev-list", "--count", &made])
            .await
            .ok()
            .and_then(|count| count.trim().parse().ok()),
        unmerged,
    }
}

/// Whether everything done in this worktree is merged and nothing in it would be lost.
pub(crate) async fn spent(record: &WorktreeRecord) -> bool {
    awake(Path::new(&record.repo)) && facts(record).await.spent()
}

async fn find_offers(db: &Arc<Mutex<Database>>, root: &Path) -> Vec<Offer> {
    let (kept, workers) = {
        let db = db.lock().await;
        let kept: BTreeSet<String> = load(&db, KEPT_KEY);
        (kept, crate::workers::chat_labels(&db))
    };
    let folder = root.to_owned();
    let records = tokio::task::spawn_blocking(move || wt::record_index(&folder))
        .await
        .unwrap_or_default();
    let mut offers = Vec::new();
    for (id, record) in records {
        // Workers' worktrees have a cleanup of their own, in the Workers pane.
        if kept.contains(&id)
            || workers.contains_key(&id)
            // First: looking for its agents reads the folder, which would start a stopped WSL.
            || !awake(Path::new(&record.repo))
            || wt::in_use(&record)
            || !spent(&record).await
        {
            continue;
        }
        let title = {
            let db = db.lock().await;
            crate::conversation_title(&db, &id)
        };
        offers.push(Offer {
            session_id: id,
            title,
            branch: record.branch,
            base_branch: record.base_branch,
            path: record.path,
        });
    }
    offers.sort_by(|a, b| a.branch.cmp(&b.branch));
    offers
}

/// `GET /api/v1/settings/tidy`
pub(crate) async fn settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<TidySettings>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(settings(&*state.db.lock().await)))
}

/// `POST /api/v1/settings/tidy`
pub(crate) async fn settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(asked): Json<TidySettings>,
) -> Result<Json<TidySettings>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let saved = asked.sanitized();
    let text = serde_json::to_string(&saved).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    state
        .db
        .lock()
        .await
        .conn_execute_pref(SETTINGS_KEY, &text)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let mut pace = pace();
    // What was just turned on starts now, not within the hour.
    pace.pass = None;
    Ok(Json(saved))
}

/// `GET /api/v1/tidy/worktrees`: what the last pass found.
pub(crate) async fn worktrees_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let wanted = settings(&*state.db.lock().await).offer_worktrees;
    let offers = if wanted {
        pace().offers.clone()
    } else {
        Vec::new()
    };
    Ok(Json(json!({ "worktrees": offers })))
}

/// What the person decided about the worktrees they were offered.
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Decision {
    remove: Vec<String>,
    keep: Vec<String>,
    /// Worktrees to delete with whatever is in them, each with what the person was shown.
    delete: Vec<crate::tidy_review::Seen>,
}

/// `POST /api/v1/tidy/worktrees`: removes the worktrees the person chose and stops offering
/// those they keep. Each one is checked again right before it goes.
pub(crate) async fn worktrees_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(decision): Json<Decision>,
) -> Result<Json<Value>, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(
        decide(&state.db, &wt::managed_root(), decision, wt::may_be_in_use).await,
    ))
}

async fn decide(
    db: &Arc<Mutex<Database>>,
    root: &Path,
    decision: Decision,
    busy: fn(&WorktreeRecord) -> bool,
) -> Value {
    if !decision.keep.is_empty() {
        let db = db.lock().await;
        let mut kept: BTreeSet<String> = load(&db, KEPT_KEY);
        // A worktree that is gone needs no mark.
        kept.retain(|id| wt::load_record(root, id).is_some());
        kept.extend(decision.keep.iter().cloned());
        let saved = serde_json::to_string(&kept)
            .is_ok_and(|text| db.conn_execute_pref(KEPT_KEY, &text).is_ok());
        if !saved {
            return json!({"removed": [], "failed": [], "message": "Your choice could not be saved. Try again."});
        }
    }
    let (mut removed, mut failed) = (Vec::new(), Vec::new());
    for id in &decision.remove {
        match crate::worktree_api::remove_spent(db, root, id, busy).await {
            Ok(branch) => removed.push(json!({"session_id": id, "branch": branch})),
            Err(why) => failed.push(json!({"session_id": id, "message": why.to_string()})),
        }
    }
    for seen in &decision.delete {
        let id = &seen.session_id;
        match crate::worktree_api::remove_seen(db, root, seen, busy).await {
            Ok((branch, commit)) => {
                removed.push(json!({"session_id": id, "branch": branch, "commit": commit}));
            }
            Err(why) => failed.push(json!({"session_id": id, "message": why.to_string()})),
        }
    }
    pace().offers.retain(|it| {
        let id = &it.session_id;
        !decision.keep.contains(id)
            && !decision.remove.contains(id)
            && !decision.delete.iter().any(|seen| seen.session_id == *id)
    });
    json!({"removed": removed, "failed": failed})
}

#[cfg(test)]
#[path = "tidy_tests.rs"]
mod tests;
