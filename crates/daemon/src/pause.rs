//! Pausing a worker and going on with it later (ADR 0070, "Pause and resume").
//!
//! One path for one-task workers (`workers.rs`) and those of a plan (`orchestration.rs`). A pause
//! is a message from the main chat that asks the worker to end its step, commit and write down
//! what is next; once its turn has ended, or after [`LIMIT`], its session is stopped the way Stop
//! does it. Resume reopens the same chat and tells the worker to go on.
//!
//! Noyce itself commits, deletes and resets nothing: what the worker left uncommitted stays in its
//! folder, and the pause says so.

use crate::lead::Mine;
use chrono::{DateTime, Utc};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// Where a worker writes what is done and what is next.
const STATE_FILE: &str = ".noyce/worker/STATE.md";
/// How long a worker gets to end its step.
const LIMIT: Duration = Duration::from_secs(180);
const ASK: &str = "Pause now. End the step you are in, stop everything you started (servers, tests, builds, helpers of your own), and commit your work with a message that starts with \"wip:\". Then write what is done and what is next into .noyce/worker/STATE.md and end your turn. Start nothing new: you go on from that file later.";
const GO_ON: &str = "Go on with your task. Read .noyce/worker/STATE.md first, if it is there: it says what is done and what is next. The task itself is in .noyce/worker/TASK.md.";

/// Agents are started again one after another: ten at once would take the whole computer.
pub(crate) static WAKING: Mutex<()> = Mutex::const_new(());

/// A worker on its way to a pause, or paused.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Pause {
    /// The message that asks for the pause: the only one the worker still gets.
    pub(crate) message: String,
    pub(crate) asked_at: String,
    /// It is stopped at the next look, without waiting for the end of its turn.
    pub(crate) now: bool,
    /// Its first task is still being handed over; stopping in the middle would start it again.
    pub(crate) unsent: bool,
    /// Its agent closed with Noyce or the computer, and nobody asked for a pause.
    pub(crate) lost: bool,
    /// The note on what is next that was there before, to tell a new one from it.
    pub(crate) state: Option<u64>,
    /// Its screen at the last look.
    pub(crate) screen: Option<u64>,
    /// What became of it, in plain words.
    pub(crate) note: Option<String>,
}

/// Digest of the worker's note on what is next. Its content tells whether it is new: the clock of
/// another machine, or of WSL, does not.
async fn state_of(cwd: &str) -> Option<u64> {
    let bytes = crate::ssh_host::read_file(&Path::new(cwd).join(STATE_FILE))
        .await
        .ok()?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    (!text.is_empty()).then(|| crate::workers::digest_of(&[text]))
}

/// How many files in the worker's folder are not committed; `None` when Git could not say.
async fn unsaved(cwd: &str) -> Option<usize> {
    if cwd.is_empty() {
        return None;
    }
    crate::worktree_session::git(
        Path::new(cwd),
        &["--no-optional-locks", "status", "--porcelain", "-uall"],
    )
    .await
    .ok()
    .map(|out| out.lines().count())
}

impl Pause {
    /// Call it where the worker runs (`ssh_host::scoped_session`), before `message` goes out.
    pub(crate) async fn ask(cwd: &str, message: &str, now: bool) -> Self {
        Self {
            message: message.to_owned(),
            asked_at: Utc::now().to_rfc3339(),
            now,
            state: state_of(cwd).await,
            ..Self::default()
        }
    }

    /// The pause of a worker whose agent closed with Noyce or the computer.
    pub(crate) fn lost() -> Self {
        Self {
            now: true,
            lost: true,
            ..Self::default()
        }
    }

    /// The pause of a worker whose agent was closed because the person went back in its chat.
    pub(crate) fn went_back() -> Self {
        Self {
            note: Some(
                "Its chat went back to an earlier message. It goes on with the next one there."
                    .to_owned(),
            ),
            ..Self::default()
        }
    }

    fn say(&self, files: Option<usize>, saved: bool, late: bool) -> String {
        let first = if self.lost {
            "Its agent closed when Noyce or the computer restarted."
        } else {
            "Paused."
        };
        let files = match files {
            Some(0) if saved => "Its work is saved.".to_owned(),
            Some(0) => "Nothing is uncommitted.".to_owned(),
            Some(1) => "1 file is not committed; it is still in its folder.".to_owned(),
            Some(n) => format!("{n} files are not committed; they are still in its folder."),
            None => "Noyce could not check its folder for files that are not committed.".to_owned(),
        };
        let note = if saved || self.lost {
            ""
        } else if late {
            " It did not end its step within 3 minutes and left no note on what is next."
        } else {
            " It left no note on what is next."
        };
        format!("{first} {files}{note}")
    }
}

/// One look at a worker that is to pause: stops it once its turn has ended, the time is up or the
/// person does not want to wait. Returns what is known now, and whether it is paused.
pub(crate) async fn settle(
    host: &dyn crate::workers::Host,
    session: &str,
    cwd: &str,
    pause: &Pause,
    now: DateTime<Utc>,
) -> (Pause, bool) {
    let mut pause = pause.clone();
    let Ok(probe) = host.probe(session).await else {
        return (pause, false);
    };
    let late = !pause.lost
        && DateTime::parse_from_rfc3339(&pause.asked_at)
            .is_ok_and(|at| (now - at.to_utc()).to_std().unwrap_or_default() >= LIMIT);
    let saved = !pause.lost
        && state_of(cwd)
            .await
            .is_some_and(|it| Some(it) != pause.state);
    let screen = crate::workers::digest_of(&probe.tail);
    let still = pause.screen.replace(screen) == Some(screen);
    let ended = !probe.alive || (saved && still && probe.busy != Some(true));
    if !late && (pause.unsent || !(pause.now || ended)) {
        return (pause, false);
    }
    // An agent that Noyce itself has started again meanwhile stays: it waits at its prompt.
    if !pause.lost
        && let Err(why) = host.stop(session).await
    {
        pause.note = Some(why);
        return (pause, false);
    }
    pause.note = Some(pause.say(unsaved(cwd).await, saved, late));
    (pause, true)
}

/// Said about a worker whose agent is only just being started.
pub(crate) const STARTING: &str = "It is being started. Try again in a moment.";

/// Whether the worker in `chat` is paused, or on its way there, and the message `id` has to wait.
pub(crate) fn holds(db: &Database, chat: &str, id: &str) -> bool {
    crate::workers::pause_of(db, chat)
        .or_else(|| crate::orchestration::pause_of(db, chat))
        .is_some_and(|(paused, pause)| paused || pause.message != id)
}

// ---- commands -----------------------------------------------------------------------------------

fn row(worker: &Mine, state: &str, message: &str) -> Value {
    json!({
        "plan_id": worker.plan_id,
        "worker_id": worker.id,
        "state": state,
        "message": message,
    })
}

/// `workers_pause`: one worker, those of a plan, or all of the main chat in `lead_id`.
pub(crate) async fn pause(db: &Arc<Mutex<Database>>, request: &Value) -> Result<Value, String> {
    let now = request["now"].as_bool() == Some(true);
    let one = crate::lead::field(request, "worker_id");
    let plan = crate::lead::field(request, "plan_id");
    let caller = crate::lead::field(request, "lead_id").unwrap_or_default();
    let found = crate::lead::mine(&*db.lock().await, caller, plan, one)?;
    // Whoever pauses all of them wants none to start in their place.
    let held = one.is_none() && crate::orchestration::hold(db, caller, plan, true).await?;
    let mut replies = Vec::new();
    let mut posts = Vec::new();
    for worker in found.iter().filter(|it| it.running) {
        let pausing = worker.state == "pausing";
        if pausing && !now {
            replies.push(row(worker, "pausing", "It is already on its way."));
            continue;
        }
        let id = crate::lead::message_id(replies.len());
        match worker.plan_id.as_deref() {
            Some(plan) => crate::orchestration::pause_worker(db, plan, &worker.id, &id, now).await,
            None => {
                crate::workers::Supervisor::live(db)
                    .pause(&worker.id, &id, now)
                    .await
            }
        }?;
        if let Some(chat) = worker.session_id.clone().filter(|_| !now) {
            posts.push((chat, id));
        }
        replies.push(row(
            worker,
            "pausing",
            if now {
                "It is stopped in a moment. Its folder stays."
            } else {
                "It ends its step, commits and notes what is next. After 3 minutes it is stopped anyway. Its folder stays."
            },
        ));
    }
    if replies.is_empty() && !held {
        if one.is_some() && found.iter().any(|it| it.state == "starting") {
            return Err(STARTING.to_owned());
        }
        return Err("No worker is running here, so there is nothing to pause.".to_owned());
    }
    crate::lead::post(db, &posts, ASK).await?;
    crate::lead::hurry(db, posts, true).await;
    Ok(json!({"type": "workers_pause", "workers": replies}))
}

/// `workers_resume`: the counterpart of [`pause`]. A worker named by itself may also have failed.
pub(crate) async fn resume(db: &Arc<Mutex<Database>>, request: &Value) -> Result<Value, String> {
    let one = crate::lead::field(request, "worker_id");
    let plan = crate::lead::field(request, "plan_id");
    let caller = crate::lead::field(request, "lead_id").unwrap_or_default();
    let mut found = crate::lead::mine(&*db.lock().await, caller, plan, one)?;
    let held = one.is_none() && crate::orchestration::hold(db, caller, plan, false).await?;
    found.retain(|it| one.is_some() || it.state == "paused");
    if one.is_some()
        && let Some(worker) = found.first()
    {
        match worker.state.as_str() {
            "paused" => {}
            "pausing" => {
                return Err(
                    "It is still on its way to the pause. Try again in a moment.".to_owned(),
                );
            }
            "failed" => {
                if let Some(why) = worker.closed {
                    return Err(why.to_owned());
                }
            }
            _ if worker.running => return Err("This worker is already at work.".to_owned()),
            _ => {
                return Err(worker
                    .closed
                    .unwrap_or("It has finished. Send it a message to give it more to do.")
                    .to_owned());
            }
        }
    }
    if found.is_empty() && !held {
        return Err("No worker is paused here.".to_owned());
    }
    let (tell, mut told) = tokio::sync::mpsc::unbounded_channel();
    let (all, me) = (found.clone(), Arc::clone(db));
    // It goes on by itself when starting the agents takes longer than a caller waits.
    tokio::spawn(async move {
        for (at, worker) in all.into_iter().enumerate() {
            let _ = tell.send((at, go_on(&me, &worker).await));
        }
    });
    let mut replies: Vec<Value> = found
        .iter()
        .map(|it| {
            row(
                it,
                "paused",
                "It is being started. Its status shows when it is at work.",
            )
        })
        .collect();
    let _ = tokio::time::timeout(crate::lead::ANSWER_WITHIN, async {
        while let Some((at, done)) = told.recv().await {
            replies[at] = match done {
                Ok(()) => row(&found[at], "running", "It goes on where it stopped."),
                Err(why) => row(&found[at], &found[at].state, &why),
            };
        }
    })
    .await;
    Ok(json!({"type": "workers_resume", "workers": replies}))
}

/// Reopens the chat of a paused or failed worker, counts it as running again and tells it to go
/// on. A worker that cannot be reopened stays as it is and says why.
pub(crate) async fn go_on(db: &Arc<Mutex<Database>>, worker: &Mine) -> Result<(), String> {
    let _one = WAKING.lock().await;
    let chat = worker
        .session_id
        .as_deref()
        .ok_or("This worker has not started yet.")?;
    // Somebody else may have resumed it while it waited for its turn.
    if crate::lead::state_in(&*db.lock().await, chat).is_none_or(|it| it != worker.state) {
        return Ok(());
    }
    let limit = {
        let guard = db.lock().await;
        crate::workers::used_up(&guard, &worker.agent).or_else(|| {
            let plan = worker.plan_id.as_deref()?;
            crate::orchestration::limit_reached(&guard, plan)
        })
    };
    let woken = match limit {
        Some(why) => Err(why),
        None => wake_worker(db, worker, chat).await,
    };
    if let Err(why) = woken {
        note(db, worker, &why).await;
        return Err(why);
    }
    // Waiting in the queue before the worker counts as running, so a restart loses neither.
    let id = crate::lead::message_id(0);
    let post = [(chat.to_owned(), id.clone())];
    crate::lead::post(db, &post, GO_ON).await?;
    crate::lead::Before::message(db, chat, &id, true)
        .await
        .delivered(db)
        .await;
    crate::lead::hurry(db, post.into(), false).await;
    Ok(())
}

async fn note(db: &Arc<Mutex<Database>>, worker: &Mine, why: &str) {
    match worker.plan_id.as_deref() {
        Some(plan) => crate::orchestration::note_pause(db, plan, &worker.id, why).await,
        None => {
            crate::workers::Supervisor::live(db)
                .note_pause(&worker.id, why)
                .await;
        }
    }
}

/// Starts the agent of `worker` again, with the access and the model it had and never more.
pub(crate) async fn wake_worker(
    db: &Arc<Mutex<Database>>,
    worker: &Mine,
    chat: &str,
) -> Result<(), String> {
    if crate::workers::is_live(db, chat).await {
        return Ok(());
    }
    let model = worker.model.as_deref();
    crate::project_trust::unwatched_chat(db, chat, async {
        if crate::ssh_remote::find_session(db, chat).await.is_some() {
            let reply = crate::ssh_remote::resume(db, chat, Some(model)).await;
            return match reply["type"].as_str() {
                Some("error") => Err(reply["message"]
                    .as_str()
                    .unwrap_or("The agent could not be started on its machine. Try again.")
                    .to_owned()),
                _ => Ok(()),
            };
        }
        let (agent, _) = crate::workers::split_environment(&worker.agent);
        // These two cannot reopen a conversation: they start anew in the same folder, where the
        // task and the note on what is next are. One that speaks ACP can.
        let speaks_acp = db
            .lock()
            .await
            .conversation_launch(chat)
            .ok()
            .flatten()
            .is_some_and(|launch| launch.agent == "acp");
        if let Some(profile) = agent.strip_prefix("generic-cli:").filter(|_| !speaks_acp) {
            noyce_pty::forget_exit(chat);
            return crate::api::generic_cli::start_again(db, chat, profile).await;
        }
        if agent == "opencode" {
            noyce_pty::forget_exit(chat);
            return start_opencode(db, chat, &worker.cwd, model).await;
        }
        crate::resume_conversation(db, chat)
            .await
            .map(drop)
            .map_err(|error| error.to_string())
    })
    .await
}

async fn start_opencode(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    cwd: &str,
    model: Option<&str>,
) -> Result<(), String> {
    let folder = Path::new(cwd);
    let model = crate::model_catalog::launch_model("opencode", model, cwd).await?;
    let env = {
        let guard = db.lock().await;
        let profile = guard.conversation_profile(chat).ok().flatten();
        crate::profiles::resolve_profile_env(&guard, "opencode", folder, profile.as_deref())?.1
    };
    noyce_pty::launch_session_with_env(chat, "opencode", folder, model.as_deref(), None, &env)
        .await
        .map(drop)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "pause_tests.rs"]
mod tests;
