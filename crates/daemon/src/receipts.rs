//! Actions that hurt when they happen twice run once per id: a message to an agent, a new chat,
//! a merge, a push, a pull request. A repeat (the reply was lost, the phone came back, Noyce was
//! restarted) waits for the first try and gets its result. The receipts are in SQLite
//! ([`noyce_store::Receipt`]), so they outlive this process.

use crate::remote::CommandOrigin;
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use noyce_store::{Database, Receipt};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use tokio::sync::{Mutex, watch};

/// The code of an answer that says nobody knows whether the action happened.
pub(crate) const UNCERTAIN: &str = "uncertain";

/// Commands that run once when they carry `once`, an id the client made for this one action.
const ONCE: [&str; 9] = [
    "launch",
    "worktree_merge",
    "worktree_open_pr",
    "git_merge_pr",
    "git_open_pr",
    "git_push",
    "git_sync",
    "git_force_push",
    "pr_loop_create_stacked",
];

/// Database, chat and id of an action that runs in this process now.
type Key = (usize, String, String);

static RUNNING: LazyLock<StdMutex<HashMap<Key, watch::Receiver<()>>>> =
    LazyLock::new(Default::default);

fn running() -> MutexGuard<'static, HashMap<Key, watch::Receiver<()>>> {
    RUNNING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets those who wait for the action go on, however it ends.
struct Ends {
    key: Key,
    _done: watch::Sender<()>,
}

impl Drop for Ends {
    fn drop(&mut self) {
        running().remove(&self.key);
    }
}

/// The id that makes `request` run once, when it has one.
pub(crate) fn id_of<'a>(kind: &str, request: &'a Value) -> Option<&'a str> {
    let field = match kind {
        "prompt" => "id",
        "jake" if request["op"] == "say_late" => "id",
        kind if ONCE.contains(&kind) => "once",
        _ => return None,
    };
    crate::api::valid_message_id(request.get(field)?.as_str()?)
}

/// What makes a message this message.
pub(crate) fn message_words(text: &str, shell: bool) -> String {
    format!("prompt {shell} {}", text.trim())
}

/// Runs a command that [`id_of`] knows.
pub(crate) async fn command(
    db: &Arc<Mutex<Database>>,
    kind: &str,
    id: &str,
    request: Value,
    origin: CommandOrigin,
) -> Value {
    let to_jake = kind == "jake";
    let chat = if to_jake {
        crate::jake::HERE
    } else {
        request["session_id"].as_str().unwrap_or("")
    };
    let chat = chat.to_owned();
    let words = if kind == "prompt" || to_jake {
        message_words(
            request["text"].as_str().unwrap_or(""),
            request["shell"] == true,
        )
    } else {
        let mut said = request.clone();
        if let Some(said) = said.as_object_mut() {
            said.remove("request_id");
        }
        said.to_string()
    };
    let work = crate::remote::boxed_request(Arc::clone(db), request, origin);
    once(db, &chat, id, &words, work).await
}

/// Runs an HTTP handler's `work` once for `id`; see [`once`].
pub(crate) async fn http(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    id: &str,
    words: &str,
    work: impl Future<Output = Result<Response, StatusCode>> + Send + 'static,
) -> Result<Response, StatusCode> {
    let packed = async move {
        let (status, body) = match work.await {
            Ok(response) => {
                let status = response.status();
                let bytes = axum::body::to_bytes(response.into_body(), 1 << 20).await;
                let body = bytes.ok().and_then(|it| serde_json::from_slice(&it).ok());
                (status, body.unwrap_or(Value::Null))
            }
            Err(status) => (status, Value::Null),
        };
        if status.is_success() {
            return body;
        }
        json!({"type": "error", "code": body["code"], "http": status.as_u16(), "body": body})
    };
    let reply = once(db, chat, id, words, packed).await;
    if reply["type"] != "error" {
        return Ok(Json(reply).into_response());
    }
    let status = reply["http"]
        .as_u64()
        .and_then(|it| u16::try_from(it).ok())
        .and_then(|it| StatusCode::from_u16(it).ok());
    match (status, &reply["body"]) {
        (Some(status), Value::Null) => Err(status),
        (Some(status), body) => Ok((status, Json(body)).into_response()),
        (None, _) => Ok((StatusCode::CONFLICT, Json(reply)).into_response()),
    }
}

/// Does `work` unless `id` was done before in `chat`: then its result is returned with
/// `deduplicated`. `work` goes on when the caller leaves, so what it did is always recorded. An
/// error means nothing happened and the id may try again, except one with the code [`UNCERTAIN`].
pub(crate) async fn once(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    id: &str,
    words: &str,
    work: impl Future<Output = Value> + Send + 'static,
) -> Value {
    let ends = loop {
        let guard = db.lock().await;
        let chat_id = guard
            .conversation_id(chat)
            .unwrap_or_else(|_| chat.to_owned());
        let key = (Arc::as_ptr(db) as usize, chat_id, id.to_owned());
        let mut first = match guard.begin_action(chat, id, words) {
            Ok(Receipt::New) => {
                let (done, wait) = watch::channel(());
                running().insert(key.clone(), wait);
                break Some(Ends { key, _done: done });
            }
            Ok(Receipt::Begun) => match running().get(&key) {
                Some(first) => first.clone(),
                None => return uncertain(words),
            },
            Ok(Receipt::Done(result)) => return again(&guard, chat, id, words, &result),
            Ok(Receipt::Other) => return other(words),
            // Without a place for the receipt the person can still send.
            Err(error) => {
                tracing::warn!(%error, "no receipt could be kept for an action");
                break None;
            }
        };
        drop(guard);
        // Ends with an error once the first try is over: its result, or none, is there then.
        let _ = first.changed().await;
    };
    let (database, chat, id) = (Arc::clone(db), chat.to_owned(), id.to_owned());
    let work = crate::project_trust::carried(work);
    let work = crate::jake::sealed::carried(work);
    tokio::spawn(async move {
        let reply = work.await;
        if let Some(ends) = ends {
            let happened = reply["type"] != "error" || reply["code"] == UNCERTAIN;
            let result = happened.then(|| redacted(reply.clone()).to_string());
            let guard = database.lock().await;
            if let Err(error) = guard.end_action(&chat, &id, result.as_deref()) {
                tracing::warn!(%error, "the receipt of an action could not be saved");
            }
            drop(ends);
        }
        reply
    })
    .await
    .unwrap_or_else(|_| uncertain(words))
}

/// `reply` as it may be kept: what git or a forge said can hold a secret.
fn redacted(reply: Value) -> Value {
    match reply {
        Value::String(text) => json!(noyce_core::redact::redact_chat_content(&text)),
        Value::Array(all) => all.into_iter().map(redacted).collect(),
        Value::Object(all) => all.into_iter().map(|(k, v)| (k, redacted(v))).collect(),
        other => other,
    }
}

/// The first result, for a repeat. A message that was queued has moved on since.
fn again(db: &Database, chat: &str, id: &str, words: &str, result: &str) -> Value {
    let Ok(mut reply) = serde_json::from_str::<Value>(result) else {
        return uncertain(words);
    };
    if let Some(reply) = reply.as_object_mut() {
        if reply.contains_key("status")
            && let Ok(Some(item)) = db.get_scheduled_message(chat, id)
        {
            let status = message_status(&item.status);
            reply.insert("status".into(), json!(status));
        }
        reply.insert("deduplicated".into(), json!(true));
    }
    reply
}

/// How a queued message's state is said in the answer to its send.
pub(crate) fn message_status(stored: &str) -> &str {
    match stored {
        "pending" => "queued",
        "delivering" => "sending",
        "delivered" => "sent",
        other => other,
    }
}

fn uncertain(words: &str) -> Value {
    let message = if words.starts_with("prompt ") {
        "Noyce stopped while it was sending this message, so it may have arrived. Look in the chat, and send it again if it is not there."
    } else {
        "Noyce stopped while it was doing this, so it may be done. Check first, then try again."
    };
    json!({"type": "error", "code": UNCERTAIN, "message": message})
}

fn other(words: &str) -> Value {
    let message = if words.starts_with("prompt ") {
        "An earlier version of this message has already arrived, so this one was not sent."
    } else {
        "This was already asked for in another form, so nothing was done. Try again."
    };
    json!({"type": "error", "code": "other_words", "message": message})
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn open(path: &std::path::Path) -> Arc<Mutex<Database>> {
        Arc::new(Mutex::new(Database::open(path).expect("database")))
    }

    /// Something that counts how often it is done.
    fn deed(count: &Arc<AtomicUsize>, reply: Value) -> impl Future<Output = Value> + Send + use<> {
        let count = Arc::clone(count);
        async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            count.fetch_add(1, Ordering::SeqCst);
            reply
        }
    }

    #[tokio::test]
    async fn a_lost_reply_and_a_restart_do_not_send_twice() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("noyce.db");
        let count = Arc::new(AtomicUsize::new(0));
        let sent = json!({"type": "prompt_ack", "status": "sent"});
        let words = message_words("hello", false);
        let db = open(&path);
        // The one who asked leaves before the answer.
        let asked = once(&db, "chat", "m1", &words, deed(&count, sent.clone()));
        assert!(
            tokio::time::timeout(Duration::from_millis(5), asked)
                .await
                .is_err()
        );
        let reply = once(&db, "chat", "m1", &words, deed(&count, sent.clone())).await;
        assert_eq!(
            (&reply["status"], &reply["deduplicated"]),
            (&json!("sent"), &json!(true))
        );
        drop(db);

        let db = open(&path);
        let reply = once(&db, "chat", "m1", &words, deed(&count, sent.clone())).await;
        assert_eq!(
            (&reply["status"], &reply["deduplicated"]),
            (&json!("sent"), &json!(true))
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);

        // The same id with other words, and another device with its own id.
        let changed = message_words("goodbye", false);
        let reply = once(&db, "chat", "m1", &changed, deed(&count, sent.clone())).await;
        assert_eq!(reply["code"], "other_words", "{reply}");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let reply = once(&db, "chat", "m2", &words, deed(&count, sent)).await;
        assert!(reply["deduplicated"].is_null());
        assert_eq!(count.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn cut_off_by_a_restart_is_said_and_not_repeated() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("noyce.db");
        let words = message_words("hello", false);
        Database::open(&path)
            .expect("database")
            .begin_action("chat", "m1", &words)
            .expect("begin");
        let count = Arc::new(AtomicUsize::new(0));
        let db = open(&path);
        let reply = once(&db, "chat", "m1", &words, deed(&count, json!({}))).await;
        assert_eq!(reply["code"], UNCERTAIN, "{reply}");
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn a_refusal_may_try_again_but_an_unconfirmed_send_may_not() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let count = Arc::new(AtomicUsize::new(0));
        let refused = json!({"type": "error", "message": "The agent is busy."});
        for tries in 1..3 {
            once(&db, "chat", "m1", "push", deed(&count, refused.clone())).await;
            assert_eq!(count.load(Ordering::SeqCst), tries);
        }
        let unsure = json!({"type": "error", "code": UNCERTAIN});
        for _ in 0..2 {
            let reply = once(&db, "chat", "m2", "push", deed(&count, unsure.clone())).await;
            assert_eq!(reply["code"], UNCERTAIN);
        }
        assert_eq!(count.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn repeats_at_the_same_moment_share_one_result() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let count = Arc::new(AtomicUsize::new(0));
        let ask = || {
            once(
                &db,
                "",
                "a",
                "launch",
                deed(&count, json!({"session_id": "s"})),
            )
        };
        let (one, two, three) = tokio::join!(ask(), ask(), ask());
        for reply in [one, two, three] {
            assert_eq!(reply["session_id"], "s");
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(
            !running()
                .keys()
                .any(|key| key.0 == Arc::as_ptr(&db) as usize)
        );
    }

    #[tokio::test]
    async fn a_repeat_of_a_queued_message_says_where_it_is_now() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let words = message_words("hello", false);
        let queued = json!({"type": "prompt_ack", "status": "queued", "id": "m1"});
        db.lock()
            .await
            .schedule_message("m1", "chat", "hello", 0)
            .expect("queue");
        let send = || {
            once(
                &db,
                "chat",
                "m1",
                &words,
                std::future::ready(queued.clone()),
            )
        };
        send().await;
        assert_eq!(send().await["status"], "queued");
        db.lock()
            .await
            .cancel_message("chat", "m1")
            .expect("cancel");
        assert_eq!(send().await["status"], "cancelled");
    }

    #[tokio::test]
    async fn an_http_answer_is_the_same_the_second_time() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let bad = || async {
            Ok((StatusCode::BAD_REQUEST, Json(json!({"message": "No."}))).into_response())
        };
        let good = || async { Ok(Json(json!({"session_id": "s1"})).into_response()) };
        let read = async |response: Response| -> Value {
            let bytes = axum::body::to_bytes(response.into_body(), 1 << 16)
                .await
                .expect("body");
            serde_json::from_slice(&bytes).expect("json")
        };
        let refused = http(&db, "", "a", "launch", bad()).await.expect("answer");
        assert_eq!(refused.status(), StatusCode::BAD_REQUEST);
        assert_eq!(read(refused).await["message"], "No.");
        for _ in 0..2 {
            let started = http(&db, "", "a", "launch", good()).await.expect("answer");
            assert_eq!(started.status(), StatusCode::OK);
            assert_eq!(read(started).await["session_id"], "s1");
        }
        let other = http(&db, "", "a", "another", good()).await.expect("answer");
        assert_eq!(other.status(), StatusCode::CONFLICT);
        assert_eq!(read(other).await["code"], "other_words");
    }

    /// Both ways a command comes in look at the receipt before anything is done.
    #[tokio::test]
    async fn a_command_with_a_receipt_is_answered_from_it() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let launch = json!({"type": "launch", "agent": "codex", "once": "do-1"});
        let first = [
            (
                "c1",
                "m1",
                message_words("hi", false),
                json!({"type": "prompt_ack", "status": "sent"}),
            ),
            (
                "",
                "do-1",
                launch.to_string(),
                json!({"type": "launch_ack", "session_id": "s1"}),
            ),
        ];
        for (chat, id, words, reply) in first {
            let db = db.lock().await;
            assert!(matches!(
                db.begin_action(chat, id, &words),
                Ok(Receipt::New)
            ));
            db.end_action(chat, id, Some(&reply.to_string()))
                .expect("end");
        }
        let ask = async |request: Value| crate::remote::dispatch(&db, request).await;
        let mut again = launch.clone();
        again["request_id"] = json!("another");
        let reply = ask(again).await;
        assert_eq!(
            (&reply["session_id"], &reply["deduplicated"]),
            (&json!("s1"), &json!(true)),
            "{reply}"
        );
        let prompt =
            |text: &str| json!({"type": "prompt", "session_id": "c1", "id": "m1", "text": text});
        let reply = ask(prompt("hi")).await;
        assert_eq!(
            (&reply["status"], &reply["deduplicated"]),
            (&json!("sent"), &json!(true)),
            "{reply}"
        );
        assert_eq!(ask(prompt("other")).await["code"], "other_words");
    }

    #[test]
    fn only_the_actions_that_hurt_carry_an_id() {
        let request = json!({"once": "a-1", "id": "m-1"});
        assert_eq!(id_of("git_push", &request), Some("a-1"));
        assert_eq!(id_of("prompt", &request), Some("m-1"));
        assert_eq!(id_of("git_stage", &request), None);
        let jake = |op: &str| json!({"type": "jake", "op": op, "id": "m-1"});
        assert_eq!(id_of("jake", &jake("say_late")), Some("m-1"));
        // The person's Try again sends the same id on purpose.
        assert_eq!(id_of("jake", &jake("say")), None);
        assert_eq!(id_of("launch", &json!({"once": "not valid"})), None);
    }
}
