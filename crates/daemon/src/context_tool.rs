//! `noyce_context` and `noyce_record_decision`: how an agent looks up its chat's record, and puts
//! a decision on it. The chat is always the one that started the agent, never one it names.

use std::fmt::Write as _;

use chrono::Utc;
use noyce_core::ledger::{Mark, MarkKind, Origin, RequestState, bounded_redacted};
use noyce_store::Database;
use serde_json::{Value, json};

use crate::handoff_brief::Handoff;

/// Most characters one call answers with.
const MAX_REPLY: usize = 8_000;

const NO_CHAT: &str =
    "This agent was not started from a Noyce chat, so there is no chat to look up.";
const STORE: &str = "Noyce could not read this chat's record. Try again.";

pub(crate) fn definitions() -> Vec<Value> {
    let word = json!({ "type": "string" });
    let number = json!({ "type": "integer" });
    vec![
        json!({
            "name": "noyce_context",
            "description": "Look up this chat's earlier work: overview; requests (still open); tests; topics; file (path); search (text); turns (messages from..to). close_request marks request id as done.",
            "inputSchema": {
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["overview", "requests", "tests", "topics", "file", "search", "turns", "close_request"] },
                    "path": word, "text": word, "from": number, "to": number, "id": word
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "noyce_record_decision",
            "description": "Put a settled choice on this chat's record, so the next agent keeps it. One sentence with the reason; no secrets.",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": { "text": word, "files": { "type": "array", "items": word } },
                "additionalProperties": false
            }
        }),
    ]
}

/// The chat an agent may look at, and whether it may change that chat's record: a side chat reads
/// its main chat.
fn scope(db: &Database, host: &str) -> Result<(String, bool), noyce_store::Error> {
    Ok(match crate::side_chat::main_of(db, host)? {
        Some(main) => (main, false),
        None => (host.to_owned(), true),
    })
}

/// Lines from the start that fit one reply, and how many did not.
fn fit(lines: Vec<String>) -> String {
    let mut out = String::new();
    let total = lines.len();
    for (index, line) in lines.into_iter().enumerate() {
        if out.chars().count() + line.chars().count() > MAX_REPLY {
            let _ = write!(out, "({} more not shown)", total - index);
            return out;
        }
        out.push_str(&line);
        out.push('\n');
    }
    if out.is_empty() {
        out.push_str("Nothing on record.");
    }
    out
}

/// Answers `noyce_context`. Blocking: it takes the database lock and may read the whole chat.
pub(crate) fn context(
    db: &tokio::sync::Mutex<Database>,
    host: Option<&str>,
    args: &Value,
) -> Result<String, String> {
    let host = host.ok_or(NO_CHAT)?;
    let store = |error: noyce_store::Error| {
        tracing::warn!(%error, "chat record lookup failed");
        STORE.to_owned()
    };
    let hosted = noyce_pty::list_active_sessions();
    let (handoff, id, may_write) = {
        let guard = db.blocking_lock();
        let (id, may_write) = scope(&guard, host).map_err(store)?;
        let mut handoff = Handoff::read(&guard, &id, &hosted, "").map_err(store)?;
        handoff.pending = noyce_store::PendingHandoff::default();
        (handoff, id, may_write)
    };
    let word = |key: &str| args[key].as_str().map(str::trim).filter(|w| !w.is_empty());
    let op = args["op"].as_str().unwrap_or_default();
    if op == "overview" {
        let (brief, _) = handoff.write(noyce_core::ledger::BriefTarget::SideChat);
        return Ok(bounded(&brief.text));
    }
    let view = handoff.view();
    let lines = match op {
        "requests" => view
            .requests
            .iter()
            .filter(|r| matches!(r.state, RequestState::Open | RequestState::PossiblyDone))
            .map(|r| {
                let state = if r.state == RequestState::Open { "open" } else { "maybe done" };
                format!("{} ({}, {state}, message {}): {}", r.id, r.kind.as_str(), r.message, r.text)
            })
            .collect(),
        "tests" => view
            .tests
            .iter()
            .map(|t| {
                let failing = if t.failing.is_empty() {
                    String::new()
                } else {
                    format!("; failing: {}", t.failing.join(", "))
                };
                let changed = if t.changed_since.is_empty() {
                    String::new()
                } else {
                    format!("; changed since: {}", t.changed_since.join(", "))
                };
                format!("{}: {}{failing}{changed}", t.command, t.state.as_str())
            })
            .collect(),
        "topics" => view
            .topics
            .iter()
            .rev()
            .map(|t| {
                let messages: Vec<String> = t.messages.iter().map(usize::to_string).collect();
                format!("{} (messages {})", t.label, messages.join(", "))
            })
            .collect(),
        "file" => {
            let path = word("path").ok_or("Pass path: the file to look up.")?;
            handoff.file_history(path)
        }
        "search" => {
            let text = word("text").ok_or("Pass text: the words to look for.")?;
            let words: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
            view.messages
                .iter()
                .rev()
                .filter(|m| {
                    let lower = m.text.to_lowercase();
                    words.iter().all(|word| lower.contains(word))
                })
                .map(|m| line(m, 400))
                .collect()
        }
        "turns" => {
            let last = view.messages.len() as u64;
            let from = args["from"].as_u64().unwrap_or(last.saturating_sub(5)).max(1);
            let to = args["to"].as_u64().unwrap_or(last.max(from));
            if from > to {
                return Err("from must not be after to.".into());
            }
            view.messages
                .iter()
                .filter(|m| (from..=to).contains(&(m.number as u64)))
                .map(|m| line(m, MAX_REPLY - 200))
                .collect()
        }
        "close_request" => {
            if !may_write {
                return Err("A side chat only reads its main chat; close the request there.".into());
            }
            let wanted = word("id").ok_or("Pass id: a request id from op requests.")?;
            let request = view
                .requests
                .iter()
                .find(|r| r.id == wanted)
                .ok_or("No request with that id. List them with op requests.")?;
            let guard = db.blocking_lock();
            put(
                &guard,
                &id,
                MarkKind::RequestStatus,
                &request.id,
                &request.text,
                Some(RequestState::Done),
                Vec::new(),
            )
            .map_err(store)?;
            return Ok(format!("Marked as done: {}", request.text));
        }
        _ => return Err("Unknown op. Use overview, requests, tests, topics, file, search, turns or close_request.".into()),
    };
    Ok(fit(lines))
}

fn bounded(text: &str) -> String {
    text.chars().take(MAX_REPLY * 3).collect()
}

fn line(message: &noyce_core::ledger::Message, max: usize) -> String {
    let who = if message.from_user { "person" } else { "agent" };
    let mut text: String = message.text.chars().take(max).collect();
    if text.len() < message.text.len() {
        text.push_str(" (cut)");
    }
    format!("[{}] {who}: {text}", message.number)
}

fn put(
    db: &Database,
    id: &str,
    kind: MarkKind,
    key: &str,
    text: &str,
    status: Option<RequestState>,
    files: Vec<String>,
) -> Result<(), noyce_store::Error> {
    let conversation = db.ledger_conversation_for_session(id)?;
    db.ledger_put_mark(
        &conversation,
        &Mark {
            kind,
            key: key.to_owned(),
            text: text.to_owned(),
            status: status.map(|state| state.as_str().to_owned()),
            origin: Origin::AgentDeclared,
            files,
            at: Utc::now(),
        },
    )
}

/// Answers `noyce_record_decision`.
pub(crate) fn record_decision(
    db: &Database,
    host: Option<&str>,
    args: &Value,
) -> Result<String, String> {
    let host = host.ok_or(NO_CHAT)?;
    let text = bounded_redacted(args["text"].as_str().unwrap_or_default().trim(), 300);
    if text.is_empty() {
        return Err("Pass text: the decision in one sentence.".into());
    }
    let files: Vec<String> = args["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .take(20)
        .map(str::to_owned)
        .collect();
    let store = |error: noyce_store::Error| {
        tracing::warn!(%error, "decision was not recorded");
        "Noyce could not save the decision. Try again.".to_owned()
    };
    let (id, may_write) = scope(db, host).map_err(store)?;
    if !may_write {
        return Err("A side chat only reads its main chat; record the decision there.".into());
    }
    // The same decision told twice is one decision.
    let key = text.to_lowercase();
    put(db, &id, MarkKind::Decision, &key, &text, None, files).map_err(store)?;
    Ok(format!("Recorded: {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff_brief::tests::{CHAT, chat};
    use tokio::sync::Mutex;

    fn ask(db: &Mutex<Database>, args: Value) -> Result<String, String> {
        context(db, Some(CHAT), &args)
    }

    #[test]
    fn each_lookup_answers_from_this_chats_record() {
        let db = Mutex::new(chat());
        for (args, expected) in [
            (json!({"op":"overview"}), "Add tax to the cart."),
            (json!({"op":"requests"}), "update the README."),
            (json!({"op":"tests"}), "cargo test -p shop"),
            (json!({"op":"tests"}), "failing: adds_tax"),
            (json!({"op":"topics"}), "Add tax to the cart."),
            (json!({"op":"file","path":"tax.rs"}), "src/tax.rs"),
            (
                json!({"op":"search","text":"TAX fails"}),
                "[2] agent: Tax is in",
            ),
            (json!({"op":"turns","from":1,"to":1}), "[1] person: Add tax"),
        ] {
            let reply = ask(&db, args.clone()).expect("answers");
            assert!(reply.contains(expected), "{args}: {reply}");
        }
        assert!(
            !ask(&db, json!({"op":"turns","from":1,"to":1}))
                .expect("turns")
                .contains("[2]")
        );
        assert_eq!(
            ask(&db, json!({"op":"search","text":"zebra"})).expect("search"),
            "Nothing on record."
        );
        for wrong in [
            json!({"op":"file"}),
            json!({"op":"nope"}),
            json!({}),
            json!({"op":"turns","from":3,"to":1}),
        ] {
            assert!(ask(&db, wrong).is_err());
        }
        assert!(context(&db, None, &json!({"op":"overview"})).is_err());
    }

    #[test]
    fn another_chat_sees_none_of_it() {
        let db = Mutex::new(chat());
        let reply = context(&db, Some("codex:other"), &json!({"op":"turns"})).expect("answers");
        assert_eq!(reply, "Nothing on record.");
    }

    #[test]
    fn replies_are_bounded_and_hide_secrets() {
        let db = chat();
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        for minute in 10..40 {
            db.insert_chat_event(&crate::handoff_brief::tests::say(
                minute,
                noyce_core::ChatRole::User,
                &format!("{secret} {}", "word ".repeat(200)),
            ))
            .expect("message");
        }
        let db = Mutex::new(db);
        let reply = ask(&db, json!({"op":"turns","from":1})).expect("turns");
        assert!(reply.chars().count() <= MAX_REPLY + 40, "{}", reply.len());
        assert!(reply.contains("more not shown)"));
        assert!(!reply.contains(&secret));
    }

    #[test]
    fn a_request_is_closed_by_its_id_and_a_side_chat_cannot() {
        let db = Mutex::new(chat());
        let listed = ask(&db, json!({"op":"requests"})).expect("requests");
        let id = listed.split(' ').next().expect("id").to_owned();
        crate::side_chat::link_for_test(&db.blocking_lock(), "side", CHAT);
        let close = json!({"op":"close_request","id":id});
        assert!(context(&db, Some("side"), &close).is_err());
        assert!(
            context(&db, Some("side"), &json!({"op":"requests"}))
                .expect("reads")
                .contains(&id)
        );
        assert!(record_decision(&db.blocking_lock(), Some("side"), &json!({"text":"x"})).is_err());
        ask(&db, close).expect("closes");
        assert_eq!(
            ask(&db, json!({"op":"requests"})).expect("requests"),
            "Nothing on record."
        );
        assert!(ask(&db, json!({"op":"close_request","id":"r0"})).is_err());
    }

    #[test]
    fn a_decision_is_recorded_once_redacted_with_its_files() {
        let db = chat();
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        let args =
            json!({"text": format!("Store money as cents, not {secret}"), "files": ["src/tax.rs"]});
        record_decision(&db, Some(CHAT), &args).expect("records");
        record_decision(&db, Some(CHAT), &args).expect("records again");
        assert!(record_decision(&db, Some(CHAT), &json!({"text":" "})).is_err());
        let view = Handoff::read(&db, CHAT, &[], "codex").expect("read").view();
        assert_eq!(view.decisions.len(), 1);
        assert_eq!(view.decisions[0].files, ["src/tax.rs"]);
        assert_eq!(view.decisions[0].origin, Origin::AgentDeclared);
        assert!(!view.decisions[0].text.contains(&secret));
    }

    #[test]
    fn the_definitions_stay_small() {
        let size: usize = definitions()
            .iter()
            .map(|tool| tool.to_string().len())
            .sum();
        assert!(size < 1_600, "{size}");
    }
}
