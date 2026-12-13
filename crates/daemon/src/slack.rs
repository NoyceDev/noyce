//! Slack notification integration: bot token (`xoxb-...`) or incoming webhook,
//! metadata-only message formatting, rate-limiting/deduplication, and 429
//! `Retry-After` handling.

use noyce_store::{SlackChannelRef, SlackMode, SlackSettings};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Key name used in `noyce_platform::secrets`.
pub const SLACK_SECRET_KEY: &str = "slack_credential";

/// Default Slack Web API base URL.
pub const DEFAULT_SLACK_API_BASE: &str = "https://slack.com/api";

/// Most `conversations.list` pages fetched for the channel picker.
const MAX_CHANNEL_PAGES: usize = 5;

/// Default dedupe window for identical `(project, agent, event)` bursts.
pub const DEFAULT_DEDUPE_WINDOW: Duration = Duration::from_secs(60);

/// Channels the bot can see, plus a note when part of the list is unavailable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackChannelList {
    /// Channels sorted by name.
    pub channels: Vec<SlackChannel>,
    /// Shown next to the picker when the token cannot list every channel type.
    pub note: Option<String>,
}

const PRIVATE_CHANNELS_NOTE: &str = "Only public channels are listed. To pick a private channel, add the groups:read scope to your Slack app, reinstall it, and reload this list.";

/// Slack channel returned by `conversations.list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackChannel {
    /// Slack channel ID (e.g. `C0123456789`).
    pub id: String,
    /// Channel name without leading `#`.
    pub name: String,
    /// Whether the channel is private.
    pub is_private: bool,
    /// Whether the bot is already a member of the channel.
    pub is_member: bool,
}

/// Result of a successful `test_connection` call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlackConnectionInfo {
    /// Connected workspace or team name.
    pub workspace_name: Option<String>,
    /// Connected bot username (bot token mode).
    pub bot_user: Option<String>,
}

/// Kind of metadata-only event sent to Slack.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlackEventKind {
    /// Agent finished a turn or task.
    AgentFinished,
    /// Agent is waiting for user input or approval.
    AgentNeedsInput,
    /// Agent encountered an error.
    AgentErrored,
    /// Agent opened a pull request.
    PrOpened,
    /// User-initiated test notification.
    TestMessage,
}

impl SlackEventKind {
    /// Returns whether this event kind is enabled in the user's Slack settings.
    #[must_use]
    pub const fn is_enabled(self, settings: &SlackSettings) -> bool {
        match self {
            Self::AgentFinished => settings.events.agent_finished,
            Self::AgentNeedsInput => settings.events.agent_needs_input,
            Self::AgentErrored => settings.events.agent_errored,
            Self::PrOpened => settings.events.pr_activity,
            Self::TestMessage => true,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::AgentFinished => "finished",
            Self::AgentNeedsInput => "needs input or approval",
            Self::AgentErrored => "errored",
            Self::PrOpened => "opened a PR",
            Self::TestMessage => "test notification",
        }
    }
}

/// Metadata-only Slack notification payload. Never carries chat content,
/// prompts, or file contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlackEvent {
    /// Event category.
    pub kind: SlackEventKind,
    /// Project or workspace display name.
    pub project_name: String,
    /// Project key used for per-project channel override lookup.
    pub project_key: Option<String>,
    /// Agent display name (e.g. `Claude Code`, `Codex`, `Antigravity`).
    pub agent_name: String,
    /// Short, metadata-only summary (capped and redacted).
    pub summary: Option<String>,
    /// Optional link back to the PR or local session.
    pub link_url: Option<String>,
}

/// Structured Slack error with plain-English recovery guidance.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SlackError {
    /// Token was rejected, expired, or revoked.
    #[error(
        "Slack rejected the token. It may be mistyped, expired, or revoked. Copy a fresh Bot User OAuth Token (xoxb-...) from your Slack app's OAuth & Permissions page and test again."
    )]
    InvalidToken,
    /// Bot token lacks a required OAuth scope.
    #[error(
        "Slack token is missing the `{needed}` scope. Open your Slack app settings -> OAuth & Permissions -> Bot Token Scopes, add `{needed}`, reinstall the app to your workspace, and paste the updated token."
    )]
    MissingScope {
        /// The missing OAuth scope reported by Slack.
        needed: String,
    },
    /// Channel does not exist or is invisible to the bot.
    #[error(
        "Slack could not find channel `{channel}`. It may have been deleted or renamed, or it is a private channel the bot cannot see. Refresh the channel list and pick an active channel."
    )]
    ChannelNotFound {
        /// Channel ID or name.
        channel: String,
    },
    /// Bot has not been invited to the target channel.
    #[error(
        "The Slack bot is not in `{channel}`. Open `{channel}` in Slack and run `/invite` to add your bot, then try again."
    )]
    NotInChannel {
        /// Channel ID or name.
        channel: String,
    },
    /// Slack returned HTTP 429 with Retry-After.
    #[error(
        "Slack rate-limited requests for {retry_after_secs}s. Noyce will pause Slack notifications until the cooldown ends."
    )]
    RateLimited {
        /// Seconds to wait from Slack's `Retry-After` header.
        retry_after_secs: u64,
    },
    /// Incoming webhook URL failed validation.
    #[error(
        "Invalid Slack webhook URL. It must start with `https://hooks.slack.com/services/`. Create an Incoming Webhook in your Slack app settings and paste the full URL."
    )]
    InvalidWebhookUrl,
    /// Saved credential belongs to the other connection method.
    #[error(
        "The saved Slack credential does not match the chosen connection method. Paste the matching bot token or webhook URL and press Save, or switch back to the method you saved."
    )]
    ModeMismatch,
    /// No target channel configured for bot token mode.
    #[error(
        "No Slack channel selected. Pick a default channel in Settings > Slack before sending notifications."
    )]
    MissingChannel,
    /// Network or transport failure.
    #[error(
        "Could not reach Slack ({detail}). Check your internet connection, proxy, or firewall and try again."
    )]
    Network {
        /// Short transport error description.
        detail: String,
    },
    /// Unexpected Slack API error code.
    #[error(
        "Slack returned error `{code}`. Check your Slack app permissions and workspace settings, then try again."
    )]
    ApiError {
        /// Slack error code string.
        code: String,
    },
}

impl SlackError {
    /// Machine-readable error code for the UI.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::InvalidToken => "invalid_token",
            Self::MissingScope { .. } => "missing_scope",
            Self::ChannelNotFound { .. } => "channel_not_found",
            Self::NotInChannel { .. } => "not_in_channel",
            Self::RateLimited { .. } => "rate_limited",
            Self::InvalidWebhookUrl => "invalid_webhook_url",
            Self::ModeMismatch => "mode_mismatch",
            Self::MissingChannel => "missing_channel",
            Self::Network { .. } => "network_error",
            Self::ApiError { .. } => "slack_api_error",
        }
    }
}

/// Reason a notification was skipped before hitting Slack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlackSkipReason {
    /// Identical `(project, agent, event)` was already sent within the dedupe window.
    Deduplicated,
    /// Global 429 `Retry-After` cooldown is still active.
    RateLimitCooldown,
}

/// Formats a strictly metadata-only Slack message.
///
/// Never includes chat content, prompts, or file contents; sanitizes any
/// summary text and caps length so messages stay short and scannable.
#[must_use]
pub fn format_event_message(event: &SlackEvent) -> String {
    let project = escape_mrkdwn(&sanitize_field(&event.project_name, 60));
    let agent = escape_mrkdwn(&sanitize_field(&event.agent_name, 40));
    let mut parts = vec![format!(
        "[Noyce] {project} - {agent} {}",
        event.kind.label()
    )];
    if let Some(summary) = event.summary.as_deref() {
        let clean = escape_mrkdwn(&sanitize_field(summary, 140));
        if !clean.is_empty() {
            parts.push(clean);
        }
    }
    if let Some(link) = event.link_url.as_deref() {
        let trimmed = link.trim();
        if trimmed.starts_with("https://") || trimmed.starts_with("http://") {
            let safe = trimmed.replace(['<', '>', '|', ' '], "");
            parts.push(format!("<{safe}|Open link>"));
        }
    }
    parts.join(" | ")
}

/// Escapes the characters Slack treats as markup so a name such as `<!channel>`
/// cannot ping a channel.
fn escape_mrkdwn(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn sanitize_field(raw: &str, max_chars: usize) -> String {
    let single_line: String = raw
        .chars()
        .map(|c| {
            if c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let trimmed = single_line.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_owned()
    } else {
        let mut out: String = trimmed.chars().take(max_chars.saturating_sub(3)).collect();
        out.push_str("...");
        out
    }
}

/// Resolves the target channel for a project, preferring per-project overrides.
#[must_use]
pub fn resolve_channel<'a>(
    settings: &'a SlackSettings,
    project_key: Option<&str>,
) -> Option<&'a SlackChannelRef> {
    if let Some(key) = project_key
        && let Some(override_ch) = settings.project_channels.get(key)
    {
        return Some(override_ch);
    }
    settings.default_channel.as_ref()
}

/// Validates an incoming webhook URL. Allows `http://127.0.0.1` only when
/// `allow_loopback` is enabled (used in tests).
#[must_use]
pub fn is_valid_webhook_url(url: &str, allow_loopback: bool) -> bool {
    let trimmed = url.trim();
    if trimmed.starts_with("https://hooks.slack.com/services/") {
        return trimmed.len() > "https://hooks.slack.com/services/".len();
    }
    if allow_loopback && trimmed.starts_with("http://127.0.0.1:") {
        return true;
    }
    false
}

/// In-memory deduplicator and 429 `Retry-After` backoff tracker.
#[derive(Debug)]
pub struct SlackRateLimiter {
    dedupe_window: Duration,
    last_sent: HashMap<(String, String, SlackEventKind), Instant>,
    retry_until: Option<Instant>,
}

impl SlackRateLimiter {
    /// Creates a new rate limiter with the given dedupe window.
    #[must_use]
    pub fn new(dedupe_window: Duration) -> Self {
        Self {
            dedupe_window,
            last_sent: HashMap::new(),
            retry_until: None,
        }
    }

    /// Checks whether an event is allowed to send at `now`.
    ///
    /// # Errors
    /// Returns [`SlackSkipReason`] when throttled by cooldown or deduplication.
    pub fn check(
        &self,
        project: &str,
        agent: &str,
        kind: SlackEventKind,
        now: Instant,
    ) -> Result<(), SlackSkipReason> {
        if let Some(until) = self.retry_until
            && now < until
        {
            return Err(SlackSkipReason::RateLimitCooldown);
        }
        if kind == SlackEventKind::TestMessage {
            return Ok(());
        }
        let key = (project.to_owned(), agent.to_owned(), kind);
        if let Some(&prev) = self.last_sent.get(&key)
            && now.saturating_duration_since(prev) < self.dedupe_window
        {
            return Err(SlackSkipReason::Deduplicated);
        }
        Ok(())
    }

    /// Atomically checks and reserves an event so concurrent dispatches of the
    /// same event cannot both pass. Also prunes entries older than the window.
    ///
    /// # Errors
    /// Returns [`SlackSkipReason`] when throttled by cooldown or deduplication.
    pub fn reserve(
        &mut self,
        project: &str,
        agent: &str,
        kind: SlackEventKind,
        now: Instant,
    ) -> Result<(), SlackSkipReason> {
        let window = self.dedupe_window;
        self.last_sent
            .retain(|_, prev| now.saturating_duration_since(*prev) < window);
        self.check(project, agent, kind, now)?;
        self.record_sent(project, agent, kind, now);
        Ok(())
    }

    /// Rolls back a reservation after a failed delivery so a retry is not suppressed.
    pub fn release(&mut self, project: &str, agent: &str, kind: SlackEventKind) {
        self.last_sent
            .remove(&(project.to_owned(), agent.to_owned(), kind));
    }

    /// Records a successfully sent event.
    pub fn record_sent(&mut self, project: &str, agent: &str, kind: SlackEventKind, now: Instant) {
        if kind != SlackEventKind::TestMessage {
            self.last_sent
                .insert((project.to_owned(), agent.to_owned(), kind), now);
        }
    }

    /// Records a Slack 429 `Retry-After` cooldown.
    pub fn record_rate_limit(&mut self, retry_after_secs: u64, now: Instant) {
        let wait = Duration::from_secs(retry_after_secs.max(1));
        self.retry_until = Some(now + wait);
    }
}

/// HTTP client for Slack Web API and incoming webhooks.
#[derive(Debug, Clone)]
pub struct SlackClient {
    http: Client,
    api_base: String,
    allow_loopback_webhook: bool,
}

impl Default for SlackClient {
    fn default() -> Self {
        Self::new(DEFAULT_SLACK_API_BASE.to_owned(), false)
    }
}

impl SlackClient {
    /// Creates a Slack client pointing at `api_base`.
    #[must_use]
    pub fn new(api_base: String, allow_loopback_webhook: bool) -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self {
            http,
            api_base: api_base.trim_end_matches('/').to_owned(),
            allow_loopback_webhook,
        }
    }

    /// Tests a bot token (`auth.test`) or validates a webhook URL.
    ///
    /// # Errors
    /// Returns [`SlackError`] with plain-English recovery guidance.
    pub async fn test_connection(
        &self,
        mode: SlackMode,
        secret: &str,
    ) -> Result<SlackConnectionInfo, SlackError> {
        let secret = secret.trim();
        match mode {
            SlackMode::Webhook => {
                if !is_valid_webhook_url(secret, self.allow_loopback_webhook) {
                    return Err(SlackError::InvalidWebhookUrl);
                }
                // A webhook cannot be checked without posting, so only the format is verified.
                Ok(SlackConnectionInfo {
                    workspace_name: None,
                    bot_user: None,
                })
            }
            SlackMode::BotToken => {
                if !secret.starts_with("xoxb-") {
                    return Err(SlackError::InvalidToken);
                }
                let url = format!("{}/auth.test", self.api_base);
                let resp = self
                    .http
                    .post(&url)
                    .bearer_auth(secret)
                    .send()
                    .await
                    .map_err(network_error)?;
                check_rate_limit(&resp)?;
                let body: SlackAuthTestResponse = resp.json().await.map_err(network_error)?;
                if !body.ok {
                    return Err(map_slack_error(
                        body.error.as_deref().unwrap_or("unknown_error"),
                        body.needed.as_deref(),
                        None,
                    ));
                }
                Ok(SlackConnectionInfo {
                    workspace_name: body.team,
                    bot_user: body.user,
                })
            }
        }
    }

    /// Lists public and private channels visible to the bot.
    ///
    /// # Errors
    /// Returns [`SlackError`] if the token is invalid, missing `channels:read`, or Slack is unreachable.
    pub async fn list_channels(&self, token: &str) -> Result<SlackChannelList, SlackError> {
        let token = token.trim();
        if !token.starts_with("xoxb-") {
            return Err(SlackError::InvalidToken);
        }
        match self
            .fetch_channels(token, "public_channel,private_channel")
            .await
        {
            Err(SlackError::MissingScope { needed }) if needed.contains("groups:read") => {
                let channels = self.fetch_channels(token, "public_channel").await?;
                Ok(SlackChannelList {
                    channels,
                    note: Some(PRIVATE_CHANNELS_NOTE.to_owned()),
                })
            }
            other => other.map(|channels| SlackChannelList {
                channels,
                note: None,
            }),
        }
    }

    async fn fetch_channels(
        &self,
        token: &str,
        types: &str,
    ) -> Result<Vec<SlackChannel>, SlackError> {
        let mut channels: Vec<SlackChannel> = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_CHANNEL_PAGES {
            let mut url = format!(
                "{}/conversations.list?types={types}&exclude_archived=true&limit=200",
                self.api_base
            );
            if let Some(next) = cursor.as_deref() {
                url.push_str("&cursor=");
                url.push_str(&next.replace('=', "%3D"));
            }
            let resp = self
                .http
                .get(&url)
                .bearer_auth(token)
                .send()
                .await
                .map_err(network_error)?;
            check_rate_limit(&resp)?;
            let body: SlackChannelsResponse = resp.json().await.map_err(network_error)?;
            if !body.ok {
                return Err(map_slack_error(
                    body.error.as_deref().unwrap_or("unknown_error"),
                    body.needed.as_deref(),
                    None,
                ));
            }
            channels.extend(
                body.channels
                    .unwrap_or_default()
                    .into_iter()
                    .map(|c| SlackChannel {
                        id: c.id,
                        name: c.name,
                        is_private: c.is_private.unwrap_or(false),
                        is_member: c.is_member.unwrap_or(false),
                    }),
            );
            cursor = body
                .response_metadata
                .and_then(|m| m.next_cursor)
                .filter(|c| !c.is_empty());
            if cursor.is_none() {
                break;
            }
        }
        channels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(channels)
    }

    /// Posts a message using either a bot token or an incoming webhook.
    ///
    /// # Errors
    /// Returns [`SlackError`] on auth, scope, channel, rate-limit, or network failures.
    pub async fn post_message(
        &self,
        mode: SlackMode,
        secret: &str,
        channel: Option<&SlackChannelRef>,
        text: &str,
    ) -> Result<(), SlackError> {
        let secret = secret.trim();
        match mode {
            SlackMode::Webhook => {
                if !is_valid_webhook_url(secret, self.allow_loopback_webhook) {
                    return Err(SlackError::InvalidWebhookUrl);
                }
                let resp = self
                    .http
                    .post(secret)
                    .json(&serde_json::json!({ "text": text }))
                    .send()
                    .await
                    .map_err(network_error)?;
                check_rate_limit(&resp)?;
                if !resp.status().is_success() {
                    let body = resp.text().await.unwrap_or_default();
                    return Err(map_slack_error(body.trim(), None, None));
                }
                Ok(())
            }
            SlackMode::BotToken => {
                let target = channel.ok_or(SlackError::MissingChannel)?;
                let url = format!("{}/chat.postMessage", self.api_base);
                let resp = self
                    .http
                    .post(&url)
                    .bearer_auth(secret)
                    .json(&serde_json::json!({
                        "channel": target.id,
                        "text": text,
                        "unfurl_links": false,
                        "unfurl_media": false,
                    }))
                    .send()
                    .await
                    .map_err(network_error)?;
                check_rate_limit(&resp)?;
                let body: SlackPostResponse = resp.json().await.map_err(network_error)?;
                if !body.ok {
                    let display = format!("#{}", target.name);
                    return Err(map_slack_error(
                        body.error.as_deref().unwrap_or("unknown_error"),
                        body.needed.as_deref(),
                        Some(&display),
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Coordinates rate-limited, deduplicated Slack notifications.
#[derive(Debug)]
pub struct SlackNotifier {
    client: SlackClient,
    limiter: Mutex<SlackRateLimiter>,
}

impl Default for SlackNotifier {
    fn default() -> Self {
        Self::new(SlackClient::default(), DEFAULT_DEDUPE_WINDOW)
    }
}

impl SlackNotifier {
    /// Creates a notifier with a custom client and dedupe window.
    #[must_use]
    pub fn new(client: SlackClient, dedupe_window: Duration) -> Self {
        Self {
            client,
            limiter: Mutex::new(SlackRateLimiter::new(dedupe_window)),
        }
    }

    /// Sends an event if enabled and not throttled/deduplicated.
    ///
    /// # Errors
    /// Returns [`SlackError`] on delivery failure (caller should fail open).
    pub async fn notify(
        &self,
        settings: &SlackSettings,
        secret: &str,
        event: &SlackEvent,
    ) -> Result<bool, SlackError> {
        if !settings.enabled && event.kind != SlackEventKind::TestMessage {
            return Ok(false);
        }
        if !event.kind.is_enabled(settings) {
            return Ok(false);
        }
        let now = Instant::now();
        {
            let mut limiter = self.limiter.lock().await;
            if limiter
                .reserve(&event.project_name, &event.agent_name, event.kind, now)
                .is_err()
            {
                return Ok(false);
            }
        }
        let channel = resolve_channel(settings, event.project_key.as_deref())
            .filter(|_| {
                event
                    .project_key
                    .as_deref()
                    .is_some_and(|k| settings.project_channels.contains_key(k))
            })
            .or_else(|| resolve_channel(settings, Some(event.project_name.as_str())));
        let text = format_event_message(event);
        match self
            .client
            .post_message(settings.mode, secret, channel, &text)
            .await
        {
            Ok(()) => Ok(true),
            Err(err) => {
                let mut limiter = self.limiter.lock().await;
                limiter.release(&event.project_name, &event.agent_name, event.kind);
                if let SlackError::RateLimited { retry_after_secs } = &err {
                    limiter.record_rate_limit(*retry_after_secs, now);
                }
                Err(err)
            }
        }
    }
}

/// Splits a repository path into a display name (the folder name) and the
/// project key used for per-project channel overrides (the full path).
#[must_use]
pub fn project_from_repo(repo: &str) -> (String, Option<String>) {
    let trimmed = repo.trim().trim_end_matches(['/', '\\']);
    let name = trimmed
        .rsplit(['/', '\\'])
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or("Noyce");
    (
        name.to_owned(),
        (!trimmed.is_empty()).then(|| trimmed.to_owned()),
    )
}

/// Looks up the project (name, key) and agent for a session or conversation id.
/// Falls back to a generic name when Noyce did not launch the session.
pub(crate) async fn session_project(
    db: &Mutex<noyce_store::Database>,
    id: &str,
) -> (String, Option<String>, Option<String>) {
    let launch = db.lock().await.conversation_launch(id).ok().flatten();
    match launch {
        Some(launch) => {
            let (name, key) = project_from_repo(&launch.repo);
            (name, key, Some(launch.agent))
        }
        None => ("Noyce".to_owned(), None, None),
    }
}

/// Fire-and-forget delivery of a metadata-only event for real agent activity.
///
/// Also hands the event to Discord notifications. For Slack: loads settings and the keychain
/// secret, then sends through a process-wide
/// notifier so dedupe and `Retry-After` cooldowns are shared. Failures are
/// logged without secrets and never affect the caller.
pub(crate) fn dispatch(db: std::sync::Arc<Mutex<noyce_store::Database>>, event: SlackEvent) {
    static NOTIFIER: std::sync::OnceLock<SlackNotifier> = std::sync::OnceLock::new();
    tokio::spawn(async move {
        let (profile_id, settings) = {
            let guard = db.lock().await;
            let ws = event.project_key.as_deref().map(std::path::Path::new);
            let (profile_id, _) = crate::profiles::session_or_workspace_profile(&guard, None, ws);
            let Ok(settings) = guard.get_slack_settings_for_profile(&profile_id) else {
                return;
            };
            (profile_id, settings)
        };
        crate::discord_notify::dispatch_for_profile(db.clone(), profile_id.clone(), event.clone());
        if !settings.enabled || !event.kind.is_enabled(&settings) {
            return;
        }
        let secret = tokio::task::spawn_blocking(move || {
            crate::profiles::load_profile_secret(&profile_id, SLACK_SECRET_KEY)
        })
        .await
        .ok()
        .and_then(Result::ok)
        .flatten();
        let Some(secret) = secret else { return };
        let notifier = NOTIFIER.get_or_init(SlackNotifier::default);
        if let Err(err) = notifier.notify(&settings, &secret, &event).await {
            tracing::warn!(code = err.code(), "slack notification not delivered");
        }
    });
}

/// Maps a transport error to a fixed description. The reqwest error text embeds
/// the request URL, which for incoming webhooks is the secret, so it is never shown.
fn network_error(err: reqwest::Error) -> SlackError {
    let detail = if err.is_timeout() {
        "the request timed out"
    } else if err.is_connect() {
        "the connection failed"
    } else {
        "the request failed"
    };
    SlackError::Network {
        detail: detail.to_owned(),
    }
}

/// Longest cooldown honoured from a `Retry-After` header.
const MAX_RETRY_AFTER_SECS: u64 = 15 * 60;

fn check_rate_limit(resp: &reqwest::Response) -> Result<(), SlackError> {
    if resp.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let retry_after_secs = resp
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(30)
            .min(MAX_RETRY_AFTER_SECS);
        return Err(SlackError::RateLimited { retry_after_secs });
    }
    Ok(())
}

fn map_slack_error(code: &str, needed: Option<&str>, channel: Option<&str>) -> SlackError {
    match code {
        "invalid_auth" | "not_authed" | "token_revoked" | "token_expired" | "account_inactive" => {
            SlackError::InvalidToken
        }
        "missing_scope" => SlackError::MissingScope {
            needed: needed.unwrap_or("chat:write").to_owned(),
        },
        "channel_not_found" | "is_archived" => SlackError::ChannelNotFound {
            channel: channel.unwrap_or("selected channel").to_owned(),
        },
        "not_in_channel" => SlackError::NotInChannel {
            channel: channel.unwrap_or("selected channel").to_owned(),
        },
        "no_service" | "invalid_token" | "action_prohibited" => SlackError::InvalidWebhookUrl,
        other => SlackError::ApiError {
            code: other.to_owned(),
        },
    }
}

#[derive(Debug, Deserialize)]
struct SlackAuthTestResponse {
    ok: bool,
    team: Option<String>,
    user: Option<String>,
    error: Option<String>,
    needed: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SlackChannelsResponse {
    ok: bool,
    channels: Option<Vec<SlackChannelWire>>,
    response_metadata: Option<SlackResponseMetadata>,
    error: Option<String>,
    needed: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SlackResponseMetadata {
    next_cursor: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SlackChannelWire {
    id: String,
    name: String,
    is_private: Option<bool>,
    is_member: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct SlackPostResponse {
    ok: bool,
    error: Option<String>,
    needed: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    async fn start_mock_slack(app: Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn test_connection_and_channel_list_with_mocked_http() {
        let app = Router::new()
            .route(
                "/auth.test",
                post(|| async {
                    Json(serde_json::json!({
                        "ok": true,
                        "team": "Acme Eng",
                        "user": "noyce-bot"
                    }))
                }),
            )
            .route(
                "/conversations.list",
                get(|| async {
                    Json(serde_json::json!({
                        "ok": true,
                        "channels": [
                            {"id": "C2", "name": "general", "is_private": false, "is_member": true},
                            {"id": "C1", "name": "alerts", "is_private": true, "is_member": false}
                        ]
                    }))
                }),
            );
        let base = start_mock_slack(app).await;
        let client = SlackClient::new(base, true);

        let info = client
            .test_connection(SlackMode::BotToken, "xoxb-valid-token")
            .await
            .expect("auth.test");
        assert_eq!(info.workspace_name.as_deref(), Some("Acme Eng"));
        assert_eq!(info.bot_user.as_deref(), Some("noyce-bot"));

        let channels = client
            .list_channels("xoxb-valid-token")
            .await
            .expect("list")
            .channels;
        assert_eq!(channels.len(), 2);
        assert_eq!(channels[0].name, "alerts");
        assert_eq!(channels[1].name, "general");
    }

    #[tokio::test]
    async fn maps_slack_errors_with_recovery_guidance() {
        let app = Router::new()
            .route(
                "/auth.test",
                post(|| async { Json(serde_json::json!({"ok": false, "error": "invalid_auth"})) }),
            )
            .route(
                "/conversations.list",
                get(|| async {
                    Json(serde_json::json!({
                        "ok": false,
                        "error": "missing_scope",
                        "needed": "channels:read"
                    }))
                }),
            )
            .route(
                "/chat.postMessage",
                post(|| async {
                    Json(serde_json::json!({"ok": false, "error": "not_in_channel"}))
                }),
            );
        let base = start_mock_slack(app).await;
        let client = SlackClient::new(base, true);

        let err = client
            .test_connection(SlackMode::BotToken, "xoxb-bad")
            .await
            .expect_err("invalid");
        assert_eq!(err, SlackError::InvalidToken);

        let scope_err = client.list_channels("xoxb-ok").await.expect_err("scope");
        assert_eq!(
            scope_err,
            SlackError::MissingScope {
                needed: "channels:read".to_owned()
            }
        );
        assert!(scope_err.to_string().contains("channels:read"));

        let ch = SlackChannelRef {
            id: "C99".to_owned(),
            name: "deploys".to_owned(),
        };
        let invite_err = client
            .post_message(SlackMode::BotToken, "xoxb-ok", Some(&ch), "hi")
            .await
            .expect_err("not_in_channel");
        assert!(invite_err.to_string().contains("/invite"));
    }

    #[tokio::test]
    async fn honours_429_retry_after_and_deduplicates_flapping_agent() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_clone = Arc::clone(&calls);
        let app = Router::new().route(
            "/chat.postMessage",
            post(move || {
                let c = Arc::clone(&calls_clone);
                async move {
                    let n = c.fetch_add(1, Ordering::SeqCst);
                    if n == 0 {
                        (StatusCode::OK, Json(serde_json::json!({"ok": true}))).into_response()
                    } else {
                        (
                            StatusCode::TOO_MANY_REQUESTS,
                            [("Retry-After", "12")],
                            "rate limited",
                        )
                            .into_response()
                    }
                }
            }),
        );
        let base = start_mock_slack(app).await;
        let notifier = SlackNotifier::new(SlackClient::new(base, true), Duration::from_secs(60));
        let settings = SlackSettings {
            enabled: true,
            mode: SlackMode::BotToken,
            default_channel: Some(SlackChannelRef {
                id: "C1".to_owned(),
                name: "alerts".to_owned(),
            }),
            ..SlackSettings::default()
        };
        let ev = SlackEvent {
            kind: SlackEventKind::AgentErrored,
            project_name: "noyce".to_owned(),
            project_key: None,
            agent_name: "Codex".to_owned(),
            summary: Some("Build failed".to_owned()),
            link_url: None,
        };

        assert!(
            notifier
                .notify(&settings, "xoxb-ok", &ev)
                .await
                .expect("first")
        );
        // Same event within dedupe window is skipped without hitting Slack.
        assert!(
            !notifier
                .notify(&settings, "xoxb-ok", &ev)
                .await
                .expect("deduped")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Different event hits mock 429 with Retry-After: 12.
        let ev2 = SlackEvent {
            kind: SlackEventKind::AgentFinished,
            ..ev.clone()
        };
        let err = notifier
            .notify(&settings, "xoxb-ok", &ev2)
            .await
            .expect_err("429");
        assert_eq!(
            err,
            SlackError::RateLimited {
                retry_after_secs: 12
            }
        );

        // Subsequent event during Retry-After cooldown is skipped without HTTP call.
        let ev3 = SlackEvent {
            kind: SlackEventKind::PrOpened,
            ..ev
        };
        assert!(
            !notifier
                .notify(&settings, "xoxb-ok", &ev3)
                .await
                .expect("cooldown")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn formats_short_metadata_only_messages() {
        let msg = format_event_message(&SlackEvent {
            kind: SlackEventKind::PrOpened,
            project_name: "noyce".to_owned(),
            project_key: None,
            agent_name: "Claude Code".to_owned(),
            summary: Some("PR #520 ready for review".to_owned()),
            link_url: Some("https://github.com/org/repo/pull/520".to_owned()),
        });
        assert_eq!(
            msg,
            "[Noyce] noyce - Claude Code opened a PR | PR #520 ready for review | <https://github.com/org/repo/pull/520|Open link>"
        );
    }

    #[tokio::test]
    async fn network_errors_never_leak_the_webhook_url() {
        let client = SlackClient::new("http://127.0.0.1:1".to_owned(), true);
        let secret = "http://127.0.0.1:1/services/T000/B000/topsecretvalue";
        let err = client
            .post_message(SlackMode::Webhook, secret, None, "hi")
            .await
            .expect_err("nothing listens on port 1");
        let text = err.to_string();
        assert!(matches!(err, SlackError::Network { .. }));
        assert!(!text.contains("topsecretvalue"), "leaked: {text}");
        assert!(!text.contains("127.0.0.1"), "leaked: {text}");
    }

    #[tokio::test]
    async fn channel_list_falls_back_to_public_when_groups_read_is_missing() {
        let app = Router::new().route(
            "/conversations.list",
            get(
                |axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
                    if q.unwrap_or_default().contains("private_channel") {
                        Json(serde_json::json!({
                            "ok": false, "error": "missing_scope", "needed": "groups:read"
                        }))
                    } else {
                        Json(serde_json::json!({"ok": true, "channels": [
                            {"id": "C1", "name": "general", "is_private": false}]}))
                    }
                },
            ),
        );
        let base = start_mock_slack(app).await;
        let list = SlackClient::new(base, true)
            .list_channels("xoxb-token")
            .await
            .expect("public channels still listed");
        assert_eq!(list.channels.len(), 1);
        let note = list.note.expect("note about private channels");
        assert!(note.contains("groups:read"), "{note}");
    }

    #[tokio::test]
    async fn channel_list_has_no_note_when_the_token_can_read_everything() {
        let app = Router::new().route(
            "/conversations.list",
            get(|| async { Json(serde_json::json!({"ok": true, "channels": []})) }),
        );
        let base = start_mock_slack(app).await;
        let list = SlackClient::new(base, true)
            .list_channels("xoxb-token")
            .await
            .expect("list");
        assert!(list.note.is_none());
    }

    #[tokio::test]
    async fn channel_list_follows_cursor_pages() {
        let app = Router::new().route(
            "/conversations.list",
            get(
                |axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
                    if q.unwrap_or_default().contains("cursor=page2") {
                        Json(serde_json::json!({"ok": true, "channels": [
                        {"id": "C2", "name": "zeta"}], "response_metadata": {"next_cursor": ""}}))
                    } else {
                        Json(serde_json::json!({"ok": true, "channels": [
                        {"id": "C1", "name": "alpha"}],
                        "response_metadata": {"next_cursor": "page2"}}))
                    }
                },
            ),
        );
        let base = start_mock_slack(app).await;
        let channels = SlackClient::new(base, true)
            .list_channels("xoxb-token")
            .await
            .expect("list")
            .channels;
        let names: Vec<_> = channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["alpha", "zeta"]);
    }

    #[test]
    fn reservation_blocks_concurrent_duplicates_and_rolls_back() {
        let mut limiter = SlackRateLimiter::new(Duration::from_secs(60));
        let now = Instant::now();
        let kind = SlackEventKind::AgentFinished;
        assert!(limiter.reserve("p", "a", kind, now).is_ok());
        assert_eq!(
            limiter.reserve("p", "a", kind, now),
            Err(SlackSkipReason::Deduplicated)
        );
        // Another project is not suppressed by the first one.
        assert!(limiter.reserve("q", "a", kind, now).is_ok());
        limiter.release("p", "a", kind);
        assert!(limiter.reserve("p", "a", kind, now).is_ok());
        // Entries past the window are pruned.
        let later = now + Duration::from_secs(61);
        assert!(limiter.reserve("r", "a", kind, later).is_ok());
        assert_eq!(limiter.last_sent.len(), 1);
    }

    #[test]
    fn markup_in_names_is_escaped_and_projects_are_named() {
        let msg = format_event_message(&SlackEvent {
            kind: SlackEventKind::AgentFinished,
            project_name: "<!channel> & co".to_owned(),
            project_key: None,
            agent_name: "Codex".to_owned(),
            summary: None,
            link_url: None,
        });
        assert!(!msg.contains("<!channel>"));
        assert!(msg.contains("&lt;!channel&gt; &amp; co"));
        assert_eq!(
            project_from_repo("C:\\work\\my-app\\"),
            ("my-app".to_owned(), Some("C:\\work\\my-app".to_owned()))
        );
        assert_eq!(
            project_from_repo("/home/u/proj"),
            ("proj".to_owned(), Some("/home/u/proj".to_owned()))
        );
    }

    #[test]
    fn overrides_match_by_project_path_or_folder_name() {
        let mut settings = SlackSettings::default();
        let default = SlackChannelRef {
            id: "C0".into(),
            name: "all".into(),
        };
        let team = SlackChannelRef {
            id: "C1".into(),
            name: "team".into(),
        };
        settings.default_channel = Some(default.clone());
        settings.project_channels.insert("app".into(), team.clone());
        assert_eq!(resolve_channel(&settings, Some("app")), Some(&team));
        assert_eq!(resolve_channel(&settings, Some("/other")), Some(&default));
    }
}
