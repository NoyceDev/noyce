//! What Noyce already knows on this computer: agent limits, failed runs, chats that wait for an
//! approval and branches of Jake's that no longer merge. Uses no network.

use super::watch::{Polled, WatchError, event, save};
use crate::automation::store;
use crate::automation_runs::{GUEST, RunStatus, load};
use crate::commit_writer;
use noyce_core::jake::{EventKind, EventSource, JakeSettings, StateNow};
use noyce_core::redact::redact_chat_content;
use noyce_core::{QuotaSnapshot, TrustLevel};
use noyce_store::Database;
use std::sync::Arc;
use tokio::sync::Mutex;

/// From here a limit is close enough to its end that its reset is worth telling.
const NEARLY_USED: f64 = 85.0;

pub(super) async fn quotas(
    db: &Arc<Mutex<Database>>,
    settings: &JakeSettings,
) -> Result<(), String> {
    let now = store(db, |db| {
        let readings = db.get_latest_quota_snapshots()?;
        let named = |it: &QuotaSnapshot| quota(it, &commit_writer::agent_name(db, &it.provider));
        Ok(readings.iter().filter_map(named).collect())
    })
    .await?;
    save(db, EventSource::Quota, settings.clone(), move |seen| {
        let was_used = seen.clone();
        let news = seen.states(now, true);
        // A limit that was never close to its end resets without anybody noticing.
        news.into_iter()
            .filter(|event| was_used.state(&event.external_id) == Some("used"))
            .collect()
    })
    .await
}

fn quota(reading: &QuotaSnapshot, agent: &str) -> Option<StateNow> {
    if !matches!(reading.basis, TrustLevel::Exact | TrustLevel::Api) {
        return None;
    }
    let key = format!(
        "{}:{}:{:?}:{}",
        reading.provider, reading.limit_id, reading.window, reading.origin
    );
    Some(StateNow {
        event: event(
            EventSource::Quota,
            EventKind::QuotaReset,
            &key,
            &format!("{agent} has room again"),
            reading.observed_at,
        ),
        key,
        state: Some(if reading.used_pct >= NEARLY_USED {
            "used"
        } else {
            "free"
        }),
    })
}

pub(super) async fn poll(db: &Arc<Mutex<Database>>) -> Result<Polled, WatchError> {
    let now = chrono::Utc::now();
    let (mut states, mut questions) = (Vec::new(), Vec::new());
    let mut add = |kind, key: String, title: &str, at: chrono::DateTime<chrono::Utc>| {
        states.push(StateNow {
            state: Some("new"),
            event: event(EventSource::Local, kind, &key, title, at),
            key,
        });
    };
    let runs = store(db, |db| Ok(load(db).unwrap_or_default()))
        .await
        .map_err(|_| WatchError::Failed(None))?;
    for run in runs {
        let ended = run
            .finished_at
            .as_deref()
            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
            .map(|at| at.to_utc());
        // His own runs report through their task.
        if run.status == RunStatus::Failed
            && !matches!(run.request.source.as_str(), "jake" | GUEST)
            && let Some(ended) = ended
            && now - ended < chrono::Duration::days(1)
        {
            let key = format!("run:{}", run.id);
            add(EventKind::RunFailed, key, &run.request.name, ended);
        }
    }
    // What an agent of the person's own chats asks is between the two of them.
    let his = store(db, Database::jake_working_chats)
        .await
        .map_err(|_| WatchError::Failed(None))?;
    for approval in crate::approvals::global().pending() {
        // What he asks himself has a message of its own.
        if approval.agent == "Jake" {
            continue;
        }
        let Some(title) = his.get(&approval.session_id) else {
            continue;
        };
        let at = i64::try_from(approval.created_at)
            .ok()
            .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
            .unwrap_or(now);
        let chat = super::chats::about(&approval.session_id);
        let mut asks = event(
            EventSource::Local,
            EventKind::ApprovalWaiting,
            &chat,
            title,
            at,
        );
        asks.payload_redacted = redact_chat_content(&approval.summary);
        questions.push(StateNow {
            state: Some("new"),
            event: asks,
            key: format!("approval:{}", approval.id),
        });
    }
    for branch in crate::conflicts::unmergeable_branches().await {
        if branch.starts_with("jake/") {
            add(
                EventKind::MergeConflict,
                format!("conflict:{branch}"),
                &branch,
                now,
            );
        }
    }
    states.append(&mut questions);
    Ok(Polled {
        states,
        ..Polled::default()
    })
}
