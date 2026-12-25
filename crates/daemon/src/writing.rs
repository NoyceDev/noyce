//! `message_being_written`: the reply the agent of a chat is writing, for the chat screen here and
//! on a phone. One request, one answer: a screen asks for what is newer than what it has and asks
//! again when it got it, so a slow phone gets the newest text and never a queue of old ones. A
//! phone only gets it for a chat that is shared, like every request that names a chat.
//!
//! The text is redacted like a stored message and is stored nowhere.

use noyce_adapters::antigravity::{STEP_DONE, STEP_MESSAGE, parse_step_text};
use noyce_core::ChatRole;
use noyce_core::writing::{is_stored, released};
use noyce_pty::{SessionRecord, Written};
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};
use tokio::sync::Mutex;

/// Least time between two texts a screen gets.
const SPACING: Duration = Duration::from_millis(400);
/// How long a request waits for something newer.
const WAIT: Duration = Duration::from_millis(1_500);
/// How long the host of a chat is remembered: finding it asks Git about every host.
const KEEP_HOST: Duration = Duration::from_secs(10);
/// An Antigravity file that has not changed for this long is not being written: what it holds is in
/// the log, or the person stopped it.
const LEFT: Duration = Duration::from_secs(20);

/// Where the text of a chat comes from.
#[derive(Clone)]
enum Source {
    Host(SessionRecord),
    /// Antigravity in its terminal: its own conversation file.
    File(PathBuf),
}

type Sources = HashMap<String, (Instant, Option<Source>)>;
static SOURCES: LazyLock<std::sync::Mutex<Sources>> = LazyLock::new(std::sync::Mutex::default);

async fn source_of(db: &Arc<Mutex<Database>>, id: &str) -> Option<Source> {
    let known = SOURCES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(id)
        .filter(|(at, _)| at.elapsed() < KEEP_HOST)
        .cloned();
    if let Some((_, source)) = known {
        return source;
    }
    let source = find_source(db, id).await;
    let mut sources = SOURCES.lock().unwrap_or_else(PoisonError::into_inner);
    sources.retain(|_, (at, _)| at.elapsed() < KEEP_HOST);
    // A chat that has just started gets its host, or its agent's own id, any moment now.
    if source.is_some() {
        sources.insert(id.to_owned(), (Instant::now(), source.clone()));
    }
    source
}

async fn find_source(db: &Arc<Mutex<Database>>, id: &str) -> Option<Source> {
    let host = crate::session_setup::host_of(db, id).await?;
    if !matches!(host.agent.as_str(), "agy" | "antigravity")
        || noyce_pty::is_protocol(&host).await == Some(true)
    {
        return Some(Source::Host(host));
    }
    let chat = id.to_owned();
    let native = crate::reads::read(db, move |db| db.conversation_target(&chat))
        .await?
        .ok()?
        .and_then(|(_, native, _)| native)
        .or(host.native_id)
        .unwrap_or_else(|| id.to_owned());
    let conversation = native.strip_prefix("antigravity:")?.to_owned();
    tokio::task::spawn_blocking(move || {
        noyce_platform::discover_agent_roots()
            .into_iter()
            .filter(|root| root.agent == noyce_core::AgentId::Antigravity)
            .find_map(|root| conversation_file(&root.path, &conversation))
    })
    .await
    .ok()?
    .map(Source::File)
}

/// The file of `conversation` beside the `brain` folder of an Antigravity home.
fn conversation_file(brain: &Path, conversation: &str) -> Option<PathBuf> {
    let safe = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if conversation.is_empty() || !conversation.chars().all(safe) {
        return None;
    }
    let file = brain
        .parent()?
        .join("conversations")
        .join(format!("{conversation}.db"));
    file.is_file().then_some(file)
}

/// When and how large the file and its write-ahead log were last, to read them only when they changed.
fn stamp(path: &Path) -> [Option<(SystemTime, u64)>; 2] {
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    [path, Path::new(&log)].map(|path| {
        let meta = std::fs::metadata(path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    })
}

/// What the newest step of an Antigravity conversation says. Its position rises with the step and
/// with the text shown of it.
fn read_file(path: &Path) -> Written {
    let changed = stamp(path).into_iter().flatten().map(|(at, _)| at).max();
    if changed.is_none_or(|at| at.elapsed().is_ok_and(|age| age >= LEFT)) {
        return Written::default();
    }
    let shared = noyce_core::wsl::distro_of(&path.to_string_lossy()).is_some();
    let Ok(Some(step)) = noyce_store::newest_step(path, shared) else {
        return Written::default();
    };
    let text = (step.kind == STEP_MESSAGE)
        .then(|| parse_step_text(&step.payload))
        .flatten()
        .unwrap_or_default();
    let shown = if step.status == STEP_DONE {
        text.len()
    } else {
        released(text)
    };
    Written {
        at: (u64::try_from(step.idx).unwrap_or(0) << 24) | (shown as u64 & 0xFF_FFFF),
        text: text[..shown].to_owned(),
    }
}

async fn written(source: &Source, after: u64, wait: Duration) -> Option<Written> {
    let path = match source {
        Source::Host(host) => return noyce_pty::written(host, after, wait).await.ok(),
        Source::File(path) => path,
    };
    let until = Instant::now() + wait;
    let mut read = None;
    loop {
        let file = path.clone();
        read = tokio::task::spawn_blocking(move || {
            let now = stamp(&file);
            match read {
                Some((then, written)) if then == now => Some((then, written)),
                _ => Some((now, read_file(&file))),
            }
        })
        .await
        .ok()?;
        let (_, written) = read.as_ref()?;
        if written.at != after || Instant::now() >= until {
            return Some(written.clone());
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

/// The newest stored reply of a chat, and whether `said` is the start of one of the last ones.
fn stored(db: &Database, chat: &str, said: &str) -> (Option<String>, bool) {
    // Many steps may follow a reply: only then is more than the end of the chat read.
    for limit in [20, 400] {
        let events = crate::remote::conversation_chat_readonly(db, chat, chat, Some(limit), None)
            .unwrap_or_default();
        let replies = || {
            events
                .iter()
                .rev()
                .filter(|event| event.role == ChatRole::Assistant)
        };
        if let Some(last) = replies().next() {
            let known = replies().any(|event| is_stored(said, &event.content));
            return (Some(last.event_id.clone()), known);
        }
    }
    (None, false)
}

/// Answers `{session_id, after, wait}`: `at` and `text` of the message being written, the newest
/// stored reply (`last`), and whether the message is `stored` by now. `text` is null when nothing
/// changed since `after`. `wait` false answers at once instead of waiting for something newer.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let id = request["session_id"].as_str().unwrap_or("").to_owned();
    let after = request["after"].as_u64().unwrap_or(0);
    let nothing =
        json!({"type": "writing", "session_id": id, "hosted": false, "at": 0, "text": ""});
    if after > 0 {
        tokio::time::sleep(SPACING).await;
    }
    let Some(source) = source_of(db, &id).await else {
        return nothing;
    };
    let wait = if request["wait"] == false {
        Duration::ZERO
    } else {
        WAIT
    };
    let Some(written) = written(&source, after, wait).await else {
        SOURCES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
        return nothing;
    };
    let text = noyce_core::redact::redact_chat_content(&written.text);
    let (chat, said) = (id.clone(), text.clone());
    // Read after the text: a message that is stored by now is never sent as still being written.
    let (last, stored) = crate::reads::read(db, move |db| stored(db, &chat, &said))
        .await
        .unwrap_or_default();
    json!({
        "type": "writing",
        "session_id": id,
        "hosted": true,
        "at": written.at,
        "text": (written.at != after).then_some(text),
        "stored": stored,
        "last": last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One step of a conversation as Antigravity CLI 1.6.4 stores it.
    fn payload(text: &str) -> Vec<u8> {
        let mut answer = vec![0x0a, u8::try_from(text.len()).expect("short")];
        answer.extend_from_slice(text.as_bytes());
        let mut payload = vec![
            0x08,
            15,
            0xa2,
            0x01,
            u8::try_from(answer.len()).expect("short"),
        ];
        payload.extend(answer);
        payload
    }

    #[test]
    fn antigravitys_text_grows_with_its_file() {
        let home = tempfile::tempdir().expect("home");
        let folder = home.path().join("conversations");
        std::fs::create_dir_all(&folder).expect("folder");
        let brain = home.path().join("brain");
        assert_eq!(conversation_file(&brain, "c-1"), None);
        let path = folder.join("c-1.db");
        let writer = rusqlite::Connection::open(&path).expect("open");
        writer
            .execute_batch("PRAGMA journal_mode=wal; CREATE TABLE steps(idx INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER, step_payload BLOB)")
            .expect("table");
        assert_eq!(
            conversation_file(&brain, "c-1").as_deref(),
            Some(path.as_path())
        );
        assert_eq!(conversation_file(&brain, "../c-1"), None);
        assert_eq!(read_file(&path), Written::default());
        let step = |idx: i64, kind: i64, status: i64, text: &str| {
            writer
                .execute(
                    "INSERT OR REPLACE INTO steps VALUES(?1, ?2, ?3, ?4)",
                    rusqlite::params![idx, kind, status, payload(text)],
                )
                .expect("step");
            read_file(&path)
        };
        let first = step(1, STEP_MESSAGE, 8, "One. Tw");
        assert_eq!(first.text, "One.");
        let more = step(1, STEP_MESSAGE, 8, "One. Two. Th");
        assert_eq!(more.text, "One. Two.");
        assert!(more.at > first.at);
        let done = step(1, STEP_MESSAGE, STEP_DONE, "One. Two. Three");
        assert_eq!(done.text, "One. Two. Three");
        // A tool step is no message, and what comes after it is another one.
        let tool = step(2, 132, 8, "ls");
        assert_eq!(tool.text, "");
        assert!(tool.at > done.at);
        assert!(step(3, STEP_MESSAGE, 8, "Next. ").at > tool.at);
        // Stopped in the middle, long ago.
        for name in ["c-1.db", "c-1.db-wal"] {
            let file = std::fs::File::options()
                .write(true)
                .open(folder.join(name))
                .expect("file");
            file.set_modified(SystemTime::now() - LEFT * 2)
                .expect("time");
        }
        assert_eq!(read_file(&path), Written::default());
    }

    fn reply(id: &str, turn: i64, role: ChatRole, content: &str) -> noyce_core::ChatEvent {
        noyce_core::ChatEvent {
            event_id: id.into(),
            session_id: "claude-code:s".into(),
            turn_index: turn,
            role,
            content: content.into(),
            tool_name: None,
            status: None,
            created_at: chrono::Utc::now(),
        }
    }

    /// The log stays the truth: once it holds the message, the growing one is said to be stored,
    /// also after many steps, and an earlier reply is never shown again at the next turn.
    #[test]
    fn the_log_takes_over_from_the_growing_message() {
        let mut db = Database::open_in_memory().expect("database");
        let chat = "claude-code:s";
        crate::workers::tests::seed_tray_session(
            &mut db,
            chat,
            noyce_core::AgentId::ClaudeCode,
            noyce_core::SessionState::Idle,
            None,
            "/noyce-test-repo",
        );
        assert_eq!(stored(&db, chat, "One."), (None, false));
        db.insert_chat_event(&reply("e1", 1, ChatRole::Assistant, "One. Two."))
            .expect("insert");
        assert_eq!(stored(&db, chat, "One."), (Some("e1".into()), true));
        assert_eq!(stored(&db, chat, "Other."), (Some("e1".into()), false));
        for n in 2..60 {
            db.insert_chat_event(&reply(&format!("e{n}"), n, ChatRole::Tool, "ran a command"))
                .expect("insert");
        }
        assert_eq!(stored(&db, chat, "One. Two."), (Some("e1".into()), true));
    }

    /// What a screen gets is redacted like a stored message.
    #[tokio::test]
    async fn the_text_is_redacted_and_a_phone_gets_it_for_shared_chats_only() {
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        let answer = json!({"at": 3, "text": format!("Push it with {secret} now.")});
        let app = axum::Router::new().route(
            "/writing",
            axum::routing::get(move || std::future::ready(axum::Json(answer.clone()))),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let host: SessionRecord = serde_json::from_value(json!({
            "session_id": "growing-1", "agent": "claude", "repo_path": "/work", "model": null,
            "host_pid": 1, "child_pid": 1, "token": "h0st", "started_at": "x",
            "port": listener.local_addr().expect("addr").port(),
        }))
        .expect("record");
        tokio::spawn(async move { axum::serve(listener, app).await });
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let known = |id: &str, host: SessionRecord| {
            SOURCES
                .lock()
                .expect("sources")
                .insert(id.to_owned(), (Instant::now(), Some(Source::Host(host))));
        };
        known("growing-1", host.clone());
        let reply = command(&db, &json!({"session_id": "growing-1"})).await;
        let text = reply["text"].as_str().expect("text");
        assert!(text.starts_with("Push it with ") && !text.contains(&secret));
        assert_eq!((&reply["at"], &reply["stored"]), (&json!(3), &json!(false)));
        // Nothing newer: no text is sent again.
        let again = json!({"session_id": "growing-1", "after": 3, "wait": false});
        assert_eq!(command(&db, &again).await["text"], Value::Null);
        // A phone gets it only for a chat that is shared; the computer itself always does.
        let ask = |origin| {
            let request = json!({"type": "message_being_written", "session_id": "growing-1"});
            crate::remote::dispatch_with_origin(&db, request, origin)
        };
        use crate::remote::CommandOrigin::{Local, Remote};
        assert_eq!(ask(Local).await["at"], 3);
        let refused = ask(Remote).await;
        assert_eq!(refused["type"], "error", "{refused}");
        assert!(!refused.to_string().contains("Push it"), "{refused}");
        db.lock()
            .await
            .set_conversation_remote_exposed("growing-1", true)
            .expect("share");
        assert_eq!(ask(Remote).await["at"], 3);
        // A host from a Noyce without this has no such address.
        let gone = SessionRecord { port: 1, ..host };
        known("growing-2", gone);
        let none = command(&db, &json!({"session_id": "growing-2"})).await;
        assert_eq!(
            (&none["type"], &none["hosted"]),
            (&json!("writing"), &json!(false))
        );
    }
}
