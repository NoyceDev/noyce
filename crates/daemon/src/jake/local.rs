//! What Noyce already knows on this computer: agent limits, failed runs and branches of Jake's that
//! no longer merge. Uses no network.

use super::watch::{Polled, WatchError, event, save};
use crate::automation::store;
use crate::automation_runs::{AutomationRun, RunStatus, load};
use crate::commit_writer;
use noyce_core::jake::{EventKind, EventSource, JakeSettings, StateNow};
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

/// When a run was over.
pub(super) fn ended(run: &AutomationRun) -> Option<chrono::DateTime<chrono::Utc>> {
    let at = chrono::DateTime::parse_from_rfc3339(run.finished_at.as_deref()?);
    Some(at.ok()?.to_utc())
}

pub(super) async fn poll(db: &Arc<Mutex<Database>>) -> Result<Polled, WatchError> {
    let now = chrono::Utc::now();
    let mut states = Vec::new();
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
        // His own runs report through their task.
        if run.status == RunStatus::Failed
            && !run.request.jakes()
            && let Some(ended) = ended(&run)
            && now - ended < chrono::Duration::days(1)
        {
            let key = format!("run:{}", run.id);
            add(EventKind::RunFailed, key, &run.request.name, ended);
        }
    }
    let mut polled = conflicts(crate::conflicts::base_conflicts().await);
    polled.states.extend(states);
    Ok(polled)
}

/// Branches of his that no longer merge. One that is not in the answer merges again or is gone;
/// one that could not be checked stays as it was, and so do all before the first check.
pub(super) fn conflicts(found: Option<Vec<(String, Option<bool>)>>) -> Polled {
    let mut polled = Polled {
        partial: found.is_none(),
        ..Polled::default()
    };
    if found.is_some() {
        polled.listed.push("conflict:".to_owned());
    }
    let his = found.into_iter().flatten();
    let his = his.filter(|(branch, state)| branch.starts_with("jake/") && *state != Some(false));
    polled.states.extend(his.map(|(branch, state)| {
        let key = format!("conflict:{branch}");
        let kind = EventKind::MergeConflict;
        StateNow {
            event: event(EventSource::Local, kind, &key, &branch, chrono::Utc::now()),
            state: state.map(|_| "new"),
            key,
        }
    }));
    polled
}
