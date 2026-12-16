//! Discord bot: REST calls (replies in a thread per request, Approve and Deny buttons, slash
//! commands) and turning Gateway events into bot requests. The Gateway connection itself lives
//! in `discord_gateway.rs`.
//!
//! The bot works without the privileged Message Content intent: Discord still sends the text of
//! messages that mention the bot, of direct messages, and of slash commands.

use crate::bot_inbound::{Creds, Endpoints, Inbound};
use crate::bots::{BotConnector, BotOrigin, BotTask, ConnectorKind};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::Duration;
use tokio::sync::Mutex;

/// Discord REST API, pinned to version 10.
pub(crate) const DEFAULT_API: &str = "https://discord.com/api/v10";

/// Gateway intents: servers, server messages and direct messages. No privileged intent.
pub(crate) const INTENTS: u64 = 1 | (1 << 9) | (1 << 12);

/// Permissions the install link asks for, by their names in Discord, and their bit numbers.
/// Each is for something the bot does: see channels, post replies and status messages, read
/// what was asked while Noyce was off (catch-up), start a thread for each request and reply in
/// it. Replies are plain text with no embeds or files, so Embed Links and Attach Files are not
/// asked for. Slash commands come from the `applications.commands` scope, not a permission.
pub(crate) const PERMISSIONS: &[(&str, u32)] = &[
    ("View Channels", 10),
    ("Send Messages", 11),
    ("Read Message History", 16),
    ("Create Public Threads", 35),
    ("Send Messages in Threads", 38),
];

/// The permissions integer for the install link: the bits in [`PERMISSIONS`],
/// 1024 + 2048 + 65536 + 34359738368 + 274877906944.
pub(crate) const PERMISSION_BITS: u64 = 309_237_713_920;

const MAX_MESSAGE: usize = 2000;
const MAX_RETRIES: u32 = 3;
/// Channel types that are threads (announcement, public, private).
const THREAD_TYPES: [u64; 3] = [10, 11, 12];

/// Discord error codes Noyce acts on.
const UNKNOWN_CHANNEL: u64 = 10003;
const THREAD_EXISTS: u64 = 160_004;

/// The bitfield of [`PERMISSIONS`], computed; tests check it equals [`PERMISSION_BITS`].
#[cfg(test)]
pub(crate) fn permission_bits() -> u64 {
    PERMISSIONS
        .iter()
        .fold(0, |bits, (_, bit)| bits | (1 << bit))
}

/// An application ID is a Discord snowflake: 17 to 20 digits.
pub(crate) fn app_id_shape(value: &str) -> bool {
    (17..=20).contains(&value.len()) && value.chars().all(|c| c.is_ascii_digit())
}

/// The link that adds the bot to a server with the scopes and permissions it needs.
pub(crate) fn install_url(app_id: &str) -> String {
    format!(
        "https://discord.com/oauth2/authorize?client_id={app_id}&scope=bot%20applications.commands&permissions={PERMISSION_BITS}"
    )
}

static APP_ID: LazyLock<StdMutex<HashMap<String, String>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

/// The application ID last seen for `profile_id`'s token, for the install link.
pub(crate) fn known_app_id_for_profile(profile_id: &str) -> Option<String> {
    APP_ID
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(profile_id)
        .cloned()
}

pub(crate) fn remember_app_id_for_profile(profile_id: &str, id: Option<&str>) {
    let mut map = APP_ID.lock().unwrap_or_else(PoisonError::into_inner);
    match id.filter(|id| !id.is_empty()) {
        Some(id) => {
            map.insert(profile_id.to_owned(), id.to_owned());
        }
        None => {
            map.remove(profile_id);
        }
    }
}

/// A Discord failure, with what to do about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiscordError {
    pub status: u16,
    /// Discord's JSON error code, 0 when there was none.
    pub code: u64,
    pub message: String,
    pub recovery: String,
    /// Retrying will not help until the owner changes something.
    pub fatal: bool,
}

impl DiscordError {
    pub(crate) fn new(message: &str, recovery: &str, fatal: bool) -> Self {
        Self {
            status: 0,
            code: 0,
            message: message.to_owned(),
            recovery: recovery.to_owned(),
            fatal,
        }
    }

    /// One sentence pair for a reply failure or a status line.
    pub(crate) fn text(&self) -> String {
        format!("{} {}", self.message, self.recovery)
    }
}

pub(crate) fn network(detail: &str) -> DiscordError {
    DiscordError::new(
        &format!("Could not reach Discord: {detail}."),
        "Check this computer's internet connection. Noyce keeps retrying on its own.",
        false,
    )
}

pub(crate) fn bad_token() -> DiscordError {
    DiscordError::new(
        "Discord rejected the bot token.",
        "Open your app in the Discord developer portal, choose Bot, then Reset Token, and paste the new token in Settings, Discord.",
        true,
    )
}

fn permission_list() -> String {
    PERMISSIONS
        .iter()
        .map(|(name, _)| *name)
        .collect::<Vec<_>>()
        .join(", ")
}

/// A Discord REST error in plain words.
fn failure(status: u16, body: &Value) -> DiscordError {
    let code = body["code"].as_u64().unwrap_or(0);
    let detail = body["message"].as_str().unwrap_or_default();
    let mut error = match (status, code) {
        (401, _) => bad_token(),
        (_, 50001) => DiscordError::new(
            "The bot cannot see that channel or server.",
            "Add the bot to the server with the install link in Settings, Discord, and make sure its role can view the channel.",
            true,
        ),
        (_, 50013) => DiscordError::new(
            "The bot is missing a permission in that channel.",
            &format!(
                "In the server settings, give the bot's role these permissions for the channel: {}.",
                permission_list()
            ),
            true,
        ),
        (_, 10004) => DiscordError::new(
            "The bot is not in that server.",
            "Add it with the install link in Settings, Discord.",
            true,
        ),
        (_, UNKNOWN_CHANNEL) => DiscordError::new(
            "Discord could not find that channel.",
            "The channel may be deleted, or the bot was removed from the server. Add it again with the install link in Settings, Discord.",
            true,
        ),
        (429, _) => DiscordError::new(
            "Discord asked Noyce to slow down.",
            "Noyce retries shortly on its own.",
            false,
        ),
        (500.., _) => DiscordError::new(
            "Discord had a problem on its side.",
            "Noyce retries shortly on its own. Check discordstatus.com if it keeps happening.",
            false,
        ),
        _ => DiscordError::new(
            &if detail.is_empty() {
                format!("Discord returned an error ({status}).")
            } else {
                format!("Discord returned an error ({status}: {detail}).")
            },
            "Choose Test connection in Settings, Discord to check the bot.",
            false,
        ),
    };
    error.status = status;
    error.code = code;
    error
}

/// One REST call with the bot token. Waits out rate limits a few times before giving up.
pub(crate) async fn call(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    token: &str,
    body: Option<&Value>,
) -> Result<Value, DiscordError> {
    let mut attempt = 0;
    loop {
        let mut request = client
            .request(method.clone(), url)
            .header("Authorization", format!("Bot {}", token.trim()));
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request
            .send()
            .await
            .map_err(|_| network("the request failed"))?;
        let status = response.status().as_u16();
        let value: Value = response.json().await.unwrap_or(Value::Null);
        if (200..300).contains(&status) {
            return Ok(value);
        }
        if status == 429 && attempt < MAX_RETRIES {
            attempt += 1;
            let wait = value["retry_after"]
                .as_f64()
                .unwrap_or(1.0)
                .clamp(0.05, 10.0);
            tokio::time::sleep(Duration::from_secs_f64(wait)).await;
            continue;
        }
        return Err(failure(status, &value));
    }
}

fn api_url(api: &str, path: &str) -> String {
    format!("{}{path}", api.trim_end_matches('/'))
}

/// The bot's own user: `(id, name)`. Proves the token works.
pub(crate) async fn me(
    client: &reqwest::Client,
    api: &str,
    token: &str,
) -> Result<(String, String), DiscordError> {
    let body = call(
        client,
        reqwest::Method::GET,
        &api_url(api, "/users/@me"),
        token,
        None,
    )
    .await?;
    let id = body["id"].as_str().unwrap_or_default().to_owned();
    if id.is_empty() {
        return Err(network("Discord sent an unexpected answer"));
    }
    Ok((id, body["username"].as_str().unwrap_or("bot").to_owned()))
}

/// The application ID of the bot's app, for slash commands and the install link.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn application(
    client: &reqwest::Client,
    api: &str,
    token: &str,
) -> Result<String, DiscordError> {
    application_for_profile(client, api, DEFAULT_PROFILE_ID, token).await
}

/// Profile-scoped variant of [`application`].
pub(crate) async fn application_for_profile(
    client: &reqwest::Client,
    api: &str,
    profile_id: &str,
    token: &str,
) -> Result<String, DiscordError> {
    let body = call(
        client,
        reqwest::Method::GET,
        &api_url(api, "/oauth2/applications/@me"),
        token,
        None,
    )
    .await?;
    let id = body["id"].as_str().unwrap_or_default().to_owned();
    remember_app_id_for_profile(profile_id, Some(&id));
    Ok(id)
}

/// The Gateway address to connect to. Only a secure address is accepted, except from a local
/// test server, so the token is never sent in the clear.
pub(crate) async fn gateway_url(
    client: &reqwest::Client,
    api: &str,
    token: &str,
) -> Result<String, DiscordError> {
    let body = call(
        client,
        reqwest::Method::GET,
        &api_url(api, "/gateway/bot"),
        token,
        None,
    )
    .await?;
    let url = body["url"].as_str().unwrap_or_default();
    if secure_gateway(api, url) {
        Ok(url.trim_end_matches('/').to_owned())
    } else {
        Err(network("Discord sent no usable Gateway address"))
    }
}

pub(crate) fn secure_gateway(api: &str, url: &str) -> bool {
    url.starts_with("wss://")
        || api.starts_with("http://127.0.0.1:") && url.starts_with("ws://127.0.0.1:")
}

/// Splits text into messages Discord accepts, preferring line breaks.
pub(crate) fn chunks(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in text.split_inclusive('\n') {
        for piece in line.chars().collect::<Vec<_>>().chunks(MAX_MESSAGE) {
            let piece: String = piece.iter().collect();
            if current.chars().count() + piece.chars().count() > MAX_MESSAGE {
                out.push(std::mem::take(&mut current));
            }
            current.push_str(&piece);
        }
    }
    if !current.trim().is_empty() || out.is_empty() {
        out.push(current);
    }
    out
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_MESSAGE).collect()
}

/// Approve and Deny buttons for an approval, or none.
fn buttons(approval: Option<&str>) -> Value {
    match approval {
        Some(id) => json!([{
            "type": 1,
            "components": [
                {"type": 2, "style": 3, "label": "Approve", "custom_id": format!("noyce:approve:{id}")},
                {"type": 2, "style": 4, "label": "Deny", "custom_id": format!("noyce:deny:{id}")},
            ],
        }]),
        None => json!([]),
    }
}

/// Never ping anyone from agent output (`@everyone`, roles, people).
fn no_mentions() -> Value {
    json!({"parse": []})
}

pub(crate) async fn post_message(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    channel: &str,
    content: &str,
    approval: Option<&str>,
) -> Result<String, DiscordError> {
    let body = json!({
        "content": content,
        "allowed_mentions": no_mentions(),
        "components": buttons(approval),
    });
    let posted = call(
        client,
        reqwest::Method::POST,
        &api_url(api, &format!("/channels/{channel}/messages")),
        token,
        Some(&body),
    )
    .await?;
    Ok(posted["id"].as_str().unwrap_or_default().to_owned())
}

/// Starts the request's thread from its message. A thread that already exists is fine.
async fn start_thread(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    origin: &BotOrigin,
) -> Result<(), DiscordError> {
    let who = if origin.user_name.is_empty() {
        "a member".to_owned()
    } else {
        origin.user_name.clone()
    };
    let name: String = format!("Noyce: request from {who}")
        .chars()
        .take(100)
        .collect();
    let result = call(
        client,
        reqwest::Method::POST,
        &api_url(
            api,
            &format!(
                "/channels/{}/messages/{}/threads",
                origin.place, origin.thread
            ),
        ),
        token,
        Some(&json!({"name": name, "auto_archive_duration": 1440})),
    )
    .await;
    match result {
        Ok(_) => Ok(()),
        Err(error) if error.code == THREAD_EXISTS => Ok(()),
        Err(mut error) if error.code == 50013 => {
            error.message = "The bot could not start a thread for its reply.".into();
            error.recovery = "Give the bot's role Create Public Threads and Send Messages in Threads in that channel.".into();
            Err(error)
        }
        Err(error) => Err(error),
    }
}

/// Posts `text` in the request's thread (started on first use; in a direct message, the
/// conversation itself) and returns the first message's ID so the status can be edited later.
pub(crate) async fn post_reply(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    origin: &BotOrigin,
    text: &str,
    approval: Option<&str>,
) -> Result<String, String> {
    let parts = chunks(text);
    let mut first = None;
    for (index, part) in parts.iter().enumerate() {
        let buttons = approval.filter(|_| index == 0);
        let posted = match post_message(client, api, token, &origin.thread, part, buttons).await {
            Err(error) if error.code == UNKNOWN_CHANNEL && origin.thread != origin.place => {
                start_thread(client, api, token, origin)
                    .await
                    .map_err(|error| error.text())?;
                post_message(client, api, token, &origin.thread, part, buttons).await
            }
            other => other,
        }
        .map_err(|error| error.text())?;
        first.get_or_insert(posted);
    }
    Ok(first.unwrap_or_default())
}

/// Replaces a status message the bot posted, and its buttons.
pub(crate) async fn update_message(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    origin: &BotOrigin,
    reference: &str,
    text: &str,
    approval: Option<&str>,
) -> Result<(), String> {
    call(
        client,
        reqwest::Method::PATCH,
        &api_url(
            api,
            &format!("/channels/{}/messages/{reference}", origin.thread),
        ),
        token,
        Some(&json!({
            "content": clip(text),
            "allowed_mentions": no_mentions(),
            "components": buttons(approval),
        })),
    )
    .await
    .map(|_| ())
    .map_err(|error| error.text())
}

// ---------------------------------------------------------------------------------------------
// Gateway events.

fn display_name(user: &Value) -> String {
    let name = user["global_name"]
        .as_str()
        .filter(|name| !name.is_empty())
        .or_else(|| user["username"].as_str())
        .unwrap_or_default();
    if name.is_empty() {
        String::new()
    } else {
        format!("@{name}")
    }
}

/// Role IDs that stand for this bot: its managed role in each server, plus roles the server
/// gave the bot's member. A mention of any of them counts as mentioning the bot, since the
/// @ menu in Discord offers the bot's role under the same name as the bot.
static BOT_ROLES: LazyLock<StdMutex<HashMap<String, Vec<String>>>> =
    LazyLock::new(|| StdMutex::new(HashMap::new()));

/// Learns the bot's roles from a `GUILD_CREATE`: roles tagged with the bot's ID, and the roles
/// on the bot's own member entry when the server sent it.
pub(crate) fn learn_bot_roles(guild: &Value, bot_id: &str) {
    let mut found: Vec<String> = guild["roles"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|role| role["tags"]["bot_id"] == bot_id)
        .filter_map(|role| role["id"].as_str().map(str::to_owned))
        .collect();
    for member in guild["members"].as_array().into_iter().flatten() {
        if member["user"]["id"] == bot_id {
            found.extend(
                member["roles"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|role| role.as_str().map(str::to_owned)),
            );
        }
    }
    let mut all = BOT_ROLES.lock().unwrap_or_else(PoisonError::into_inner);
    let roles = all.entry(bot_id.to_owned()).or_default();
    for role in found {
        if !role.is_empty() && !roles.contains(&role) {
            roles.push(role);
        }
    }
}

fn bot_roles(bot_id: &str) -> Vec<String> {
    BOT_ROLES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(bot_id)
        .cloned()
        .unwrap_or_default()
}

/// Message text without the bot's own mention or its role's mention.
fn clean_text(raw: &str, bot_id: &str, roles: &[String]) -> String {
    let mut text = raw
        .replace(&format!("<@{bot_id}>"), " ")
        .replace(&format!("<@!{bot_id}>"), " ");
    for role in roles {
        text = text.replace(&format!("<@&{role}>"), " ");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Turns a `MESSAGE_CREATE` into a request: a direct message, or a server message that
/// mentions the bot. Everything else, and anything a bot sent, is ignored.
#[cfg(test)]
pub(crate) fn parse_message(message: &Value, bot_id: &str) -> Option<Inbound> {
    parse_message_with(message, bot_id, &bot_roles(bot_id)).ok()
}

/// Like [`parse_message`], and logs why a message that could have been for the bot was
/// dropped (channel, author and reason only, never the text).
pub(crate) fn parse_or_log(message: &Value, bot_id: &str, source: &str) -> Option<Inbound> {
    match parse_message_with(message, bot_id, &bot_roles(bot_id)) {
        Ok(inbound) => Some(inbound),
        Err(Dropped::Quiet) => None,
        Err(Dropped::Because(reason)) => {
            log_dropped(
                message["channel_id"].as_str().unwrap_or("?"),
                message["author"]["id"].as_str().unwrap_or("?"),
                &format!("{source}: {reason}"),
            );
            None
        }
    }
}

/// Why a message did not become a request. `Quiet` is ordinary chatter that is not worth a log
/// line (bots, joins, server messages that never named the bot).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Dropped {
    Quiet,
    Because(&'static str),
}

/// Writes one line to `logs/discord.log` in the Noyce home (the folder bug reports collect),
/// and to the daemon's tracing output.
pub(crate) fn log_dropped(channel: &str, author: &str, reason: &str) {
    tracing::warn!("discord message dropped: channel={channel} author={author} reason={reason}");
    let dir = noyce_platform::noyce_home().join("logs");
    let path = dir.join("discord.log");
    let _ = std::fs::create_dir_all(&dir);
    // Keep the file small: start over past 1 MB.
    if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > 1_000_000) {
        let _ = std::fs::remove_file(&path);
    }
    let line = format!(
        "{} dropped channel={channel} author={author} reason={reason}\n",
        chrono::Utc::now().to_rfc3339()
    );
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        use std::io::Write as _;
        let _ = file.write_all(line.as_bytes());
    }
}

pub(crate) fn parse_message_with(
    message: &Value,
    bot_id: &str,
    roles: &[String],
) -> Result<Inbound, Dropped> {
    let author = &message["author"];
    if author["bot"] == true || author["id"] == bot_id {
        return Err(Dropped::Quiet);
    }
    // Default messages and replies only: joins, pins and thread notices never start work.
    if !matches!(message["type"].as_u64(), Some(0 | 19) | None) {
        return Err(Dropped::Quiet);
    }
    let user = author["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or(Dropped::Because("no author ID"))?;
    let channel = message["channel_id"]
        .as_str()
        .ok_or(Dropped::Because("no channel ID"))?;
    let id = message["id"]
        .as_str()
        .ok_or(Dropped::Because("no message ID"))?;
    let content = message["content"].as_str().unwrap_or_default();
    let direct = message["guild_id"].as_str().is_none();
    let mentioned = message["mentions"]
        .as_array()
        .is_some_and(|list| list.iter().any(|user| user["id"] == bot_id))
        || content.contains(&format!("<@{bot_id}>"))
        || content.contains(&format!("<@!{bot_id}>"));
    let role_mentioned = message["mention_roles"].as_array().is_some_and(|list| {
        list.iter().any(|role| {
            role.as_str()
                .is_some_and(|r| roles.iter().any(|own| own == r))
        })
    }) || roles
        .iter()
        .any(|role| content.contains(&format!("<@&{role}>")));
    if !direct && !mentioned && !role_mentioned {
        return Err(Dropped::Quiet);
    }
    let text = clean_text(content, bot_id, roles);
    if text.is_empty() {
        return Err(Dropped::Because(if content.is_empty() {
            "the message reached Noyce without its text (Message Content intent may be off)"
        } else {
            "the message only mentioned the bot"
        }));
    }
    Ok(Inbound {
        kind: ConnectorKind::Discord,
        event_id: format!("discord:{channel}:{id}"),
        origin: BotOrigin {
            user_id: user.to_owned(),
            user_name: display_name(author),
            place: channel.to_owned(),
            place_label: if direct {
                "a direct message".into()
            } else {
                format!("channel {channel}")
            },
            thread: if direct { channel } else { id }.to_owned(),
        },
        text,
        bot_hint: None,
        posted_at: None,
        caught_up: false,
    })
}

/// Names the channel, and for a message inside a thread, points the request at the thread and
/// its parent channel so a follow-up continues the same work. Best effort: IDs stay on failure.
pub(crate) async fn decorate(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    origin: &mut BotOrigin,
) {
    if origin.place == origin.thread {
        return;
    }
    let url = api_url(api, &format!("/channels/{}", origin.place));
    let lookup = call(client, reqwest::Method::GET, &url, token, None);
    let Ok(Ok(channel)) = tokio::time::timeout(Duration::from_secs(4), lookup).await else {
        return;
    };
    let name = channel["name"].as_str().unwrap_or_default();
    let in_thread = channel["type"]
        .as_u64()
        .is_some_and(|kind| THREAD_TYPES.contains(&kind));
    match channel["parent_id"].as_str() {
        Some(parent) if in_thread => {
            origin.thread = origin.place.clone();
            parent.clone_into(&mut origin.place);
            origin.place_label = format!("thread {name}");
        }
        _ if !name.is_empty() => origin.place_label = format!("#{name}"),
        _ => {}
    }
}

/// The `/noyce` command registered in each server the bot is in.
pub(crate) fn command() -> Value {
    json!({
        "name": "noyce",
        "type": 1,
        "description": "Ask a Noyce bot for work",
        "options": [
            {"type": 1, "name": "run", "description": "Ask for work. The bot replies in a thread.", "options": [
                {"type": 3, "name": "prompt", "description": "What you want done", "required": true, "max_length": 4000},
                {"type": 3, "name": "bot", "description": "The word that picks a bot, when several answer here", "required": false, "max_length": 40},
            ]},
            {"type": 1, "name": "status", "description": "Show your recent requests"},
            {"type": 1, "name": "stop", "description": "Stop your request that is running here"},
        ],
    })
}

/// Registers `/noyce` in one server. Server commands show up at once.
pub(crate) async fn register_commands(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    app_id: &str,
    guild_id: &str,
) -> Result<(), DiscordError> {
    call(
        client,
        reqwest::Method::PUT,
        &api_url(api, &format!("/applications/{app_id}/guilds/{guild_id}/commands")),
        token,
        Some(&json!([command()])),
    )
    .await
    .map(|_| ())
    .map_err(|mut error| {
        if error.code == 50001 {
            error.message = "Discord did not let the bot add the /noyce command in one of its servers.".into();
            error.recovery = "Add the bot again with the install link in Settings, Discord; it includes the applications.commands scope. Mentions and direct messages still work.".into();
        }
        error
    })
}

// ---------------------------------------------------------------------------------------------
// Interactions: slash commands and buttons. Each must be acknowledged within three seconds, so
// Noyce answers "thinking" first and does the work after.

/// Shown only to the person who clicked or typed.
const EPHEMERAL: u64 = 64;

struct Interaction<'a> {
    id: &'a str,
    token: &'a str,
    app_id: &'a str,
}

impl Interaction<'_> {
    async fn respond(
        &self,
        client: &reqwest::Client,
        api: &str,
        bot: &str,
        body: Value,
    ) -> Result<(), DiscordError> {
        call(
            client,
            reqwest::Method::POST,
            &api_url(
                api,
                &format!("/interactions/{}/{}/callback", self.id, self.token),
            ),
            bot,
            Some(&body),
        )
        .await
        .map(|_| ())
    }

    async fn edit_original(
        &self,
        client: &reqwest::Client,
        api: &str,
        bot: &str,
        body: Value,
    ) -> Result<Value, DiscordError> {
        call(
            client,
            reqwest::Method::PATCH,
            &api_url(
                api,
                &format!(
                    "/webhooks/{}/{}/messages/@original",
                    self.app_id, self.token
                ),
            ),
            bot,
            Some(&body),
        )
        .await
    }

    async fn follow_up(
        &self,
        client: &reqwest::Client,
        api: &str,
        bot: &str,
        text: &str,
        private: bool,
    ) {
        let mut body = json!({"content": clip(text), "allowed_mentions": no_mentions()});
        if private {
            body["flags"] = json!(EPHEMERAL);
        }
        if let Err(error) = call(
            client,
            reqwest::Method::POST,
            &api_url(api, &format!("/webhooks/{}/{}", self.app_id, self.token)),
            bot,
            Some(&body),
        )
        .await
        {
            tracing::warn!("discord follow-up not sent: {}", error.message);
        }
    }
}

/// Profile-scoped Discord `INTERACTION_CREATE` handler.
pub(crate) async fn interaction_for_profile(
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    creds: Creds,
    profile_id: String,
    token: String,
    payload: Value,
) {
    let (Some(id), Some(itoken), Some(app_id)) = (
        payload["id"].as_str(),
        payload["token"].as_str(),
        payload["application_id"].as_str(),
    ) else {
        return;
    };
    let reply = Interaction {
        id,
        token: itoken,
        app_id,
    };
    let client = crate::bot_inbound::http();
    let api = endpoints.discord_api.as_str();
    let user = if payload["member"]["user"].is_object() {
        &payload["member"]["user"]
    } else {
        &payload["user"]
    };
    let user_id = user["id"].as_str().unwrap_or_default().to_owned();
    let user_name = display_name(user);
    let result = match payload["type"].as_u64() {
        Some(2) => {
            let sub = &payload["data"]["options"][0];
            let name = sub["name"].as_str().unwrap_or_default();
            let flags = if name == "run" { 0 } else { EPHEMERAL };
            // Acknowledge first; the answer replaces the "thinking" message.
            if let Err(error) = reply
                .respond(
                    &client,
                    api,
                    &token,
                    json!({"type": 5, "data": {"flags": flags}}),
                )
                .await
            {
                tracing::warn!("discord command not acknowledged: {}", error.message);
                return;
            }
            let option = |key: &str| {
                sub["options"]
                    .as_array()
                    .and_then(|list| list.iter().find(|option| option["name"] == key))
                    .and_then(|option| option["value"].as_str())
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            };
            let channel = payload["channel_id"]
                .as_str()
                .unwrap_or_default()
                .to_owned();
            let direct = payload["guild_id"].as_str().is_none();
            match name {
                "run" => {
                    let prompt = option("prompt");
                    let word = option("bot");
                    let text = if word.is_empty() {
                        prompt
                    } else {
                        format!("{word} {prompt}")
                    };
                    run_command(
                        &db,
                        &endpoints,
                        &creds,
                        &profile_id,
                        &token,
                        &reply,
                        id,
                        &user_id,
                        &user_name,
                        &channel,
                        direct,
                        text,
                    )
                    .await
                }
                "status" => {
                    let text = status_text(&*db.lock().await, &profile_id, &user_id);
                    reply
                        .edit_original(
                            &client,
                            api,
                            &token,
                            json!({"content": clip(&text), "allowed_mentions": no_mentions()}),
                        )
                        .await
                        .map(|_| ())
                }
                "stop" => {
                    let text = stop_request(&db, &profile_id, &user_id, &channel).await;
                    reply
                        .edit_original(
                            &client,
                            api,
                            &token,
                            json!({"content": text, "allowed_mentions": no_mentions()}),
                        )
                        .await
                        .map(|_| ())
                }
                _ => Ok(()),
            }
        }
        Some(3) => {
            let custom = payload["data"]["custom_id"].as_str().unwrap_or_default();
            let Some((decision, approval)) = parse_button(custom) else {
                return;
            };
            if let Err(error) = reply
                .respond(&client, api, &token, json!({"type": 6}))
                .await
            {
                tracing::warn!("discord click not acknowledged: {}", error.message);
                return;
            }
            // Who decided goes in the thread before the decision is recorded: recording it
            // lets the run start, and a quick run would otherwise post its result first.
            let checked =
                may_decide_for_profile(&*db.lock().await, &profile_id, approval, &user_id);
            match checked {
                Ok(()) => {
                    let done = match decision {
                        noyce_core::approval::Decision::Allow => "Approved",
                        noyce_core::approval::Decision::Deny => "Denied",
                    };
                    let removed = reply
                        .edit_original(&client, api, &token, json!({"components": []}))
                        .await
                        .map(|_| ());
                    reply
                        .follow_up(
                            &client,
                            api,
                            &token,
                            &format!(
                                "{done} by {}.",
                                if user_name.is_empty() {
                                    "a listed member"
                                } else {
                                    &user_name
                                }
                            ),
                            false,
                        )
                        .await;
                    if let Err(refusal) = record_decision(approval, decision) {
                        reply.follow_up(&client, api, &token, &refusal, true).await;
                    }
                    removed
                }
                Err(refusal) => {
                    reply.follow_up(&client, api, &token, &refusal, true).await;
                    Ok(())
                }
            }
        }
        _ => Ok(()),
    };
    if let Err(error) = result {
        crate::bot_inbound::set_error_for(
            &profile_id,
            ConnectorKind::Discord,
            &error.message,
            &error.recovery,
        );
    }
}

/// `noyce:approve:<id>` or `noyce:deny:<id>`.
pub(crate) fn parse_button(custom: &str) -> Option<(noyce_core::approval::Decision, &str)> {
    use noyce_core::approval::Decision;
    let rest = custom.strip_prefix("noyce:")?;
    let (verb, id) = rest.split_once(':')?;
    let decision = match verb {
        "approve" => Decision::Allow,
        "deny" => Decision::Deny,
        _ => return None,
    };
    (!id.is_empty()).then_some((decision, id))
}

fn gone() -> String {
    "This request was already decided, or it lapsed.".to_owned()
}

/// Whether `user_id` may decide an Approve or Deny click for `profile_id`.
pub(crate) fn may_decide_for_profile(
    db: &Database,
    profile_id: &str,
    approval: &str,
    user_id: &str,
) -> Result<(), String> {
    let runs = crate::automation_runs::load(db).map_err(|_| gone())?;
    let run = runs
        .iter()
        .find(|run| run.approval_id.as_deref() == Some(approval))
        .ok_or_else(gone)?;
    if crate::approvals::global().state(approval) != Some(noyce_core::approval::State::Pending) {
        return Err(gone());
    }
    let effective_profile = run.request.profile_id.as_deref().unwrap_or(profile_id);
    let tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(db, effective_profile, crate::bots::INBOX_KEY)
            .unwrap_or_default();
    let connectors: Vec<BotConnector> =
        crate::bots::load_json_for_profile(db, effective_profile, crate::bots::CONNECTORS_KEY)
            .unwrap_or_default();
    let task = tasks
        .iter()
        .find(|task| task.id == run.request.source_id && task.connector == ConnectorKind::Discord)
        .ok_or_else(gone)?;
    let listed = connectors.iter().any(|config| {
        config.kind == ConnectorKind::Discord
            && config.bot_id() == task.bot_id
            && config
                .allowed_users
                .iter()
                .any(|allowed| allowed.trim() == user_id)
    });
    if !listed {
        return Err("Only people on this bot's list in Noyce can approve or deny requests. Ask the owner to add your Discord user ID.".into());
    }
    Ok(())
}

/// Records a decision [`may_decide`] allowed.
fn record_decision(
    approval: &str,
    decision: noyce_core::approval::Decision,
) -> Result<&'static str, String> {
    use noyce_core::approval::{Decider, Decision};
    crate::approvals::global()
        .decide(approval, decision, Decider::Chat)
        .map_err(|_| gone())?;
    Ok(match decision {
        Decision::Allow => "Approved",
        Decision::Deny => "Denied",
    })
}

/// `/noyce run`: shows the request as the command's message, then takes it like a mention,
/// with the reply thread started from that message.
#[allow(clippy::too_many_arguments)]
async fn run_command(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    profile_id: &str,
    token: &str,
    reply: &Interaction<'_>,
    interaction_id: &str,
    user_id: &str,
    user_name: &str,
    channel: &str,
    direct: bool,
    text: String,
) -> Result<(), DiscordError> {
    let client = crate::bot_inbound::http();
    let shown = noyce_core::redact::redact_chat_content(&text);
    let who = if user_name.is_empty() {
        "Someone"
    } else {
        user_name
    };
    let message = reply
        .edit_original(
            &client,
            &endpoints.discord_api,
            token,
            json!({"content": clip(&format!("{who} asked: {shown}")), "allowed_mentions": no_mentions()}),
        )
        .await?;
    let message_id = message["id"].as_str().unwrap_or_default();
    if text.trim().is_empty() || message_id.is_empty() {
        return Ok(());
    }
    let mut origin = BotOrigin {
        user_id: user_id.to_owned(),
        user_name: user_name.to_owned(),
        place: channel.to_owned(),
        place_label: if direct {
            "a direct message".into()
        } else {
            format!("channel {channel}")
        },
        thread: if direct { channel } else { message_id }.to_owned(),
    };
    decorate(&client, &endpoints.discord_api, token, &mut origin).await;
    let inbound = Inbound {
        kind: ConnectorKind::Discord,
        event_id: format!("discord:interaction:{interaction_id}"),
        origin,
        text,
        bot_hint: None,
        posted_at: None,
        caught_up: false,
    };
    if let Err(error) =
        crate::bot_inbound::receive_for_profile(db, profile_id, endpoints, creds, inbound, None)
            .await
    {
        tracing::warn!("discord request not stored: {error}");
    }
    Ok(())
}

fn state_words(task: &BotTask, db: &Database) -> String {
    let runs = crate::automation_runs::load(db).unwrap_or_default();
    let run = task
        .run_id
        .as_deref()
        .and_then(|id| runs.iter().find(|run| run.id == id));
    use crate::automation_runs::RunStatus;
    match run.map(|run| run.status) {
        Some(RunStatus::AwaitingApproval) => "waiting for approval",
        Some(RunStatus::Completed) => "done",
        Some(RunStatus::Failed) => "could not finish",
        Some(RunStatus::Stopped) => "stopped",
        Some(_) => "working",
        None => "queued",
    }
    .to_owned()
}

/// `/noyce status`: the person's latest Discord requests.
fn status_text(db: &Database, profile_id: &str, user_id: &str) -> String {
    let tasks: Vec<BotTask> =
        crate::bots::load_json_for_profile(db, profile_id, crate::bots::INBOX_KEY)
            .unwrap_or_default();
    let mine: Vec<String> = tasks
        .iter()
        .rev()
        .filter(|task| {
            task.connector == ConnectorKind::Discord
                && task
                    .origin
                    .as_ref()
                    .is_some_and(|origin| origin.user_id == user_id)
        })
        .take(5)
        .map(|task| format!("- {}: {}", task.untrusted_summary, state_words(task, db)))
        .collect();
    if mine.is_empty() {
        "You have no recent requests. Mention the bot or use /noyce run to ask for work.".into()
    } else {
        format!("Your latest requests:\n{}", mine.join("\n"))
    }
}

/// `/noyce stop`: stops the person's request that is running in this channel or thread.
async fn stop_request(
    db: &Arc<Mutex<Database>>,
    profile_id: &str,
    user_id: &str,
    channel: &str,
) -> String {
    let found = {
        let guard = db.lock().await;
        let tasks: Vec<BotTask> =
            crate::bots::load_json_for_profile(&guard, profile_id, crate::bots::INBOX_KEY)
                .unwrap_or_default();
        let runs = crate::automation_runs::load(&guard).unwrap_or_default();
        tasks
            .iter()
            .rev()
            .find(|task| {
                task.connector == ConnectorKind::Discord
                    && task.origin.as_ref().is_some_and(|origin| {
                        origin.user_id == user_id
                            && (origin.place == channel || origin.thread == channel)
                    })
                    && task
                        .run_id
                        .as_deref()
                        .and_then(|id| runs.iter().find(|run| run.id == id))
                        .is_some_and(|run| run.status.active())
            })
            .map(|task| task.id.clone())
    };
    let Some(task_id) = found else {
        return "You have no request running here, so nothing was stopped.".into();
    };
    let result = crate::bots::remote_command(
        db,
        &json!({"type": "bot_task_action", "action": "stop", "id": task_id, "profile_id": profile_id}),
    )
    .await;
    if result["type"] == "error" {
        format!(
            "Noyce could not stop it: {} The owner can stop it in Noyce, Automations.",
            result["message"].as_str().unwrap_or("unknown error")
        )
    } else {
        "Stopped your request.".into()
    }
}
