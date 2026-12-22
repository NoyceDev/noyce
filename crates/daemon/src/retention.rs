//! Applies the history retention settings to Noyce's own database rows.
//!
//! Only Noyce-owned rows in `state.db` are deleted; agent-owned logs are never touched.
//! Chat attachments are pruned separately by [`crate::attachments::prune_if_due`].

use noyce_store::Database;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);

/// Days of quota readings kept: only each limit's newest one and the minutes before it are read.
const QUOTA_READING_DAYS: u32 = 2;

/// Deletes activity rows past the saved retention window and quota readings no screen reads.
/// Returns the rows deleted.
fn apply(db: &Database) -> Result<usize, noyce_store::Error> {
    let quota = db.purge_quota_snapshots_older_than(QUOTA_READING_DAYS)?;
    let activity = match db
        .get_user_settings()?
        .activity_retention_days
        .filter(|days| *days > 0)
    {
        Some(days) => db.purge_activity_events_older_than(days)?,
        None => 0,
    };
    Ok(quota + activity)
}

/// Applies retention when the daemon starts and then at most once an hour; called from the
/// automation loop.
pub(crate) async fn prune_if_due(db: &Arc<Mutex<Database>>) {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    {
        let Ok(mut last) = LAST.lock() else { return };
        if last.is_some_and(|at| at.elapsed() < PRUNE_EVERY) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let db = Arc::clone(db);
    match tokio::task::spawn_blocking(move || apply(&db.blocking_lock())).await {
        Ok(Ok(0)) => {}
        Ok(Ok(removed)) => tracing::info!("history retention removed {removed} old rows"),
        _ => tracing::warn!("history retention could not run; it retries in an hour"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use noyce_core::{
        ActivityEvent, ActivityKind, AgentId, Project, Session, SessionState, Surface,
    };

    fn database_with_activity(days_ago: &[i64]) -> Database {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/workspace/retention", None);
        let session = Session {
            id: "codex:retention".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let activity: Vec<_> = days_ago
            .iter()
            .map(|days| ActivityEvent {
                session_id: session.id.clone(),
                timestamp: Utc::now() - chrono::Duration::days(*days),
                kind: ActivityKind::ToolStart,
                tool_name: None,
                summary_redacted: None,
                duration_ms: None,
            })
            .collect();
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/retention.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "retention".into(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(&[project], &[session], &[], &activity, &[], &checkpoint)
            .expect("activity");
        db
    }

    /// Counts the rows left by deleting everything up to now (all test rows are in the past).
    fn activity_rows(db: &Database) -> usize {
        db.purge_activity_events_older_than(0).expect("count")
    }

    #[test]
    fn retention_deletes_activity_past_the_saved_window() {
        let db = database_with_activity(&[45, 31, 2]);
        assert_eq!(apply(&db).expect("default window is 30 days"), 2);
        assert_eq!(activity_rows(&db), 1);

        let db = database_with_activity(&[45, 2]);
        db.set_user_settings(&noyce_core::UserSettings {
            activity_retention_days: Some(60),
            ..noyce_core::UserSettings::default()
        })
        .expect("save window");
        assert_eq!(apply(&db).expect("longer window"), 0);
        assert_eq!(activity_rows(&db), 2);
    }

    #[test]
    fn retention_keeps_everything_when_set_to_forever() {
        for days in [None, Some(0)] {
            let db = database_with_activity(&[400]);
            db.set_user_settings(&noyce_core::UserSettings {
                activity_retention_days: days,
                ..noyce_core::UserSettings::default()
            })
            .expect("save");
            assert_eq!(apply(&db).expect("forever"), 0);
            assert_eq!(activity_rows(&db), 1);
        }
    }
}
