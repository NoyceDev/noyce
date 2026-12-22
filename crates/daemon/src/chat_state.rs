//! The State panel: what a chat's record says now (`chat_state`), and what a person puts on it or
//! takes off it (`chat_state_mark`). Both are console commands, so phones have them too.

use std::sync::Arc;

use chrono::Utc;
use noyce_core::ledger::{LedgerView, Mark, MarkKind, Origin, RequestState};
use noyce_pty::code_map::{Project, State};
use noyce_store::{Database, PendingHandoff};
use serde_json::{Value, json};
use tokio::sync::Mutex;

use crate::handoff_brief::Handoff;

const READ: &str = "Noyce could not read this chat's record. Try again.";
const GONE: &str = "That is no longer in this chat. Reload it and try again.";

fn error(message: &str) -> Value {
    json!({ "type": "error", "message": message })
}

fn read(db: &Database, id: &str) -> Result<(LedgerView, Option<Project>), noyce_store::Error> {
    let hosted = noyce_pty::list_active_sessions();
    let mut handoff = Handoff::read(db, id, &hosted, "")?;
    handoff.pending = PendingHandoff::default();
    Ok((handoff.view(), handoff.code_map()))
}

/// How the project's code map stands, for the panel.
fn map_state(project: &Project) -> Value {
    let status = project.status();
    let state = match (project.choice(), &status) {
        (Some(false), _) => json!("off"),
        // The person said to map it anyway; it is made when an agent asks or a chat starts.
        (Some(true), Some(status)) if status.state == State::TooLarge => json!("none"),
        (_, Some(status)) => json!(status.state),
        (_, None) => json!("none"),
    };
    json!({ "state": state, "files": status.map(|status| status.files) })
}

/// Answers `chat_state`, `chat_handoff` (the last handoff alone) and `chat_state_mark`.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request["session_id"]
        .as_str()
        .filter(|id| !id.trim().is_empty() && id.len() <= 256)
        .map(str::to_owned)
    else {
        return error("Pick a chat, then try again.");
    };
    let delivered = db.lock().await.delivered_handoff(&id).ok().flatten();
    let handoff: Value = delivered
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    if request["type"] == "chat_handoff" {
        return json!({ "type": "chat_handoff", "session_id": id, "handoff": handoff });
    }
    let chat = id.clone();
    let (view, project) = match crate::reads::read(db, move |guard| read(guard, &chat)).await {
        Some(Ok(found)) => found,
        _ => return error(READ),
    };
    if request["type"] == "chat_state" {
        return json!({ "type": "chat_state", "session_id": id, "state": view, "handoff": handoff, "code_map": project.as_ref().map(map_state) });
    }
    if let Some(on) = request["code_map"].as_bool() {
        return match project.map(|project| project.choose(on)) {
            Some(Ok(())) => json!({ "type": "chat_state_marked", "session_id": id }),
            _ => error("Noyce could not change the code map for this project. Try again."),
        };
    }
    let marked = mark(&*db.lock().await, &id, &view, request);
    match marked {
        Ok(()) => json!({ "type": "chat_state_marked", "session_id": id }),
        Err(message) => error(message),
    }
}

/// One change a person makes. `event_id` names a message, `id` something the panel lists.
fn mark(db: &Database, id: &str, view: &LedgerView, request: &Value) -> Result<(), &'static str> {
    let message = || {
        let event = request["event_id"].as_str();
        view.messages
            .iter()
            .find(|m| Some(m.event_id.as_str()) == event)
            .ok_or(GONE)
    };
    let entry = request["id"].as_str().unwrap_or_default();
    // The selected words, else the whole message.
    let words = request["text"].as_str().map(str::trim).unwrap_or_default();
    let (kind, key, text, status) = match request["action"].as_str().unwrap_or_default() {
        action @ ("mark_decision" | "mark_request" | "mark_constraint") => {
            let message = message()?;
            let kind = match action {
                "mark_decision" => MarkKind::Decision,
                "mark_request" => MarkKind::Request,
                _ => MarkKind::Constraint,
            };
            let text = if words.is_empty() {
                &message.text
            } else {
                words
            };
            (kind, message.event_id.as_str(), text, None)
        }
        "new_topic" => {
            let message = message()?;
            (MarkKind::TopicStart, message.event_id.as_str(), "", None)
        }
        action @ ("close_request" | "reopen_request" | "drop_request") => {
            let state = match action {
                "close_request" => RequestState::Done,
                "reopen_request" => RequestState::Open,
                _ => RequestState::Withdrawn,
            };
            let request = view.requests.iter().find(|r| r.id == entry).ok_or(GONE)?;
            (
                MarkKind::RequestStatus,
                entry,
                request.text.as_str(),
                Some(state.as_str()),
            )
        }
        "drop_decision" => {
            let decision = view.decisions.iter().find(|d| d.id == entry).ok_or(GONE)?;
            (
                MarkKind::Decision,
                entry,
                decision.text.as_str(),
                Some("superseded"),
            )
        }
        action @ ("rename_topic" | "join_topic") => {
            let topic = view.topics.iter().position(|t| t.id == entry).ok_or(GONE)?;
            if action == "join_topic" {
                if topic == 0 {
                    return Err("The first topic has none before it to join.");
                }
                // The start and the join are one choice: the last one made stands.
                let conversation = db.ledger_conversation_for_session(id).map_err(|_| READ)?;
                db.ledger_remove_mark(&conversation, MarkKind::TopicStart, entry)
                    .map_err(|_| READ)?;
                (MarkKind::TopicJoin, entry, "", None)
            } else if words.is_empty() {
                return Err("Give the topic a name.");
            } else {
                (MarkKind::TopicName, entry, words, None)
            }
        }
        _ => return Err("Noyce does not know this action. Update Noyce on both devices."),
    };
    let mark = Mark {
        kind,
        key: key.to_owned(),
        text: text.to_owned(),
        status: status.map(str::to_owned),
        origin: Origin::UserPinned,
        files: Vec::new(),
        at: Utc::now(),
    };
    let saved = db
        .ledger_conversation_for_session(id)
        .and_then(|chat| db.ledger_put_mark(&chat, &mark));
    saved.map_err(|error| {
        tracing::warn!(%error, "chat record could not be changed");
        "Noyce could not save this. Try again."
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handoff_brief::tests::{CHAT, chat};

    async fn ask(db: &Arc<Mutex<Database>>, request: Value) -> Value {
        let mut request = request;
        request["session_id"] = json!(CHAT);
        crate::remote::dispatch(db, request).await
    }

    async fn state(db: &Arc<Mutex<Database>>) -> Value {
        let reply = ask(db, json!({ "type": "chat_state" })).await;
        assert_eq!(reply["type"], "chat_state", "{reply}");
        reply["state"].clone()
    }

    async fn act(db: &Arc<Mutex<Database>>, action: Value) {
        let mut request = action;
        request["type"] = json!("chat_state_mark");
        let reply = ask(db, request).await;
        assert_eq!(reply["type"], "chat_state_marked", "{reply}");
    }

    #[tokio::test]
    async fn the_panel_shows_the_record_without_the_conversation() {
        let db = Arc::new(Mutex::new(chat()));
        let state = state(&db).await;
        assert_eq!(state["requests"][0]["state"], "open");
        assert_eq!(state["tests"][0]["failed"], 1);
        assert_eq!(state["files"][0]["path"], "src/tax.rs");
        assert_eq!(state["topics"][0]["id"], "e1");
        assert!(state.get("messages").is_none());
    }

    #[tokio::test]
    async fn requests_are_closed_reopened_and_dropped() {
        let db = Arc::new(Mutex::new(chat()));
        let id = state(&db).await["requests"][0]["id"].clone();
        for (action, expected) in [
            ("close_request", "done"),
            ("reopen_request", "open"),
            ("drop_request", "withdrawn"),
        ] {
            act(&db, json!({ "action": action, "id": id })).await;
            assert_eq!(state(&db).await["requests"][0]["state"], expected);
        }
    }

    #[tokio::test]
    async fn messages_become_decisions_requests_and_topics() {
        let db = Arc::new(Mutex::new(chat()));
        act(
            &db,
            json!({ "action": "mark_decision", "event_id": "e3", "text": "Tax is in" }),
        )
        .await;
        act(
            &db,
            json!({ "action": "mark_constraint", "event_id": "e1" }),
        )
        .await;
        act(&db, json!({ "action": "new_topic", "event_id": "e3" })).await;
        let now = state(&db).await;
        assert_eq!(now["decisions"][0]["text"], "Tax is in");
        assert_eq!(now["decisions"][0]["origin"], "user_pinned");
        assert!(now["requests"].to_string().contains("constraint"));
        act(&db, json!({ "action": "drop_decision", "id": "e3" })).await;
        act(
            &db,
            json!({ "action": "rename_topic", "id": "e1", "text": "Tax" }),
        )
        .await;
        let now = state(&db).await;
        assert_eq!(now["decisions"], json!([]));
        assert_eq!(now["topics"][0]["label"], "Tax");
    }

    #[tokio::test]
    async fn the_last_handoff_is_kept_for_the_console_until_the_chat_is_deleted() {
        let db = chat();
        let handoff = Handoff::read(&db, CHAT, &[], "codex").expect("read");
        assert_eq!(
            handoff.agent_before("codex").as_deref(),
            Some("Claude Code")
        );
        assert_eq!(handoff.agent_before("claude-code"), None);
        let (brief, view) = handoff.write(noyce_core::ledger::BriefTarget::Switch);
        let sent =
            crate::handoff_brief::delivered(&brief, &view, Some("Claude Code".into()), "codex");
        db.save_delivered_handoff(CHAT, &sent.to_string())
            .expect("save");
        let db = Arc::new(Mutex::new(db));
        let reply = ask(&db, json!({ "type": "chat_handoff" })).await;
        let handoff = &reply["handoff"];
        assert_eq!(
            (&handoff["from"], &handoff["to"]),
            (&json!("Claude Code"), &json!("Codex"))
        );
        assert_eq!(
            (&handoff["requests"], &handoff["files"]),
            (&json!(1), &json!(1))
        );
        assert!(
            handoff["brief"]
                .as_str()
                .is_some_and(|text| text.contains("src/tax.rs"))
        );
        db.lock()
            .await
            .delete_conversation_chat(CHAT)
            .expect("delete");
        let reply = ask(&db, json!({ "type": "chat_handoff" })).await;
        assert_eq!(reply["handoff"], Value::Null);
    }

    #[tokio::test]
    async fn what_is_not_there_is_refused_in_plain_words() {
        let db = Arc::new(Mutex::new(chat()));
        for action in [
            json!({ "action": "close_request", "id": "r0" }),
            json!({ "action": "mark_decision", "event_id": "nope" }),
            json!({ "action": "join_topic", "id": "e1" }),
            json!({ "action": "rename_topic", "id": "e1", "text": " " }),
            json!({ "action": "dance" }),
        ] {
            let mut request = action.clone();
            request["type"] = json!("chat_state_mark");
            assert_eq!(ask(&db, request).await["type"], "error", "{action}");
        }
        let nobody = json!({ "type": "chat_state", "session_id": "" });
        assert_eq!(command(&db, &nobody).await["type"], "error");
    }
}
