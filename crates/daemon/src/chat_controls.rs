//! Explicit native context controls shared by the desktop and encrypted Remote.

use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

fn target<'a>(
    db: &Database,
    id: &str,
    sessions: &[noyce_core::Session],
    hosted: &'a [noyce_pty::SessionRecord],
) -> Option<&'a noyce_pty::SessionRecord> {
    if db.hidden_conversations().ok()?.contains(id)
        || db
            .conversation_target(id)
            .ok()?
            .is_some_and(|(_, _, pending)| pending)
    {
        return None;
    }
    crate::remote::conversation_host(db, id, sessions, hosted)
        .ok()?
        .filter(|host| noyce_pty::supports_compact(&host.agent))
}

pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request["session_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 128)
    else {
        return json!({"type":"error","message":"Choose a hosted conversation."});
    };
    let _control = crate::CONVERSATION_CONTROL.for_conversation(db, id).await;
    let database = Arc::clone(db);
    let conversation = id.to_owned();
    let host = tokio::task::spawn_blocking(move || {
        let db = database.blocking_lock();
        let sessions = db.list_active_sessions(usize::MAX).ok()?;
        let hosted = noyce_pty::list_active_sessions();
        target(&db, &conversation, &sessions, &hosted).cloned()
    })
    .await
    .ok()
    .flatten();
    if request["type"] == "chat_controls" {
        // Capability and readiness are separate answers. Whether this agent can compact at all
        // decides if the control belongs in the composer; whether it is idle right now decides
        // if pressing it would do anything. Reporting only the first is what put an enabled
        // button in front of a session that then refused the command.
        let Some(record) = host else {
            return json!({
                "type": "chat_controls", "session_id": id, "compact": false,
                "ready": false,
                "reason": "This chat has no active agent that supports compacting. Resume it first.",
            });
        };
        let ready = crate::conversation_accepts_prompt(db, id)
            .await
            .unwrap_or(false);
        return json!({
            "type": "chat_controls", "session_id": id, "compact": true,
            "ready": ready,
            "agent": record.agent,
            "reason": if ready { Value::Null } else {
                json!("The agent is working or waiting for approval. Compacting is available once it is idle.")
            },
        });
    }
    let Some(host) = host else {
        return json!({"type":"error","message":"This chat has no active agent that supports compacting. Resume it first."});
    };
    if !crate::conversation_accepts_prompt(db, id)
        .await
        .unwrap_or(false)
    {
        return json!({"type":"error","message":"The agent is working or waiting for approval. Try compacting when it is idle."});
    }
    match noyce_pty::compact(&host).await {
        Ok(()) => json!({"type":"chat_compact_ack","session_id":id,"status":"sent"}),
        Err(_) => {
            json!({"type":"error","message":"The agent did not accept the compact command. Check its terminal before retrying."})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_requires_the_owned_active_host_and_no_pending_handoff() {
        let db = Database::open_in_memory().unwrap();
        let mut host = noyce_pty::SessionRecord {
            session_id: "host-a".into(),
            agent: "claude-code".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 0,
            token: String::new(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        db.save_conversation_launch("host-a", "claude-code", ".", None)
            .unwrap();
        assert!(target(&db, "host-a", &[], std::slice::from_ref(&host)).is_some());
        assert!(target(&db, "outside-chat", &[], std::slice::from_ref(&host)).is_none());
        assert!(target(&db, "host-a", &[], &[]).is_none());
        host.agent = "terminal".into();
        assert!(target(&db, "host-a", &[], std::slice::from_ref(&host)).is_none());
        host.agent = "codex".into();
        db.continue_conversation("host-a", "next-host").unwrap();
        host.session_id = "next-host".into();
        db.save_conversation_launch("next-host", "codex", ".", None)
            .unwrap();
        assert!(target(&db, "host-a", &[], std::slice::from_ref(&host)).is_none());
        db.conversation_context_delivered("next-host").unwrap();
        assert!(target(&db, "host-a", &[], std::slice::from_ref(&host)).is_some());
        db.hide_conversation("host-a").unwrap();
        assert!(target(&db, "host-a", &[], std::slice::from_ref(&host)).is_none());
    }
}
