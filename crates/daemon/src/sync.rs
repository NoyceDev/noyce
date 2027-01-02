//! Supabase cloud synchronization client structures and rollup hashing (`SPEC §3.15`).
//!
//! Provides:
//! - Device registration payload and token hash verification.
//! - Hourly usage rollup batching (`usage_hourly_sync`).
//! - Cross-device quota pool sync (`quota_pool_sync`).
//! - HMAC-SHA256 privacy-preserving project key generation (`SPEC §3.15.D`).

use crate::account_devices::lost;
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Serialize)]
pub(crate) struct CloudSyncStatus {
    state: &'static str,
    last_attempt_at: Option<String>,
    last_success_at: Option<String>,
    message: &'static str,
}

static SYNC_STATUS: Mutex<CloudSyncStatus> = Mutex::const_new(CloudSyncStatus {
    state: "unknown",
    last_attempt_at: None,
    last_success_at: None,
    message: "Cloud publication has not been checked in this daemon run.",
});

pub(crate) async fn cloud_sync_status() -> CloudSyncStatus {
    SYNC_STATUS.lock().await.clone()
}

#[derive(Clone, Serialize)]
pub(crate) struct UsageSyncStatus {
    state: &'static str,
    last_attempt_at: Option<String>,
    last_success_at: Option<String>,
    pushed_records: u64,
    message: &'static str,
}

static USAGE_SYNC_STATUS: Mutex<UsageSyncStatus> = Mutex::const_new(UsageSyncStatus {
    state: "off",
    last_attempt_at: None,
    last_success_at: None,
    pushed_records: 0,
    message: "Usage history backup is off.",
});

pub(crate) async fn usage_sync_status() -> UsageSyncStatus {
    USAGE_SYNC_STATUS.lock().await.clone()
}

/// Synchronized hourly usage record for multi-device mirroring and team rollups.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourlyUsageSync {
    /// Associated organization ID.
    pub org_id: String,
    /// Associated user ID.
    pub user_id: String,
    /// Originating device ID.
    pub device_id: String,
    /// UTC hourly bucket timestamp (e.g. `2026-10-26T15:00:00Z`).
    pub hour_bucket: DateTime<Utc>,
    /// Privacy-preserving HMAC-SHA256 hash or plaintext project key.
    pub project_key: String,
    /// Optional plaintext project name (omitted unless user opted in).
    pub project_label: Option<String>,
    /// Agent identifier.
    pub agent: String,
    /// Model identifier.
    pub model: String,
    /// Total input tokens during this hour bucket.
    pub input_tokens: u64,
    /// Total output tokens during this hour bucket.
    pub output_tokens: u64,
    /// Total cached input tokens read.
    pub cache_read_tokens: u64,
    /// Total cache write tokens.
    pub cache_write_tokens: u64,
    /// Total API-equivalent cost in USD.
    pub cost_usd: f64,
    /// Cost basis (`exact` or `estimated`).
    pub cost_basis: String,
    /// Number of turns executed.
    pub turn_count: u32,
}

/// Computes the privacy-preserving HMAC-SHA256 project key (`SPEC §3.15.D`).
///
/// A building block for hash-only project keys. The live snapshot does not use it yet: it sends
/// project names, as SPEC §3.15 discloses before an account is connected.
#[must_use]
pub fn hash_project_key(org_salt: &[u8], canonical_project_name: &str) -> String {
    let Ok(mut mac) = HmacSha256::new_from_slice(org_salt) else {
        return "proj_unhashed".to_owned();
    };
    mac.update(canonical_project_name.as_bytes());
    let res = mac.finalize().into_bytes();
    let mut hex = String::with_capacity(32);
    for b in &res[..16] {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    format!("proj_{hex}")
}

/// A range's project totals for Remote. Names and totals only: the report's id can be derived
/// from a local path.
fn project_totals(
    db: &Database,
    range: &str,
    from: Option<&str>,
) -> Result<Vec<Value>, noyce_store::Error> {
    Ok(db
        .generate_project_report(range, from, None)?
        .into_iter()
        .take(500)
        .map(|p| json!({"name": p.name, "sessions": p.sessions, "total_tokens": p.total_tokens, "cost_usd": p.cost_usd, "priced_turns": p.priced_turns, "unpriced_turns": p.unpriced_turns}))
        .collect())
}

/// `insights` over Remote: one range's totals, plan value, activity and projects, as the
/// desktop's Insights page reads them, so a phone does not depend on the published snapshot
/// (which is off unless the person publishes usage to their account).
///
/// `from` is where the range begins for another computer, whose day may begin at another time.
pub(crate) fn remote_insights(
    db: &Database,
    range: &str,
    from: Option<&str>,
) -> Result<Value, noyce_store::Error> {
    let timeline = db.generate_usage_report_timeline(range, from, None)?;
    let roi = crate::api::report_roi(&timeline, &db.get_user_profile()?, range);
    Ok(json!({
        "type": "insights",
        "range": range,
        "timeline": timeline,
        "roi_by_provider": roi["roi_by_provider"],
        "activity_heatmap": db.activity_heatmap(Utc::now().date_naive())?,
        "projects": project_totals(db, range, from)?,
    }))
}

fn build_remote_snapshot(db: &Database) -> Result<Value, noyce_store::Error> {
    let today = db.generate_usage_report_timeline("today", None, None)?;
    let week = db.generate_usage_report_timeline("7d", None, None)?;
    let month = db.generate_usage_report_timeline("30d", None, None)?;
    let calendar_month = db.generate_usage_report_timeline("month", None, None)?;
    let all = db.generate_usage_report_timeline("all", None, None)?;
    let profile = db.get_user_profile()?;
    let roi_by_timeline = json!({
        "today":crate::api::report_roi(&today,&profile,"today"),
        "7d":crate::api::report_roi(&week,&profile,"7d"),
        "30d":crate::api::report_roi(&month,&profile,"30d"),
        "month":crate::api::report_roi(&calendar_month,&profile,"month"),
        "all":crate::api::report_roi(&all,&profile,"all"),
    });
    let live_hosted = crate::remote::live_hosted_native_ids(db);
    let (sessions, count) =
        db.list_sessions_paginated_with_hosts(None, None, &live_hosted, 0, 200)?;
    let sessions: Vec<_> = sessions
        .into_iter()
        .map(|s| {
            json!({
                "id": s.id, "agent": s.agent, "surface": s.surface,
                "project_name": s.project_name, "model": s.model, "state": s.state,
                "is_active": s.is_active, "is_ongoing": s.is_ongoing, "presence": s.presence,
                "home_group": s.home_group,
                "started_at": s.started_at, "last_event_at": s.last_event_at,
                "input_tokens": s.input_tokens, "output_tokens": s.output_tokens,
                "cache_read_tokens": s.cache_read_tokens, "context_tokens": s.context_tokens,
                "context_window": s.context_window, "total_tokens": s.total_tokens,
                "context_fill_pct": s.context_fill_pct, "total_cost_usd": s.total_cost_usd,
                "priced_turns": s.priced_turns, "unpriced_turns": s.unpriced_turns,
                "usage_available": s.usage_available, "cost_basis": s.cost_basis,
            })
        })
        .collect();
    let mut sessions = crate::remote::snapshot_conversation_rows(db, sessions, &live_hosted);
    let (ongoing_count, active_count, total_count) = if crate::byovm::is_headless_mode() {
        let (_, ongoing_count) =
            db.list_sessions_paginated_with_hosts(None, Some("ongoing"), &live_hosted, 0, 1)?;
        let (_, active_count) =
            db.list_sessions_paginated_with_hosts(None, Some("active"), &live_hosted, 0, 1)?;
        (ongoing_count, active_count, count)
    } else {
        let exposed = db.remote_exposed_conversations().unwrap_or_default();
        sessions.retain(|row| row["id"].as_str().is_some_and(|id| exposed.contains(id)));
        if count <= 200 {
            let ongoing = sessions.iter().filter(|s| s["is_ongoing"] == true).count();
            let active = sessions.iter().filter(|s| s["is_active"] == true).count();
            (ongoing, active, sessions.len())
        } else {
            let (all_rows, _) =
                db.list_sessions_paginated_with_hosts(None, None, &live_hosted, 0, count)?;
            let all_json: Vec<Value> = all_rows
                .into_iter()
                .map(|s| {
                    json!({
                        "id": s.id,
                        "surface": s.surface,
                        "is_active": s.is_active,
                        "is_ongoing": s.is_ongoing,
                        "last_event_at": s.last_event_at,
                    })
                })
                .collect();
            let mut all_scoped =
                crate::remote::snapshot_conversation_rows(db, all_json, &live_hosted);
            all_scoped.retain(|row| row["id"].as_str().is_some_and(|id| exposed.contains(id)));
            let ongoing = all_scoped
                .iter()
                .filter(|s| s["is_ongoing"] == true)
                .count();
            let active = all_scoped.iter().filter(|s| s["is_active"] == true).count();
            (ongoing, active, all_scoped.len())
        }
    };
    let activity_heatmap = db.activity_heatmap(Utc::now().date_naive())?;
    // Per-range totals from the same report the desktop shows, so Remote never sums a partial list.
    let mut projects_by_timeline = serde_json::Map::new();
    for range in ["today", "7d", "30d", "all"] {
        projects_by_timeline.insert(range.into(), json!(project_totals(db, range, None)?));
    }
    let profiles: Vec<Value> = db
        .list_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|p| {
            json!({
                "id": p.id,
                "name": p.name,
                "color": p.color,
                "is_default": p.is_default,
                "primary_bot_host_id": p.primary_bot_host_id,
                "bot_lease_epoch": p.bot_lease_epoch,
            })
        })
        .collect();
    let host_name = noyce_platform::hostname();
    let remote_enabled = crate::remote_scope::effective_enabled(db);
    let active_profile_id = db
        .active_profile_id()
        .unwrap_or_else(|_| noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned());
    let active_profile = db.get_profile(&active_profile_id).ok().flatten();
    let active_profile_name = active_profile.as_ref().map_or_else(
        || crate::profiles::profile_display_name(db, &active_profile_id),
        |p| p.name.clone(),
    );
    let mut quota_views = crate::api::quota::quota_views_from_db(
        db,
        synced_quota(db.get_latest_quota_snapshots()?),
        Utc::now(),
    )?;
    if let Some(profile) = active_profile.as_ref() {
        quota_views.retain(|view| profile.agent_config(&view.snapshot.provider).enabled);
    }
    let waiting: Vec<Value> = if remote_enabled {
        let now_secs = u64::try_from(Utc::now().timestamp()).unwrap_or(0);
        crate::approvals::global()
            .pending()
            .into_iter()
            .filter(|item| crate::remote_scope::chat_visible_to_remote(db, &item.session_id))
            .map(|item| {
                let (_, prof_name) =
                    crate::profiles::session_or_workspace_profile(db, Some(&item.session_id), None);
                json!({
                    "id": item.id,
                    "agent": item.agent,
                    "session_id": item.session_id,
                    "expires_at": item.expires_at,
                    "remaining_secs": item.expires_at.saturating_sub(now_secs),
                    "host_name": host_name,
                    "profile_name": prof_name,
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(json!({
        "generated_at": Utc::now().to_rfc3339(),
        "host_name": host_name,
        "headless": crate::byovm::is_headless_mode(),
        "remote_enabled": remote_enabled,
        "active_profile_id": active_profile_id,
        "active_profile_name": active_profile_name,
        "timeline": today,
        "roi_by_timeline":roi_by_timeline,
        "timelines": { "today": today, "7d": week, "30d": month, "month": calendar_month, "all": all },
        "activity_heatmap": activity_heatmap,
        "projects_by_timeline": projects_by_timeline,
        "sessions": sessions,
        "waiting": waiting,
        "quota": quota_views,
        "profiles": profiles,
        "active_count": active_count,
        "ongoing_count": ongoing_count,
        "total_count": total_count,
    }))
}

/// Quota for the synced snapshot: one reading per pool (the newest across origins, as before
/// per-account limits) with the origin blanked, so no WSL distro name leaves this computer.
fn synced_quota(mut snapshots: Vec<noyce_core::QuotaSnapshot>) -> Vec<noyce_core::QuotaSnapshot> {
    snapshots.sort_by_key(|q| std::cmp::Reverse(q.observed_at));
    let mut seen = std::collections::HashSet::new();
    snapshots.retain(|q| seen.insert((q.provider.clone(), q.limit_id.clone(), q.window)));
    for q in &mut snapshots {
        q.origin.clear();
    }
    snapshots
}

/// Runs once: account sync used to be on by default, so a desktop that was already signed in
/// with the default keeps publishing. Every later sign-in leaves it off until turned on.
fn keep_existing_account_sync(db: &Database, signed_in: bool) -> Result<(), noyce_store::Error> {
    const DONE: &str = "account_sync_default_off";
    if db.conn_query_pref(DONE)?.is_some() {
        return Ok(());
    }
    if signed_in && db.conn_query_pref("feature_toggles")?.is_none() {
        db.set_feature_toggles(&noyce_core::FeatureToggles {
            account_sync_enabled: true,
            ..noyce_core::FeatureToggles::default()
        })?;
    }
    db.conn_execute_pref(DONE, "1")
}

/// Pushes a privacy-filtered live snapshot every minute after the user pairs an account.
pub fn spawn_cloud_sync(
    db: Arc<Mutex<Database>>,
    remote: Arc<crate::remote::RemoteManager>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let signed_in = noyce_platform::noyce_home().join("session.json").exists();
        let shared = Arc::clone(&db);
        if !matches!(
            tokio::task::spawn_blocking(move || {
                keep_existing_account_sync(&shared.blocking_lock(), signed_in)
            })
            .await,
            Ok(Ok(()))
        ) {
            tracing::warn!("could not record the account sync default");
        }
        let Ok(client) = crate::loopback_http::client_builder()
            .timeout(Duration::from_secs(10))
            .build()
        else {
            tracing::warn!("cloud sync client could not start");
            return;
        };
        tokio::spawn(crate::credential_sync::run(
            client.clone(),
            db.clone(),
            remote.clone(),
        ));
        // The device directory carries the desktop heartbeat. It runs on its own task so snapshot
        // and usage publication, which wait on the database, can never make a running desktop
        // look offline to signed-in phones.
        tokio::spawn({
            let (client, db, remote) = (client.clone(), db.clone(), remote.clone());
            async move {
                let mut devices_ticker = tokio::time::interval(Duration::from_secs(5));
                devices_ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                let mut backoff_secs = 0u64;
                let mut push_backoff_secs = 0u64;
                let mut next_push = tokio::time::Instant::now();
                let mut resets = ResetSchedule::default();
                loop {
                    tokio::select! {
                        _ = devices_ticker.tick() => {},
                        () = remote.devices.changed() => {},
                    }
                    match poll_devices(&client, &db, &remote).await {
                        Ok(paired) => {
                            backoff_secs = 0;
                            let now = tokio::time::Instant::now();
                            let Some((auth, devices)) = paired.filter(|_| now >= next_push) else {
                                continue;
                            };
                            // Notices wait on their own. When they cannot be sent, a lost device
                            // is still shut out, and a new one let in, at the next look.
                            match push_notifications(&client, &db, &auth, &devices, &mut resets)
                                .await
                            {
                                Ok(()) => push_backoff_secs = 0,
                                Err(error) => {
                                    push_backoff_secs = (push_backoff_secs * 2).clamp(5, 60);
                                    next_push = now + Duration::from_secs(push_backoff_secs);
                                    tracing::warn!(
                                        "Notices for phones not sent (retry in {push_backoff_secs}s): {}",
                                        loggable(&*error)
                                    );
                                }
                            }
                        }
                        Err(error) => {
                            // Back off so a rejected login or an outage is not retried every 5s.
                            backoff_secs = (backoff_secs * 2).clamp(5, 60);
                            tracing::warn!(
                                "Device directory unavailable (retry in {backoff_secs}s): {}",
                                loggable(&*error)
                            );
                            tokio::time::sleep(Duration::from_secs(backoff_secs)).await;
                        }
                    }
                }
            }
        });
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        let mut usage_backoff_secs = 0u64;
        let mut next_usage_attempt = tokio::time::Instant::now();
        loop {
            tokio::select! {
                _ = ticker.tick() => {},
                () = remote.discovery_changed() => {},
            }
            if !db
                .lock()
                .await
                .get_feature_toggles()
                .map(|toggles| toggles.account_sync_enabled)
                .unwrap_or(false)
            {
                let mut status = SYNC_STATUS.lock().await;
                status.state = "frozen";
                status.message =
                    "Account sync is turned off in Settings, so the web console has no snapshot.";
            } else {
                {
                    let mut status = SYNC_STATUS.lock().await;
                    status.state = "publishing";
                    status.last_attempt_at = Some(Utc::now().to_rfc3339());
                    status.message = "Publishing the latest metadata snapshot.";
                }
                let result = push_snapshot(&client, &db, &remote).await;
                let mut status = SYNC_STATUS.lock().await;
                match result {
                    Ok(true) => {
                        status.state = "connected";
                        status.last_success_at = Some(Utc::now().to_rfc3339());
                        status.message = "Cloud snapshot published successfully.";
                    }
                    Ok(false) => {
                        status.state = "unpaired";
                        status.message = "Connect an account to publish desktop snapshots.";
                    }
                    Err(error) => {
                        status.state = "error";
                        status.message = "Cloud publication failed. Check connectivity and reconnect account pairing if needed.";
                        tracing::warn!("cloud sync failed: {}", loggable(&*error));
                    }
                }
            }

            if tokio::time::Instant::now() >= next_usage_attempt {
                match push_usage_history_step(&client, &db, &remote).await {
                    Ok(true) => {
                        usage_backoff_secs = 0;
                        next_usage_attempt = tokio::time::Instant::now();
                    }
                    Ok(false) => {
                        usage_backoff_secs = 0;
                        next_usage_attempt = tokio::time::Instant::now();
                    }
                    Err(error) => {
                        usage_backoff_secs = if usage_backoff_secs == 0 {
                            120
                        } else {
                            (usage_backoff_secs * 2).min(900)
                        };
                        next_usage_attempt =
                            tokio::time::Instant::now() + Duration::from_secs(usage_backoff_secs);
                        tracing::warn!(
                            "usage history sync failed (backing off {usage_backoff_secs}s): {}",
                            loggable(&*error)
                        );
                    }
                }
            }
        }
    })
}

/// An error as written to the log: request addresses are left out, as they carry account and
/// device IDs.
fn loggable(error: &(dyn std::error::Error + Send + Sync + 'static)) -> String {
    match error.downcast_ref::<reqwest::Error>() {
        Some(error) => error.status().map_or_else(
            || "the request did not complete".to_owned(),
            |status| format!("the server answered {status}"),
        ),
        None => error.to_string(),
    }
}

/// One look at the account's devices. Answers with the sign-in and the devices when notices may go
/// to the phones.
async fn poll_devices(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    remote: &crate::remote::RemoteManager,
) -> Result<Option<(CloudAuth, Value)>, Box<dyn std::error::Error + Send + Sync>> {
    let path = noyce_platform::noyce_home().join("session.json");
    let auth = match read_cloud_auth(client, &path).await {
        Ok(auth) => auth,
        Err(error) => {
            remote.devices.unanswered().await;
            return Err(error);
        }
    };
    // Whether a device was lost comes first: nobody is let in before the account has said so.
    let auth = match auth {
        Some(auth) if !remote.devices.learn(client, &auth, db).await? => {
            end_cloud_session(&path, &auth.access_token).await?;
            None
        }
        auth => auth,
    };
    if let Some(auth) = auth {
        remote.devices.settle(client, &auth, db).await?;
        remote.devices.poll(client, &auth, db.clone()).await?;
        let devices = remote.devices.view().await;
        let desktop_remote_enabled = {
            let guard = db.lock().await;
            crate::remote_scope::effective_enabled(&guard)
        };
        if desktop_remote_enabled
            && devices["account_access"] == true
            && devices["remote_enabled"] == true
        {
            return Ok(Some((auth, devices)));
        }
    } else {
        remote.devices.disconnect().await?;
        lost::tell_ended(&path, db).await;
    }
    Ok(None)
}

/// The expected resets stay in the account until they are due, so they are sent when they change,
/// not on every look at the devices. Only this computer's memory of what the account took stops a
/// repeat, so a set is also sent again after this long, which puts back rows the account lost in
/// a way this computer cannot see: each request replaces all rows of one computer, so a copy of
/// this home that runs elsewhere replaces them, and the account's data can be restored. A row is
/// otherwise deleted only once it is due, and by then it has left the set here too. Six hours,
/// because a five-hour limit window changes the set by itself: only a reset that is days away
/// depends on this, and it is back long before it is due.
const RESET_SCHEDULE_REFRESH: Duration = Duration::from_secs(6 * 60 * 60);
/// The shortest time between two requests, whatever the readings do, and the wait after the
/// first refusal. A reset is minutes away at the least and the account looks for due ones every
/// five minutes, so nothing is late for it.
const RESET_SCHEDULE_GAP: Duration = Duration::from_secs(60);
/// The longest wait between two tries while the account refuses the set or cannot be reached.
const RESET_SCHEDULE_MAX_WAIT: Duration = Duration::from_secs(60 * 60);

/// The expected resets of one sign-in on this computer, as the account is told them.
#[derive(Clone, Debug, PartialEq)]
struct ResetSet {
    /// Whose they are: another sign-in on this computer starts from nothing.
    account: String,
    /// The request: the resets in a fixed order, and this computer.
    body: Value,
}

impl ResetSet {
    fn is_empty(&self) -> bool {
        self.body["schedules"].as_array().is_none_or(Vec::is_empty)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ScheduleStep {
    Post,
    Wait,
}

/// Whether the expected resets go to the account now.
///
/// A set that differs from the last one the account took is sent at once, also an empty one, so
/// the account drops what no longer holds. The set it has is sent again only for the refresh, and
/// an empty one never. No request follows another within a minute. `attempt` is the set last sent
/// with when, and `failures` how often in a row it was refused: each refusal doubles the wait,
/// from a minute to an hour. Refusals of another set do not count, so a change is not held back
/// by them.
fn reset_schedule_step(
    accepted: Option<&ResetSet>,
    attempt: Option<(&ResetSet, std::time::Instant)>,
    failures: u32,
    now: std::time::Instant,
    wanted: &ResetSet,
) -> ScheduleStep {
    let since = attempt.map(|(_, at)| now.saturating_duration_since(at));
    let failures = match attempt {
        Some((last, _)) if last == wanted => failures,
        _ => 0,
    };
    if since.is_some_and(|since| since < retry_wait(failures)) {
        return ScheduleStep::Wait;
    }
    let refresh = failures > 0 || since.is_none_or(|since| since >= RESET_SCHEDULE_REFRESH);
    if accepted != Some(wanted) || !wanted.is_empty() && refresh {
        ScheduleStep::Post
    } else {
        ScheduleStep::Wait
    }
}

/// The wait after a request before the next one: a minute, doubled by each refusal after the
/// first, an hour at the most. A sign-in renewal that fails waits the same way
/// (`connections::renew_post`).
pub(crate) fn retry_wait(failures: u32) -> Duration {
    RESET_SCHEDULE_GAP
        .saturating_mul(1 << failures.saturating_sub(1).min(6))
        .min(RESET_SCHEDULE_MAX_WAIT)
}

/// What this computer remembers of the expected resets it gave the account. It is kept in memory
/// only: after a restart the set is sent once more.
#[derive(Default)]
struct ResetSchedule {
    /// The last set the account took.
    accepted: Option<ResetSet>,
    /// The set last sent, with when.
    attempt: Option<(ResetSet, std::time::Instant)>,
    /// How often in a row the set last sent was refused.
    failures: u32,
}

impl ResetSchedule {
    fn step(&self, now: std::time::Instant, wanted: &ResetSet) -> ScheduleStep {
        let attempt = self.attempt.as_ref().map(|(set, at)| (set, *at));
        reset_schedule_step(self.accepted.as_ref(), attempt, self.failures, now, wanted)
    }

    /// Notes one request and whether the account took the set.
    fn sent(&mut self, set: ResetSet, at: std::time::Instant, taken: bool) {
        let again = self.attempt.as_ref().is_some_and(|(last, _)| *last == set);
        self.failures = match (taken, again) {
            (true, _) => 0,
            (false, true) => self.failures.saturating_add(1),
            (false, false) => 1,
        };
        if taken {
            self.accepted = Some(set.clone());
        }
        self.attempt = Some((set, at));
    }
}

async fn push_notifications(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    auth: &CloudAuth,
    devices: &Value,
    resets: &mut ResetSchedule,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let Some(brand) = noyce_core::branding::branding() else {
        return Ok(());
    };
    let local = noyce_core::env::var("PUSH_URL").ok();
    let site = push_site(&brand.base_url, local.as_deref());
    push_notifications_to_url(client, db, auth, site, devices, resets).await
}

/// The website that sends notifications to phones. `NOYCE_PUSH_URL` may name a copy of it on
/// this computer (`http://127.0.0.1:...`), so that a test which signs a daemon in posts nothing
/// to the real one. Any other address is ignored.
fn push_site<'a>(website: &'a str, local: Option<&'a str>) -> &'a str {
    local
        .and_then(crate::update::loopback_url)
        .map_or(website, |local| local.trim_end_matches('/'))
}

async fn push_notifications_to_url(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    auth: &CloudAuth,
    base_url: &str,
    devices: &Value,
    resets: &mut ResetSchedule,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    // A push leaves this computer through the account and the phone's push service. They see only
    // what the phone needs to open the chat; its words are sealed for the paired phones. Nothing
    // is sent about chats that are not shared with Remote.
    let (enabled, pending, mut keys) = {
        let shared = db.clone();
        tokio::task::spawn_blocking(move || -> Result<_, noyce_store::Error> {
            let guard = shared.blocking_lock();
            if !crate::remote_scope::effective_enabled(&guard) {
                return Ok((false, Vec::new(), Vec::new()));
            }
            let jake = guard.jake_settings()?.on_phone || crate::byovm::is_headless_mode();
            let mut send = Vec::new();
            for notice in guard.pending_push_notices_with_meta()? {
                if notice.conversation_id.is_empty()
                    || jake && notice.conversation_id == noyce_store::JAKE
                    || crate::remote_scope::chat_visible_to_remote(&guard, &notice.conversation_id)
                {
                    let said = said_in(&guard, &notice)?;
                    send.push((notice, said));
                } else {
                    // Settled without sending, so it never goes out later either.
                    guard.mark_notice_pushed(&notice.id)?;
                }
            }
            Ok((true, send, guard.push_keys()?))
        })
        .await??
    };
    if !enabled {
        return Ok(());
    }
    // A phone that was removed has no say any more.
    let paired = devices["devices"].as_array();
    keys.retain(|key| paired.is_some_and(|all| all.iter().any(|it| it["id"] == *key.device)));
    let desktop = devices["desktop_id"].as_str().unwrap_or_default();
    // Once Jake is in the account, his words are sealed only with the keys phones handed over
    // under his key.
    let his = crate::jake::sealed::push_keys(&keys);
    // Arm expected reset notices while a computer is online.
    let mut schedules = {
        let guard = db.lock().await;
        let settings = guard.get_notification_settings()?;
        let now = chrono::Utc::now();
        let mut schedules = Vec::new();
        if settings.limit_reset {
            for q in guard.get_latest_quota_snapshots()? {
                let Some(reset) = q
                    .resets_at
                    .filter(|r| *r > now && *r < now + chrono::Duration::days(32))
                else {
                    continue;
                };
                if noyce_core::quota::is_stale(&q, now)
                    || q.basis == noyce_core::TrustLevel::Unknown
                {
                    continue;
                }
                let id = format!(
                    "quota-reset:{}:{}:{:?}:{}",
                    q.provider,
                    q.limit_id,
                    q.window,
                    reset.timestamp().div_euclid(60)
                );
                schedules.push(json!({"event_id":noyce_core::notifications::sanitize_push_id(&id),
                    "kind":"agent_event","event":"limit_reset","agent":noyce_core::notifications::agent_display_name(&q.provider),
                    "due_at":reset,"desktop_id":desktop}));
            }
        }
        schedules
    };
    // The same resets are the same set, in whatever order the readings come.
    schedules.sort_by_cached_key(Value::to_string);
    let wanted = ResetSet {
        account: auth.user_id.clone(),
        body: json!({"schedules":schedules,"desktop_id":desktop}),
    };
    let now = std::time::Instant::now();
    if resets.step(now, &wanted) == ScheduleStep::Post {
        let taken = client
            .post(format!("{base_url}/api/push/schedule"))
            .bearer_auth(&auth.access_token)
            .json(&wanted.body)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);
        resets.sent(wanted, now, taken.is_ok());
        // The notices below go out all the same.
        if let Err(error) = taken {
            tracing::warn!(
                "Expected limit resets not saved to the account (retry in {}s): {}",
                retry_wait(resets.failures).as_secs(),
                loggable(&error)
            );
        }
    }

    for (notice, said) in pending {
        let to = if notice.conversation_id == noyce_store::JAKE {
            &his
        } else {
            &keys
        };
        let response = client
            .post(format!("{base_url}/api/push/send"))
            .bearer_auth(&auth.access_token)
            .json(&push_body(&notice, said.as_ref(), desktop, to))
            .send()
            .await?;
        let status = response.status();
        // Refused for what it is: sent again it would only hold up the others.
        let refused = matches!(status.as_u16(), 400 | 413 | 422);
        if !refused {
            let accepted: Value = response.error_for_status()?.json().await?;
            if accepted["ok"] != true {
                continue;
            }
        }
        let shared = db.clone();
        let id = notice.id;
        tokio::task::spawn_blocking(move || shared.blocking_lock().mark_notice_pushed(&id))
            .await??;
    }
    Ok(())
}

/// The message a notice is about, for the phone to show before it has reached this computer.
fn said_in(
    db: &Database,
    notice: &noyce_store::PendingPushNotice,
) -> Result<Option<noyce_store::FinishedMessage>, noyce_store::Error> {
    use noyce_core::notifications::NotificationEventKind::TurnFinished;
    let now = chrono::Utc::now();
    if notice.conversation_id == noyce_store::JAKE {
        // Only what he said is in his conversation; an error of his is not.
        let id = match notice.id.strip_prefix("jake-said:") {
            Some(id) => id,
            None if notice.id.starts_with("reminder-") || notice.id.starts_with("morning-") => {
                &notice.id
            }
            None => return Ok(None),
        };
        return Ok(Some(noyce_store::FinishedMessage {
            id: id.to_owned(),
            agent: noyce_store::JAKE.to_owned(),
            text: notice.message.clone(),
            at: now,
        }));
    }
    match &notice.payload {
        Some(about) if about.event == TurnFinished => {
            db.finished_message(&notice.conversation_id, now - crate::automation::JUST_NOW)
        }
        _ => Ok(None),
    }
}

/// The push request for one notice: its id, event and agent, the computer and the chat to open,
/// and its words, which only the phones can read.
fn push_body(
    notice: &noyce_store::PendingPushNotice,
    said: Option<&noyce_store::FinishedMessage>,
    desktop: &str,
    keys: &[noyce_store::PushKey],
) -> Value {
    let mut body = json!({"event_id": notice.id, "kind": "agent_event"});
    let his = notice.conversation_id == noyce_store::JAKE;
    if let Some(payload) = &notice.payload {
        body["event"] = json!(payload.event);
        body["agent"] = json!(payload.agent);
    } else if his {
        body["event"] = json!("jake");
    }
    if !notice.conversation_id.is_empty() {
        body["conversation_id"] = json!(notice.conversation_id);
    }
    // The account knows its computers by this id. Jake is the same one on all of them.
    if !his && !desktop.is_empty() {
        body["desktop_id"] = json!(desktop);
    }
    let words = push_words(notice, said, desktop).to_string();
    let sealed: serde_json::Map<String, Value> = keys
        .iter()
        .filter_map(|key| Some((key.kid.clone(), json!(sealed(key, &words)?))))
        .collect();
    if !sealed.is_empty() {
        body["sealed"] = Value::Object(sealed);
    }
    body
}

/// What the server takes for one device is 2600 characters of base64: 1950 bytes, of which the
/// nonce and the tag are 28. With the plain fields around it that fits the 4 KB of a push service.
const MAX_PUSH_WORDS: usize = 1950 - 28;

/// The words of a notice and, as far as there is room, the message it is about.
fn push_words(
    notice: &noyce_store::PendingPushNotice,
    said: Option<&noyce_store::FinishedMessage>,
    desktop: &str,
) -> Value {
    let mut words = json!({
        "title": notice.title,
        "body": noyce_core::notifications::excerpt(&notice.message),
    });
    if let Some(said) = said {
        let mut whole = words.clone();
        whole["desktop"] = json!(desktop);
        whole["chat"] = json!(notice.conversation_id);
        whole["message"] =
            json!({"id": said.id, "agent": said.agent, "at": said.at, "text": "", "cut": false});
        let room = MAX_PUSH_WORDS.saturating_sub(whole.to_string().len());
        let text = fits(&said.text, room);
        // An excerpt ends in the sign for more.
        let cut = text.len() < said.text.len() || text.ends_with('\u{2026}');
        if !text.is_empty() {
            whole["message"]["text"] = json!(text);
            whole["message"]["cut"] = json!(cut);
            words = whole;
        }
    }
    words
}

/// The start of `text` that takes at most `room` bytes in JSON, up to a whole word.
fn fits(text: &str, room: usize) -> &str {
    let mut taken = 0;
    for (at, letter) in text.char_indices() {
        taken += match letter {
            '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
            it if it < ' ' => 6,
            it => it.len_utf8(),
        };
        if taken > room {
            let start = &text[..at];
            let word = start.rfind(char::is_whitespace);
            // A language without spaces, or one long line, is cut where the room ends.
            return match word.filter(|it| it * 2 > at) {
                Some(end) => start[..end].trim_end(),
                None => start.trim_end(),
            };
        }
    }
    text
}

fn sealed(key: &noyce_store::PushKey, words: &str) -> Option<String> {
    let mut nonce = [0; 12];
    getrandom::fill(&mut nonce).ok()?;
    let sealed = noyce_core::remote_crypto::seal_push(&key.key, nonce, words.as_bytes()).ok()?;
    Some(noyce_core::file_preview::encode_base64(&sealed))
}

async fn push_snapshot(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    remote: &crate::remote::RemoteManager,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let session_path = noyce_platform::noyce_home().join("session.json");
    let Some(CloudAuth {
        user_id,
        access_token,
        base_url,
        public_key,
    }) = read_cloud_auth(client, &session_path).await?
    else {
        return Ok(false);
    };

    let desktop = remote.devices.snapshot_desktop_id(&user_id).await?;
    let db = Arc::clone(db);
    let mut snapshot = tokio::task::spawn_blocking(move || {
        let guard = db.blocking_lock();
        build_remote_snapshot(&guard)
    })
    .await??;
    snapshot["remote_offer"] = Value::Null;
    // It can be hundreds of kilobytes, and most minutes nothing in it changed.
    let print = (format!("{user_id}/{desktop}"), snapshot_print(&snapshot));
    let mut last = LAST_SNAPSHOT.lock().await;
    if let Some((sent, at)) = &*last
        && *sent == print
        && at.elapsed() < SNAPSHOT_AGAIN
    {
        return Ok(true);
    }
    client
        .patch(format!(
            "{base_url}/rest/v1/spawnt_desktops?user_id=eq.{user_id}&id=eq.{desktop}"
        ))
        .header("apikey", &public_key)
        .bearer_auth(&access_token)
        .header("Prefer", "resolution=merge-duplicates,return=minimal")
        .json(&json!({
            "live_snapshot": snapshot,
        }))
        .send()
        .await?
        .error_for_status()?;
    *last = Some((print, tokio::time::Instant::now()));
    Ok(true)
}

/// An unchanged snapshot is sent again after this long, so it never looks abandoned.
const SNAPSHOT_AGAIN: Duration = Duration::from_secs(600);
type SentSnapshot = ((String, u64), tokio::time::Instant);
/// Whose snapshot was sent last, what was in it, and when.
static LAST_SNAPSHOT: Mutex<Option<SentSnapshot>> = Mutex::const_new(None);

/// What is in a snapshot, without the time it was made and what is only worked out from that time.
fn snapshot_print(snapshot: &Value) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::hash::DefaultHasher::new();
    for (key, value) in snapshot.as_object().into_iter().flatten() {
        match (key.as_str(), value) {
            ("generated_at", _) => {}
            ("quota", Value::Array(limits)) => {
                for limit in limits {
                    let mut limit = limit.clone();
                    if let Some(pace) = limit["pace"].as_object_mut() {
                        pace.remove("delta_pct");
                        pace.remove("pace_remaining_pct");
                    }
                    limit.to_string().hash(&mut hasher);
                }
            }
            _ => (key, value.to_string()).hash(&mut hasher),
        }
    }
    hasher.finish()
}

const USAGE_SYNC_BATCH: usize = 500;

/// Builds privacy-bounded Supabase row payloads for `gnomcode_session_meta` and `gnomcode_usage_record`.
pub(crate) fn build_usage_sync_payloads(
    user_id: &str,
    desktop_id: &str,
    sessions: &[noyce_store::CloudSessionMeta],
    records: &[noyce_store::CloudUsageRecord],
) -> (Vec<Value>, Vec<Value>) {
    let session_rows = sessions
        .iter()
        .map(|s| {
            json!({
                "user_id": user_id,
                "session_id": s.session_id,
                "agent": s.agent,
                "surface": s.surface,
                "model": s.model,
                "project_name": s.project_name,
                "started_at": s.started_at,
                "last_event_at": s.last_event_at,
            })
        })
        .collect();
    let usage_rows = records
        .iter()
        .map(|r| {
            json!({
                "user_id": user_id,
                "desktop_id": desktop_id,
                "dedup_key": r.dedup_key,
                "session_id": r.session_id,
                "timestamp": r.timestamp,
                "model": r.model,
                "input_tokens": r.input_tokens,
                "output_tokens": r.output_tokens,
                "reasoning_tokens": r.reasoning_tokens,
                "cache_read_tokens": r.cache_read_tokens,
                "cache_write_5m_tokens": r.cache_write_5m_tokens,
                "cache_write_1h_tokens": r.cache_write_1h_tokens,
                "context_tokens": r.context_tokens,
                "context_window": r.context_window,
                "cost_usd": r.cost_usd,
                "cache_savings_usd": r.cache_savings_usd,
                "cost_basis": r.cost_basis,
                "pricing_version": r.pricing_version,
            })
        })
        .collect();
    (session_rows, usage_rows)
}

async fn push_usage_history_step(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    remote: &crate::remote::RemoteManager,
) -> Result<bool, Box<dyn std::error::Error + Send + Sync>> {
    let enabled = {
        let shared = Arc::clone(db);
        tokio::task::spawn_blocking(move || {
            shared
                .blocking_lock()
                .get_feature_toggles()
                .map(|toggles| toggles.usage_history_sync_enabled)
        })
        .await??
    };
    if !enabled {
        let mut status = USAGE_SYNC_STATUS.lock().await;
        status.state = "off";
        status.message = "Usage history backup is off.";
        return Ok(false);
    }

    let session_path = noyce_platform::noyce_home().join("session.json");
    let Some(auth) = read_cloud_auth(client, &session_path).await? else {
        let mut status = USAGE_SYNC_STATUS.lock().await;
        status.state = "unpaired";
        status.message = "Connect an account to back up usage history.";
        return Ok(false);
    };

    let desktop_id = remote.devices.snapshot_desktop_id(&auth.user_id).await?;
    {
        let mut status = USAGE_SYNC_STATUS.lock().await;
        status.state = "syncing";
        status.last_attempt_at = Some(Utc::now().to_rfc3339());
        status.message = "Backing up usage records.";
    }

    let result = push_usage_batches(client, db, &auth, &desktop_id).await;
    let mut status = USAGE_SYNC_STATUS.lock().await;
    match result {
        Ok(pushed) => {
            status.state = "connected";
            status.last_success_at = Some(Utc::now().to_rfc3339());
            status.pushed_records = status.pushed_records.saturating_add(pushed);
            status.message = "Usage history is backed up.";
            Ok(true)
        }
        Err(error) => {
            status.state = "error";
            status.message = "Usage history backup failed; will retry automatically.";
            Err(error)
        }
    }
}

pub(crate) async fn push_usage_batches(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    auth: &CloudAuth,
    desktop_id: &str,
) -> Result<u64, Box<dyn std::error::Error + Send + Sync>> {
    let mut total_pushed = 0u64;
    loop {
        let shared = Arc::clone(db);
        let (mut watermark, sessions, records) = tokio::task::spawn_blocking(move || {
            let guard = shared.blocking_lock();
            let wm = guard.get_usage_sync_watermark()?;
            let sessions = guard
                .read_session_meta_batch(wm.last_session_event_at.as_deref(), USAGE_SYNC_BATCH)?;
            let records = guard.read_usage_sync_batch(wm.last_usage_rowid, USAGE_SYNC_BATCH)?;
            Ok::<_, noyce_store::Error>((wm, sessions, records))
        })
        .await??;

        if sessions.is_empty() && records.is_empty() {
            break;
        }

        let raw_records: Vec<noyce_store::CloudUsageRecord> =
            records.iter().map(|(_, r)| r.clone()).collect();
        let (session_rows, usage_rows) =
            build_usage_sync_payloads(&auth.user_id, desktop_id, &sessions, &raw_records);

        if !session_rows.is_empty() {
            client
                .post(format!(
                    "{}/rest/v1/gnomcode_session_meta?on_conflict=user_id,session_id",
                    auth.base_url
                ))
                .header("apikey", &auth.public_key)
                .bearer_auth(&auth.access_token)
                .header("Prefer", "resolution=merge-duplicates,return=minimal")
                .json(&session_rows)
                .send()
                .await?
                .error_for_status()?;
            if let Some(last) = sessions.last() {
                watermark.last_session_event_at = Some(last.last_event_at.clone());
            }
        }

        if !usage_rows.is_empty() {
            client
                .post(format!(
                    "{}/rest/v1/gnomcode_usage_record?on_conflict=user_id,dedup_key",
                    auth.base_url
                ))
                .header("apikey", &auth.public_key)
                .bearer_auth(&auth.access_token)
                .header("Prefer", "resolution=merge-duplicates,return=minimal")
                .json(&usage_rows)
                .send()
                .await?
                .error_for_status()?;
            if let Some((last_rowid, _)) = records.last() {
                watermark.last_usage_rowid = *last_rowid;
            }
            total_pushed = total_pushed.saturating_add(usage_rows.len() as u64);
        }

        let shared = Arc::clone(db);
        tokio::task::spawn_blocking(move || {
            shared.blocking_lock().set_usage_sync_watermark(&watermark)
        })
        .await??;

        if sessions.len() < USAGE_SYNC_BATCH && records.len() < USAGE_SYNC_BATCH {
            break;
        }
    }
    Ok(total_pushed)
}

#[derive(Serialize)]
pub(crate) struct RestoreUsageSummary {
    pub ok: bool,
    pub restored_records: usize,
    pub restored_sessions: usize,
    pub cloud_records: usize,
}

pub(crate) async fn restore_usage_history(
    db: &Arc<Mutex<Database>>,
) -> Result<RestoreUsageSummary, (axum::http::StatusCode, String)> {
    use axum::http::StatusCode;
    let client = crate::loopback_http::client_builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let session_path = noyce_platform::noyce_home().join("session.json");
    let auth = read_cloud_auth(&client, &session_path)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?
        .ok_or((
            StatusCode::PRECONDITION_REQUIRED,
            "Sign in to your account before restoring usage history.".to_owned(),
        ))?;

    let mut sessions = Vec::new();
    let mut offset = 0usize;
    loop {
        let page: Vec<noyce_store::CloudSessionMeta> = client
            .get(format!(
                "{}/rest/v1/gnomcode_session_meta?user_id=eq.{}&select=session_id,agent,surface,model,project_name,started_at,last_event_at&order=started_at.asc&limit=1000&offset={offset}",
                auth.base_url, auth.user_id
            ))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Could not fetch cloud sessions: {e}")))?
            .error_for_status()
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Cloud session query failed: {e}")))?
            .json()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Invalid cloud session payload: {e}")))?;
        let len = page.len();
        sessions.extend(page);
        if len < 1000 {
            break;
        }
        offset += 1000;
    }

    let mut records = Vec::new();
    let mut offset = 0usize;
    loop {
        let page: Vec<noyce_store::CloudUsageRecord> = client
            .get(format!(
                "{}/rest/v1/gnomcode_usage_record?user_id=eq.{}&select=dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,context_window,cost_usd,cache_savings_usd,cost_basis,pricing_version&order=timestamp.asc&limit=1000&offset={offset}",
                auth.base_url, auth.user_id
            ))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Could not fetch cloud usage records: {e}")))?
            .error_for_status()
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Cloud usage query failed: {e}")))?
            .json()
            .await
            .map_err(|e| (StatusCode::BAD_GATEWAY, format!("Invalid cloud usage payload: {e}")))?;
        let len = page.len();
        records.extend(page);
        if len < 1000 {
            break;
        }
        offset += 1000;
    }

    let cloud_records = records.len();
    let shared = Arc::clone(db);
    let (restored_records, restored_sessions) = tokio::task::spawn_blocking(move || {
        shared
            .blocking_lock()
            .restore_cloud_usage_history(&sessions, &records)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(RestoreUsageSummary {
        ok: true,
        restored_records,
        restored_sessions,
        cloud_records,
    })
}

pub(crate) async fn delete_cloud_usage_history(
    db: &Arc<Mutex<Database>>,
) -> Result<(), (axum::http::StatusCode, String)> {
    use axum::http::StatusCode;
    let client = crate::loopback_http::client_builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let session_path = noyce_platform::noyce_home().join("session.json");
    let auth = read_cloud_auth(&client, &session_path)
        .await
        .map_err(|e| (StatusCode::BAD_GATEWAY, e.to_string()))?
        .ok_or((
            StatusCode::PRECONDITION_REQUIRED,
            "Sign in to your account before deleting cloud usage history.".to_owned(),
        ))?;

    client
        .delete(format!(
            "{}/rest/v1/gnomcode_usage_record?user_id=eq.{}",
            auth.base_url, auth.user_id
        ))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Failed to delete cloud usage records: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Cloud delete rejected: {e}"),
            )
        })?;

    client
        .delete(format!(
            "{}/rest/v1/gnomcode_session_meta?user_id=eq.{}",
            auth.base_url, auth.user_id
        ))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .send()
        .await
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Failed to delete cloud session metadata: {e}"),
            )
        })?
        .error_for_status()
        .map_err(|e| {
            (
                StatusCode::BAD_GATEWAY,
                format!("Cloud session delete rejected: {e}"),
            )
        })?;

    let shared = Arc::clone(db);
    tokio::task::spawn_blocking(move || {
        let guard = shared.blocking_lock();
        guard.reset_usage_sync_watermark()?;
        let mut toggles = guard.get_feature_toggles()?;
        toggles.usage_history_sync_enabled = false;
        guard.set_feature_toggles(&toggles)
    })
    .await
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut status = USAGE_SYNC_STATUS.lock().await;
    status.state = "off";
    status.pushed_records = 0;
    status.message = "Cloud usage history deleted and backup turned off.";
    Ok(())
}

pub(crate) struct CloudAuth {
    pub user_id: String,
    pub access_token: String,
    pub base_url: String,
    pub public_key: String,
}

static AUTH_REFRESH_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn credential_lock(path: &std::path::Path) -> Result<std::fs::File, std::io::Error> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let lock_path = path.with_extension("json.lock");
    for _ in 0..150 {
        match noyce_platform::open_exclusive_lock(&lock_path) {
            Ok(file) => return Ok(file),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock
                    || error.kind() == std::io::ErrorKind::PermissionDenied =>
            {
                tokio::time::sleep(Duration::from_millis(100)).await
            }
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::other(
        "Account credentials are busy; try again",
    ))
}

fn stored_auth_session(session: &Value) -> Value {
    // Persist only the credentials needed for desktop summary sync.
    json!({"access_token":session["access_token"],"refresh_token":session["refresh_token"],
        "expires_at":session["expires_at"],"expires_in":session["expires_in"],"token_type":"bearer",
        "user":{"id":session.pointer("/user/id"),"email":session.pointer("/user/email")}})
}

pub(crate) async fn save_cloud_session(
    path: &std::path::Path,
    session: &Value,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let _guard = AUTH_REFRESH_LOCK.lock().await;
    let _file_guard = credential_lock(path).await?;
    noyce_platform::write_private_file(path, &serde_json::to_vec(&stored_auth_session(session))?)?;
    lost::clear_ended(path);
    Ok(())
}

pub(crate) async fn remove_cloud_session(path: &std::path::Path) -> Result<(), std::io::Error> {
    let _guard = AUTH_REFRESH_LOCK.lock().await;
    let _file_guard = credential_lock(path).await?;
    lost::clear_ended(path);
    match tokio::fs::remove_file(path).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// The account ended this sign-in. It is forgotten here unless the person signed in again since.
async fn end_cloud_session(path: &std::path::Path, token: &str) -> Result<(), std::io::Error> {
    let _guard = AUTH_REFRESH_LOCK.lock().await;
    let _file_guard = credential_lock(path).await?;
    let still = std::fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
        .is_some_and(|session| session["access_token"] == token);
    if still {
        forget_ended(path)?;
    }
    Ok(())
}

/// Call it with the locks of the session file held.
fn forget_ended(path: &std::path::Path) -> Result<(), std::io::Error> {
    std::fs::remove_file(path)?;
    lost::note_ended(path);
    tracing::info!("the account ended this computer's sign-in");
    Ok(())
}

/// Whether the sign-in service refused to renew because the sign-in does not exist any more. An
/// outage, too many requests or a wrong project key are not that.
fn sign_in_ended(status: reqwest::StatusCode, body: &Value) -> bool {
    let code = body["error_code"]
        .as_str()
        .or_else(|| body["code"].as_str());
    let gone = matches!(
        code,
        Some(
            "refresh_token_not_found"
                | "refresh_token_already_used"
                | "session_not_found"
                | "session_expired"
                | "user_not_found"
        )
    );
    // Older versions of the service have one word for it and say the rest in a sentence.
    let older = body["error"] == "invalid_grant"
        && body["error_description"]
            .as_str()
            .is_some_and(|it| it.starts_with("Invalid Refresh Token"));
    status.is_client_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS && (gone || older)
}

pub(crate) async fn read_cloud_auth(
    client: &reqwest::Client,
    session_path: &std::path::Path,
) -> Result<Option<CloudAuth>, Box<dyn std::error::Error + Send + Sync>> {
    // Desktop sync and manual account linking share one rotating login session.
    let _refresh_guard = AUTH_REFRESH_LOCK.lock().await;
    if !session_path.exists() {
        return Ok(None);
    }
    let _file_guard = credential_lock(session_path).await?;
    let raw = match tokio::fs::read_to_string(session_path).await {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let mut session: Value = serde_json::from_str(&raw)?;
    let Some(user_id) = session
        .pointer("/user/id")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    let (base_url, public_key) = cloud_config();
    let expires_at = session
        .get("expires_at")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if expires_at <= chrono::Utc::now().timestamp() + 120 {
        let Some(refresh_token) = session.get("refresh_token").and_then(Value::as_str) else {
            return Ok(None);
        };
        let refresh_url = format!("{base_url}/auth/v1/token?grant_type=refresh_token");
        let answer = client
            .post(refresh_url)
            .header("apikey", &public_key)
            .json(&json!({ "refresh_token": refresh_token }))
            .send()
            .await?;
        let status = answer.status();
        let refused = answer.error_for_status_ref().err();
        let refreshed: Value = match refused {
            None => answer.json().await?,
            Some(error) => {
                let body = answer.json().await.unwrap_or_default();
                if sign_in_ended(status, &body) {
                    forget_ended(session_path)?;
                    return Ok(None);
                }
                return Err(error.into());
            }
        };
        if refreshed
            .get("access_token")
            .and_then(Value::as_str)
            .is_none()
        {
            return Ok(None);
        }
        session = refreshed;
        if session.get("expires_at").is_none() {
            let expires_in = session
                .get("expires_in")
                .and_then(Value::as_i64)
                .unwrap_or(3600);
            session["expires_at"] = json!(chrono::Utc::now().timestamp() + expires_in);
        }
        noyce_platform::write_private_file(
            session_path,
            &serde_json::to_vec(&stored_auth_session(&session))?,
        )?;
    }
    let Some(access_token) = session
        .get("access_token")
        .and_then(Value::as_str)
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    Ok(Some(CloudAuth {
        user_id,
        access_token,
        base_url,
        public_key,
    }))
}

pub(crate) async fn validate_session(
    client: &reqwest::Client,
    base: &str,
    key: &str,
    session: &Value,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let token = session["access_token"]
        .as_str()
        .filter(|v| !v.is_empty())
        .ok_or("Missing login token")?;
    let id = session
        .pointer("/user/id")
        .and_then(Value::as_str)
        .ok_or("Missing account ID")?;
    if session["refresh_token"].as_str().is_none_or(str::is_empty) {
        return Err("A renewable login session is required".into());
    }
    let response = client
        .get(format!("{base}/auth/v1/user"))
        .header("apikey", key)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|_| "Cannot validate account login")?;
    if !response.status().is_success() {
        return Err("Login expired or belongs to another Supabase project".into());
    }
    let user: Value = response
        .json()
        .await
        .map_err(|_| "Invalid account response")?;
    if user["id"].as_str() != Some(id) {
        return Err("Account identity mismatch".into());
    }
    Ok(())
}

pub(crate) fn cloud_config() -> (String, String) {
    let brand = noyce_core::branding::branding();
    let url = noyce_core::env::var("SUPABASE_URL")
        .unwrap_or_else(|_| brand.map(|b| b.supabase_url.clone()).unwrap_or_default());
    let key = noyce_core::env::var("SUPABASE_KEY").unwrap_or_else(|_| {
        brand
            .map(|b| b.supabase_publishable_key.clone())
            .unwrap_or_default()
    });
    (url.trim_end_matches('/').to_owned(), key)
}

#[cfg(test)]
mod tests {
    #[test]
    fn notifications_go_to_the_website_or_to_a_copy_on_this_computer() {
        let website = "https://noyce.dev";
        assert_eq!(super::push_site(website, None), website);
        assert_eq!(
            super::push_site(website, Some(" http://127.0.0.1:3000/ ")),
            "http://127.0.0.1:3000"
        );
        assert_eq!(
            super::push_site(website, Some("http://localhost:3000")),
            "http://localhost:3000"
        );
        // Only this computer: the sign-in that goes with the post is never sent elsewhere.
        for elsewhere in [
            "https://example.com",
            "http://127.0.0.1.example.com",
            "http://127.0.0.1:80@example.com",
            "",
        ] {
            assert_eq!(super::push_site(website, Some(elsewhere)), website);
        }
    }

    #[test]
    fn only_a_sign_in_that_is_gone_ends_here() {
        use reqwest::StatusCode as Status;
        use serde_json::json;
        let code = |code: &str| json!({"code": 400, "error_code": code, "msg": "x"});
        for gone in [
            "refresh_token_not_found",
            "refresh_token_already_used",
            "session_not_found",
            "session_expired",
            "user_not_found",
        ] {
            assert!(super::sign_in_ended(Status::BAD_REQUEST, &code(gone)));
            assert!(super::sign_in_ended(
                Status::FORBIDDEN,
                &json!({"code": gone})
            ));
        }
        let older = json!({"error": "invalid_grant", "error_description": "Invalid Refresh Token: Refresh Token Not Found"});
        assert!(super::sign_in_ended(Status::BAD_REQUEST, &older));
        // An outage, a limit, a wrong project key or an answer from something in between.
        for (status, body) in [
            (Status::BAD_GATEWAY, code("refresh_token_not_found")),
            (Status::TOO_MANY_REQUESTS, code("over_request_rate_limit")),
            (Status::UNAUTHORIZED, json!({"message": "Invalid API key"})),
            (Status::FORBIDDEN, json!({})),
            (Status::BAD_REQUEST, code("validation_failed")),
        ] {
            assert!(!super::sign_in_ended(status, &body), "{status} {body}");
        }
    }

    #[tokio::test]
    async fn a_sign_in_the_account_ended_goes_unless_a_new_one_took_its_place() {
        use crate::account_devices::lost;
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("session.json");
        let session =
            serde_json::json!({"access_token": "new", "refresh_token": "r", "user": {"id": "u"}});
        super::save_cloud_session(&path, &session)
            .await
            .expect("save");
        super::end_cloud_session(&path, "old").await.expect("kept");
        assert!(path.exists() && lost::ended_at(&path).is_none());
        super::end_cloud_session(&path, "new").await.expect("ended");
        assert!(!path.exists() && lost::ended_at(&path).is_some());
        // Signing in again, or out by oneself, clears the note.
        super::save_cloud_session(&path, &session)
            .await
            .expect("save");
        assert_eq!(lost::ended_at(&path), None);
        super::end_cloud_session(&path, "new").await.expect("ended");
        super::remove_cloud_session(&path)
            .await
            .expect("signed out");
        assert_eq!(lost::ended_at(&path), None);
    }

    #[tokio::test]
    async fn logged_sync_errors_leave_out_account_ids() {
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .expect("port")
            .port();
        let error = reqwest::Client::new()
            .get(format!(
                "http://127.0.0.1:{port}/rest?user_id=eq.account-123"
            ))
            .send()
            .await
            .expect_err("closed port");
        assert!(error.to_string().contains("account-123"));
        let boxed: Box<dyn std::error::Error + Send + Sync> = Box::new(error);
        assert_eq!(super::loggable(&*boxed), "the request did not complete");
    }

    use super::*;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface, TrustLevel, UsageRecord};
    use noyce_store::SourceCheckpoint;

    #[test]
    fn account_sync_stays_on_only_for_desktops_already_signed_in_with_the_old_default() {
        let existing = Database::open_in_memory().expect("db");
        keep_existing_account_sync(&existing, true).expect("upgrade");
        assert!(
            existing
                .get_feature_toggles()
                .expect("toggles")
                .account_sync_enabled
        );

        let fresh = Database::open_in_memory().expect("db");
        keep_existing_account_sync(&fresh, false).expect("upgrade signed out");
        keep_existing_account_sync(&fresh, true).expect("sign in later, restart");
        assert!(
            !fresh
                .get_feature_toggles()
                .expect("toggles")
                .account_sync_enabled,
            "signing in after the upgrade never turns account sync on"
        );

        let chosen = Database::open_in_memory().expect("db");
        chosen
            .set_feature_toggles(&noyce_core::FeatureToggles::default())
            .expect("explicit choice");
        keep_existing_account_sync(&chosen, true).expect("upgrade");
        assert!(
            !chosen
                .get_feature_toggles()
                .expect("toggles")
                .account_sync_enabled
        );
    }

    #[test]
    fn saved_credentials_exclude_oauth_provider_tokens() {
        let input = serde_json::json!({"access_token":"account","refresh_token":"renew","provider_token":"must-not-copy","user":{"id":"user-1","email":"test@example.invalid","user_metadata":{"anything":"must-not-copy"}}});
        let saved = super::stored_auth_session(&input);
        assert_eq!(saved["access_token"], "account");
        assert_eq!(saved["user"]["id"], "user-1");
        assert!(!saved.to_string().contains("must-not-copy"));
    }

    #[test]
    fn a_snapshot_counts_as_the_same_when_only_the_time_went_on() {
        let made = |at: &str, pace: f64, left: i64, title: &str| {
            snapshot_print(&json!({
                "generated_at": at,
                "quota": [{"remaining_pct": left, "pace": {"delta_pct": pace, "pace_remaining_pct": pace, "verdict": "behind"}}],
                "sessions": [{"title": title}],
            }))
        };
        let first = made("10:00", 1.0, 40, "a");
        assert_eq!(first, made("10:01", 1.5, 40, "a"));
        assert_ne!(first, made("10:01", 1.5, 39, "a"), "a limit moved");
        assert_ne!(first, made("10:01", 1.5, 40, "b"), "a chat changed");
    }

    #[test]
    fn project_key_hashing_is_deterministic_and_prefixes_proj() {
        let salt = b"noyce-test-org-salt-123456";
        let h1 = hash_project_key(salt, "github.com/mwahaj36/gnomcode");
        let h2 = hash_project_key(salt, "github.com/mwahaj36/gnomcode");
        let h3 = hash_project_key(salt, "github.com/other/project");

        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
        assert!(h1.starts_with("proj_"));
        assert_eq!(h1.len(), 5 + 32);
    }

    #[test]
    fn remote_snapshot_reports_total_beyond_the_session_limit() {
        use chrono::Utc;
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        use noyce_store::{Database, SourceCheckpoint};

        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "/test/project", None);
        let sessions: Vec<_> = (0..201)
            .map(|i| Session {
                id: format!("codex:{i}"),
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
            })
            .collect();
        let checkpoint = SourceCheckpoint {
            file_path: "/test/source".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "test".to_owned(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
            .expect("commit");
        for i in 0..201 {
            db.set_conversation_remote_exposed(&format!("codex:{i}"), true)
                .expect("expose");
        }
        let snapshot = super::build_remote_snapshot(&db).expect("snapshot");
        assert!(
            snapshot["roi_by_timeline"]["all"]["roi_by_provider"].is_array(),
            "cloud reports need Rust-computed ROI for each timeline"
        );
        assert_eq!(
            snapshot["sessions"].as_array().expect("sessions").len(),
            200
        );
        assert_eq!(snapshot["total_count"], 201);
        assert!(snapshot.get("total_pages").is_none());
    }

    #[test]
    fn remote_snapshot_contains_no_local_project_path_or_pairing_token() {
        use chrono::Utc;
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        use noyce_store::{Database, SourceCheckpoint};

        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "/private/client/source", None);
        let session = Session {
            id: "codex:test".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-6.1-sol".to_owned()),
            title: Some("private prompt title".to_owned()),
            state: SessionState::Thinking,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let checkpoint = SourceCheckpoint {
            file_path: "/private/client/source/rollout.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "test".to_owned(),
            last_ingested_at: Utc::now(),
        };
        let quota = noyce_core::QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "pool".into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: 10.0,
            resets_at: None,
            plan: None,
            basis: noyce_core::TrustLevel::Exact,
            observed_at: Utc::now(),
            origin: String::new(),
        };
        // A usage row, so the per-range project totals are not empty and their keys are checked.
        let usage = noyce_core::UsageRecord {
            dedup_key: "codex:test:1".to_owned(),
            session_id: "codex:test".to_owned(),
            timestamp: Utc::now(),
            model: "gpt-6.1-sol".to_owned(),
            input_tokens: 42,
            output_tokens: 18,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 60,
            context_window: Some(200_000),
            cost_usd: 0.004,
            cache_savings_usd: 0.0,
            cost_basis: noyce_core::TrustLevel::Exact,
            pricing_version: "v1".to_owned(),
        };
        db.commit_batch(&[project], &[session], &[usage], &[], &[quota], &checkpoint)
            .expect("commit");
        db.set_conversation_remote_exposed("codex:test", true)
            .expect("expose");
        let snapshot = super::build_remote_snapshot(&db).expect("snapshot");
        for range in ["today", "7d", "30d", "all"] {
            let rows = snapshot["projects_by_timeline"][range]
                .as_array()
                .expect("project rows");
            assert_eq!(rows.len(), 1, "{range}");
            let mut row_keys: Vec<_> = rows[0]
                .as_object()
                .expect("project row")
                .keys()
                .map(String::as_str)
                .collect();
            row_keys.sort_unstable();
            assert_eq!(
                row_keys,
                [
                    "cost_usd",
                    "name",
                    "priced_turns",
                    "sessions",
                    "total_tokens",
                    "unpriced_turns"
                ]
            );
        }
        let encoded = snapshot.to_string();
        let mut keys: Vec<_> = snapshot
            .as_object()
            .expect("snapshot object")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "active_count",
                "active_profile_id",
                "active_profile_name",
                "activity_heatmap",
                "generated_at",
                "headless",
                "host_name",
                "ongoing_count",
                "profiles",
                "projects_by_timeline",
                "quota",
                "remote_enabled",
                "roi_by_timeline",
                "sessions",
                "timeline",
                "timelines",
                "total_count",
                "waiting"
            ]
        );
        let mut session_keys: Vec<_> = snapshot["sessions"][0]
            .as_object()
            .expect("session object")
            .keys()
            .map(String::as_str)
            .collect();
        session_keys.sort_unstable();
        assert_eq!(
            session_keys,
            [
                "agent",
                "cache_read_tokens",
                "context_fill_pct",
                "context_tokens",
                "context_window",
                "cost_basis",
                "home_group",
                "id",
                "input_tokens",
                "is_active",
                "is_ongoing",
                "last_event_at",
                "managed",
                "model",
                "output_tokens",
                "presence",
                "priced_turns",
                "project_name",
                "started_at",
                "state",
                "surface",
                "total_cost_usd",
                "total_tokens",
                "unpriced_turns",
                "usage_available"
            ]
        );
        let mut quota_keys: Vec<_> = snapshot["quota"][0]
            .as_object()
            .expect("quota object")
            .keys()
            .map(String::as_str)
            .collect();
        quota_keys.sort_unstable();
        assert_eq!(
            quota_keys,
            [
                "basis",
                "label",
                "limit_id",
                "observed_at",
                "origin",
                "pace",
                "plan",
                "pool",
                "provider",
                "remaining_pct",
                "reset_passed",
                "resets_at",
                "stale",
                "state",
                "used_pct",
                "window",
                "window_label"
            ]
        );
        let mut profile_keys: Vec<_> = snapshot["profiles"][0]
            .as_object()
            .expect("profile object")
            .keys()
            .map(String::as_str)
            .collect();
        profile_keys.sort_unstable();
        assert_eq!(
            profile_keys,
            [
                "bot_lease_epoch",
                "color",
                "id",
                "is_default",
                "name",
                "primary_bot_host_id"
            ]
        );
        assert!(!encoded.contains("/private/client"));
        assert!(!encoded.contains("rollout.jsonl"));
        assert!(!encoded.contains("private prompt title"));
        assert!(snapshot.get("context_relays").is_none());
        assert!(snapshot.get("user_profile").is_none());
        assert!(!encoded.contains("paired_session"));
        assert!(!encoded.contains("relay_commands"));
        assert_eq!(snapshot["active_count"], 1);
        assert!(
            chrono::DateTime::parse_from_rfc3339(
                snapshot["generated_at"].as_str().expect("source timestamp")
            )
            .is_ok()
        );
    }

    #[test]
    fn usage_sync_payload_excludes_titles_and_chat_content() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "C:\\private\\secret-project", None);
        let session = Session {
            id: "codex:payload-check".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::DesktopApp,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-5".to_owned()),
            title: Some("Top secret user prompt title".to_owned()),
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let cp = SourceCheckpoint {
            file_path: "rollout.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".to_owned(),
            last_ingested_at: Utc::now(),
        };
        let record = UsageRecord {
            dedup_key: "codex:payload-check:1".to_owned(),
            session_id: "codex:payload-check".to_owned(),
            timestamp: Utc::now(),
            model: "gpt-5".to_owned(),
            input_tokens: 42,
            output_tokens: 18,
            reasoning_tokens: 0,
            cache_read_tokens: 10,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 60,
            context_window: Some(200_000),
            cost_usd: 0.004,
            cache_savings_usd: 0.001,
            cost_basis: TrustLevel::Exact,
            pricing_version: "v1".to_owned(),
        };
        db.commit_batch(&[project], &[session], &[record], &[], &[], &cp)
            .expect("commit");

        let sessions = db.read_session_meta_batch(None, 10).expect("sessions");
        let records: Vec<_> = db
            .read_usage_sync_batch(0, 10)
            .expect("records")
            .into_iter()
            .map(|(_, r)| r)
            .collect();
        let (session_rows, usage_rows) =
            build_usage_sync_payloads("user-1", "desk-1", &sessions, &records);
        let encoded = serde_json::to_string(&json!({
            "sessions": session_rows,
            "records": usage_rows,
        }))
        .expect("json");
        assert!(!encoded.contains("Top secret user prompt title"));
        assert!(!encoded.contains("\"title\""));
        assert!(!encoded.contains("C:\\private\\secret-project"));
        assert!(encoded.contains("secret-project"));
        assert!(encoded.contains("codex:payload-check:1"));
    }

    #[tokio::test]
    async fn failed_usage_sync_push_fails_open_and_does_not_advance_watermark() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "C:\\work\\failopen", None);
        let session = Session {
            id: "codex:failopen".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-5".to_owned()),
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let cp = SourceCheckpoint {
            file_path: "rollout.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".to_owned(),
            last_ingested_at: Utc::now(),
        };
        let record = UsageRecord {
            dedup_key: "codex:failopen:1".to_owned(),
            session_id: "codex:failopen".to_owned(),
            timestamp: Utc::now(),
            model: "gpt-5".to_owned(),
            input_tokens: 10,
            output_tokens: 5,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 15,
            context_window: None,
            cost_usd: 0.001,
            cache_savings_usd: 0.0,
            cost_basis: TrustLevel::Exact,
            pricing_version: "v1".to_owned(),
        };
        db.commit_batch(&[project], &[session], &[record], &[], &[], &cp)
            .expect("commit");
        let shared = Arc::new(Mutex::new(db));
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(200))
            .build()
            .expect("client");
        let auth = CloudAuth {
            user_id: "00000000-0000-0000-0000-000000000000".to_owned(),
            access_token: "token".to_owned(),
            base_url: "https://127.0.0.1:9".to_owned(),
            public_key: "key".to_owned(),
        };
        let res = push_usage_batches(&client, &shared, &auth, "desk-1").await;
        assert!(res.is_err());
        assert_eq!(
            shared
                .lock()
                .await
                .get_usage_sync_watermark()
                .expect("wm")
                .last_usage_rowid,
            0
        );
    }

    #[tokio::test]
    async fn push_notifications_handles_retry_revoked_pairing_and_duplicate_dedupe() {
        use axum::{Json, Router, extract::State, http::StatusCode, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let db = Database::open_in_memory().expect("db");
        let payload = noyce_core::notifications::RedactedNotificationPayload {
            event: noyce_core::notifications::NotificationEventKind::BudgetExceeded,
            agent: "Noyce".to_owned(),
            session_title: "Secret repo title".to_owned(),
        };
        assert!(
            db.automation_notice_with_push(
                "budget:p1",
                "sess-99",
                None,
                "Budget reached",
                &payload
            )
            .expect("insert")
        );
        db.set_conversation_remote_exposed("sess-99", true)
            .expect("share");
        crate::remote_scope::save_settings(
            &db,
            &crate::remote_scope::DesktopRemoteSettings {
                enabled: true,
                auto_on_lock: false,
            },
        )
        .expect("enable remote scope");
        let shared = Arc::new(Mutex::new(db));
        let calls = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/api/push/send",
                post(
                    |State(calls): State<Arc<AtomicUsize>>, Json(body): Json<Value>| async move {
                        assert_eq!(body["conversation_id"], "sess-99");
                        assert_eq!(body["event"], "budget_exceeded");
                        assert!(body.get("session_title").is_none());
                        assert!(body.get("host_name").is_none());
                        assert!(body.get("profile_name").is_none());
                        match calls.fetch_add(1, Ordering::SeqCst) {
                            0 => (
                                StatusCode::BAD_GATEWAY,
                                Json(json!({"error":"Push service did not accept"})),
                            ),
                            1 => (StatusCode::UNAUTHORIZED, Json(json!({"error":"Revoked"}))),
                            _ => (StatusCode::OK, Json(json!({"ok":true,"duplicate":true}))),
                        }
                    },
                ),
            )
            .with_state(calls.clone());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });

        let client = reqwest::Client::new();
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: format!("http://{addr}"),
            public_key: "pk".to_owned(),
        };

        // 1st attempt: 502 transient error -> stays pending for retry
        assert!(
            push_notifications_to_url(
                &client,
                &shared,
                &auth,
                &auth.base_url,
                &json!({}),
                &mut ResetSchedule::default(),
            )
            .await
            .is_err()
        );
        assert_eq!(
            shared
                .lock()
                .await
                .pending_push_notices_with_meta()
                .expect("pending")
                .len(),
            1
        );

        // 2nd attempt: 401 revoked pairing -> stays pending, not marked pushed
        assert!(
            push_notifications_to_url(
                &client,
                &shared,
                &auth,
                &auth.base_url,
                &json!({}),
                &mut ResetSchedule::default(),
            )
            .await
            .is_err()
        );
        assert_eq!(
            shared
                .lock()
                .await
                .pending_push_notices_with_meta()
                .expect("pending")
                .len(),
            1
        );

        // 3rd attempt: 200 duplicate:true -> marked pushed
        push_notifications_to_url(
            &client,
            &shared,
            &auth,
            &auth.base_url,
            &json!({}),
            &mut ResetSchedule::default(),
        )
        .await
        .expect("ok");
        assert!(
            shared
                .lock()
                .await
                .pending_push_notices_with_meta()
                .expect("pending")
                .is_empty()
        );
        server.abort();
    }

    #[tokio::test]
    async fn push_notifications_skip_chats_not_shared_with_remote() {
        use axum::{Json, Router, extract::State, routing::post};

        let db = Database::open_in_memory().expect("db");
        let payload = noyce_core::notifications::RedactedNotificationPayload {
            event: noyce_core::notifications::NotificationEventKind::ApprovalWaiting,
            agent: "codex".to_owned(),
            session_title: "Secret".to_owned(),
        };
        for (id, chat) in [
            ("n:private", "sess-private"),
            ("n:shared", "sess-shared"),
            ("n:quota", ""),
        ] {
            assert!(
                db.automation_notice_with_push(id, chat, None, "Approval waiting", &payload)
                    .expect("insert")
            );
        }
        db.set_conversation_remote_exposed("sess-shared", true)
            .expect("share");
        db.automation_notice("jake-said:1", noyce_store::JAKE, "Hidden from phones")
            .expect("his");
        for (device, kid) in [("phone", "a1"), ("removed", "b2")] {
            db.save_push_key(noyce_store::PushKey {
                device: device.into(),
                kid: kid.into(),
                key: "07".repeat(32),
            })
            .expect("key");
        }
        crate::remote_scope::save_settings(
            &db,
            &crate::remote_scope::DesktopRemoteSettings {
                enabled: true,
                auto_on_lock: false,
            },
        )
        .expect("enable remote scope");
        let shared = Arc::new(Mutex::new(db));
        let sent = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let app = Router::new()
            .route(
                "/api/push/send",
                post(
                    |State(sent): State<Arc<std::sync::Mutex<Vec<Value>>>>,
                     Json(body): Json<Value>| async move {
                        sent.lock().expect("sent").push(body);
                        Json(json!({"ok":true}))
                    },
                ),
            )
            .with_state(sent.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: format!("http://{addr}"),
            public_key: "pk".to_owned(),
        };
        push_notifications_to_url(
            &reqwest::Client::new(),
            &shared,
            &auth,
            &auth.base_url,
            &json!({"devices": [{"id": "phone"}]}),
            &mut ResetSchedule::default(),
        )
        .await
        .expect("push");
        let bodies = sent.lock().expect("sent").clone();
        let ids: Vec<&str> = bodies
            .iter()
            .filter_map(|body| body["event_id"].as_str())
            .collect();
        assert_eq!(ids, ["n:shared", "n:quota"]);
        for body in &bodies {
            assert!(body.get("host_name").is_none(), "{body}");
            assert!(body.get("profile_name").is_none(), "{body}");
            assert!(body.get("session_title").is_none(), "{body}");
            // The words are there for the paired phone only, and nobody on the way can read them.
            let sealed = body["sealed"].as_object().expect("sealed");
            assert_eq!(sealed.keys().collect::<Vec<_>>(), ["a1"]);
            assert!(!body.to_string().contains("Approval waiting"), "{body}");
        }
        // The unshared notice is settled, never sent on a later pass.
        assert!(
            shared
                .lock()
                .await
                .pending_push_notices_with_meta()
                .expect("pending")
                .is_empty()
        );
        server.abort();
    }

    /// What one phone reads after its own key opened the box.
    fn opened(sealed: &Value) -> Value {
        use aes_gcm::aead::{Aead, KeyInit, Payload};
        let bytes = crate::plugins::decode_base64(sealed.as_str().expect("a box")).expect("base64");
        let (nonce, secret) = bytes.split_at(12);
        let payload = Payload {
            msg: secret,
            aad: b"noyce-push-v1",
        };
        let nonce: [u8; 12] = nonce.try_into().expect("nonce");
        let text = aes_gcm::Aes256Gcm::new(&[7; 32].into())
            .decrypt(&nonce.into(), payload)
            .expect("opens");
        serde_json::from_slice(&text).expect("json")
    }

    /// Runs one push pass against a stand-in server and answers what it was sent.
    async fn pushed_from(db: Database, desktop: &str) -> Vec<Value> {
        use axum::{Json, Router, extract::State, routing::post};
        type Sent = Arc<std::sync::Mutex<Vec<Value>>>;
        let sent = Sent::default();
        let app = Router::new()
            .route(
                "/api/push/send",
                post(
                    |State(sent): State<Sent>, Json(body): Json<Value>| async move {
                        sent.lock().expect("sent").push(body);
                        Json(json!({"ok":true}))
                    },
                ),
            )
            .with_state(sent.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: base.clone(),
            public_key: "pk".to_owned(),
        };
        push_notifications_to_url(
            &reqwest::Client::new(),
            &Arc::new(Mutex::new(db)),
            &auth,
            &base,
            &json!({"desktop_id": desktop, "devices": [{"id": "phone"}]}),
            &mut ResetSchedule::default(),
        )
        .await
        .expect("push");
        server.abort();
        sent.lock().expect("sent").clone()
    }

    #[tokio::test]
    async fn a_push_says_which_computer_and_carries_the_message_for_the_phone_alone() {
        use noyce_core::notifications::NotificationEventKind as Kind;
        const DESK: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
        // Longest in bytes for its letters, and with everything JSON has to escape.
        let long = "\u{1f6d2} \"empty\" \\ cart\n".repeat(400);
        for (text, whole) in [("The cart keeps its items.", true), (long.as_str(), false)] {
            let mut db = Database::open_in_memory().expect("db");
            let now = Utc::now();
            let project = Project::from_origin(None, "/work/shop", None);
            let session = Session {
                id: "codex:said".into(),
                agent: AgentId::Codex,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some("Empty carts".into()),
                state: SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            };
            let read = SourceCheckpoint {
                file_path: "said".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: String::new(),
                last_ingested_at: now,
            };
            let said = noyce_core::ChatEvent {
                event_id: "said:1".into(),
                session_id: session.id.clone(),
                turn_index: 1,
                role: noyce_core::ChatRole::Assistant,
                content: text.into(),
                tool_name: None,
                status: None,
                created_at: now,
            };
            db.commit_batch_with_chat(&[project], &[session], &[], &[], &[], &read, &[said])
                .expect("chat");
            db.set_conversation_remote_exposed("codex:said", true)
                .expect("share");
            db.save_push_key(noyce_store::PushKey {
                device: "phone".into(),
                kid: "a1".into(),
                key: "07".repeat(32),
            })
            .expect("key");
            crate::remote_scope::save_settings(
                &db,
                &crate::remote_scope::DesktopRemoteSettings {
                    enabled: true,
                    auto_on_lock: false,
                },
            )
            .expect("remote on");
            for (id, chat, event) in [
                ("n:done", "codex:said", Kind::TurnFinished),
                ("n:asks", "codex:said", Kind::ApprovalWaiting),
                ("n:limit", "", Kind::LimitLow),
            ] {
                let about = noyce_core::notifications::RedactedNotificationPayload {
                    event,
                    agent: "Codex".into(),
                    session_title: "Empty carts".into(),
                };
                db.automation_notice_with_push(id, chat, None, "Codex is done.", &about)
                    .expect("notice");
            }

            let bodies = pushed_from(db, DESK).await;
            assert_eq!(bodies.len(), 3);
            for body in &bodies {
                assert_eq!(body["desktop_id"], DESK);
                assert!(!body.to_string().contains("cart"), "{body}");
                let sealed = body["sealed"]["a1"].as_str().expect("sealed");
                assert!(sealed.len() <= 2600, "{} letters", sealed.len());
            }
            let words = opened(&bodies[0]["sealed"]["a1"]);
            assert_eq!(words["body"], "Codex is done.");
            assert_eq!(words["desktop"], DESK);
            assert_eq!(words["chat"], "codex:said");
            assert_eq!(words["message"]["id"], "said:1");
            assert_eq!(words["message"]["agent"], "codex");
            assert_eq!(words["message"]["cut"], !whole);
            let got = words["message"]["text"].as_str().expect("text");
            assert!(if whole {
                got == text
            } else {
                text.starts_with(got) && got.len() > 1000
            });
            // The other kinds are about no message.
            assert!(opened(&bodies[1]["sealed"]["a1"]).get("message").is_none());
        }
    }

    #[test]
    fn a_message_is_cut_between_words_and_inside_none_of_its_letters() {
        assert_eq!(fits("one two three", 100), "one two three");
        assert_eq!(fits("one two three", 9), "one two");
        assert_eq!(fits("\u{e4}\u{e4}\u{e4}", 5), "\u{e4}\u{e4}");
        assert_eq!(fits("a\nb", 3), "a");
        assert_eq!(fits("word", 0), "");
    }

    #[tokio::test]
    async fn desktop_remote_off_suppresses_push_notifications() {
        use axum::{Json, Router, extract::State, routing::post};
        use std::sync::atomic::{AtomicUsize, Ordering};

        let db = Database::open_in_memory().expect("db");
        crate::remote_scope::save_settings(
            &db,
            &crate::remote_scope::DesktopRemoteSettings {
                enabled: false,
                auto_on_lock: false,
            },
        )
        .expect("disable remote scope");
        let payload = noyce_core::notifications::RedactedNotificationPayload {
            event: noyce_core::notifications::NotificationEventKind::ApprovalWaiting,
            agent: "codex".to_owned(),
            session_title: "Secret".to_owned(),
        };
        assert!(
            db.automation_notice_with_push(
                "apr:1",
                "sess-hidden",
                None,
                "Approval waiting",
                &payload
            )
            .expect("insert")
        );
        let shared = Arc::new(Mutex::new(db));
        let calls = Arc::new(AtomicUsize::new(0));
        let app = Router::new()
            .route(
                "/api/push/send",
                post(|State(calls): State<Arc<AtomicUsize>>| async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Json(json!({"ok":true}))
                }),
            )
            .with_state(calls.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        let client = reqwest::Client::new();
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: format!("http://{addr}"),
            public_key: "pk".to_owned(),
        };

        push_notifications_to_url(
            &client,
            &shared,
            &auth,
            &auth.base_url,
            &json!({}),
            &mut ResetSchedule::default(),
        )
        .await
        .expect("suppressed push succeeds cleanly");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            shared
                .lock()
                .await
                .pending_push_notices_with_meta()
                .expect("pending")
                .len(),
            1
        );
        server.abort();
    }

    const MINUTE: Duration = Duration::from_secs(60);
    const HOUR: Duration = Duration::from_secs(60 * 60);

    /// One sign-in's expected resets, named by their ids.
    fn reset_set(account: &str, ids: &[&str]) -> ResetSet {
        let schedules: Vec<Value> = ids.iter().map(|id| json!({"event_id": id})).collect();
        ResetSet {
            account: account.to_owned(),
            body: json!({"schedules": schedules, "desktop_id": "d"}),
        }
    }

    /// How many of the looks the 5-second loop takes in `lasting` would send `wanted`, when the
    /// account answers each request with `taken`.
    fn posts_in(
        schedule: &mut ResetSchedule,
        from: std::time::Instant,
        lasting: Duration,
        wanted: &ResetSet,
        taken: bool,
    ) -> u32 {
        let mut posts = 0;
        for look in 0..lasting.as_secs() / 5 {
            let now = from + Duration::from_secs(look * 5);
            if schedule.step(now, wanted) == ScheduleStep::Post {
                schedule.sent(wanted.clone(), now, taken);
                posts += 1;
            }
        }
        posts
    }

    #[test]
    fn an_unchanged_reset_schedule_is_not_sent_again() {
        let start = std::time::Instant::now();
        let mut schedule = ResetSchedule::default();
        let resets = reset_set("u1", &["codex:5h"]);
        assert_eq!(schedule.step(start, &resets), ScheduleStep::Post);
        schedule.sent(resets.clone(), start, true);
        // Every look of the 5-second loop for the rest of five hours.
        assert_eq!(
            posts_in(
                &mut schedule,
                start + Duration::from_secs(5),
                5 * HOUR,
                &resets,
                true
            ),
            0
        );
    }

    #[test]
    fn a_changed_reset_schedule_is_sent_at_once() {
        let start = std::time::Instant::now();
        let mut schedule = ResetSchedule::default();
        schedule.sent(reset_set("u1", &["codex:5h"]), start, true);
        let later = start + 10 * MINUTE;
        let more = reset_set("u1", &["codex:5h", "claude:week"]);
        assert_eq!(schedule.step(later, &more), ScheduleStep::Post);
        schedule.sent(more.clone(), later, true);
        assert_eq!(
            schedule.step(later + Duration::from_secs(5), &more),
            ScheduleStep::Wait
        );
        // Readings that go back and forth still make one request a minute at the most.
        let back = reset_set("u1", &["codex:5h"]);
        assert_eq!(
            schedule.step(later + Duration::from_secs(5), &back),
            ScheduleStep::Wait
        );
        assert_eq!(schedule.step(later + MINUTE, &back), ScheduleStep::Post);
        // The same resets under another sign-in are not the ones the account has.
        assert_eq!(
            schedule.step(
                later + MINUTE,
                &reset_set("u2", &["codex:5h", "claude:week"])
            ),
            ScheduleStep::Post
        );
    }

    #[test]
    fn an_empty_reset_schedule_is_sent_once_after_one_with_resets() {
        let start = std::time::Instant::now();
        let mut schedule = ResetSchedule::default();
        schedule.sent(reset_set("u1", &["codex:5h"]), start, true);
        let none = reset_set("u1", &[]);
        // Over two days, so the refresh time passes many times: nothing is left to put back.
        assert_eq!(
            posts_in(&mut schedule, start + 5 * MINUTE, 48 * HOUR, &none, true),
            1
        );
        assert_eq!(schedule.accepted, Some(none));
    }

    #[test]
    fn a_reset_schedule_is_sent_again_after_the_refresh_time() {
        let start = std::time::Instant::now();
        let mut schedule = ResetSchedule::default();
        let resets = reset_set("u1", &["claude:week"]);
        schedule.sent(resets.clone(), start, true);
        let before = start + RESET_SCHEDULE_REFRESH - Duration::from_secs(1);
        assert_eq!(schedule.step(before, &resets), ScheduleStep::Wait);
        let due = start + RESET_SCHEDULE_REFRESH;
        assert_eq!(schedule.step(due, &resets), ScheduleStep::Post);
        schedule.sent(resets.clone(), due, true);
        assert_eq!(schedule.step(due + HOUR, &resets), ScheduleStep::Wait);
        // Four times a day and no more.
        let mut day = ResetSchedule::default();
        assert_eq!(posts_in(&mut day, start, 24 * HOUR, &resets, true), 4);
        // A refresh that was refused is tried again after the wait, not six hours later.
        let mut refused = ResetSchedule::default();
        refused.sent(resets.clone(), start, true);
        refused.sent(resets.clone(), due, false);
        assert_eq!(
            refused.step(due + Duration::from_secs(59), &resets),
            ScheduleStep::Wait
        );
        assert_eq!(refused.step(due + MINUTE, &resets), ScheduleStep::Post);
    }

    #[test]
    fn a_refused_reset_schedule_waits_longer_each_time_until_it_is_taken_or_changes() {
        let start = std::time::Instant::now();
        let resets = reset_set("u1", &["codex:5h"]);
        let mut schedule = ResetSchedule::default();
        let mut at = start;
        let mut waits = Vec::new();
        for _ in 0..9 {
            assert_eq!(schedule.step(at, &resets), ScheduleStep::Post);
            schedule.sent(resets.clone(), at, false);
            let wait = retry_wait(schedule.failures);
            assert_eq!(
                schedule.step(at + wait - Duration::from_secs(1), &resets),
                ScheduleStep::Wait
            );
            waits.push(wait.as_secs() / 60);
            at += wait;
        }
        assert_eq!(waits, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
        // A day the account cannot be reached costs a few requests, not 17,280.
        let mut outage = ResetSchedule::default();
        assert_eq!(posts_in(&mut outage, start, 24 * HOUR, &resets, false), 29);

        // Other resets are not held back by the refusals of these: only by the minute.
        let other = reset_set("u1", &["codex:5h", "claude:week"]);
        let last = at - HOUR;
        assert_eq!(
            schedule.step(last + Duration::from_secs(59), &other),
            ScheduleStep::Wait
        );
        assert_eq!(schedule.step(last + MINUTE, &other), ScheduleStep::Post);
        schedule.sent(other.clone(), last + MINUTE, false);
        assert_eq!(schedule.failures, 1);

        // Once the account takes a set, the next refusal starts at a minute again.
        schedule.sent(other.clone(), at, true);
        assert_eq!(schedule.failures, 0);
        assert_eq!(schedule.accepted, Some(other.clone()));
        schedule.sent(resets.clone(), at + HOUR, false);
        assert_eq!(retry_wait(schedule.failures), MINUTE);
        // What the account has is still the set it took.
        assert_eq!(schedule.accepted, Some(other));
    }

    #[test]
    fn after_a_restart_the_reset_schedule_is_sent_once() {
        let start = std::time::Instant::now();
        // Nothing is remembered, so the account is told once, also that there is nothing: it may
        // hold resets from before.
        let sets: [&[&str]; 2] = [&[], &["codex:5h"]];
        for ids in sets {
            let wanted = reset_set("u1", ids);
            let mut schedule = ResetSchedule::default();
            assert_eq!(schedule.step(start, &wanted), ScheduleStep::Post);
            assert_eq!(posts_in(&mut schedule, start, HOUR, &wanted, true), 1);
        }
    }

    /// A stand-in for the site that counts what it is asked to schedule and answers `status`.
    async fn schedule_server(
        status: axum::http::StatusCode,
    ) -> (
        String,
        Arc<std::sync::Mutex<Vec<Value>>>,
        tokio::task::JoinHandle<()>,
    ) {
        use axum::{Json, Router, extract::State, routing::post};
        type Seen = Arc<std::sync::Mutex<Vec<Value>>>;
        let seen = Seen::default();
        let app = Router::new()
            .route(
                "/api/push/schedule",
                post(
                    move |State(seen): State<Seen>, Json(body): Json<Value>| async move {
                        seen.lock().expect("seen").push(body);
                        (status, Json(json!({"ok": status.is_success()})))
                    },
                ),
            )
            .with_state(seen.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        (base, seen, server)
    }

    /// A database with Remote on and one fresh reading whose limit resets in two hours.
    fn db_with_a_reset_ahead() -> Database {
        let mut db = Database::open_in_memory().expect("db");
        let now = Utc::now();
        let quota = noyce_core::QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: 40.0,
            resets_at: Some(now + chrono::Duration::hours(2)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now,
            origin: String::new(),
        };
        let read = SourceCheckpoint {
            file_path: "limits".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: now,
        };
        db.commit_batch(&[], &[], &[], &[], &[quota], &read)
            .expect("reading");
        crate::remote_scope::save_settings(
            &db,
            &crate::remote_scope::DesktopRemoteSettings {
                enabled: true,
                auto_on_lock: false,
            },
        )
        .expect("remote on");
        db
    }

    #[tokio::test]
    async fn the_reset_schedule_is_posted_when_it_changes_not_on_every_pass() {
        const DESK: &str = "cccccccccccccccccccccccccccccccc";
        let (base, seen, server) = schedule_server(axum::http::StatusCode::OK).await;
        let shared = Arc::new(Mutex::new(db_with_a_reset_ahead()));
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: base.clone(),
            public_key: "pk".to_owned(),
        };
        let client = reqwest::Client::new();
        let devices = json!({"desktop_id": DESK, "devices": []});
        let mut resets = ResetSchedule::default();
        for _ in 0..5 {
            push_notifications_to_url(&client, &shared, &auth, &base, &devices, &mut resets)
                .await
                .expect("pass");
        }
        {
            let seen = seen.lock().expect("seen");
            assert_eq!(seen.len(), 1, "five passes, one request");
            assert_eq!(seen[0]["desktop_id"], DESK);
            assert_eq!(seen[0]["schedules"][0]["event"], "limit_reset");
            assert_eq!(seen[0]["schedules"][0]["agent"], "Codex");
        }
        assert!(resets.accepted.as_ref().is_some_and(|set| !set.is_empty()));

        // The person turns the reset notice off: the account is told once that nothing is left.
        {
            let guard = shared.lock().await;
            let mut settings = guard.get_notification_settings().expect("settings");
            settings.limit_reset = false;
            guard.save_notification_settings(&settings).expect("save");
        }
        // As if the last request was long ago, not in this same second.
        resets.attempt = None;
        for _ in 0..5 {
            push_notifications_to_url(&client, &shared, &auth, &base, &devices, &mut resets)
                .await
                .expect("pass");
        }
        let seen = seen.lock().expect("seen").clone();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[1]["schedules"], json!([]));
        assert!(resets.accepted.as_ref().is_some_and(ResetSet::is_empty));
        server.abort();
    }

    #[tokio::test]
    async fn a_refused_reset_schedule_is_not_repeated_on_the_next_pass() {
        let (base, seen, server) =
            schedule_server(axum::http::StatusCode::SERVICE_UNAVAILABLE).await;
        let shared = Arc::new(Mutex::new(db_with_a_reset_ahead()));
        let auth = CloudAuth {
            user_id: "u1".to_owned(),
            access_token: "tok".to_owned(),
            base_url: base.clone(),
            public_key: "pk".to_owned(),
        };
        let client = reqwest::Client::new();
        let mut resets = ResetSchedule::default();
        for _ in 0..5 {
            // The pass itself does not fail: notices still go out.
            push_notifications_to_url(&client, &shared, &auth, &base, &json!({}), &mut resets)
                .await
                .expect("pass");
        }
        assert_eq!(seen.lock().expect("seen").len(), 1);
        assert_eq!(resets.failures, 1);
        assert_eq!(resets.accepted, None);
        server.abort();
    }

    #[test]
    fn remote_snapshot_excludes_unmarked_sessions_on_interactive_desktop() {
        use chrono::Utc;
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        use noyce_store::{Database, SourceCheckpoint};

        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/repo/scoped", None);
        let sessions = vec![
            Session {
                id: "codex:local-only".to_owned(),
                agent: AgentId::Codex,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some("Local only".to_owned()),
                state: SessionState::Idle,
                pid: None,
                started_at: Utc::now(),
                last_event_at: Utc::now(),
            },
            Session {
                id: "codex:shared".to_owned(),
                agent: AgentId::Codex,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some("Shared chat".to_owned()),
                state: SessionState::Idle,
                pid: None,
                started_at: Utc::now(),
                last_event_at: Utc::now(),
            },
        ];
        let cp = SourceCheckpoint {
            file_path: "rollout.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".to_owned(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &cp)
            .expect("commit");
        db.set_conversation_remote_exposed("codex:shared", true)
            .expect("expose");

        let snapshot = super::build_remote_snapshot(&db).expect("snapshot");
        let listed = snapshot["sessions"].as_array().expect("sessions");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0]["id"], "codex:shared");
        assert_eq!(snapshot["total_count"], 1);
    }
}
