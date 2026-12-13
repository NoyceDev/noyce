//! Discord catch-up: mentions and direct messages sent while Noyce was off (closed, asleep, or
//! the connection down too long to resume) never arrive over the Gateway. After a fresh login
//! Noyce reads the recent history of each place the bot was asked in, from the last moment it
//! was listening, and sends what it finds through the same intake as live messages: the same
//! allow list, the same event ID per message (so nothing runs twice), and the rules for requests
//! made while Noyce was off (old ones get one "mention me again" reply instead of a run).
//!
//! It never reads further back than [`MAX_LOOKBACK_HOURS`], nor from before this computer took
//! the bot over from another one, so it never answers what the other computer already did.

use crate::bot_inbound::{Creds, Endpoints, set_status_for};
use crate::bots::{BotConnector, BotTask, ConnectorKind};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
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

/// Records that `profile_id` was listening to Discord up to now.
pub(crate) fn mark_listening_for_profile(db: &Database, profile_id: &str) {
    if let Err(error) = db.set_profile_pref(profile_id, SEEN_KEY, &chrono::Utc::now().to_rfc3339())
    {
        tracing::warn!("discord listening time not saved: {error}");
    }
}

fn listening_until(db: &Database, profile_id: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    db.get_profile_pref(profile_id, SEEN_KEY)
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
fn places(db: &Database, profile_id: &str) -> Vec<String> {
    let connectors: Vec<BotConnector> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::CONNECTORS_KEY)
            .unwrap_or_default();
    let tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::INBOX_KEY)
            .unwrap_or_default();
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
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn catch_up(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    creds: Creds,
    token: String,
    bot_id: String,
    done: Arc<AtomicBool>,
) {
    catch_up_for_profile(
        db,
        endpoints,
        creds,
        DEFAULT_PROFILE_ID.to_owned(),
        token,
        bot_id,
        done,
    )
    .await;
}

/// Profile-scoped Discord catch-up after Gateway READY.
pub(crate) async fn catch_up_for_profile(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    creds: Creds,
    profile_id: String,
    token: String,
    bot_id: String,
    done: Arc<AtomicBool>,
) {
    let (start, places) = {
        let guard = db.lock().await;
        (
            floor(
                listening_until(&guard, &profile_id),
                crate::bot_lease::took_over_at(&profile_id, ConnectorKind::Discord),
                chrono::Utc::now(),
            ),
            places(&guard, &profile_id),
        )
    };
    let Some(start) = start else {
        mark_listening_for_profile(&*db.lock().await, &profile_id);
        done.store(true, Ordering::SeqCst);
        return;
    };
    let client = crate::bot_inbound::http();
    let api = endpoints.discord_api.trim_end_matches('/').to_owned();
    let after = snowflake_at(start);
    let mut failed: Vec<String> = Vec::new();
    for place in places {
        let url = format!("{api}/channels/{place}");
        let channel =
            match crate::discord::call(&client, reqwest::Method::GET, &url, &token, None).await {
                Ok(channel) => channel,
                Err(error) => {
                    failed.push(format!("channel {place}: {}", error.text()));
                    continue;
                }
            };
        let direct = channel["type"] == 1;
        // The bot's role may not be known yet (catch-up starts before the server list
        // arrives), so learn it here; a mention of the role then counts.
        if let Some(guild) = channel["guild_id"].as_str() {
            let url = format!("{api}/guilds/{guild}/roles");
            if let Ok(roles) =
                crate::discord::call(&client, reqwest::Method::GET, &url, &token, None).await
            {
                crate::discord::learn_bot_roles(&serde_json::json!({ "roles": roles }), &bot_id);
            }
        }
        let url = format!("{api}/channels/{place}/messages?after={after}&limit={PAGE}");
        let messages =
            match crate::discord::call(&client, reqwest::Method::GET, &url, &token, None).await {
                Ok(messages) => messages,
                Err(error) => {
                    failed.push(format!("messages in {place}: {}", error.text()));
                    continue;
                }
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
            let Some(mut inbound) = crate::discord::parse_or_log(&message, &bot_id, "catch-up")
            else {
                continue;
            };
            inbound.posted_at = message["timestamp"]
                .as_str()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .map(|at| at.with_timezone(&chrono::Utc));
            inbound.caught_up = true;
            crate::discord::decorate(&client, &api, &token, &mut inbound.origin).await;
            if let Err(error) = crate::bot_inbound::receive_for_profile(
                &db,
                &profile_id,
                &endpoints,
                &creds,
                inbound,
                None,
            )
            .await
            {
                tracing::warn!("discord catch-up request not stored: {error}");
            }
        }
    }
    set_status_for(&profile_id, ConnectorKind::Discord, |status| {
        status.catch_up_note = catch_up_note(&failed);
    });
    mark_listening_for_profile(&*db.lock().await, &profile_id);
    done.store(true, Ordering::SeqCst);
}

/// What the Bots screen says when catch-up could not read some places, with what to do.
pub(crate) fn catch_up_note(failed: &[String]) -> Option<String> {
    for place in failed {
        tracing::warn!("discord catch-up could not read {place}");
    }
    (!failed.is_empty()).then(|| {
        format!(
            "Noyce could not check {} for messages sent while it was away ({}). Make sure the bot can View Channels and Read Message History there, then restart Noyce or choose Test to try again.",
            if failed.len() == 1 { "one channel".to_owned() } else { format!("{} channels", failed.len()) },
            failed.join("; ")
        )
    })
}
