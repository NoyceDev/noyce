//! Jira Cloud integration (Plan item 11, ADR 0067).
//!
//! Stores the API token exclusively via `noyce_platform::write_private_file`
//! (never in SQLite prefs, never logged, never returned over HTTP).

use crate::forge::ForgeAuth as _;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Json},
};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fmt;
use std::path::Path as StdPath;
use std::time::Duration;
use tokio::sync::Mutex;

use crate::api::{AppState, validate_auth};

const CONFIG_PREF_KEY: &str = "jira_config";
const SESSION_LINKS_PREF_KEY: &str = "jira_session_links";
const CREDENTIALS_FILE: &str = "jira-credentials.json";
const HTTP_TIMEOUT_SECS: u64 = 15;

/// Per-project automatic transition IDs for PR lifecycle events.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraProjectTransitions {
    /// Transition ID to apply when a PR is opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_pr_open: Option<String>,
    /// Transition ID to apply when a worktree/PR is merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_pr_merge: Option<String>,
}

/// Non-secret Jira Cloud configuration persisted in SQLite prefs.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraConfig {
    /// Jira Cloud site base URL (e.g. `https://acme.atlassian.net`).
    #[serde(default)]
    pub site_url: String,
    /// Atlassian account email.
    #[serde(default)]
    pub email: String,
    /// Per-project transition IDs keyed by uppercase project key (e.g. `ENG`).
    #[serde(default)]
    pub project_transitions: BTreeMap<String, JiraProjectTransitions>,
}

/// Public view of Jira configuration returned over HTTP (never includes the token).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraConfigPublic {
    /// Jira Cloud site base URL.
    pub site_url: String,
    /// Atlassian account email.
    pub email: String,
    /// Whether an API token is currently saved in the private credential file.
    pub has_token: bool,
    /// Per-project transition rules.
    pub project_transitions: BTreeMap<String, JiraProjectTransitions>,
}

/// Secret Jira API token persisted only via `write_private_file`.
#[derive(Clone, Serialize, Deserialize)]
struct JiraSecret {
    api_token: String,
}

impl fmt::Debug for JiraSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JiraSecret")
            .field("api_token", &"<REDACTED>")
            .finish()
    }
}

/// Normalized Jira issue returned to the UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraIssue {
    /// Issue key, e.g. `ENG-42`.
    pub key: String,
    /// Issue summary / title.
    pub summary: String,
    /// Description as Markdown, from Jira ADF or text.
    pub description: String,
    /// Current workflow status name.
    pub status: String,
    /// Project key, e.g. `ENG`.
    pub project_key: String,
    /// Direct browser URL to the issue.
    pub url: String,
    /// Issue type name (e.g. `Bug`, `Task`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue_type: Option<String>,
    /// Assignee display name, if assigned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    /// Priority name (e.g. `High`), if the issue has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// Last update time as Jira reports it (ISO 8601), if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<String>,
    /// Labels on the issue.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
}

/// Available workflow transition for a Jira issue.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraTransition {
    /// Transition ID passed to Jira's transitions endpoint.
    pub id: String,
    /// Human-readable transition name.
    pub name: String,
    /// Target status name, if present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_status: Option<String>,
}

/// An issue type a project accepts for a new issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JiraIssueType {
    /// Issue type ID.
    pub id: String,
    /// Issue type name, such as `Task` or `Bug`.
    pub name: String,
    /// Whether it is a sub-task type, which needs a parent issue.
    pub subtask: bool,
}

/// Jira issue linked to a Noyce session or conversation.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraSessionLink {
    /// Issue key, e.g. `ENG-42`.
    pub key: String,
    /// Issue summary.
    pub summary: String,
    /// Last known workflow status name.
    pub status: String,
    /// Direct browser URL to the issue.
    pub url: String,
    /// Project key, e.g. `ENG`.
    pub project_key: String,
    /// Linked pull request URL, if one has been opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
}

/// Identity returned by Jira `/rest/api/3/myself`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JiraMyself {
    /// Atlassian account ID.
    pub account_id: String,
    /// Display name.
    pub display_name: String,
    /// Email address, if returned by Jira.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub email_address: Option<String>,
}

/// Structured Jira error with plain-English what/why/recovery copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JiraError {
    /// Machine-readable error code.
    pub code: &'static str,
    /// HTTP status code for local API responses.
    pub status: StatusCode,
    /// User-facing plain-English message (what went wrong, why, how to recover).
    pub message: String,
}

impl JiraError {
    fn bad_token() -> Self {
        Self {
            code: "jira_bad_token",
            status: StatusCode::UNAUTHORIZED,
            message: "Jira rejected your email or API token. The token may be expired, revoked, or copied with extra spaces. Generate a new API token in Atlassian Account Settings and update it in Settings > Jira.".to_owned(),
        }
    }

    fn no_permission() -> Self {
        Self {
            code: "jira_no_permission",
            status: StatusCode::FORBIDDEN,
            message: "Jira denied permission for this action. Your account does not have access to this project or issue. Ask a Jira administrator to grant access, or connect an account with the required permissions.".to_owned(),
        }
    }

    fn not_found() -> Self {
        Self {
            code: "jira_not_found",
            status: StatusCode::NOT_FOUND,
            message: "Jira could not find the requested site or issue. Check that the site URL and issue key are spelled correctly and that the issue has not been deleted.".to_owned(),
        }
    }

    fn transition_not_allowed(detail: &str) -> Self {
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(" ({detail})")
        };
        Self {
            code: "jira_transition_not_allowed",
            status: StatusCode::BAD_REQUEST,
            message: format!(
                "Jira did not allow this transition{suffix}. The issue's current workflow status cannot move to the selected transition. Pick a valid transition for this project in Settings > Jira or transition the issue manually in Jira."
            ),
        }
    }

    fn invalid_request(detail: &str) -> Self {
        Self {
            code: "jira_invalid_request",
            status: StatusCode::BAD_REQUEST,
            message: format!(
                "Jira rejected the request ({detail}). Check your site URL, JQL filter, or input and try again."
            ),
        }
    }

    /// Names the host and a short reason. The reqwest text itself is dropped: it repeats the
    /// full request URL and client wording that mean nothing to the person reading it.
    fn transport(err: &reqwest::Error) -> Self {
        let host = err
            .url()
            .and_then(reqwest::Url::host_str)
            .unwrap_or("the site");
        let reason = if err.is_timeout() {
            "the request timed out"
        } else if err.is_connect() {
            "the connection failed"
        } else {
            "the request failed"
        };
        Self::site_unreachable(&format!("{host}: {reason}"))
    }

    fn site_unreachable(detail: &str) -> Self {
        Self {
            code: "jira_site_unreachable",
            status: StatusCode::BAD_GATEWAY,
            message: format!(
                "Could not reach the Jira site ({detail}). Check your internet connection and verify the site URL (for example, https://your-team.atlassian.net) in Settings > Jira."
            ),
        }
    }

    fn site_changed_needs_token(saved: &str, requested: &str) -> Self {
        Self {
            code: "jira_token_required",
            status: StatusCode::BAD_REQUEST,
            message: format!(
                "The Jira site changed from {saved} to {requested}, so the saved API token was not kept. A token only goes to the site it was saved for. Paste an API token for the new site in Settings > Jira, then save."
            ),
        }
    }

    fn not_configured() -> Self {
        Self {
            code: "jira_not_configured",
            status: StatusCode::BAD_REQUEST,
            message: "Jira is not connected yet. Open Settings > Jira, enter your site URL, email, and API token, then save your connection.".to_owned(),
        }
    }

    fn not_configured_for(profile_id: &str, profile_name: &str) -> Self {
        if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
            Self::not_configured()
        } else {
            Self {
                code: "jira_not_configured",
                status: StatusCode::BAD_REQUEST,
                message: noyce_core::profiles::fail_closed_error("Jira", profile_name),
            }
        }
    }

    fn storage(detail: &str) -> Self {
        Self {
            code: "jira_storage_error",
            status: StatusCode::INTERNAL_SERVER_ERROR,
            message: format!(
                "Could not save or read Jira settings ({detail}). Check that Noyce's data folder is writable and try again."
            ),
        }
    }

    fn into_response(self) -> axum::response::Response {
        (
            self.status,
            Json(json!({
                "error": self.message,
                "code": self.code,
            })),
        )
            .into_response()
    }
}

/// Validates and normalizes a Jira Cloud site URL.
pub fn normalize_site_url(raw: &str) -> Result<String, JiraError> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(JiraError::invalid_request("site URL is empty"));
    }
    let lower = trimmed.to_ascii_lowercase();
    let is_https = lower.starts_with("https://");
    let is_http = lower.starts_with("http://");
    if !is_https && !is_http {
        return Err(JiraError::invalid_request(
            "site URL must start with https:// (for example, https://your-team.atlassian.net)",
        ));
    }
    let host_part = trimmed
        .split_once("://")
        .map_or("", |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host_part.is_empty() || host_part.contains(char::is_whitespace) || host_part.contains('@') {
        return Err(JiraError::invalid_request("site URL has an invalid host"));
    }
    if is_http {
        let host = host_part
            .rsplit_once(':')
            .map_or(host_part, |(h, _)| h)
            .to_ascii_lowercase();
        if host != "localhost" && host != "127.0.0.1" {
            return Err(JiraError::invalid_request(
                "plain http:// is only allowed for localhost; use https:// (for example, https://your-team.atlassian.net)",
            ));
        }
    }
    Ok(trimmed.to_owned())
}

/// Derives a clean git branch name from a Jira issue key (e.g. `ENG-42` -> `eng-42`).
#[must_use]
pub fn branch_name_for_issue(key: &str) -> String {
    let mut out = String::new();
    let mut prev_dash = false;
    for ch in key.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_owned();
    if trimmed.is_empty() {
        "jira-issue".to_owned()
    } else {
        trimmed
    }
}

/// Rebuilds a client-supplied session link so the stored URL always points at the configured site.
fn trusted_link(site_url: &str, mut link: JiraSessionLink) -> JiraSessionLink {
    link.url = format!("{}/browse/{}", site_url.trim_end_matches('/'), link.key);
    link.pr_url = None;
    if link.project_key.trim().is_empty() {
        link.project_key = link.key.split('-').next().unwrap_or_default().to_owned();
    }
    link
}

/// Whether a connection test must refuse to reuse the saved token for a different site.
fn test_needs_fresh_token(saved_site: &str, requested_site: &str, has_new_token: bool) -> bool {
    let norm = |s: &str| s.trim().trim_end_matches('/').to_ascii_lowercase();
    !has_new_token && !saved_site.trim().is_empty() && norm(saved_site) != norm(requested_site)
}

/// Refuses to save a different site with the saved token, so the token is never paired with,
/// and later sent to, an address it was not created for.
fn check_site_change(
    saved_site: &str,
    requested_site: &str,
    has_new_token: bool,
    has_saved_token: bool,
) -> Result<(), JiraError> {
    if has_saved_token && test_needs_fresh_token(saved_site, requested_site, has_new_token) {
        return Err(JiraError::site_changed_needs_token(
            saved_site,
            requested_site,
        ));
    }
    Ok(())
}

/// Removes a session's Jira link (called when the session is deleted).
pub(crate) fn forget_session_link(db: &Database, session_id: &str) {
    let profile_id = db
        .resolved_conversation_profile_id(session_id)
        .unwrap_or_else(|_| noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned());
    if let Ok(mut links) = load_session_links_for_profile(db, &profile_id)
        && links.remove(session_id).is_some()
    {
        let _ = save_session_links_for_profile(db, &profile_id, &links);
    }
    if profile_id != noyce_core::profiles::DEFAULT_PROFILE_ID
        && let Ok(mut links) =
            load_session_links_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID)
        && links.remove(session_id).is_some()
    {
        let _ =
            save_session_links_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID, &links);
    }
}

/// Removes every session's Jira link for `profile_id` (called when Jira is disconnected).
fn forget_all_session_links_for_profile(db: &Database, profile_id: &str) {
    let _ = save_session_links_for_profile(db, profile_id, &BTreeMap::new());
}

/// Removes every session's Jira link in the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn forget_all_session_links(db: &Database) {
    forget_all_session_links_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID);
}

/// Builds the initial agent prompt from a Jira issue's key, summary, and description.
#[must_use]
pub fn initial_prompt_for_issue(issue: &JiraIssue) -> String {
    let desc = issue.description.trim();
    if desc.is_empty() {
        format!("{}: {}", issue.key, issue.summary.trim())
    } else {
        format!("{}: {}\n\n{}", issue.key, issue.summary.trim(), desc)
    }
}

/// Extracts plain text from a Jira Cloud Atlassian Document Format (ADF) node or string.
#[must_use]
pub fn extract_adf_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            if let Some(Value::String(text)) = map.get("text") {
                return text.clone();
            }
            if let Some(Value::Array(content)) = map.get("content") {
                let node_type = map.get("type").and_then(Value::as_str).unwrap_or("");
                let joiner = match node_type {
                    "doc" | "bulletList" | "orderedList" | "blockquote" => "\n",
                    _ => "",
                };
                let parts: Vec<String> = content
                    .iter()
                    .map(extract_adf_text)
                    .filter(|s| !s.is_empty())
                    .collect();
                return parts.join(joiner);
            }
            String::new()
        }
        Value::Array(items) => items
            .iter()
            .map(extract_adf_text)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Wraps plain text into a minimal Jira Cloud ADF comment payload.
#[must_use]
pub fn build_adf_comment(text: &str) -> Value {
    let paragraphs: Vec<Value> = text
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            json!({
                "type": "paragraph",
                "content": [{ "type": "text", "text": line }]
            })
        })
        .collect();
    let content = if paragraphs.is_empty() {
        vec![json!({
            "type": "paragraph",
            "content": [{ "type": "text", "text": text }]
        })]
    } else {
        paragraphs
    };
    json!({
        "body": {
            "type": "doc",
            "version": 1,
            "content": content
        }
    })
}

fn read_secret_at(path: &StdPath) -> Result<Option<String>, JiraError> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let parsed: JiraSecret = serde_json::from_slice(&bytes)
                .map_err(|_| JiraError::storage("saved Jira credentials file is unreadable"))?;
            let token = parsed.api_token.trim().to_owned();
            if token.is_empty() {
                Ok(None)
            } else {
                Ok(Some(token))
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(JiraError::storage(&err.to_string())),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn write_secret_at(path: &StdPath, token: &str) -> Result<(), JiraError> {
    let payload = JiraSecret {
        api_token: token.trim().to_owned(),
    };
    let bytes = serde_json::to_vec(&payload).map_err(|err| JiraError::storage(&err.to_string()))?;
    noyce_platform::write_private_file(path, &bytes)
        .map_err(|err| JiraError::storage(&err.to_string()))
}

fn read_secret_for_profile(profile_id: &str) -> Result<Option<String>, JiraError> {
    let Some(path) =
        crate::profiles::resolve_profile_secret_file_for_read(profile_id, CREDENTIALS_FILE)
    else {
        return Ok(None);
    };
    read_secret_at(&path)
}

fn write_secret_for_profile(profile_id: &str, token: &str) -> Result<(), JiraError> {
    let payload = JiraSecret {
        api_token: token.trim().to_owned(),
    };
    let bytes = serde_json::to_vec(&payload).map_err(|err| JiraError::storage(&err.to_string()))?;
    crate::profiles::write_profile_secret_file(profile_id, CREDENTIALS_FILE, &bytes)
        .map_err(|err| JiraError::storage(&err))
}

fn remove_secret_for_profile(profile_id: &str) -> Result<(), JiraError> {
    crate::profiles::remove_profile_secret_file(profile_id, CREDENTIALS_FILE)
        .map_err(|err| JiraError::storage(&err))
}

/// True when the profile has a Jira site and API token saved (not a sign-in). Never returns the token.
pub(crate) fn token_saved(db: &Database, profile_id: &str) -> bool {
    load_config_for_profile(db, profile_id).is_ok_and(|cfg| !cfg.site_url.trim().is_empty())
        && read_secret_for_profile(profile_id).ok().flatten().is_some()
}

fn load_config_for_profile(db: &Database, profile_id: &str) -> Result<JiraConfig, JiraError> {
    match db
        .get_profile_pref(profile_id, CONFIG_PREF_KEY)
        .map_err(|err| JiraError::storage(&err.to_string()))?
    {
        Some(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(&raw).map_err(|err| JiraError::storage(&err.to_string()))
        }
        _ => Ok(JiraConfig::default()),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn load_config(db: &Database) -> Result<JiraConfig, JiraError> {
    load_config_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID)
}

fn save_config_for_profile(
    db: &Database,
    profile_id: &str,
    cfg: &JiraConfig,
) -> Result<(), JiraError> {
    let raw = serde_json::to_string(cfg).map_err(|err| JiraError::storage(&err.to_string()))?;
    db.set_profile_pref(profile_id, CONFIG_PREF_KEY, &raw)
        .map_err(|err| JiraError::storage(&err.to_string()))
}

#[cfg_attr(not(test), allow(dead_code))]
fn save_config(db: &Database, cfg: &JiraConfig) -> Result<(), JiraError> {
    save_config_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID, cfg)
}

fn load_session_links_for_profile(
    db: &Database,
    profile_id: &str,
) -> Result<BTreeMap<String, JiraSessionLink>, JiraError> {
    match db
        .get_profile_pref(profile_id, SESSION_LINKS_PREF_KEY)
        .map_err(|err| JiraError::storage(&err.to_string()))?
    {
        Some(raw) if !raw.trim().is_empty() => {
            serde_json::from_str(&raw).map_err(|err| JiraError::storage(&err.to_string()))
        }
        _ => Ok(BTreeMap::new()),
    }
}

#[cfg_attr(not(test), allow(dead_code))]
fn load_session_links(db: &Database) -> Result<BTreeMap<String, JiraSessionLink>, JiraError> {
    load_session_links_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID)
}

fn save_session_links_for_profile(
    db: &Database,
    profile_id: &str,
    links: &BTreeMap<String, JiraSessionLink>,
) -> Result<(), JiraError> {
    let raw = serde_json::to_string(links).map_err(|err| JiraError::storage(&err.to_string()))?;
    db.set_profile_pref(profile_id, SESSION_LINKS_PREF_KEY, &raw)
        .map_err(|err| JiraError::storage(&err.to_string()))
}

#[cfg_attr(not(test), allow(dead_code))]
fn save_session_links(
    db: &Database,
    links: &BTreeMap<String, JiraSessionLink>,
) -> Result<(), JiraError> {
    save_session_links_for_profile(db, noyce_core::profiles::DEFAULT_PROFILE_ID, links)
}

/// HTTP client for Jira Cloud REST API v3.
pub struct JiraClient {
    http: reqwest::Client,
    /// Where the REST API is: the site itself, or `api.atlassian.com/ex/jira/{cloud id}` for a
    /// Jira sign-in.
    site_url: String,
    /// Where people open issues in a browser: always the site itself.
    browse_url: String,
    email: String,
    api_token: String,
}

impl fmt::Debug for JiraClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JiraClient")
            .field("site_url", &self.site_url)
            .field("email", &self.email)
            .field("api_token", &"<REDACTED>")
            .finish()
    }
}

impl JiraClient {
    /// Creates a new Jira Cloud client with validated site URL and credentials.
    pub fn new(site_url: &str, email: &str, api_token: &str) -> Result<Self, JiraError> {
        let normalized = normalize_site_url(site_url)?;
        let email_trimmed = email.trim();
        let token_trimmed = api_token.trim();
        if email_trimmed.is_empty() {
            return Err(JiraError::invalid_request("account email is required"));
        }
        if token_trimmed.is_empty() {
            return Err(JiraError::invalid_request("API token is required"));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
            .build()
            .map_err(|err| JiraError::transport(&err))?;
        Ok(Self {
            http,
            browse_url: normalized.clone(),
            site_url: normalized,
            email: email_trimmed.to_owned(),
            api_token: token_trimmed.to_owned(),
        })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    fn from_saved(db: &Database, secret_path: &StdPath) -> Result<(Self, JiraConfig), JiraError> {
        let cfg = load_config(db)?;
        let token = read_secret_at(secret_path)?.ok_or_else(JiraError::not_configured)?;
        if cfg.site_url.trim().is_empty() || cfg.email.trim().is_empty() {
            return Err(JiraError::not_configured());
        }
        let client = Self::new(&cfg.site_url, &cfg.email, &token)?;
        Ok((client, cfg))
    }

    /// A client for the profile's Jira sign-in: the REST API through Atlassian's gateway with
    /// the signed-in token, links on the site the person picked. `None` without a usable one.
    fn signed_in(db: &Database, profile_id: &str) -> Option<(Self, JiraConfig)> {
        let provider = crate::connections::Provider::Jira;
        let site = crate::connections::connection(db, profile_id, provider)?.site?;
        let token = crate::connections::current_token(profile_id, provider)?;
        let browse_url = normalize_site_url(&site.url).ok()?;
        let api = crate::connections::Endpoints::live().atlassian_api;
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
            .build()
            .ok()?;
        let mut cfg = load_config_for_profile(db, profile_id).unwrap_or_default();
        cfg.site_url.clone_from(&browse_url);
        let client = Self {
            http,
            site_url: format!("{}/ex/jira/{}", api.trim_end_matches('/'), site.cloud_id),
            browse_url,
            email: "oauth".to_owned(),
            api_token: format!("{}{token}", crate::connections::OAUTH_PREFIX),
        };
        Some((client, cfg))
    }

    pub(crate) fn from_saved_for_profile(
        db: &Database,
        profile_id: &str,
        profile_name: &str,
    ) -> Result<(Self, JiraConfig), JiraError> {
        if let Some(signed_in) = Self::signed_in(db, profile_id) {
            return Ok(signed_in);
        }
        let cfg = load_config_for_profile(db, profile_id)?;
        let token = read_secret_for_profile(profile_id)?
            .ok_or_else(|| JiraError::not_configured_for(profile_id, profile_name))?;
        if cfg.site_url.trim().is_empty() || cfg.email.trim().is_empty() {
            return Err(JiraError::not_configured_for(profile_id, profile_name));
        }
        let client = Self::new(&cfg.site_url, &cfg.email, &token)?;
        Ok((client, cfg))
    }

    /// The client an agent tool uses in `profile_id`, and the account it acts as: the Jira
    /// sign-in when `signed_in` holds its token (already renewed), reached through
    /// `atlassian_api`; otherwise the pasted API token. Never another profile's.
    pub(crate) fn for_agent_tool(
        db: &Database,
        profile_id: &str,
        profile_name: &str,
        signed_in: Option<&str>,
        atlassian_api: &str,
    ) -> Result<(Self, String), JiraError> {
        let bare = |url: &str| {
            url.trim_start_matches("https://")
                .trim_start_matches("http://")
                .to_owned()
        };
        if let Some(token) = signed_in
            && let Some(connection) =
                crate::connections::connection(db, profile_id, crate::connections::Provider::Jira)
            && let Some(site) = connection.site
        {
            let browse_url = normalize_site_url(&site.url)?;
            let http = reqwest::Client::builder()
                .timeout(Duration::from_secs(HTTP_TIMEOUT_SECS))
                .build()
                .map_err(|err| JiraError::transport(&err))?;
            let account = format!("{} on {}", connection.account.login, bare(&browse_url));
            let client = Self {
                http,
                site_url: format!(
                    "{}/ex/jira/{}",
                    atlassian_api.trim_end_matches('/'),
                    site.cloud_id
                ),
                browse_url,
                email: "oauth".to_owned(),
                api_token: format!("{}{token}", crate::connections::OAUTH_PREFIX),
            };
            return Ok((client, account));
        }
        let cfg = load_config_for_profile(db, profile_id)?;
        let token = read_secret_for_profile(profile_id)?
            .ok_or_else(|| JiraError::not_configured_for(profile_id, profile_name))?;
        if cfg.site_url.trim().is_empty() || cfg.email.trim().is_empty() {
            return Err(JiraError::not_configured_for(profile_id, profile_name));
        }
        let client = Self::new(&cfg.site_url, &cfg.email, &token)?;
        let account = format!("{} on {}", client.email, bare(&client.browse_url));
        Ok((client, account))
    }

    /// The credential this client sends, so an agent tool can make sure no result repeats it.
    pub(crate) fn credential_for_redaction(&self) -> String {
        self.api_token.clone()
    }

    /// Reads one issue via `GET /rest/api/3/issue/{key}`.
    pub async fn get_issue(&self, issue_key: &str) -> Result<JiraIssue, JiraError> {
        let key = sanitize_issue_key(issue_key)?;
        let url = format!(
            "{}/rest/api/3/issue/{key}?fields=summary,description,status,project,issuetype,assignee,priority,updated,labels",
            self.site_url
        );
        let resp = self
            .http
            .get(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| JiraError::site_unreachable("invalid JSON from Jira"))?;
        parse_issue(&value, &self.browse_url)
            .ok_or_else(|| JiraError::site_unreachable("unexpected issue from Jira"))
    }

    fn map_http_error(status: reqwest::StatusCode, body: &str, is_transition: bool) -> JiraError {
        let detail = extract_jira_error_detail(body);
        match status.as_u16() {
            401 => JiraError::bad_token(),
            403 => JiraError::no_permission(),
            404 => JiraError::not_found(),
            400 if is_transition => JiraError::transition_not_allowed(&detail),
            400 => JiraError::invalid_request(if detail.is_empty() {
                "bad request"
            } else {
                &detail
            }),
            _ => JiraError::site_unreachable(&format!("HTTP {}", status.as_u16())),
        }
    }

    /// Verifies credentials against `GET /rest/api/3/myself`.
    pub async fn test_connection(&self) -> Result<JiraMyself, JiraError> {
        let url = format!("{}/rest/api/3/myself", self.site_url);
        let resp = self
            .http
            .get(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| JiraError::site_unreachable("unexpected response from Jira"))?;
        Ok(JiraMyself {
            account_id: value
                .get("accountId")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            display_name: value
                .get("displayName")
                .and_then(Value::as_str)
                .unwrap_or("Jira User")
                .to_owned(),
            email_address: value
                .get("emailAddress")
                .and_then(Value::as_str)
                .map(ToOwned::to_owned),
        })
    }

    /// Searches issues using JQL via `POST /rest/api/3/search/jql`.
    pub async fn search_issues(
        &self,
        jql: &str,
        max_results: u32,
    ) -> Result<Vec<JiraIssue>, JiraError> {
        const FIELDS: [&str; 9] = [
            "summary",
            "description",
            "status",
            "project",
            "issuetype",
            "assignee",
            "priority",
            "updated",
            "labels",
        ];
        let issues = self.search(jql, max_results, &FIELDS).await?;
        Ok(issues
            .iter()
            .filter_map(|item| parse_issue(item, &self.browse_url))
            .collect())
    }

    /// Searches issues and answers with these fields as Jira gives them.
    pub(crate) async fn search(
        &self,
        jql: &str,
        max_results: u32,
        fields: &[&str],
    ) -> Result<Vec<Value>, JiraError> {
        let url = format!("{}/rest/api/3/search/jql", self.site_url);
        let payload = json!({
            "jql": jql,
            "maxResults": max_results.clamp(1, 100),
            "fields": fields
        });
        let resp = self
            .http
            .post(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| JiraError::site_unreachable("invalid JSON from Jira search"))?;
        Ok(value
            .get("issues")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// Lists available transitions for an issue via `GET /rest/api/3/issue/{key}/transitions`.
    pub async fn list_transitions(
        &self,
        issue_key: &str,
    ) -> Result<Vec<JiraTransition>, JiraError> {
        let key = sanitize_issue_key(issue_key)?;
        let url = format!("{}/rest/api/3/issue/{key}/transitions", self.site_url);
        let resp = self
            .http
            .get(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        let value: Value = serde_json::from_str(&text)
            .map_err(|_| JiraError::site_unreachable("invalid JSON from Jira transitions"))?;
        let list = value
            .get("transitions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .filter_map(|item| {
                let id = item.get("id").and_then(Value::as_str)?.to_owned();
                let name = item.get("name").and_then(Value::as_str)?.to_owned();
                let to_status = item
                    .pointer("/to/name")
                    .and_then(Value::as_str)
                    .map(ToOwned::to_owned);
                Some(JiraTransition {
                    id,
                    name,
                    to_status,
                })
            })
            .collect())
    }

    /// Posts a plain-text comment (encoded as ADF) to an issue.
    pub async fn add_comment(&self, issue_key: &str, body: &str) -> Result<(), JiraError> {
        let key = sanitize_issue_key(issue_key)?;
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return Err(JiraError::invalid_request("comment body cannot be empty"));
        }
        let url = format!("{}/rest/api/3/issue/{key}/comment", self.site_url);
        let resp = self
            .http
            .post(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .json(&build_adf_comment(trimmed))
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        Ok(())
    }

    /// Transitions an issue to a target transition ID.
    pub async fn transition_issue(
        &self,
        issue_key: &str,
        transition_id: &str,
    ) -> Result<(), JiraError> {
        let key = sanitize_issue_key(issue_key)?;
        let tid = transition_id.trim();
        if tid.is_empty() {
            return Err(JiraError::invalid_request("transition ID is required"));
        }
        let url = format!("{}/rest/api/3/issue/{key}/transitions", self.site_url);
        let resp = self
            .http
            .post(&url)
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .json(&json!({ "transition": { "id": tid } }))
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, true));
        }
        Ok(())
    }
}

impl JiraClient {
    /// Sends one request with this client's credential and reads its JSON answer.
    async fn send_json(&self, request: reqwest::RequestBuilder) -> Result<Value, JiraError> {
        let resp = request
            .bitbucket_auth(&self.email, &self.api_token)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|err| JiraError::transport(&err))?;
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(Self::map_http_error(status, &text, false));
        }
        serde_json::from_str(&text)
            .map_err(|_| JiraError::site_unreachable("invalid JSON from Jira"))
    }

    /// The issue types `project_key` accepts for a new issue, via
    /// `GET /rest/api/3/issue/createmeta/{project}/issuetypes`.
    pub async fn create_issue_types(
        &self,
        project_key: &str,
    ) -> Result<Vec<JiraIssueType>, JiraError> {
        let key = sanitize_project_key(project_key)?;
        let url = format!(
            "{}/rest/api/3/issue/createmeta/{key}/issuetypes?maxResults=100",
            self.site_url
        );
        let value = self.send_json(self.http.get(&url)).await?;
        // Jira Cloud answers `issueTypes`; some sites still answer `values`.
        let list = value
            .get("issueTypes")
            .or_else(|| value.get("values"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(list
            .iter()
            .filter_map(|item| {
                Some(JiraIssueType {
                    id: item.get("id").and_then(Value::as_str)?.to_owned(),
                    name: item.get("name").and_then(Value::as_str)?.to_owned(),
                    subtask: item.get("subtask").and_then(Value::as_bool) == Some(true),
                })
            })
            .collect())
    }

    /// Creates an issue via `POST /rest/api/3/issue` and returns its key and browser link.
    /// `description` is plain text, sent as ADF; empty leaves it out.
    pub async fn create_issue(
        &self,
        project_key: &str,
        issue_type_id: &str,
        summary: &str,
        description: &str,
    ) -> Result<(String, String), JiraError> {
        let key = sanitize_project_key(project_key)?;
        let summary = summary.trim();
        if summary.is_empty() {
            return Err(JiraError::invalid_request("summary cannot be empty"));
        }
        let mut fields = json!({
            "project": { "key": key },
            "issuetype": { "id": issue_type_id },
            "summary": summary,
        });
        if !description.trim().is_empty() {
            fields["description"] = build_adf_comment(description.trim())["body"].clone();
        }
        let url = format!("{}/rest/api/3/issue", self.site_url);
        let value = self
            .send_json(self.http.post(&url).json(&json!({ "fields": fields })))
            .await?;
        let created = value
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| JiraError::site_unreachable("Jira did not return the new issue's key"))?
            .to_owned();
        let url = format!("{}/browse/{created}", self.browse_url.trim_end_matches('/'));
        Ok((created, url))
    }
}

/// A project key such as `ENG`, upper-cased.
fn sanitize_project_key(raw: &str) -> Result<String, JiraError> {
    let trimmed = raw.trim();
    let ok = trimmed.len() <= 64
        && trimmed.starts_with(|c: char| c.is_ascii_alphabetic())
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ok {
        return Err(JiraError::invalid_request(
            "project key must start with a letter and contain only letters, digits and underscores (for example, ENG)",
        ));
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn sanitize_issue_key(raw: &str) -> Result<String, JiraError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(JiraError::invalid_request(
            "issue key must contain only letters, digits, and hyphens (for example, ENG-42)",
        ));
    }
    Ok(trimmed.to_ascii_uppercase())
}

fn extract_jira_error_detail(body: &str) -> String {
    if let Ok(val) = serde_json::from_str::<Value>(body) {
        if let Some(msgs) = val.get("errorMessages").and_then(Value::as_array) {
            let joined: Vec<&str> = msgs.iter().filter_map(Value::as_str).collect();
            if !joined.is_empty() {
                return joined.join("; ");
            }
        }
        if let Some(errs) = val.get("errors").and_then(Value::as_object) {
            let joined: Vec<String> = errs
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| format!("{k}: {s}")))
                .collect();
            if !joined.is_empty() {
                return joined.join("; ");
            }
        }
    }
    String::new()
}

fn parse_issue(item: &Value, site_url: &str) -> Option<JiraIssue> {
    let key = item.get("key").and_then(Value::as_str)?.to_owned();
    let fields = item.get("fields").unwrap_or(&Value::Null);
    let summary = fields
        .get("summary")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let description = fields
        .get("description")
        .map(crate::adf::to_markdown)
        .unwrap_or_default();
    let status = fields
        .pointer("/status/name")
        .and_then(Value::as_str)
        .unwrap_or("Unknown")
        .to_owned();
    let project_key = fields
        .pointer("/project/key")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| key.split('-').next().unwrap_or_default().to_owned());
    let issue_type = fields
        .pointer("/issuetype/name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let assignee = fields
        .pointer("/assignee/displayName")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let priority = fields
        .pointer("/priority/name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let updated = fields
        .pointer("/updated")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned);
    let url = format!("{}/browse/{key}", site_url.trim_end_matches('/'));
    Some(JiraIssue {
        key,
        summary,
        description,
        status,
        project_key,
        url,
        issue_type,
        assignee,
        priority,
        updated,
        labels: fields["labels"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|label| label.as_str().map(str::to_owned))
            .collect(),
    })
}

/// PR lifecycle event that can post a Jira comment and trigger a project transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrEvent {
    Opened,
    Merged,
}

/// Posts a Jira comment and applies any configured per-project transition for a linked session.
/// Returns a short status note when Jira was updated or failed; never fails the caller's Git/PR action.
pub(crate) async fn notify_pr_event(
    db: &std::sync::Arc<Mutex<Database>>,
    session_id: &str,
    event: PrEvent,
    branch: &str,
    pr_url: Option<&str>,
) -> Option<String> {
    let folder = chat_folder(db, session_id).await;
    let (client, cfg, link) = {
        let guard = db.lock().await;
        let (profile_id, profile_name) =
            resolve_profile_for_session(&guard, session_id, folder.as_deref());
        let mut links = load_session_links_for_profile(&guard, &profile_id).ok()?;
        let link = links.get_mut(session_id)?;
        if let Some(url) = pr_url {
            link.pr_url = Some(url.to_owned());
            let snapshot = link.clone();
            let _ = save_session_links_for_profile(&guard, &profile_id, &links);
            let (client, cfg) =
                JiraClient::from_saved_for_profile(&guard, &profile_id, &profile_name).ok()?;
            (client, cfg, snapshot)
        } else {
            let snapshot = link.clone();
            let (client, cfg) =
                JiraClient::from_saved_for_profile(&guard, &profile_id, &profile_name).ok()?;
            (client, cfg, snapshot)
        }
    };
    deliver_pr_event(&client, &cfg, &link, event, branch, pr_url).await
}

#[cfg_attr(not(test), allow(dead_code))]
async fn notify_pr_event_at(
    db: &Mutex<Database>,
    secret_path: &StdPath,
    session_id: &str,
    event: PrEvent,
    branch: &str,
    pr_url: Option<&str>,
) -> Option<String> {
    let (client, cfg, link) = {
        let guard = db.lock().await;
        let mut links = load_session_links(&guard).ok()?;
        let link = links.get_mut(session_id)?;
        if let Some(url) = pr_url {
            link.pr_url = Some(url.to_owned());
            let snapshot = link.clone();
            let _ = save_session_links(&guard, &links);
            let (client, cfg) = JiraClient::from_saved(&guard, secret_path).ok()?;
            (client, cfg, snapshot)
        } else {
            let snapshot = link.clone();
            let (client, cfg) = JiraClient::from_saved(&guard, secret_path).ok()?;
            (client, cfg, snapshot)
        }
    };
    deliver_pr_event(&client, &cfg, &link, event, branch, pr_url).await
}

async fn deliver_pr_event(
    client: &JiraClient,
    cfg: &JiraConfig,
    link: &JiraSessionLink,
    event: PrEvent,
    branch: &str,
    pr_url: Option<&str>,
) -> Option<String> {
    let comment = match (event, pr_url) {
        (PrEvent::Opened, Some(url)) => {
            format!("Pull request opened from Noyce (branch {branch}): {url}")
        }
        (PrEvent::Opened, None) => {
            format!("Pull request opened from Noyce (branch {branch}).")
        }
        (PrEvent::Merged, Some(url)) => {
            format!("Worktree branch {branch} merged from Noyce: {url}")
        }
        (PrEvent::Merged, None) => {
            format!("Worktree branch {branch} merged from Noyce.")
        }
    };

    if let Err(err) = client.add_comment(&link.key, &comment).await {
        tracing::warn!(issue = %link.key, code = err.code, "Jira PR comment failed");
        return Some(format!("Jira comment failed: {}", err.message));
    }

    let transition_id = cfg
        .project_transitions
        .get(&link.project_key.to_ascii_uppercase())
        .and_then(|rules| match event {
            PrEvent::Opened => rules.on_pr_open.as_deref(),
            PrEvent::Merged => rules.on_pr_merge.as_deref(),
        })
        .map(str::trim)
        .filter(|s| !s.is_empty());

    if let Some(tid) = transition_id {
        if let Err(err) = client.transition_issue(&link.key, tid).await {
            tracing::warn!(issue = %link.key, code = err.code, "Jira PR transition failed");
            return Some(format!(
                "Commented on {}, but transition failed: {}",
                link.key, err.message
            ));
        }
        return Some(format!("Updated and transitioned Jira {}.", link.key));
    }

    Some(format!("Commented on Jira {}.", link.key))
}

// --- HTTP Handlers ---

#[derive(Debug, Deserialize)]
pub(crate) struct ProfileQuery {
    #[serde(default)]
    profile_id: Option<String>,
}

fn resolve_requested_profile(
    db: &Database,
    requested: Option<&str>,
) -> Result<(String, String), JiraError> {
    let pid = crate::profiles::effective_profile_id(db, requested)
        .map_err(|e| JiraError::invalid_request(&e))?;
    let name = crate::profiles::profile_display_name(db, &pid);
    Ok((pid, name))
}

/// `folder` is the chat's, looked up before the database lock is taken: its disk can be slow.
fn resolve_profile_for_session(
    db: &Database,
    session_id: &str,
    folder: Option<&StdPath>,
) -> (String, String) {
    crate::profiles::session_or_workspace_profile(db, Some(session_id), folder)
}

async fn chat_folder(
    db: &std::sync::Arc<Mutex<Database>>,
    session_id: &str,
) -> Option<std::path::PathBuf> {
    crate::workspace_files::session_workspace(db, session_id)
        .await
        .ok()
}

#[derive(Debug, Deserialize)]
pub(crate) struct SaveJiraConfigRequest {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    site_url: String,
    #[serde(default)]
    email: String,
    #[serde(default)]
    api_token: Option<String>,
    #[serde(default)]
    project_transitions: Option<BTreeMap<String, JiraProjectTransitions>>,
    #[serde(default)]
    clear: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TestJiraRequest {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    site_url: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    api_token: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct SearchIssuesQuery {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    jql: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    mine: Option<bool>,
    #[serde(default)]
    max_results: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct CommentRequest {
    body: String,
}

#[derive(Debug, Deserialize)]
pub(crate) struct TransitionRequest {
    transition_id: String,
}

/// `GET /api/v1/jira/config`
pub(crate) async fn get_config_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileQuery>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let db = state.db.lock().await;
    let (profile_id, _) = match resolve_requested_profile(&db, query.profile_id.as_deref()) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };
    let cfg = match load_config_for_profile(&db, &profile_id) {
        Ok(c) => c,
        Err(err) => return err.into_response(),
    };
    let has_token = read_secret_for_profile(&profile_id)
        .ok()
        .flatten()
        .is_some();
    Json(JiraConfigPublic {
        site_url: cfg.site_url,
        email: cfg.email,
        has_token,
        project_transitions: cfg.project_transitions,
    })
    .into_response()
}

/// `PUT /api/v1/jira/config`
pub(crate) async fn put_config_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SaveJiraConfigRequest>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let db = state.db.lock().await;
    let (profile_id, _) = match resolve_requested_profile(&db, req.profile_id.as_deref()) {
        Ok(p) => p,
        Err(err) => return err.into_response(),
    };
    if req.clear {
        if let Err(err) = remove_secret_for_profile(&profile_id) {
            return err.into_response();
        }
        let empty = JiraConfig::default();
        if let Err(err) = save_config_for_profile(&db, &profile_id, &empty) {
            return err.into_response();
        }
        forget_all_session_links_for_profile(&db, &profile_id);
        return Json(JiraConfigPublic {
            site_url: String::new(),
            email: String::new(),
            has_token: false,
            project_transitions: BTreeMap::new(),
        })
        .into_response();
    }

    let normalized_url = match normalize_site_url(&req.site_url) {
        Ok(u) => u,
        Err(err) => return err.into_response(),
    };
    let email = req.email.trim().to_owned();
    if email.is_empty() {
        return JiraError::invalid_request("account email is required").into_response();
    }

    let existing = load_config_for_profile(&db, &profile_id).unwrap_or_default();
    let new_token = req
        .api_token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());
    let has_saved_token = read_secret_for_profile(&profile_id)
        .ok()
        .flatten()
        .is_some();
    if let Err(err) = check_site_change(
        &existing.site_url,
        &normalized_url,
        new_token.is_some(),
        has_saved_token,
    ) {
        return err.into_response();
    }

    if let Some(token) = new_token
        && let Err(err) = write_secret_for_profile(&profile_id, token)
    {
        return err.into_response();
    }

    let project_transitions = req
        .project_transitions
        .map(|map| {
            map.into_iter()
                .map(|(k, v)| (k.trim().to_ascii_uppercase(), v))
                .filter(|(k, _)| !k.is_empty())
                .collect()
        })
        .unwrap_or(existing.project_transitions);

    let next = JiraConfig {
        site_url: normalized_url,
        email,
        project_transitions,
    };
    if let Err(err) = save_config_for_profile(&db, &profile_id, &next) {
        return err.into_response();
    }
    let has_token = read_secret_for_profile(&profile_id)
        .ok()
        .flatten()
        .is_some();
    Json(JiraConfigPublic {
        site_url: next.site_url,
        email: next.email,
        has_token,
        project_transitions: next.project_transitions,
    })
    .into_response()
}

/// `POST /api/v1/jira/test`
pub(crate) async fn test_connection_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<TestJiraRequest>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let (site_url, email, token) = {
        let db = state.db.lock().await;
        let (profile_id, profile_name) =
            match resolve_requested_profile(&db, req.profile_id.as_deref()) {
                Ok(p) => p,
                Err(err) => return err.into_response(),
            };
        let saved = load_config_for_profile(&db, &profile_id).unwrap_or_default();
        let site_url = req
            .site_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| saved.site_url.clone());
        let has_new_token = req
            .api_token
            .as_deref()
            .is_some_and(|t| !t.trim().is_empty());
        if test_needs_fresh_token(&saved.site_url, &site_url, has_new_token) {
            return JiraError::invalid_request(
                "enter the API token again to test a different site, so the saved token is never sent to a new address",
            )
            .into_response();
        }
        let email = req
            .email
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(saved.email);
        let token = match req.api_token.filter(|s| !s.trim().is_empty()) {
            Some(t) => t,
            None => match read_secret_for_profile(&profile_id) {
                Ok(Some(t)) => t,
                Ok(None) => {
                    return JiraError::not_configured_for(&profile_id, &profile_name)
                        .into_response();
                }
                Err(err) => return err.into_response(),
            },
        };
        (site_url, email, token)
    };

    let client = match JiraClient::new(&site_url, &email, &token) {
        Ok(c) => c,
        Err(err) => return err.into_response(),
    };
    match client.test_connection().await {
        Ok(me) => Json(json!({
            "ok": true,
            "account_id": me.account_id,
            "display_name": me.display_name,
            "email_address": me.email_address,
        }))
        .into_response(),
        Err(err) => err.into_response(),
    }
}

/// `GET /api/v1/jira/issues`
pub(crate) async fn search_issues_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<SearchIssuesQuery>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    match search(&state.db, query).await {
        Ok(found) => Json(found).into_response(),
        Err(err) => err.into_response(),
    }
}

/// The issues with `q` in their summary or as their key, only the person's open ones when `mine`.
fn issues_jql(q: &str, mine: bool) -> String {
    let mut clauses = Vec::new();
    if mine {
        clauses.push("assignee = currentUser() AND resolution = Unresolved".to_owned());
    }
    let q = q.trim();
    if !q.is_empty() {
        let escaped = q.replace('\\', "\\\\").replace('"', "\\\"");
        clauses.push(format!("(summary ~ \"{escaped}\" OR key = \"{escaped}\")"));
    }
    if clauses.is_empty() {
        // Jira refuses a query without any filter.
        clauses.push("resolution = Unresolved".to_owned());
    }
    format!("{} ORDER BY updated DESC", clauses.join(" AND "))
}

/// Searches issues for the Tasks page and the issue picker: custom JQL, or the person's open
/// issues and a summary or key search.
async fn search(
    db: &std::sync::Arc<Mutex<Database>>,
    query: SearchIssuesQuery,
) -> Result<Value, JiraError> {
    let client = {
        let db = db.lock().await;
        let (profile_id, profile_name) =
            resolve_requested_profile(&db, query.profile_id.as_deref())?;
        JiraClient::from_saved_for_profile(&db, &profile_id, &profile_name)?.0
    };

    let jql = if let Some(custom) = query
        .jql
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        custom.to_owned()
    } else {
        issues_jql(query.q.as_deref().unwrap_or(""), query.mine.unwrap_or(true))
    };

    let issues = client
        .search_issues(&jql, query.max_results.unwrap_or(25))
        .await?;
    Ok(json!({ "issues": issues, "jql": jql }))
}

/// `GET /api/v1/jira/issues/{key}/transitions`
pub(crate) async fn list_transitions_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(key): Path<String>,
    Query(query): Query<ProfileQuery>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let client = {
        let db = state.db.lock().await;
        let (profile_id, profile_name) =
            match resolve_requested_profile(&db, query.profile_id.as_deref()) {
                Ok(p) => p,
                Err(err) => return err.into_response(),
            };
        match JiraClient::from_saved_for_profile(&db, &profile_id, &profile_name) {
            Ok((c, _)) => c,
            Err(err) => return err.into_response(),
        }
    };
    match client.list_transitions(&key).await {
        Ok(transitions) => Json(json!({ "transitions": transitions })).into_response(),
        Err(err) => err.into_response(),
    }
}

/// `GET /api/v1/sessions/{id}/jira`
pub(crate) async fn get_session_link_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    reply(session_link(&state.db, &id).await)
}

/// `PUT /api/v1/sessions/{id}/jira`
pub(crate) async fn put_session_link_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(link): Json<JiraSessionLink>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let folder = chat_folder(&state.db, &id).await;
    let db = state.db.lock().await;
    reply(set_session_link(&db, id, folder.as_deref(), link))
}

/// `DELETE /api/v1/sessions/{id}/jira`
pub(crate) async fn delete_session_link_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let folder = chat_folder(&state.db, &id).await;
    let db = state.db.lock().await;
    reply(clear_session_link(&db, &id, folder.as_deref()))
}

fn reply(result: Result<Value, JiraError>) -> axum::response::Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(err) => err.into_response(),
    }
}

/// The issue linked to a chat, with its status refreshed from Jira when it answers quickly.
async fn session_link(db: &std::sync::Arc<Mutex<Database>>, id: &str) -> Result<Value, JiraError> {
    let folder = chat_folder(db, id).await;
    let (profile_id, link, client) = {
        let db = db.lock().await;
        let (profile_id, profile_name) = resolve_profile_for_session(&db, id, folder.as_deref());
        let links = load_session_links_for_profile(&db, &profile_id)?;
        let link = links.get(id).cloned();
        let client = link
            .as_ref()
            .and_then(|_| JiraClient::from_saved_for_profile(&db, &profile_id, &profile_name).ok())
            .map(|(client, _)| client);
        (profile_id, link, client)
    };
    let Some(mut link) = link else {
        return Ok(json!({ "issue": null }));
    };
    let Some(client) = client else {
        return Ok(json!({ "issue": link }));
    };
    let jql = format!("key = \"{}\"", link.key);
    let lookup = client.search_issues(&jql, 1);
    if let Ok(Ok(found)) = tokio::time::timeout(std::time::Duration::from_secs(4), lookup).await
        && let Some(issue) = found.into_iter().next()
        && issue.status != link.status
    {
        link.status = issue.status;
        let db = db.lock().await;
        if let Ok(mut links) = load_session_links_for_profile(&db, &profile_id)
            && let Some(slot) = links.get_mut(id)
        {
            slot.status.clone_from(&link.status);
            let _ = save_session_links_for_profile(&db, &profile_id, &links);
        }
    }
    Ok(json!({ "issue": link }))
}

/// Links an issue to a chat; the link always points at the signed-in Jira site.
fn set_session_link(
    db: &Database,
    id: String,
    folder: Option<&StdPath>,
    mut link: JiraSessionLink,
) -> Result<Value, JiraError> {
    link.key = sanitize_issue_key(&link.key)?;
    let (profile_id, profile_name) = resolve_profile_for_session(db, &id, folder);
    let signed_in_site =
        crate::connections::connection(db, &profile_id, crate::connections::Provider::Jira)
            .and_then(|connection| connection.site)
            .map(|site| site.url);
    let site_url = match signed_in_site {
        Some(url) => url,
        None => {
            let cfg = load_config_for_profile(db, &profile_id)?;
            if cfg.site_url.is_empty() {
                return Err(JiraError::not_configured_for(&profile_id, &profile_name));
            }
            cfg.site_url
        }
    };
    let link = trusted_link(&site_url, link);
    let mut links = load_session_links_for_profile(db, &profile_id)?;
    links.insert(id, link.clone());
    save_session_links_for_profile(db, &profile_id, &links)?;
    Ok(json!({ "issue": link }))
}

fn clear_session_link(
    db: &Database,
    id: &str,
    folder: Option<&StdPath>,
) -> Result<Value, JiraError> {
    let (profile_id, _) = resolve_profile_for_session(db, id, folder);
    let mut links = load_session_links_for_profile(db, &profile_id)?;
    links.remove(id);
    save_session_links_for_profile(db, &profile_id, &links)?;
    Ok(json!({ "issue": null }))
}

/// Jira over the command channel, so the console reaches it the same way on the computer and
/// on a paired phone (through Remote): `jira_issues` searches (the `GET /jira/issues` query
/// fields), and `jira_link` reads a chat's linked issue, links `issue`, or with `clear` unlinks.
/// Signing in and settings stay on the computer.
pub(crate) async fn command(db: &std::sync::Arc<Mutex<Database>>, request: &Value) -> Value {
    let kind = request.get("type").and_then(Value::as_str).unwrap_or("");
    let result = match kind {
        "jira_issues" => match serde_json::from_value::<SearchIssuesQuery>(request.clone()) {
            Ok(query) => search(db, query).await,
            Err(_) => Err(JiraError::invalid_request(
                "the search fields are not valid",
            )),
        },
        "jira_link" => {
            let Some(id) = request
                .get("session_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|id| !id.is_empty())
            else {
                return json!({"type": "error", "request_type": kind, "message": "Choose a chat first."});
            };
            if request.get("clear").and_then(Value::as_bool) == Some(true) {
                let folder = chat_folder(db, id).await;
                clear_session_link(&*db.lock().await, id, folder.as_deref())
            } else if let Some(issue) = request.get("issue").filter(|issue| !issue.is_null()) {
                match serde_json::from_value::<JiraSessionLink>(issue.clone()) {
                    Ok(link) => {
                        let folder = chat_folder(db, id).await;
                        let db = db.lock().await;
                        set_session_link(&db, id.to_owned(), folder.as_deref(), link)
                    }
                    Err(_) => Err(JiraError::invalid_request("the issue to link is not valid")),
                }
            } else {
                session_link(db, id).await
            }
        }
        _ => return json!({"type": "error", "message": "Unsupported Jira command"}),
    };
    match result {
        Ok(mut body) => {
            body["type"] = json!(kind);
            body
        }
        Err(err) => {
            json!({"type": "error", "request_type": kind, "code": err.code, "message": err.message})
        }
    }
}

/// `POST /api/v1/sessions/{id}/jira/comment`
pub(crate) async fn post_session_comment_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<CommentRequest>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let folder = chat_folder(&state.db, &id).await;
    let (client, link) = {
        let db = state.db.lock().await;
        let (profile_id, profile_name) = resolve_profile_for_session(&db, &id, folder.as_deref());
        let links = match load_session_links_for_profile(&db, &profile_id) {
            Ok(l) => l,
            Err(err) => return err.into_response(),
        };
        let Some(link) = links.get(&id).cloned() else {
            return JiraError::not_found().into_response();
        };
        let (client, _) = match JiraClient::from_saved_for_profile(&db, &profile_id, &profile_name)
        {
            Ok(c) => c,
            Err(err) => return err.into_response(),
        };
        (client, link)
    };
    match client.add_comment(&link.key, &req.body).await {
        Ok(()) => Json(json!({ "ok": true, "key": link.key })).into_response(),
        Err(err) => err.into_response(),
    }
}

/// `POST /api/v1/sessions/{id}/jira/transition`
pub(crate) async fn post_session_transition_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Json(req): Json<TransitionRequest>,
) -> impl IntoResponse {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let folder = chat_folder(&state.db, &id).await;
    let (client, link) = {
        let db = state.db.lock().await;
        let (profile_id, profile_name) = resolve_profile_for_session(&db, &id, folder.as_deref());
        let links = match load_session_links_for_profile(&db, &profile_id) {
            Ok(l) => l,
            Err(err) => return err.into_response(),
        };
        let Some(link) = links.get(&id).cloned() else {
            return JiraError::not_found().into_response();
        };
        let (client, _) = match JiraClient::from_saved_for_profile(&db, &profile_id, &profile_name)
        {
            Ok(c) => c,
            Err(err) => return err.into_response(),
        };
        (client, link)
    };
    match client.transition_issue(&link.key, &req.transition_id).await {
        Ok(()) => Json(json!({ "ok": true, "key": link.key })).into_response(),
        Err(err) => err.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        Router,
        routing::{get, post},
    };
    use std::sync::Arc;
    use tokio::net::TcpListener;

    async fn start_mock_jira(router: Router) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        format!("http://{addr}")
    }

    /// Jira refuses a query that only sorts: "Unbounded JQL queries are not allowed here."
    #[test]
    fn every_search_of_the_tasks_page_has_a_filter() {
        let open = "resolution = Unresolved ORDER BY updated DESC";
        assert_eq!(issues_jql(" ", false), open);
        assert_eq!(
            issues_jql("", true),
            format!("assignee = currentUser() AND {open}")
        );
        // Who types something also finds what is done.
        assert_eq!(
            issues_jql("say \"hi\"", false),
            r#"(summary ~ "say \"hi\"" OR key = "say \"hi\"") ORDER BY updated DESC"#
        );
    }

    #[tokio::test]
    async fn search_comment_and_transition_against_mock_server() {
        let seen_comments: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let seen_transitions: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let comments_ref = Arc::clone(&seen_comments);
        let transitions_ref = Arc::clone(&seen_transitions);

        let app = Router::new()
            .route(
                "/rest/api/3/myself",
                get(|| async {
                    Json(json!({
                        "accountId": "acc-1",
                        "displayName": "Ada Lovelace",
                        "emailAddress": "ada@example.com"
                    }))
                }),
            )
            .route(
                "/rest/api/3/search/jql",
                post(|| async {
                    Json(json!({
                        "issues": [{
                            "key": "ENG-42",
                            "fields": {
                                "summary": "Fix login timeout",
                                "description": {
                                    "type": "doc",
                                    "version": 1,
                                    "content": [{
                                        "type": "paragraph",
                                        "content": [{ "type": "text", "text": "Retry after 30s." }]
                                    }]
                                },
                                "status": { "name": "In Progress" },
                                "project": { "key": "ENG" },
                                "issuetype": { "name": "Bug" },
                                "assignee": { "displayName": "Ada Lovelace" },
                                "priority": { "name": "High" },
                                "updated": "2026-12-09T14:30:24.000+0000"
                            }
                        }]
                    }))
                }),
            )
            .route(
                "/rest/api/3/issue/{key}/comment",
                post(move |Json(body): Json<Value>| {
                    let store = Arc::clone(&comments_ref);
                    async move {
                        let text = extract_adf_text(body.get("body").unwrap_or(&Value::Null));
                        store.lock().await.push(text);
                        (StatusCode::CREATED, Json(json!({ "id": "1001" })))
                    }
                }),
            )
            .route(
                "/rest/api/3/issue/{key}/transitions",
                get(|| async {
                    Json(json!({
                        "transitions": [
                            { "id": "21", "name": "In Review", "to": { "name": "In Review" } },
                            { "id": "31", "name": "Done", "to": { "name": "Done" } }
                        ]
                    }))
                })
                .post(move |Json(body): Json<Value>| {
                    let store = Arc::clone(&transitions_ref);
                    async move {
                        let tid = body
                            .pointer("/transition/id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        store.lock().await.push(tid);
                        StatusCode::NO_CONTENT
                    }
                }),
            );

        let base = start_mock_jira(app).await;
        let client = JiraClient::new(&base, "ada@example.com", "tok-secret").expect("client");

        let me = client.test_connection().await.expect("myself");
        assert_eq!(me.display_name, "Ada Lovelace");

        let issues = client
            .search_issues("assignee = currentUser()", 10)
            .await
            .expect("search");
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].key, "ENG-42");
        assert_eq!(issues[0].description, "Retry after 30s.");
        assert_eq!(issues[0].priority.as_deref(), Some("High"));
        assert_eq!(
            issues[0].updated.as_deref(),
            Some("2026-12-09T14:30:24.000+0000")
        );
        assert_eq!(branch_name_for_issue(&issues[0].key), "eng-42");
        assert_eq!(
            initial_prompt_for_issue(&issues[0]),
            "ENG-42: Fix login timeout\n\nRetry after 30s."
        );

        let transitions = client
            .list_transitions("ENG-42")
            .await
            .expect("transitions");
        assert_eq!(transitions.len(), 2);
        assert_eq!(transitions[0].id, "21");

        client
            .add_comment("ENG-42", "Opened PR https://github.com/org/repo/pull/9")
            .await
            .expect("comment");
        client
            .transition_issue("ENG-42", "21")
            .await
            .expect("transition");

        assert_eq!(
            seen_comments.lock().await.as_slice(),
            &["Opened PR https://github.com/org/repo/pull/9"]
        );
        assert_eq!(seen_transitions.lock().await.as_slice(), &["21"]);
    }

    #[tokio::test]
    async fn error_mapping_covers_bad_token_no_permission_transition_and_unreachable() {
        let app = Router::new()
            .route("/rest/api/3/myself", get(|| async { StatusCode::UNAUTHORIZED }))
            .route(
                "/rest/api/3/search/jql",
                post(|| async { StatusCode::FORBIDDEN }),
            )
            .route(
                "/rest/api/3/issue/{key}/transitions",
                post(|| async {
                    (
                        StatusCode::BAD_REQUEST,
                        Json(json!({ "errorMessages": ["Transition 99 is not valid for this status"] })),
                    )
                }),
            );
        let base = start_mock_jira(app).await;
        let client = JiraClient::new(&base, "ada@example.com", "bad-tok").expect("client");

        let err_401 = client.test_connection().await.expect_err("401");
        assert_eq!(err_401.code, "jira_bad_token");
        assert!(err_401.message.contains("Atlassian Account Settings"));

        let err_403 = client
            .search_issues("project = ENG", 5)
            .await
            .expect_err("403");
        assert_eq!(err_403.code, "jira_no_permission");
        assert!(err_403.message.contains("permission"));

        let err_transition = client
            .transition_issue("ENG-42", "99")
            .await
            .expect_err("400 transition");
        assert_eq!(err_transition.code, "jira_transition_not_allowed");
        assert!(
            err_transition
                .message
                .contains("Transition 99 is not valid")
        );

        let unreachable = JiraClient::new("http://127.0.0.1:1", "ada@example.com", "tok")
            .expect("client")
            .test_connection()
            .await
            .expect_err("unreachable");
        assert_eq!(unreachable.code, "jira_site_unreachable");
        assert!(unreachable.message.contains("internet connection"));
        assert!(unreachable.message.contains("127.0.0.1"));
        assert!(!unreachable.message.contains("error sending request"));
        assert!(!unreachable.message.contains("/rest/api"));
    }

    #[tokio::test]
    async fn pr_event_posts_comment_and_applies_project_transition() {
        let events: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let e1 = Arc::clone(&events);
        let e2 = Arc::clone(&events);
        let app = Router::new()
            .route(
                "/rest/api/3/issue/{key}/comment",
                post(move |Json(body): Json<Value>| {
                    let store = Arc::clone(&e1);
                    async move {
                        let text = extract_adf_text(body.get("body").unwrap_or(&Value::Null));
                        store.lock().await.push(format!("comment:{text}"));
                        StatusCode::CREATED
                    }
                }),
            )
            .route(
                "/rest/api/3/issue/{key}/transitions",
                post(move |Json(body): Json<Value>| {
                    let store = Arc::clone(&e2);
                    async move {
                        let tid = body
                            .pointer("/transition/id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_owned();
                        store.lock().await.push(format!("transition:{tid}"));
                        StatusCode::NO_CONTENT
                    }
                }),
            );
        let base = start_mock_jira(app).await;
        let dir = tempfile::tempdir().expect("tmp");
        let secret_path = dir.path().join("jira-credentials.json");
        write_secret_at(&secret_path, "secret-token").expect("write secret");

        let db = Database::open_in_memory().expect("db");
        let mut transitions = BTreeMap::new();
        transitions.insert(
            "ENG".to_owned(),
            JiraProjectTransitions {
                on_pr_open: Some("21".to_owned()),
                on_pr_merge: Some("31".to_owned()),
            },
        );
        save_config(
            &db,
            &JiraConfig {
                site_url: base,
                email: "ada@example.com".to_owned(),
                project_transitions: transitions,
            },
        )
        .expect("save config");
        let mut links = BTreeMap::new();
        links.insert(
            "sess-1".to_owned(),
            JiraSessionLink {
                key: "ENG-42".to_owned(),
                summary: "Fix login".to_owned(),
                status: "In Progress".to_owned(),
                url: "https://acme.atlassian.net/browse/ENG-42".to_owned(),
                project_key: "ENG".to_owned(),
                pr_url: None,
            },
        );
        save_session_links(&db, &links).expect("save link");
        let db = Mutex::new(db);

        let note = notify_pr_event_at(
            &db,
            &secret_path,
            "sess-1",
            PrEvent::Opened,
            "eng-42",
            Some("https://github.com/org/repo/pull/7"),
        )
        .await;
        assert_eq!(
            note.as_deref(),
            Some("Updated and transitioned Jira ENG-42.")
        );
        let recorded = events.lock().await.clone();
        assert_eq!(recorded.len(), 2);
        assert!(recorded[0].contains("https://github.com/org/repo/pull/7"));
        assert_eq!(recorded[1], "transition:21");
    }

    #[test]
    fn site_url_allows_plain_http_only_for_exact_local_hosts() {
        assert!(normalize_site_url("https://acme.atlassian.net/").is_ok());
        assert!(normalize_site_url("http://localhost:8080").is_ok());
        assert!(normalize_site_url("http://127.0.0.1:9000").is_ok());
        assert!(normalize_site_url("http://localhost").is_ok());
        assert!(normalize_site_url("http://localhost.evil.com").is_err());
        assert!(normalize_site_url("http://127.0.0.1.evil.com").is_err());
        assert!(normalize_site_url("http://localhost@evil.com").is_err());
        assert!(normalize_site_url("http://acme.atlassian.net").is_err());
    }

    #[test]
    fn trusted_link_rebuilds_url_from_site_and_key() {
        let client_link = JiraSessionLink {
            key: "ENG-42".to_owned(),
            summary: "Fix login".to_owned(),
            status: "To Do".to_owned(),
            url: "javascript:alert(1)".to_owned(),
            project_key: String::new(),
            pr_url: Some("javascript:alert(2)".to_owned()),
        };
        let link = trusted_link("https://acme.atlassian.net", client_link);
        assert_eq!(link.url, "https://acme.atlassian.net/browse/ENG-42");
        assert_eq!(link.project_key, "ENG");
        assert_eq!(link.pr_url, None);
    }

    #[test]
    fn forgetting_links_removes_one_session_or_all() {
        let db = Database::open_in_memory().expect("db");
        let link = |key: &str| JiraSessionLink {
            key: key.to_owned(),
            summary: "Private title".to_owned(),
            status: "To Do".to_owned(),
            url: String::new(),
            project_key: "ENG".to_owned(),
            pr_url: None,
        };
        let mut links = BTreeMap::new();
        links.insert("a".to_owned(), link("ENG-1"));
        links.insert("b".to_owned(), link("ENG-2"));
        save_session_links(&db, &links).expect("save");
        forget_session_link(&db, "a");
        let left = load_session_links(&db).expect("load");
        assert_eq!(left.keys().collect::<Vec<_>>(), vec!["b"]);
        forget_all_session_links(&db);
        assert!(load_session_links(&db).expect("load").is_empty());
    }

    #[test]
    fn changed_site_url_needs_a_fresh_token() {
        assert!(test_needs_fresh_token(
            "https://a.atlassian.net",
            "https://b.atlassian.net",
            false
        ));
        assert!(!test_needs_fresh_token(
            "https://a.atlassian.net",
            "https://a.atlassian.net/",
            false
        ));
        assert!(!test_needs_fresh_token(
            "https://a.atlassian.net",
            "https://b.atlassian.net",
            true
        ));
        assert!(!test_needs_fresh_token(
            "",
            "https://b.atlassian.net",
            false
        ));
    }

    #[test]
    fn saving_a_different_site_needs_the_token_again() {
        let err = check_site_change(
            "https://a.atlassian.net",
            "https://b.atlassian.net",
            false,
            true,
        )
        .expect_err("site changed without a token");
        assert_eq!(err.code, "jira_token_required");
        assert!(
            err.message.contains("https://b.atlassian.net"),
            "{}",
            err.message
        );
        assert!(
            err.message.contains("Paste an API token"),
            "{}",
            err.message
        );
        // The same site, a newly typed token, a first save or no saved token are all fine.
        assert!(
            check_site_change(
                "https://a.atlassian.net",
                "https://a.atlassian.net/",
                false,
                true
            )
            .is_ok()
        );
        assert!(
            check_site_change(
                "https://a.atlassian.net",
                "https://b.atlassian.net",
                true,
                true
            )
            .is_ok()
        );
        assert!(check_site_change("", "https://b.atlassian.net", false, true).is_ok());
        assert!(
            check_site_change(
                "https://a.atlassian.net",
                "https://b.atlassian.net",
                false,
                false
            )
            .is_ok()
        );
    }
}
