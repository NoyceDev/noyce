//! Discord catch-up: mentions and direct messages sent while Noyce was off (closed, asleep, or
//! the connection down too long to resume) never arrive over the Gateway. After a fresh login
//! Noyce reads the recent history of each place the bot was asked in, from the last moment it
//! was listening, and sends what it finds through the same intake as live messages: the same
//! allow list, the same event ID per message (so nothing runs twice), and the rules for requests
//! made while Noyce was off (old ones get one "mention me again" reply instead of a run).
//!
//! It never reads further back than [`MAX_LOOKBACK_HOURS`], nor from before this computer took
//! the bot over from another one, so it never answers what the other computer already did.

use crate::bot_inbound::{Creds, Endpoints};
use crate::bots::{BotConnector, BotTask, ConnectorKind};
use noyce_store::Database;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;

/// The time up to which Noyce was listening to Discord (RFC 3339).
const SEEN_KEY: &str = "bot_discord_listening_until";
/// Never catch up on anything older.
const MAX_LOOKBACK_HOURS: i64 = 24;
/// Most places read on one catch-up, and most messages per place.
const MAX_PLACES: usize = 25;
const PAGE: usize = 100;
/// Discord's epoch for message IDs (snowflakes), in milliseconds.
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

/// Records that Noyce was listening up to now.
pub(crate) fn mark_listening(db: &Database) {
    if let Err(error) = db.conn_execute_pref(SEEN_KEY, &chrono::Utc::now().to_rfc3339()) {
        tracing::warn!("discord listening time not saved: {error}");
    }
}

fn listening_until(db: &Database) -> Option<chrono::DateTime<chrono::Utc>> {
    db.conn_query_pref(SEEN_KEY)
        .ok()
        .flatten()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
        .map(|at| at.with_timezone(&chrono::Utc))
}

/// The first message ID at or after `at`.
pub(crate) fn snowflake_at(at: chrono::DateTime<chrono::Utc>) -> u64 {
    let ms = (at.timestamp_millis() - DISCORD_EPOCH_MS).max(0);
    u64::try_from(ms).unwrap_or(0) << 22
}

/// Where catch-up starts: the last listening time, but never before a takeover or past the
/// lookback limit. `None` when Noyce has never listened (nothing was missed).
pub(crate) fn floor(
    listened: Option<chrono::DateTime<chrono::Utc>>,
    took_over: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> Option<chrono::DateTime<chrono::Utc>> {
    let listened = listened?;
    let oldest = now - chrono::Duration::hours(MAX_LOOKBACK_HOURS);
    Some(
        [Some(listened), took_over, Some(oldest)]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or(listened),
    )
}

/// Places worth reading: channels anyone may ask in, and where people recently asked.
fn places(db: &Database) -> Vec<String> {
    let connectors: Vec<BotConnector> =
        crate::bots::load_json(db, crate::bots::CONNECTORS_KEY).unwrap_or_default();
    let tasks: Vec<BotTask> =
        crate::bots::load_json(db, crate::bots::INBOX_KEY).unwrap_or_default();
    let mut out: Vec<String> = Vec::new();
    let mut add = |place: &str| {
        if !place.is_empty() && !out.iter().any(|known| known == place) {
            out.push(place.to_owned());
        }
    };
    for config in connectors
        .iter()
        .filter(|c| c.kind == ConnectorKind::Discord && c.enabled && c.intake)
    {
        for place in &config.authorized_targets {
            add(place.trim());
        }
    }
    for task in tasks
        .iter()
        .rev()
        .filter(|task| task.connector == ConnectorKind::Discord)
    {
        if let Some(origin) = &task.origin {
            add(&origin.place);
            if origin.thread != origin.place && task.status_ref.is_some() {
                add(&origin.thread);
            }
        }
    }
    out.truncate(MAX_PLACES);
    out
}

/// Reads what was missed and hands each request to intake. Sets `done` when finished, so the
/// listening time only moves on once nothing is left behind.
pub(crate) async fn catch_up(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    creds: Creds,
    token: String,
    bot_id: String,
    done: Arc<AtomicBool>,
) {
    let (start, places) = {
        let guard = db.lock().await;
        (
            floor(
                listening_until(&guard),
                crate::discord_lease::took_over_at(),
                chrono::Utc::now(),
            ),
            places(&guard),
        )
    };
    let Some(start) = start else {
        mark_listening(&*db.lock().await);
        done.store(true, Ordering::SeqCst);
        return;
    };
    let client = crate::bot_inbound::http();
    let api = endpoints.discord_api.trim_end_matches('/').to_owned();
    let after = snowflake_at(start);
    for place in places {
        let url = format!("{api}/channels/{place}");
        let Ok(channel) =
            crate::discord::call(&client, reqwest::Method::GET, &url, &token, None).await
        else {
            continue;
        };
        let direct = channel["type"] == 1;
        let url = format!("{api}/channels/{place}/messages?after={after}&limit={PAGE}");
        let Ok(messages) =
            crate::discord::call(&client, reqwest::Method::GET, &url, &token, None).await
        else {
            continue;
        };
        let mut list = messages.as_array().cloned().unwrap_or_default();
        // Discord lists newest first; oldest first keeps threads in order.
        list.reverse();
        for mut message in list {
            message["channel_id"] = serde_json::Value::from(place.as_str());
            if !direct {
                message["guild_id"] = channel["guild_id"].clone();
                if message["guild_id"].is_null() {
                    message["guild_id"] = serde_json::Value::from("server");
                }
            }
            let Some(mut inbound) = crate::discord::parse_message(&message, &bot_id) else {
                continue;
            };
            inbound.posted_at = message["timestamp"]
                .as_str()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.with_timezone(&chrono::Utc));
            inbound.caught_up = true;
            crate::discord::decorate(&client, &api, &token, &mut inbound.origin).await;
            if let Err(error) =
                crate::bot_inbound::receive(&db, &endpoints, &creds, inbound, None).await
            {
                tracing::warn!("discord catch-up request not stored: {error}");
            }
        }
    }
    mark_listening(&*db.lock().await);
    done.store(true, Ordering::SeqCst);
}
