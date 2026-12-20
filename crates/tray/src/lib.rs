//! Native desktop tray application controller and state (`SPEC §3.10`, `§4.5`).
//!
//! Provides tray menu actions, notification triggers, and window focus hooks
//! for the Noyce tray icon across Windows, macOS, and Linux.

pub mod focus;

use noyce_store::Database;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::Mutex;

/// Tray application error type.
#[derive(Debug, Error)]
pub enum Error {
    /// Store query failure.
    #[error("store error: {0}")]
    Store(#[from] noyce_store::Error),
}

/// Compact badge summary for the system tray icon (`SPEC §3.10`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayStatus {
    /// Ongoing count (user chats plus workers needing attention), including the idle grace period.
    pub active_count: usize,
    /// Number of sessions currently blocked awaiting user approval.
    pub awaiting_approval_count: usize,
    /// Number of background worker chats running without needing user attention.
    pub worker_count: usize,
    /// Formatted status tooltip string.
    pub tooltip: String,
}

/// Formats the tray tooltip and state badge.
#[must_use]
pub fn format_tray_tooltip(status: &TrayStatus) -> String {
    let suffix = if status.active_count == 1 { "" } else { "s" };
    let base = if status.active_count > 0 {
        format!("{} active session{suffix}", status.active_count)
    } else {
        "No active sessions".to_owned()
    };
    let with_workers = if status.worker_count > 0 {
        let worker_suffix = if status.worker_count == 1 { "" } else { "s" };
        format!("{base}, {} worker{worker_suffix}", status.worker_count)
    } else {
        base
    };
    if status.awaiting_approval_count > 0 {
        format!(
            "{with_workers} · {} awaiting approval",
            status.awaiting_approval_count
        )
    } else {
        with_workers
    }
}

/// Computes the current [`TrayStatus`] from the active sessions in SQLite.
///
/// # Errors
/// Returns [`Error::Store`] if querying the database fails.
pub async fn compute_tray_status(db: &Arc<Mutex<Database>>) -> Result<TrayStatus, Error> {
    let guard = db.lock().await;
    let counts = noyce_daemon::tray_session_counts(&guard)?;
    let mut status = TrayStatus {
        active_count: counts.ongoing_count,
        awaiting_approval_count: counts.awaiting_approval_count,
        worker_count: counts.worker_count,
        tooltip: String::new(),
    };
    status.tooltip = format_tray_tooltip(&status);
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::{TrayStatus, compute_tray_status, format_tray_tooltip};
    use chrono::Utc;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};
    use noyce_store::{Database, SourceCheckpoint};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn seed_session(
        db: &mut Database,
        id: &str,
        agent: AgentId,
        state: SessionState,
        project_path: &str,
    ) {
        let now = Utc::now();
        let project = Project::from_origin(None, project_path, None);
        let session = Session {
            id: id.to_owned(),
            agent,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some(format!("Session {id}")),
            state,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let cp = SourceCheckpoint {
            file_path: format!("{project_path}/{id}.log"),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: format!("fp-{id}"),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &cp)
            .expect("commit session");
    }

    #[test]
    fn format_tray_tooltip_uses_plain_branded_status_and_trust_labels() {
        let idle = TrayStatus {
            active_count: 0,
            awaiting_approval_count: 0,
            worker_count: 0,
            tooltip: String::new(),
        };
        assert_eq!(format_tray_tooltip(&idle), "No active sessions");

        let running = TrayStatus {
            active_count: 3,
            awaiting_approval_count: 0,
            worker_count: 0,
            tooltip: String::new(),
        };
        assert_eq!(format_tray_tooltip(&running), "3 active sessions");

        let waiting = TrayStatus {
            active_count: 2,
            awaiting_approval_count: 1,
            worker_count: 0,
            tooltip: String::new(),
        };
        assert_eq!(
            format_tray_tooltip(&waiting),
            "2 active sessions · 1 awaiting approval"
        );

        let with_workers = TrayStatus {
            active_count: 1,
            awaiting_approval_count: 0,
            worker_count: 9,
            tooltip: String::new(),
        };
        assert_eq!(
            format_tray_tooltip(&with_workers),
            "1 active session, 9 workers"
        );
    }

    #[tokio::test]
    async fn compute_tray_status_excludes_running_workers_but_keeps_workers_needing_attention() {
        let mut db = Database::open_in_memory().expect("db");
        seed_session(
            &mut db,
            "claude-code:user-1",
            AgentId::ClaudeCode,
            SessionState::Thinking,
            "/repo/user",
        );

        let mut workers = Vec::new();
        for (idx, agent) in [
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
            AgentId::GenericCli,
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
            AgentId::GenericCli,
        ]
        .into_iter()
        .enumerate()
        {
            let host_id = format!("worker-host-{idx}");
            let native_id = format!("{}:{host_id}", agent.as_str());
            seed_session(
                &mut db,
                &native_id,
                agent,
                SessionState::Tool,
                &format!("/repo/w{idx}"),
            );
            db.bind_conversation_host(&host_id, &native_id)
                .expect("bind");
            workers.push(serde_json::json!({
                "id": format!("w-{idx}"),
                "session_id": host_id,
                "state": "running",
            }));
        }
        db.conn_execute_pref(
            "agent_workers",
            &serde_json::Value::Array(workers).to_string(),
        )
        .expect("save workers");

        let db = Arc::new(Mutex::new(db));
        let status = compute_tray_status(&db).await.expect("status");
        assert_eq!(status.active_count, 1);
        assert_eq!(status.awaiting_approval_count, 0);
        assert_eq!(status.worker_count, 10);
        assert_eq!(status.tooltip, "1 active session, 10 workers");

        {
            let guard = db.lock().await;
            let native_id = format!("{}:worker-host-0", AgentId::ClaudeCode.as_str());
            guard
                .conn
                .execute(
                    "UPDATE session SET state = 'awaiting_approval' WHERE id = ?1",
                    [&native_id],
                )
                .expect("set awaiting_approval");
        }

        let waiting = compute_tray_status(&db).await.expect("waiting status");
        assert_eq!(waiting.active_count, 2);
        assert_eq!(waiting.awaiting_approval_count, 1);
        assert_eq!(waiting.worker_count, 9);
        assert_eq!(
            waiting.tooltip,
            "2 active sessions, 9 workers · 1 awaiting approval"
        );
    }
}
