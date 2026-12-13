//! Discord notifications: the same metadata-only events Slack gets (an agent finished, needs
//! input, errored, opened a pull request), posted by the bot to one channel the owner picks.
//! Never chat text. Only the computer running the bot sends them.

use crate::slack::{SlackEvent, SlackEventKind};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

const SETTINGS_KEY: &str = "discord_notifications";
const DEDUPE: Duration = Duration::from_secs(60);

/// Which events go to Discord, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Settings {
    pub enabled: bool,
    /// Discord channel ID.
    pub channel_id: String,
    pub agent_finished: bool,
    pub agent_needs_input: bool,
    pub agent_errored: bool,
    pub pr_activity: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            enabled: false,
            channel_id: String::new(),
            agent_finished: true,
            agent_needs_input: true,
            agent_errored: true,
            pr_activity: true,
        }
    }
}

impl Settings {
    fn wants(&self, kind: SlackEventKind) -> bool {
        match kind {
            SlackEventKind::AgentFinished => self.agent_finished,
            SlackEventKind::AgentNeedsInput => self.agent_needs_input,
            SlackEventKind::AgentErrored => self.agent_errored,
            SlackEventKind::PrOpened => self.pr_activity,
            SlackEventKind::TestMessage => true,
        }
    }
}

pub(crate) fn load_for_profile(db: &Database, profile_id: &str) -> Settings {
    db.get_profile_pref(profile_id, SETTINGS_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub(crate) fn save_for_profile(
    db: &Database,
    profile_id: &str,
    settings: &Settings,
) -> Result<(), String> {
    let raw = serde_json::to_string(settings).map_err(|e| e.to_string())?;
    db.set_profile_pref(profile_id, SETTINGS_KEY, &raw)
        .map_err(|_| "Noyce could not save the Discord notification settings.".to_owned())
}

pub(crate) fn load(db: &Database) -> Settings {
    load_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID)
}

pub(crate) fn save(db: &Database, settings: &Settings) -> Result<(), String> {
    save_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID, settings)
}

fn one_line(raw: &str, max: usize) -> String {
    let flat = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        format!("{}...", flat.chars().take(max - 3).collect::<String>())
    }
}

/// The message text: project, agent, what happened, an optional short summary and link.
pub(crate) fn format(event: &SlackEvent) -> String {
    let what = match event.kind {
        SlackEventKind::AgentFinished => "finished",
        SlackEventKind::AgentNeedsInput => "needs input or approval",
        SlackEventKind::AgentErrored => "errored",
        SlackEventKind::PrOpened => "opened a pull request",
        SlackEventKind::TestMessage => "test notification",
    };
    let mut parts = vec![format!(
        "[Noyce] {} - {} {what}",
        one_line(&event.project_name, 60),
        one_line(&event.agent_name, 40)
    )];
    if let Some(summary) = event.summary.as_deref() {
        let clean = noyce_core::redact::redact_chat_content(&one_line(summary, 140));
        if !clean.is_empty() {
            parts.push(clean);
        }
    }
    if let Some(link) = event
        .link_url
        .as_deref()
        .map(str::trim)
        .filter(|link| link.starts_with("https://"))
    {
        parts.push(format!("<{}>", link.replace(['<', '>', ' '], "")));
    }
    parts.join(" | ")
}

/// Posts one event now. Used by the Test button and by [`dispatch_for_profile`].
pub(crate) async fn send(
    api: &str,
    token: &str,
    channel: &str,
    event: &SlackEvent,
) -> Result<(), String> {
    let client = crate::bot_inbound::http();
    let body = serde_json::json!({
        "content": format(event),
        "allowed_mentions": {"parse": []},
    });
    crate::discord::call(
        &client,
        reqwest::Method::POST,
        &format!("{}/channels/{channel}/messages", api.trim_end_matches('/')),
        token,
        Some(&body),
    )
    .await
    .map(|_| ())
    .map_err(|error| error.text())
}

/// Sends an event to Discord in the background scoped strictly to `profile_id` (fail closed).
pub(crate) fn dispatch_for_profile(
    db: Arc<Mutex<Database>>,
    profile_id: String,
    event: SlackEvent,
) {
    static RECENT: StdMutex<Option<HashMap<String, Instant>>> = StdMutex::new(None);
    tokio::spawn(async move {
        let settings = load_for_profile(&*db.lock().await, &profile_id);
        if !settings.enabled
            || settings.channel_id.trim().is_empty()
            || !settings.wants(event.kind)
            || !crate::discord_lease::active()
        {
            return;
        }
        let key = format!(
            "{}|{}|{}|{:?}",
            profile_id, event.project_name, event.agent_name, event.kind
        );
        {
            let mut recent = RECENT.lock().unwrap_or_else(PoisonError::into_inner);
            let recent = recent.get_or_insert_with(HashMap::new);
            recent.retain(|_, at| at.elapsed() < DEDUPE);
            if recent.contains_key(&key) {
                return;
            }
            recent.insert(key, Instant::now());
        }
        let Some(token) = tokio::task::spawn_blocking(move || {
            crate::profiles::load_profile_secret(&profile_id, crate::bot_inbound::DISCORD_TOKEN_KEY)
                .ok()
                .flatten()
        })
        .await
        .ok()
        .flatten() else {
            return;
        };
        let api = crate::bot_inbound::Endpoints::default().discord_api;
        if let Err(error) = send(&api, &token, settings.channel_id.trim(), &event).await {
            tracing::warn!(
                "discord notification not delivered: {}",
                noyce_core::redact::redact_chat_content(&error)
            );
        }
    });
}
