//! The chats that were running when Noyce or the computer went down, and opening them again.
//!
//! There is no store of its own: a session record whose process is gone at the first look after a
//! start gets [`noyce_pty::ExitInfo::at_start`] in its exit record. The chat stays on the list until
//! it is reopened, the person dismisses it, or the exit record is old enough to be deleted.
//! Nothing here starts an agent by itself.

use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Puts the chat of the lost `host` on the list. False when Noyce looks after it in another way:
/// a scheduled task or bot run goes on with its own access.
pub(crate) async fn keep(db: &Arc<Mutex<Database>>, host: &str) -> bool {
    if crate::automation_runs::env_for_host(&*db.lock().await, host).is_some() {
        return false;
    }
    let Some(info) = noyce_pty::read_exit_info(host) else {
        return false;
    };
    noyce_pty::write_exit_info(
        host,
        &noyce_pty::ExitInfo {
            at_start: true,
            ..info
        },
    );
    true
}

/// A chat on the list.
struct Closed {
    chat: String,
    host: String,
    worker: Option<crate::lead::Mine>,
    row: Value,
}

fn closed(db: &Database, live: &[noyce_pty::SessionRecord]) -> Vec<Closed> {
    let mut hidden = db.hidden_conversations().unwrap_or_default();
    hidden.extend(db.private_chat_ids().unwrap_or_default());
    let his = db.jake_sessions().unwrap_or_default();
    let background: std::collections::HashSet<String> = crate::automation_runs::load(db)
        .unwrap_or_default()
        .into_iter()
        .flat_map(|run| [Some(run.session_id), run.native_id])
        .flatten()
        .collect();
    let mut found: Vec<Closed> = noyce_pty::closed_at_start()
        .into_iter()
        .filter_map(|(host, info)| {
            let chat = db.conversation_id(&host).ok()?;
            let runs = |id: &str| live.iter().any(|record| record.session_id == id);
            let newer = db
                .conversation_target(&chat)
                .ok()
                .flatten()
                .is_some_and(|(latest, _, _)| latest != host);
            let archived = db
                .chat_presentation(&chat)
                .is_ok_and(|(_, archived)| archived);
            if newer
                || background.contains(&host)
                || background.contains(&chat)
                || archived
                || runs(&host)
                || runs(&chat)
                || hidden.contains(&chat)
                || his.contains(&chat)
                || his.contains(&host)
            {
                return None;
            }
            let launch = db.conversation_launch(&chat).ok().flatten()?;
            if std::path::Path::new(&launch.repo) == crate::jake::folder() {
                return None;
            }
            // Somebody paused it, so it was not running.
            let paused = crate::workers::pause_of(db, &chat)
                .or_else(|| crate::orchestration::pause_of(db, &chat))
                .is_some_and(|(_, pause)| !pause.lost);
            if paused {
                return None;
            }
            let worker = crate::lead::worker_in(db, &chat)
                .filter(|it| matches!(it.state.as_str(), "paused" | "pausing"));
            let title = db.chat_title(&chat).ok().flatten();
            Some(Closed {
                row: json!({
                    "session_id": chat,
                    "title": title,
                    "agent": launch.agent,
                    "worker": worker.is_some(),
                    "closed_at": info.at,
                    "reason": info.resume_error,
                }),
                chat,
                host,
                worker,
            })
        })
        .collect();
    found.sort_by(|a, b| a.chat.cmp(&b.chat));
    found
}

async fn list(db: &Arc<Mutex<Database>>) -> Vec<Closed> {
    let db = Arc::clone(db);
    // Files and process checks block.
    tokio::task::spawn_blocking(move || {
        let live = noyce_pty::list_active_sessions();
        closed(&db.blocking_lock(), &live)
    })
    .await
    .unwrap_or_default()
}

fn save(host: &str, change: impl FnOnce(&mut noyce_pty::ExitInfo)) {
    if let Some(mut info) = noyce_pty::read_exit_info(host) {
        change(&mut info);
        noyce_pty::write_exit_info(host, &info);
    }
}

/// Opens one chat again as Resume does, with the access it had. A worker waits for a message
/// unless `go_on`.
async fn open(db: &Arc<Mutex<Database>>, it: &Closed, go_on: bool) -> Result<(), String> {
    if let Some(worker) = &it.worker {
        if worker.state == "pausing" {
            return Err("Noyce is still looking after this worker. Try again in a moment.".into());
        }
        if go_on {
            return crate::pause::go_on(db, worker).await;
        }
        let _one = crate::pause::WAKING.lock().await;
        return crate::pause::wake_worker(db, worker, &it.chat).await;
    }
    let _one = crate::pause::WAKING.lock().await;
    crate::resume_conversation(db, &it.chat)
        .await
        .map(drop)
        .map_err(|error| match error {
            crate::HandoffError::UnsupportedTarget => {
                "This agent cannot go on with an earlier conversation. Start it again in a new chat."
                    .to_owned()
            }
            error => error.to_string(),
        })
}

/// `reopen_list`, `reopen_chats` (`sessions`, `workers_go_on`) and `reopen_dismiss` (`sessions`).
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request["type"].as_str().unwrap_or_default();
    let all = list(db).await;
    if kind == "reopen_list" {
        let rows: Vec<Value> = all.into_iter().map(|it| it.row).collect();
        return json!({"type": kind, "chats": rows});
    }
    let Some(asked) = request["sessions"].as_array() else {
        return json!({"type": "error", "message": "Choose the chats."});
    };
    let chosen: Vec<Closed> = all
        .into_iter()
        .filter(|it| asked.iter().any(|id| id == it.chat.as_str()))
        .collect();
    if kind == "reopen_dismiss" {
        for it in &chosen {
            save(&it.host, |info| info.at_start = false);
        }
        return json!({"type": kind, "sessions": chosen.iter().map(|it| &it.chat).collect::<Vec<_>>()});
    }
    // What went wrong last time says nothing about this one.
    for it in &chosen {
        save(&it.host, |info| info.resume_error = None);
    }
    let sessions: Vec<String> = chosen.iter().map(|it| it.chat.clone()).collect();
    let go_on = request["workers_go_on"].as_bool() == Some(true);
    let me = Arc::clone(db);
    // One after another, and longer than a caller waits: the list tells how far it is.
    let work = tokio::spawn(async move {
        for it in chosen {
            let done = open(&me, &it, go_on).await;
            save(&it.host, |info| match done {
                Ok(()) => info.at_start = false,
                Err(why) => info.resume_error = Some(why),
            });
        }
    });
    let done = tokio::time::timeout(crate::lead::ANSWER_WITHIN, work)
        .await
        .is_ok();
    json!({"type": kind, "sessions": sessions, "done": done})
}

#[cfg(test)]
#[path = "reopen_tests.rs"]
mod tests;
