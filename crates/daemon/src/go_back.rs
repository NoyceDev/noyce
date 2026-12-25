//! What each turn changed, and going back: a chat goes on from before one of the person's
//! messages, alone or with the files of its folder as they were then. For the console and the
//! person's own devices only; no agent, bot or automation is offered any of it.
//!
//! Files are put back only from a list the person has seen, only files that this chat's own
//! turns changed, and never while somebody works in the folder. A picture of the moment before
//! stays for Undo. Commits and branches are never touched.

use crate::file_picture::{self as pictures, Difference, Picture, Place, Problem};
use crate::{agent_copy, reads, turn_files};
use chrono::Utc;
use futures_util::StreamExt as _;
use noyce_store::{ConversationLaunch, Database, GoBack, ShownMessage, TurnFiles};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;
type Answer = Result<Value, String>;

/// Messages of an earlier version sent at once.
const PAGE: u32 = 200;
/// File names listed by name; the count is always whole.
const MAX_LIST: usize = 1000;

const READ: &str = "Noyce could not read this chat. Try again.";
const GONE: &str = "That message is not in this chat any more. Reload the chat and try again.";
const NOT_KEPT: &str = "The files of this turn are no longer kept.";
const BUSY: &str =
    "The agent is still at work. Stop it or wait until it has finished, then send again.";
const OFF: &str = "Keeping the files of each turn is turned off in Settings, General, so Noyce has no picture of them.";
const NO_GIT: &str = "This folder is not in a Git repository, so its files are not kept.";

/// Answers `chat_turns`, `turn_diff`, `chat_version`, `go_back_look`, `go_back` and
/// `go_back_undo`.
pub(crate) async fn command(db: &Db, request: &Value) -> Value {
    let kind = request["type"].as_str().unwrap_or_default().to_owned();
    let Some(id) = request["session_id"]
        .as_str()
        .filter(|id| !id.trim().is_empty() && id.len() <= 256)
    else {
        return json!({ "type": "error", "message": "Pick a chat, then try again." });
    };
    let answer = if crate::ssh_remote::is_ssh_session_id(id) || crate::ssh_host::scoped().is_some()
    {
        // Its agent runs in a terminal there: Noyce has neither its messages nor its files.
        match kind.as_str() {
            "chat_turns" => Ok(json!({ "turns": [], "versions": [] })),
            _ => Err("Noyce keeps no messages or files of chats on an SSH machine.".to_owned()),
        }
    } else {
        match kind.as_str() {
            "chat_turns" => turns(db, id).await,
            "turn_diff" => turn_diff(db, id, request).await,
            "chat_version" => version(db, id, request).await,
            "go_back_look" => look(db, id, request).await,
            "go_back" => go_back(db, id, request).await,
            _ => undo(db, id, request).await,
        }
    };
    match answer {
        Ok(mut answer) => {
            answer["type"] = json!(kind);
            answer["session_id"] = json!(id);
            answer
        }
        Err(message) => json!({ "type": "error", "message": message }),
    }
}

/// Whether the person went back in a chat after message `seq` was stored.
pub(crate) async fn since(db: &Db, id: &str, seq: i64) -> bool {
    let id = id.to_owned();
    let read = reads::read(db, move |db| db.went_back_since(&id, seq)).await;
    matches!(read, Some(Ok(true)))
}

async fn read<T: Send + 'static>(
    db: &Db,
    read: impl FnOnce(&Database) -> Result<T, noyce_store::Error> + Send + 'static,
) -> Result<T, String> {
    match reads::read(db, read).await {
        Some(Ok(value)) => Ok(value),
        _ => Err(READ.to_owned()),
    }
}

/// Every turn of the chat whose files are kept, and those it says why not.
async fn chat_turns(db: &Db, id: &str) -> Result<Vec<TurnFiles>, String> {
    let id = id.to_owned();
    read(db, move |db| db.chat_turn_files(&db.conversation_id(&id)?)).await
}

async fn turns(db: &Db, id: &str) -> Answer {
    let kept = chat_turns(db, id).await?;
    let id = id.to_owned();
    let cuts = read(db, move |db| db.chat_cuts(&id)).await?;
    let can_undo = |turn: &String| {
        kept.iter()
            .any(|row| row.id == *turn && row.before.is_some() && row.after.is_some())
    };
    let versions: Vec<Value> = cuts
        .iter()
        .map(|cut| {
            json!({
                "id": cut.id,
                "at": cut.at,
                "after_event": cut.after_event,
                "messages": cut.messages,
                "undo": cut.undo.as_ref().is_some_and(can_undo),
            })
        })
        .collect();
    let turns: Vec<Value> = kept
        .iter()
        .filter(|turn| turn.event_id.is_some() && turn.ended_at.is_some())
        .map(|turn| {
            json!({
                "id": turn.id,
                "event_id": turn.event_id,
                "ended_at": turn.ended_at,
                "files": turn.files,
                "added": turn.added,
                "removed": turn.removed,
                "note": turn.note,
                "shared": turn.shared,
            })
        })
        .collect();
    Ok(json!({ "turns": turns, "versions": versions }))
}

fn name(path: &[u8]) -> String {
    String::from_utf8_lossy(path).into_owned()
}

/// The diff of one turn alone, in the shape of the Changes pane.
async fn turn_diff(db: &Db, id: &str, request: &Value) -> Answer {
    let wanted = request["turn"].as_str().unwrap_or_default();
    let turn = chat_turns(db, id)
        .await?
        .into_iter()
        .find(|turn| turn.id == wanted)
        .ok_or(NOT_KEPT)?;
    let (Some(before), Some(after)) = (&turn.before, &turn.after) else {
        return Err(turn.note.unwrap_or_else(|| NOT_KEPT.to_owned()));
    };
    let told = |problem: Problem| problem.to_string();
    let place = turn_files::place_of(&turn).await.map_err(told)?;
    if !pictures::exists(&place, before).await || !pictures::exists(&place, after).await {
        return Err(NOT_KEPT.to_owned());
    }
    let mut files = pictures::differences(&place, before, after)
        .await
        .map_err(told)?;
    let path = request["path"].as_str();
    if let Some(path) = path {
        files.retain(|file| name(&file.path) == path);
        if files.is_empty() {
            return Err("This turn did not change that file.".to_owned());
        }
    }
    let context = request["context"]
        .as_u64()
        .and_then(|lines| u32::try_from(lines).ok());
    let (mut diff, whole) = pictures::text(&place, before, after, path, context)
        .await
        .map_err(told)?;
    if !whole {
        // Each file is asked for by itself then, as in the Changes pane.
        diff.clear();
    }
    let counts = noyce_core::gitchanges::per_file_counts(&diff);
    let files: Vec<Value> = files
        .iter()
        .map(|file| {
            let path = name(&file.path);
            let count = counts.iter().find(|count| count.path == path);
            json!({
                "path": path,
                "old_path": null,
                "state": match (&file.from, &file.to) {
                    (None, _) => "added",
                    (_, None) => "deleted",
                    _ => "modified",
                },
                "staged": false,
                "unstaged": false,
                "added": count.map_or(0, |count| count.added),
                "removed": count.map_or(0, |count| count.removed),
                "binary": count.is_some_and(|count| count.binary),
                "counted": count.is_some(),
            })
        })
        .collect();
    Ok(json!({
        "turn": turn.id,
        "diff": diff,
        "truncated": !whole,
        "files": files,
        "shared": turn.shared,
    }))
}

/// One page of the messages of an earlier version, newest page first.
async fn version(db: &Db, id: &str, request: &Value) -> Answer {
    let text = |key: &str| request[key].as_str().map(str::to_owned);
    let (id, version, event, before) =
        (id.to_owned(), text("id"), text("event_id"), text("before"));
    let found = read(db, move |db| {
        let version = match (version, event) {
            (Some(version), _) => Some(version),
            (None, Some(event)) => db.chat_version_with(&id, &event)?,
            _ => None,
        };
        let Some(version) = version else {
            return Ok(None);
        };
        let rows = db.chat_version(&id, &version, PAGE, before.as_deref())?;
        Ok(Some((version, rows)))
    });
    let (version, rows) = found.await?.ok_or(GONE)?;
    let more = rows.len() == PAGE as usize;
    // The oldest one read, which cleaning the list up for reading may leave out.
    let first = rows.first().map(|(_, event)| event.event_id.clone());
    let (events, _) = crate::remote::clean_and_serialize_chat_events(rows, None);
    Ok(json!({ "id": version, "events": events, "before": first.filter(|_| more) }))
}

/// The chat and the message to go back to before.
struct Chat {
    root: String,
    event: String,
    message: ShownMessage,
    /// What the chat goes on with.
    launch: ConversationLaunch,
}

async fn chat(db: &Db, id: &str, request: &Value) -> Result<Chat, String> {
    let event = request["event_id"].as_str().ok_or(GONE)?.to_owned();
    // An agent Noyce runs is bound to its chat first: that is a write, and the read cannot.
    crate::remote::sync_bindings(db).await;
    let id = id.to_owned();
    let wanted = event.clone();
    let (root, message, launch, jake) = read(db, move |db| {
        let root = db.conversation_id(&id)?;
        let message = db.shown_message(&root, &wanted)?;
        let mut launch = db.conversation_launch(&root)?;
        if let Some(launch) = &mut launch {
            launch.model = db.shown_model(&root, None)?;
        }
        let jake = db.jake_chats()?.contains(&root);
        Ok((root, message, launch, jake))
    })
    .await?;
    if jake {
        return Err("Going back is for chats with a coding agent.".to_owned());
    }
    let launch = launch.ok_or_else(|| crate::HandoffError::ImportedSession.to_string())?;
    if crate::agent_for_model("@default", Some(&launch.agent)).is_none() {
        return Err(
            "Noyce cannot go back in a chat with this agent. If it runs in a terminal, it may have a command of its own for it.".to_owned(),
        );
    }
    Ok(Chat {
        root,
        event,
        message: message.ok_or(GONE)?,
        launch,
    })
}

/// What going back would do to the files of the folder.
struct Files {
    place: Place,
    /// The turn the message began.
    turn: TurnFiles,
    now: Picture,
    /// The picture from before the message.
    goal: String,
    /// What is put back.
    can: Vec<Difference>,
    /// Stays as it is, because a file Git ignores would be lost.
    stay: Vec<Vec<u8>>,
    /// Differs too, but not through a turn of this chat, so it stays.
    left: Vec<Vec<u8>>,
    /// Among `can`: changed again after the agent's last turn.
    later: HashSet<Vec<u8>>,
    /// A turn since then has no picture, so what it changed is not known.
    unknown: bool,
    /// Another chat worked in the folder during one of these turns.
    shared: bool,
    /// Names exactly this list and these contents.
    token: String,
}

impl Files {
    fn answer(&self) -> Value {
        let names = |paths: &[Vec<u8>]| {
            paths
                .iter()
                .take(MAX_LIST)
                .map(|path| name(path))
                .collect::<Vec<_>>()
        };
        let list: Vec<Value> = self
            .can
            .iter()
            .take(MAX_LIST)
            .map(|file| {
                json!({
                    "path": name(&file.path),
                    "change": match (&file.from, &file.to) {
                        (None, _) => "returns",
                        (_, None) => "goes",
                        _ => "changes",
                    },
                    "later": self.later.contains(&file.path),
                })
            })
            .collect();
        json!({
            "token": self.token,
            "count": self.can.len(),
            "list": list,
            "stay_count": self.stay.len(),
            "stay": names(&self.stay),
            "left_count": self.left.len(),
            "left": names(&self.left),
            "folder": self.place.scope.trim_end_matches('/'),
            "unknown": self.unknown,
            "shared": self.shared,
        })
    }
}

/// Whether an agent works in the checkout, in any chat Noyce knows, its subagents included.
async fn at_work(db: &Db, place: &Place) -> Result<bool, String> {
    let mut hosts = Vec::new();
    for record in noyce_pty::list_active_sessions() {
        if noyce_pty::turn_busy(&record).await == Some(true) {
            hosts.push(record.session_id);
        }
    }
    let chats = read(db, move |db| {
        let mut chats = db.chats_with_work()?;
        for host in hosts {
            chats.push(db.conversation_id(&host)?);
        }
        Ok(chats)
    })
    .await?;
    for chat in chats.into_iter().collect::<HashSet<_>>() {
        if let Ok(folder) = crate::working_folder::find(db, &chat).await
            && pictures::place(&folder)
                .await
                .is_ok_and(|other| other.top == place.top)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Why the files of `place` cannot be put back at this moment.
async fn hindered(db: &Db, place: &Place) -> Result<Option<String>, String> {
    if at_work(db, place).await? {
        return Ok(Some(
            "An agent is at work in this folder. Wait until it has finished, then try again."
                .to_owned(),
        ));
    }
    let what = {
        let place = place.clone();
        tokio::task::spawn_blocking(move || pictures::unfinished(&place)).await
    };
    Ok(what
        .map_err(|_| READ.to_owned())?
        .map(|what| format!("{what} is not finished in this folder. Finish or abort it first.")))
}

/// Works out which files go back to how they were before `chat.message`, or says why none can.
async fn files_before(db: &Db, chat: &Chat) -> Result<Files, String> {
    let told = |problem: Problem| match problem {
        Problem::NotGit => NO_GIT.to_owned(),
        other => other.to_string(),
    };
    let mut turns = chat_turns(db, &chat.root).await?;
    let Some(at) = turns
        .iter()
        .position(|turn| turn.event_id.as_ref() == Some(&chat.event))
    else {
        let folder = crate::working_folder::find(db, &chat.root).await?;
        pictures::place(&folder).await.map_err(told)?;
        if !turn_files::enabled(db).await {
            return Err(OFF.to_owned());
        }
        let said = chat.message.said_at;
        let amid = turns
            .iter()
            .any(|turn| turn.started_at <= said && turn.ended_at.is_none_or(|ended| said <= ended));
        return Err(if amid {
            "This message was sent while the agent was at work, so Noyce has no picture of the files from just before it.".to_owned()
        } else {
            format!(
                "Noyce has no picture of the files from before this message. It keeps them for {} days, for the newest {} turns of a chat.",
                turn_files::KEEP_DAYS,
                turn_files::KEEP_TURNS
            )
        });
    };
    let since = turns.split_off(at);
    let turn = since[0].clone();
    let Some(goal) = turn.before.clone() else {
        return Err(turn.note.unwrap_or_else(|| NOT_KEPT.to_owned()));
    };
    let place = turn_files::place_of(&turn).await.map_err(told)?;
    if !pictures::exists(&place, &goal).await {
        return Err(NOT_KEPT.to_owned());
    }
    if let Some(why) = hindered(db, &place).await? {
        return Err(why);
    }
    if since.iter().any(|turn| turn.ended_at.is_none()) {
        return Err(
            "Noyce is still storing the files of the last turn. Try again in a moment.".to_owned(),
        );
    }
    let now = pictures::now(&place).await.map_err(told)?;
    if now.unmerged {
        return Err(
            "Some files here wait for a merge conflict to be solved. Solve it first.".to_owned(),
        );
    }
    if now.branch != turn.branch {
        return Err(
            "This folder is on another branch now, and Noyce never moves a branch.".to_owned(),
        );
    }
    if now.head != turn.head {
        return Err("Commits were made since then, and Noyce never undoes a commit.".to_owned());
    }
    let here: Vec<(&String, &String)> = since
        .iter()
        .filter(|other| other.top == turn.top)
        .filter_map(|other| Some((other.before.as_ref()?, other.after.as_ref()?)))
        .collect();
    let unknown = here.len() < since.len();
    let asked: Vec<_> = here
        .iter()
        .map(|(before, after)| pictures::differences(&place, before, after))
        .collect();
    let changed: Vec<_> = futures_util::stream::iter(asked)
        .buffered(8)
        .collect()
        .await;
    let mut own = HashSet::new();
    for files in changed {
        own.extend(files.map_err(told)?.into_iter().map(|file| file.path));
    }
    let (wanted, left): (Vec<_>, Vec<_>) = pictures::differences(&place, &now.id, &goal)
        .await
        .map_err(told)?
        .into_iter()
        .partition(|file| own.contains(&file.path));
    let (can, stay) = pictures::safe(&place, &goal, wanted).await.map_err(told)?;
    let later = match here.last() {
        Some((_, last)) => pictures::differences(&place, last, &now.id)
            .await
            .map_err(told)?,
        None => Vec::new(),
    };
    let paths = |files: Vec<Difference>| files.into_iter().map(|file| file.path);
    let mut token = sha2::Sha256::new();
    token.update(format!("{} {goal}\0", now.files));
    for file in &can {
        token.update(&file.path);
        token.update([0]);
    }
    Ok(Files {
        shared: since.iter().any(|turn| turn.shared),
        place,
        turn,
        now,
        goal,
        can,
        stay: paths(stay).collect(),
        left: paths(left).collect(),
        later: paths(later).collect(),
        unknown,
        token: crate::remote_trust::hex(&token.finalize()),
    })
}

/// What going back would do, before anything is done.
async fn look(db: &Db, id: &str, request: &Value) -> Answer {
    let chat = chat(db, id, request).await?;
    Ok(match files_before(db, &chat).await {
        Ok(files) => json!({ "files": files.answer() }),
        Err(why) => json!({ "files": null, "why": why }),
    })
}

/// The agent's own copy of the session up to before the message, and the session it is of.
async fn copy(db: &Db, chat: &Chat) -> Option<(String, agent_copy::Copy)> {
    let session = &chat.message.session;
    let raw = session.strip_prefix(&format!("{}:", chat.launch.agent))?;
    // Before the first message there is nothing to copy.
    if chat.message.first {
        return None;
    }
    let (root, own, launch) = (chat.root.clone(), session.clone(), chat.launch.clone());
    let (folder, env) = read(db, move |db| {
        let folder = db
            .get_session_focus_target(&own)?
            .and_then(|target| target.repo_root)
            .unwrap_or(launch.repo);
        let profile = db.conversation_profile(&root)?;
        let env = crate::profiles::resolve_profile_env(
            db,
            &launch.agent,
            Path::new(&folder),
            profile.as_deref(),
        );
        // A profile that cannot be used is said when the next message starts the agent.
        Ok(env.ok().map(|(_, env)| (PathBuf::from(folder), env)))
    })
    .await
    .ok()??;
    let message = agent_copy::Message {
        agent: &chat.launch.agent,
        session: raw,
        folder: &folder,
        at: u64::try_from(chat.message.at).ok()?,
        env: &env,
    };
    let copy = agent_copy::before(db, &message).await?;
    Some((session.clone(), copy))
}

/// Ends the agent that has the chat: it knows what the chat goes back from.
async fn stop(db: &Db, chat: &Chat) -> Result<(), String> {
    let host = {
        let guard = db.lock().await;
        let hosted = noyce_pty::list_active_sessions();
        let sessions = crate::remote::binding_sessions(&guard, &[chat.root.as_str()], &hosted)
            .map_err(|_| READ)?;
        crate::remote::conversation_host(&guard, &chat.root, &sessions, &hosted)
            .map_err(|_| READ)?
            .map(|record| record.session_id.clone())
    };
    let Some(host) = host else {
        return Ok(());
    };
    crate::approvals::global().revoke(&host);
    match noyce_pty::stop_session(&host).await {
        Ok(()) | Err(noyce_pty::Error::SessionNotFound(_)) => Ok(()),
        Err(error) => Err(format!(
            "Nothing was changed: the agent could not be stopped ({error}). Try again."
        )),
    }
}

async fn go_back(db: &Db, id: &str, request: &Value) -> Answer {
    let _control = crate::CONVERSATION_CONTROL.for_conversation(db, id).await;
    let chat = chat(db, id, request).await?;
    let ready = crate::conversation_accepts_prompt(db, &chat.root).await;
    if !ready.map_err(|error| error.to_string())? {
        return Err(BUSY.to_owned());
    }
    // The list the person said yes to, and no other.
    let files = match request["files"].as_str() {
        Some(token) => {
            let files = files_before(db, &chat).await?;
            if files.token != token {
                return Err(Problem::Moved.to_string());
            }
            Some(files).filter(|files| !files.can.is_empty())
        }
        None => None,
    };
    let copy = copy(db, &chat).await;
    // A worker's chat: it waits for the next message instead of reading as failed.
    let stop = crate::orchestration::stopped_to_go_back(db, &chat.root, stop(db, &chat));
    crate::workers::stopped_to_go_back(db, &chat.root, stop).await?;
    let changed = match &files {
        Some(files) => {
            let row = change_row(&chat.root, &files.turn, &files.now);
            put_back(db, row, &files.place, &files.now, &files.goal, &files.can)
                .await
                .map(Some)?
        }
        None => None,
    };
    let undo = changed
        .as_ref()
        .filter(|row| row.after.is_some())
        .map(|row| row.id.clone());
    let count = files.as_ref().map_or(0, |files| files.can.len());
    let root = chat.root.clone();
    let saved = crate::automation::store(db, move |db| {
        // It was to go on by itself with what the chat goes back from.
        db.disarm_resume_queue(&chat.root)?;
        crate::hibernation::forget_hibernated(db, &[chat.root.as_str()]);
        let host = format!("back-{:x}", crate::unique_id::unique_nanos());
        let native = copy
            .as_ref()
            .map(|(_, copy)| format!("{}:{}", chat.launch.agent, copy.session));
        let made = db.go_back(&GoBack {
            chat: &chat.root,
            event_id: &chat.event,
            host: &host,
            copy: native
                .as_deref()
                .zip(copy.as_ref().map(|(from, _)| from.as_str())),
            skip: copy.as_ref().map_or(0, |(_, copy)| copy.length),
            needs_context: copy.is_none() && !chat.message.first,
            launch: &chat.launch,
        })?;
        if let (Some(version), Some(undo)) = (&made, &undo) {
            db.set_cut_undo(version, Some(undo))?;
        }
        Ok((made, db.conversation_member_ids(&chat.root)?))
    })
    .await;
    let (version, members) = match saved {
        Ok((Some(version), members)) => (version, members),
        failed => {
            // The chat stays as it was, so its files do too.
            if let (Some(files), Some(row)) = (&files, &changed) {
                revert(&files.place, row, &files.can).await?;
            }
            return Err(failed.err().unwrap_or_else(|| GONE.to_owned()));
        }
    };
    // Whoever has the messages from before needs all of the chat again, not what is new.
    crate::changes::notify_messages_turns(
        members
            .into_iter()
            .map(|member| (member, Some(0)))
            .collect(),
    );
    tracing::info!(files = count, "a chat went back to an earlier message");
    Ok(json!({
        "chat": root,
        "version": version,
        "files": count,
        "undo": changed.is_some_and(|row| row.after.is_some()),
    }))
}

/// A row for files the person puts back, kept like the turns of the chat.
fn change_row(root: &str, like: &TurnFiles, now: &Picture) -> TurnFiles {
    let at = Utc::now();
    TurnFiles {
        id: format!("{:x}", crate::unique_id::unique_nanos()),
        conversation_id: root.to_owned(),
        event_id: None,
        started_at: at,
        ended_at: Some(at),
        before: None,
        before_at: None,
        after: None,
        note: None,
        head: now.head.clone(),
        branch: now.branch.clone(),
        shared: false,
        files: 0,
        added: 0,
        removed: 0,
        ..like.clone()
    }
}

/// Puts `files` back to how `goal` has them and keeps pictures from before and after in `row`.
/// When Git stops halfway, everything is as it was again.
async fn put_back(
    db: &Db,
    mut row: TurnFiles,
    place: &Place,
    now: &Picture,
    goal: &str,
    files: &[Difference],
) -> Result<TurnFiles, String> {
    // First, so that the clean-up finds the picture whatever happens next.
    turn_files::save(db, &row).await;
    let before = turn_files::reference(&row.id, "before");
    let kept = match pictures::put_back(place, &now.id, goal, files, &before).await {
        Ok(kept) => kept,
        Err(Problem::Partly(why)) => {
            revert(place, &row, files).await?;
            return Err(format!(
                "Not all files could be put back, so all of them are as they were. Git: {why}"
            ));
        }
        Err(problem) => return Err(problem.to_string()),
    };
    row.before = Some(kept.id);
    row.before_at = Some(Utc::now());
    row.files = u32::try_from(files.len()).unwrap_or(u32::MAX);
    match pictures::take(place, &turn_files::reference(&row.id, "after")).await {
        Ok(after) => row.after = Some(after.id),
        Err(problem) => row.note = Some(problem.to_string()),
    }
    turn_files::save(db, &row).await;
    Ok(row)
}

/// Brings `files` to how they were before `row`.
async fn revert(place: &Place, row: &TurnFiles, files: &[Difference]) -> Result<(), String> {
    let before = turn_files::reference(&row.id, "before");
    let work = async {
        let now = pictures::now(place).await?;
        let paths: HashSet<&Vec<u8>> = files.iter().map(|file| &file.path).collect();
        let mut back = pictures::differences(place, &now.id, &before).await?;
        back.retain(|file| paths.contains(&file.path));
        let last = turn_files::reference(&row.id, "after");
        pictures::put_back(place, &now.id, &before, &back, &last).await
    };
    work.await.map(|_| ()).map_err(|problem| {
        format!(
            "Only some files were put back, and undoing it failed too. {problem} All of them as they were are kept in Git under {before}."
        )
    })
}

/// Undoes the change of the files that went with one way back. The chat stays as it is.
async fn undo(db: &Db, id: &str, request: &Value) -> Answer {
    const TOO_LATE: &str = "This can no longer be undone.";
    let _control = crate::CONVERSATION_CONTROL.for_conversation(db, id).await;
    let wanted = request["id"].as_str().ok_or(TOO_LATE)?.to_owned();
    let (chat, version) = (id.to_owned(), wanted.clone());
    let row = read(db, move |db| {
        let undo = db
            .chat_cuts(&chat)?
            .into_iter()
            .find(|cut| cut.id == version)
            .and_then(|cut| cut.undo);
        let rows = db.chat_turn_files(&db.conversation_id(&chat)?)?;
        Ok(rows.into_iter().find(|row| Some(&row.id) == undo.as_ref()))
    })
    .await?
    .ok_or(TOO_LATE)?;
    let (Some(before), Some(after)) = (&row.before, &row.after) else {
        return Err(TOO_LATE.to_owned());
    };
    let told = |problem: Problem| problem.to_string();
    let place = turn_files::place_of(&row).await.map_err(told)?;
    if let Some(why) = hindered(db, &place).await? {
        return Err(why);
    }
    let now = pictures::now(&place).await.map_err(told)?;
    let paths = |files: Vec<Difference>| -> HashSet<Vec<u8>> {
        files.into_iter().map(|file| file.path).collect()
    };
    let put = paths(
        pictures::differences(&place, before, after)
            .await
            .map_err(told)?,
    );
    let changed = paths(
        pictures::differences(&place, after, &now.id)
            .await
            .map_err(told)?,
    );
    let mut since: Vec<String> = put.intersection(&changed).map(|path| name(path)).collect();
    if !since.is_empty() {
        since.sort();
        let more = since.len().saturating_sub(5);
        since.truncate(5);
        let rest = if more > 0 {
            format!(" and {more} more")
        } else {
            String::new()
        };
        return Err(format!(
            "Nothing was undone: these files changed after they were put back, and that would be lost: {}{rest}.",
            since.join(", ")
        ));
    }
    let mut files = pictures::differences(&place, &now.id, before)
        .await
        .map_err(told)?;
    files.retain(|file| put.contains(&file.path));
    let (files, stay) = pictures::safe(&place, before, files).await.map_err(told)?;
    let undone = change_row(&row.conversation_id, &row, &now);
    put_back(db, undone, &place, &now, before, &files).await?;
    let members = crate::automation::store(db, move |db| {
        db.set_cut_undo(&wanted, None)?;
        db.conversation_member_ids(&row.conversation_id)
    })
    .await?;
    crate::changes::notify_messages(members);
    Ok(json!({
        "files": files.len(),
        "stay": stay.iter().map(|file| name(&file.path)).collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
#[path = "go_back_tests.rs"]
mod tests;
