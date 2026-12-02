//! Git forge abstraction (GitHub via `gh`, GitLab via REST API v4, Bitbucket Cloud via REST API 2.0).
//!
//! Detects the forge from the `origin` remote URL (`github.com`, `gitlab.com`,
//! `bitbucket.org`, or a configured self-hosted host), stores credentials in owner-private
//! files (`gnomcode_platform::write_private_file`), and implements Bitbucket Cloud
//! Pull Request listing, creation, status/Pipelines checks, comments, and merge.

use crate::worktree_session::{PrCheckItem, PrReviewItem, PrSummary};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use thiserror::Error;

/// Default Bitbucket Cloud host.
pub(crate) const BITBUCKET_HOST: &str = "bitbucket.org";

/// Default Bitbucket Cloud REST API 2.0 base URL.
pub(crate) const BITBUCKET_API_BASE: &str = "https://api.bitbucket.org/2.0";

/// Default GitLab host.
pub(crate) const DEFAULT_GITLAB_HOST: &str = "gitlab.com";

/// Supported Git forge kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ForgeKind {
    Github,
    Gitlab,
    Bitbucket,
    Unknown,
}

/// Detected forge metadata for a repository's `origin` remote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteForge {
    pub(crate) kind: ForgeKind,
    pub(crate) host: String,
    pub(crate) project_path: String,
    pub(crate) api_base: String,
}

/// Stored Bitbucket Cloud credentials (workspace + username + API token).
/// Never implements plain `Debug` of the secret token.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct BitbucketConfig {
    #[serde(default)]
    pub(crate) workspace: String,
    pub(crate) username: String,
    pub(crate) token: String,
}

impl fmt::Debug for BitbucketConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BitbucketConfig")
            .field("workspace", &self.workspace)
            .field("username", &self.username)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

/// Non-secret Bitbucket Cloud configuration status returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BitbucketConfigStatus {
    pub(crate) configured: bool,
    pub(crate) workspace: String,
    pub(crate) username: String,
}

/// Structured Pull Request / Merge Request approval state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PrApprovals {
    pub(crate) approved: bool,
    pub(crate) approved_count: u64,
    pub(crate) approvals_required: u64,
    pub(crate) approved_by: Vec<String>,
}

/// Result of inspecting a Bitbucket Cloud Pull Request for a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BitbucketPrStatus {
    pub(crate) existing_pr: Option<PrSummary>,
    pub(crate) approvals: Option<PrApprovals>,
    pub(crate) checks: Vec<PrCheckItem>,
    pub(crate) reviews: Vec<PrReviewItem>,
}

/// Result of testing Bitbucket Cloud credentials.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct BitbucketTestResult {
    pub(crate) ok: bool,
    pub(crate) username: String,
    pub(crate) workspace: String,
    pub(crate) message: String,
}

/// Errors returned by forge detection, credential storage, or Bitbucket API calls.
/// Every message explains what went wrong, why, and how to recover.
#[derive(Debug, Error)]
pub(crate) enum ForgeError {
    #[error(
        "Bitbucket credentials are not configured. Gnomcode needs your Atlassian email (or Bitbucket username) and a Bitbucket API token to access bitbucket.org. Open Gnomcode on your computer, go to Settings > Bitbucket, enter your credentials, and save."
    )]
    BitbucketMissingCredentials,

    #[error(
        "Bitbucket rejected your credentials (HTTP 401). Your Atlassian email or username, or your API token, is invalid, revoked, or expired. API tokens sign in with your Atlassian account email, not your Bitbucket username. Open Settings > Bitbucket, check the email, create a new API token in your Atlassian account, and save it."
    )]
    BitbucketInvalidCredentials,

    #[error(
        "Bitbucket denied this action (HTTP 403). Your API token lacks permission for this action (it needs the {required_scope} scope or equivalent). Create a new API token with read:repository, read:pullrequest, write:pullrequest, and read:pipeline scopes, then update it in Settings > Bitbucket."
    )]
    BitbucketMissingScope { required_scope: String },

    #[error(
        "Bitbucket could not find {project} (HTTP 404). The workspace or repository slug may be wrong, or your credentials cannot access this repository. Check your origin remote URL and confirm your workspace and permissions in Settings > Bitbucket."
    )]
    BitbucketNotFound { project: String },

    #[error(
        "Bitbucket API rate limit reached (HTTP 429). Too many requests were sent in a short window. Wait a minute and try again."
    )]
    BitbucketRateLimited,

    #[error(
        "Could not reach Bitbucket Cloud ({host}). Your network connection may be down, or a VPN or firewall is blocking api.bitbucket.org. Check your internet connection and try again."
    )]
    BitbucketUnreachable { host: String },

    #[error(
        "Bitbucket returned an unexpected error (HTTP {status}): {detail}. Check Bitbucket Cloud status and try again."
    )]
    Api { status: u16, detail: String },

    #[error(
        "Bitbucket refused the request (HTTP {status}): {detail}. The pull request may have unmet approvals, failing builds, a branch restriction, or a merge conflict. Open the pull request in Bitbucket, resolve what it lists, then try again."
    )]
    Refused { status: u16, detail: String },

    #[error(
        "Could not save Bitbucket credentials locally. Check file permissions for your Gnomcode home directory and try again."
    )]
    Persistence,
}

/// Path to the owner-private Bitbucket credential file.
#[must_use]
pub(crate) fn bitbucket_config_path() -> PathBuf {
    gnomcode_platform::gnomcode_home().join("bitbucket-forge.json")
}

/// Loads saved Bitbucket credentials from `path`, returning `None` if absent or incomplete.
#[must_use]
pub(crate) fn load_bitbucket_config_from(path: &Path) -> Option<BitbucketConfig> {
    let bytes = std::fs::read(path).ok()?;
    let cfg: BitbucketConfig = serde_json::from_slice(&bytes).ok()?;
    let username = cfg.username.trim();
    let token = cfg.token.trim();
    if username.is_empty() || token.is_empty() {
        return None;
    }
    Some(BitbucketConfig {
        workspace: cfg.workspace.trim().to_owned(),
        username: username.to_owned(),
        token: token.to_owned(),
    })
}

/// Loads saved Bitbucket credentials from the default owner-private path.
#[must_use]
pub(crate) fn load_bitbucket_config() -> Option<BitbucketConfig> {
    load_bitbucket_config_from(&bitbucket_config_path())
}

/// Returns non-secret Bitbucket configuration status for the UI.
#[must_use]
pub(crate) fn bitbucket_config_status_from(path: &Path) -> BitbucketConfigStatus {
    match load_bitbucket_config_from(path) {
        Some(cfg) => BitbucketConfigStatus {
            configured: true,
            workspace: cfg.workspace,
            username: cfg.username,
        },
        None => BitbucketConfigStatus {
            configured: false,
            workspace: String::new(),
            username: String::new(),
        },
    }
}

/// Saves Bitbucket workspace, username, and API token atomically with owner-only permissions.
pub(crate) fn save_bitbucket_config_at(
    path: &Path,
    workspace: &str,
    username: &str,
    token: &str,
) -> Result<BitbucketConfigStatus, ForgeError> {
    let trimmed_workspace = workspace.trim().to_owned();
    let trimmed_username = username.trim();
    let trimmed_token = token.trim();
    if trimmed_username.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }
    let cfg = BitbucketConfig {
        workspace: trimmed_workspace.clone(),
        username: trimmed_username.to_owned(),
        token: trimmed_token.to_owned(),
    };
    let bytes = serde_json::to_vec(&cfg).map_err(|_| ForgeError::Persistence)?;
    gnomcode_platform::write_private_file(path, &bytes).map_err(|_| ForgeError::Persistence)?;
    Ok(BitbucketConfigStatus {
        configured: true,
        workspace: trimmed_workspace,
        username: trimmed_username.to_owned(),
    })
}

/// Removes saved Bitbucket credentials if present.
pub(crate) fn clear_bitbucket_config_at(path: &Path) -> Result<BitbucketConfigStatus, ForgeError> {
    if path.exists() {
        std::fs::remove_file(path).map_err(|_| ForgeError::Persistence)?;
    }
    Ok(BitbucketConfigStatus {
        configured: false,
        workspace: String::new(),
        username: String::new(),
    })
}

/// Extracts the bare hostname (lowercase, without scheme or path) from a configured host string.
#[must_use]
fn bare_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    let without_scheme = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .unwrap_or(trimmed);
    without_scheme
        .split('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// Detects the forge, host, project path, and API base URL from a Git remote URL.
#[must_use]
pub(crate) fn detect_forge(remote_url: &str, configured_gitlab_host: Option<&str>) -> RemoteForge {
    let Some((host, project_path)) = parse_remote_host_and_path(remote_url) else {
        return RemoteForge {
            kind: ForgeKind::Unknown,
            host: String::new(),
            project_path: String::new(),
            api_base: String::new(),
        };
    };

    let host_lower = host.to_ascii_lowercase();
    let configured_bare = configured_gitlab_host.map(bare_host);

    if host_lower == "github.com" {
        return RemoteForge {
            kind: ForgeKind::Github,
            host: host_lower,
            project_path,
            api_base: String::new(),
        };
    }

    if host_lower == BITBUCKET_HOST {
        return RemoteForge {
            kind: ForgeKind::Bitbucket,
            host: host_lower,
            project_path,
            api_base: BITBUCKET_API_BASE.to_owned(),
        };
    }

    if host_lower == DEFAULT_GITLAB_HOST {
        return RemoteForge {
            kind: ForgeKind::Gitlab,
            host: host_lower,
            project_path,
            api_base: format!("https://{DEFAULT_GITLAB_HOST}/api/v4"),
        };
    }

    if let Some(ref cfg_host) = configured_bare
        && !cfg_host.is_empty()
        && host_lower == *cfg_host
    {
        return RemoteForge {
            kind: ForgeKind::Gitlab,
            host: host_lower.clone(),
            project_path,
            api_base: format!("https://{host_lower}/api/v4"),
        };
    }

    RemoteForge {
        kind: ForgeKind::Unknown,
        host: host_lower,
        project_path,
        api_base: String::new(),
    }
}

/// Parses host and repository path from HTTPS, HTTP, `ssh://`, or SCP-style (`git@host:path`) URLs.
fn parse_remote_host_and_path(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let (host_part, path_part) = if let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
        .or_else(|| trimmed.strip_prefix("ssh://"))
    {
        let (authority, path) = rest.split_once('/')?;
        let host = authority.rsplit('@').next().unwrap_or(authority);
        let host = host.split(':').next().unwrap_or(host);
        (host, path)
    } else if let Some((left, path)) = trimmed.split_once(':') {
        if left.contains('/') {
            return None;
        }
        let host = left.rsplit('@').next().unwrap_or(left);
        (host, path)
    } else {
        return None;
    };

    let host = host_part.trim().to_owned();
    let trimmed_path = path_part
        .trim()
        .trim_start_matches('/')
        .trim_end_matches('/');
    let path = trimmed_path
        .strip_suffix(".git")
        .unwrap_or(trimmed_path)
        .to_owned();

    if host.is_empty() || path.is_empty() {
        return None;
    }
    Some((host, path))
}

/// Splits a Bitbucket `workspace/repo_slug` project path into its two segments.
fn split_bitbucket_repo(project_path: &str) -> Result<(&str, &str), ForgeError> {
    let mut parts = project_path.split('/');
    let workspace = parts.next().unwrap_or("").trim();
    let repo_slug = parts.next().unwrap_or("").trim();
    if workspace.is_empty() || repo_slug.is_empty() || parts.next().is_some() {
        return Err(ForgeError::BitbucketNotFound {
            project: project_path.to_owned(),
        });
    }
    Ok((workspace, repo_slug))
}

/// Percent-encodes a single URI path or query segment.
#[must_use]
fn encode_uri_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 8);
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => {
                use std::fmt::Write as _;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

fn http_client() -> Result<reqwest::Client, ForgeError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })
}

fn map_bitbucket_status_error(
    status: u16,
    body: &str,
    project: &str,
    required_scope: &str,
) -> ForgeError {
    match status {
        401 => ForgeError::BitbucketInvalidCredentials,
        403 => ForgeError::BitbucketMissingScope {
            required_scope: required_scope.to_owned(),
        },
        404 => ForgeError::BitbucketNotFound {
            project: project.to_owned(),
        },
        429 => ForgeError::BitbucketRateLimited,
        _ => {
            let detail = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .or_else(|| v.get("message"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| body.lines().next().unwrap_or("request failed").to_owned());
            let detail: String = detail.chars().take(200).collect();
            if matches!(status, 400 | 409 | 555) {
                ForgeError::Refused { status, detail }
            } else {
                ForgeError::Api { status, detail }
            }
        }
    }
}

/// Verifies Bitbucket Cloud credentials against `/user` and optionally `/workspaces/{workspace}`.
pub(crate) async fn test_bitbucket_connection(
    api_base: &str,
    workspace: &str,
    username: &str,
    token: &str,
) -> Result<BitbucketTestResult, ForgeError> {
    let trimmed_user = username.trim();
    let trimmed_token = token.trim();
    let trimmed_workspace = workspace.trim();
    if trimmed_user.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }

    let client = http_client()?;
    let base = api_base.trim_end_matches('/');
    let user_url = format!("{base}/user");
    let resp = client
        .get(&user_url)
        .basic_auth(trimmed_user, Some(trimmed_token))
        .send()
        .await
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(map_bitbucket_status_error(
            status,
            &body,
            BITBUCKET_HOST,
            "account",
        ));
    }
    let val: Value = serde_json::from_str(&body).map_err(|_| ForgeError::Api {
        status,
        detail: "Invalid JSON response from Bitbucket /user endpoint".to_owned(),
    })?;
    let resolved_user = val
        .get("username")
        .or_else(|| val.get("nickname"))
        .or_else(|| val.get("display_name"))
        .and_then(Value::as_str)
        .unwrap_or(trimmed_user)
        .to_owned();

    if !trimmed_workspace.is_empty() {
        let ws_url = format!(
            "{base}/workspaces/{}",
            encode_uri_component(trimmed_workspace)
        );
        let ws_resp = client
            .get(&ws_url)
            .basic_auth(trimmed_user, Some(trimmed_token))
            .send()
            .await
            .map_err(|_| ForgeError::BitbucketUnreachable {
                host: BITBUCKET_HOST.to_owned(),
            })?;
        let ws_status = ws_resp.status().as_u16();
        let ws_body = ws_resp.text().await.unwrap_or_default();
        if ws_status != 200 {
            return Err(map_bitbucket_status_error(
                ws_status,
                &ws_body,
                &format!("workspace {trimmed_workspace}"),
                "repository",
            ));
        }
    }

    let message = if trimmed_workspace.is_empty() {
        format!("Connected to Bitbucket Cloud as @{resolved_user}.")
    } else {
        format!("Connected to Bitbucket Cloud workspace {trimmed_workspace} as @{resolved_user}.")
    };

    Ok(BitbucketTestResult {
        ok: true,
        username: resolved_user,
        workspace: trimmed_workspace.to_owned(),
        message,
    })
}

/// Maps a Bitbucket commit/pipeline status state to `(status, conclusion)`.
fn map_bitbucket_check_state(raw: &str) -> (&'static str, &'static str) {
    match raw.to_ascii_uppercase().as_str() {
        "SUCCESSFUL" => ("COMPLETED", "SUCCESS"),
        "FAILED" => ("COMPLETED", "FAILURE"),
        "STOPPED" | "EXPIRED" => ("COMPLETED", "CANCELLED"),
        "INPROGRESS" | "CREATED" => ("IN_PROGRESS", ""),
        _ => ("UNKNOWN", ""),
    }
}

/// Fetches Pull Request status, approvals, Bitbucket Pipelines/build checks, and comments for `branch`.
pub(crate) async fn bitbucket_pr_status(
    api_base: &str,
    project_path: &str,
    branch: &str,
    username: &str,
    token: &str,
) -> Result<BitbucketPrStatus, ForgeError> {
    let trimmed_user = username.trim();
    let trimmed_token = token.trim();
    if trimmed_user.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }

    let (workspace, repo_slug) = split_bitbucket_repo(project_path)?;
    let client = http_client()?;
    let base = api_base.trim_end_matches('/');
    let ws = encode_uri_component(workspace);
    let repo = encode_uri_component(repo_slug);

    let escaped_branch = branch.replace('"', "\\\"");
    let query = format!("source.branch.name=\"{escaped_branch}\"");
    // Ask for OPEN pull requests first so a branch with many old merged or declined
    // pull requests never hides its open one; fall back to the full history.
    let mut items: Vec<Value> = Vec::new();
    for states in [
        "state=OPEN",
        "state=OPEN&state=MERGED&state=DECLINED&state=SUPERSEDED",
    ] {
        let list_url = format!(
            "{base}/repositories/{ws}/{repo}/pullrequests?q={}&{states}&pagelen=5",
            encode_uri_component(&query)
        );
        let resp = client
            .get(&list_url)
            .basic_auth(trimmed_user, Some(trimmed_token))
            .send()
            .await
            .map_err(|_| ForgeError::BitbucketUnreachable {
                host: BITBUCKET_HOST.to_owned(),
            })?;
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        if status != 200 {
            return Err(map_bitbucket_status_error(
                status,
                &body,
                project_path,
                "read:pullrequest",
            ));
        }
        let parsed: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({}));
        items = parsed
            .get("values")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !items.is_empty() {
            break;
        }
    }

    let pr = items
        .iter()
        .find(|p| p.get("state").and_then(Value::as_str) == Some("OPEN"))
        .or_else(|| items.first());

    let Some(pr) = pr else {
        return Ok(BitbucketPrStatus {
            existing_pr: None,
            approvals: None,
            checks: Vec::new(),
            reviews: Vec::new(),
        });
    };

    let pr_id = pr.get("id").and_then(Value::as_u64).unwrap_or(0);
    let url = pr
        .pointer("/links/html/href")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let state = match pr.get("state").and_then(Value::as_str).unwrap_or("OPEN") {
        "OPEN" => "OPEN",
        "MERGED" => "MERGED",
        "DECLINED" | "SUPERSEDED" => "CLOSED",
        other => other,
    }
    .to_owned();
    let title: String = pr
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(200)
        .collect();
    let base_branch = pr
        .pointer("/destination/branch/name")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_owned();

    let summary = PrSummary {
        number: pr_id,
        url,
        state,
        title,
        base_branch,
    };

    // Extract approvals from participants when present.
    let approvals = pr
        .get("participants")
        .and_then(Value::as_array)
        .map(|participants| {
            let approved_by: Vec<String> = participants
                .iter()
                .filter(|p| p.get("approved").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(|p| {
                    p.pointer("/user/nickname")
                        .or_else(|| p.pointer("/user/display_name"))
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .collect();
            let approved_count = approved_by.len() as u64;
            PrApprovals {
                approved: approved_count > 0,
                approved_count,
                approvals_required: 0,
                approved_by,
            }
        });

    // Bitbucket Pipelines & commit statuses -> PrCheckItem.
    let checks = {
        let statuses_url =
            format!("{base}/repositories/{ws}/{repo}/pullrequests/{pr_id}/statuses?pagelen=20");
        match client
            .get(&statuses_url)
            .basic_auth(trimmed_user, Some(trimmed_token))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.get("values").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .into_iter()
                .take(20)
                .map(|s| {
                    let name = s
                        .get("name")
                        .or_else(|| s.get("key"))
                        .and_then(Value::as_str)
                        .unwrap_or("Bitbucket Pipeline")
                        .to_owned();
                    let raw_state = s.get("state").and_then(Value::as_str).unwrap_or("UNKNOWN");
                    let (check_status, conclusion) = map_bitbucket_check_state(raw_state);
                    let details_url = s
                        .get("url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    PrCheckItem {
                        name,
                        status: check_status.to_owned(),
                        conclusion: conclusion.to_owned(),
                        details_url,
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    };

    // PR comments -> PrReviewItem (skip deleted comments).
    let reviews = {
        let comments_url =
            format!("{base}/repositories/{ws}/{repo}/pullrequests/{pr_id}/comments?pagelen=30");
        match client
            .get(&comments_url)
            .basic_auth(trimmed_user, Some(trimmed_token))
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v.get("values").and_then(Value::as_array).cloned())
                .unwrap_or_default()
                .into_iter()
                .filter(|c| !c.get("deleted").and_then(Value::as_bool).unwrap_or(false))
                .take(30)
                .filter_map(|c| {
                    let body: String = c
                        .pointer("/content/raw")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(600)
                        .collect();
                    if body.is_empty() {
                        return None;
                    }
                    let author = c
                        .pointer("/user/nickname")
                        .or_else(|| c.pointer("/user/display_name"))
                        .and_then(Value::as_str)
                        .unwrap_or("reviewer")
                        .to_owned();
                    let resolved = c.get("resolution").is_some_and(|r| !r.is_null());
                    let state = if resolved { "RESOLVED" } else { "COMMENTED" }.to_owned();
                    Some(PrReviewItem {
                        author,
                        state,
                        body,
                    })
                })
                .collect(),
            _ => Vec::new(),
        }
    };

    Ok(BitbucketPrStatus {
        existing_pr: Some(summary),
        approvals,
        checks,
        reviews,
    })
}

/// Creates a Bitbucket Cloud Pull Request and returns its HTML URL.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn bitbucket_create_pr(
    api_base: &str,
    project_path: &str,
    username: &str,
    token: &str,
    source_branch: &str,
    target_branch: &str,
    title: &str,
    description: &str,
) -> Result<String, ForgeError> {
    let trimmed_user = username.trim();
    let trimmed_token = token.trim();
    if trimmed_user.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }

    let (workspace, repo_slug) = split_bitbucket_repo(project_path)?;
    let client = http_client()?;
    let base = api_base.trim_end_matches('/');
    let ws = encode_uri_component(workspace);
    let repo = encode_uri_component(repo_slug);
    let url = format!("{base}/repositories/{ws}/{repo}/pullrequests");

    let payload = json!({
        "title": title,
        "description": description,
        "source": { "branch": { "name": source_branch } },
        "destination": { "branch": { "name": target_branch } },
    });

    let resp = client
        .post(&url)
        .basic_auth(trimmed_user, Some(trimmed_token))
        .json(&payload)
        .send()
        .await
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 && status != 201 {
        return Err(map_bitbucket_status_error(
            status,
            &body,
            project_path,
            "write:pullrequest",
        ));
    }

    let val: Value = serde_json::from_str(&body).map_err(|_| ForgeError::Api {
        status,
        detail: "Invalid JSON response from Bitbucket pullrequests endpoint".to_owned(),
    })?;
    val.pointer("/links/html/href")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .filter(|u| !u.is_empty())
        .ok_or_else(|| ForgeError::Api {
            status,
            detail: "Bitbucket created the pull request but did not return its URL".to_owned(),
        })
}

/// Merges an open Bitbucket Cloud Pull Request and returns the merge commit hash if provided.
pub(crate) async fn bitbucket_merge_pr(
    api_base: &str,
    project_path: &str,
    pr_id: u64,
    username: &str,
    token: &str,
    message: Option<&str>,
) -> Result<BitbucketMergeOutcome, ForgeError> {
    let trimmed_user = username.trim();
    let trimmed_token = token.trim();
    if trimmed_user.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }

    let (workspace, repo_slug) = split_bitbucket_repo(project_path)?;
    let client = http_client()?;
    let base = api_base.trim_end_matches('/');
    let ws = encode_uri_component(workspace);
    let repo = encode_uri_component(repo_slug);
    let url = format!("{base}/repositories/{ws}/{repo}/pullrequests/{pr_id}/merge");

    let mut payload = json!({ "close_source_branch": false });
    if let Some(msg) = message.map(str::trim).filter(|m| !m.is_empty()) {
        payload["message"] = json!(msg);
    }

    let resp = client
        .post(&url)
        .basic_auth(trimmed_user, Some(trimmed_token))
        .json(&payload)
        .send()
        .await
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 && status != 202 {
        return Err(map_bitbucket_status_error(
            status,
            &body,
            project_path,
            "write:pullrequest",
        ));
    }

    let val: Value = serde_json::from_str(&body).unwrap_or_else(|_| json!({}));
    let commit = val
        .pointer("/merge_commit/hash")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(BitbucketMergeOutcome {
        commit,
        queued: status == 202,
    })
}

/// Outcome of a merge request. `queued` means Bitbucket accepted it as a background
/// task, so the merge may still fail and the pull request state must be re-read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BitbucketMergeOutcome {
    pub(crate) commit: Option<String>,
    pub(crate) queued: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::{get, post};

    #[test]
    fn detects_bitbucket_github_and_gitlab_remotes() {
        let bb_https = detect_forge("https://bitbucket.org/acme/widget.git", None);
        assert_eq!(bb_https.kind, ForgeKind::Bitbucket);
        assert_eq!(bb_https.host, "bitbucket.org");
        assert_eq!(bb_https.project_path, "acme/widget");
        assert_eq!(bb_https.api_base, BITBUCKET_API_BASE);

        let bb_https_user = detect_forge("https://alice@bitbucket.org/acme/widget.git", None);
        assert_eq!(bb_https_user.kind, ForgeKind::Bitbucket);
        assert_eq!(bb_https_user.project_path, "acme/widget");

        let bb_scp = detect_forge("git@bitbucket.org:acme/widget.git", None);
        assert_eq!(bb_scp.kind, ForgeKind::Bitbucket);
        assert_eq!(bb_scp.project_path, "acme/widget");

        let bb_ssh = detect_forge("ssh://git@bitbucket.org/acme/widget.git", None);
        assert_eq!(bb_ssh.kind, ForgeKind::Bitbucket);
        assert_eq!(bb_ssh.project_path, "acme/widget");

        let gh = detect_forge("git@github.com:org/repo.git", None);
        assert_eq!(gh.kind, ForgeKind::Github);

        let gl = detect_forge("https://gitlab.com/group/repo.git", None);
        assert_eq!(gl.kind, ForgeKind::Gitlab);

        let unknown = detect_forge("https://example.invalid/a/b.git", None);
        assert_eq!(unknown.kind, ForgeKind::Unknown);
    }

    #[test]
    fn bitbucket_config_persists_privately_and_redacts_debug() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("bitbucket-forge.json");

        assert!(!bitbucket_config_status_from(&path).configured);

        let saved =
            save_bitbucket_config_at(&path, "acme", "alice", "bb-secret-123").expect("save config");
        assert!(saved.configured);
        assert_eq!(saved.workspace, "acme");
        assert_eq!(saved.username, "alice");

        let loaded = load_bitbucket_config_from(&path).expect("load config");
        let dbg = format!("{loaded:?}");
        assert!(
            !dbg.contains("bb-secret-123"),
            "token leaked in Debug: {dbg}"
        );
        assert!(dbg.contains("[REDACTED]"));

        let cleared = clear_bitbucket_config_at(&path).expect("clear config");
        assert!(!cleared.configured);
        assert!(load_bitbucket_config_from(&path).is_none());
    }

    async fn spawn_mock(app: Router) -> String {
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
    async fn bitbucket_test_connection_handles_success_and_errors() {
        let app = Router::new()
            .route(
                "/user",
                get(|| async {
                    (
                        StatusCode::OK,
                        axum::Json(json!({ "username": "alice", "display_name": "Alice" })),
                    )
                }),
            )
            .route(
                "/workspaces/acme",
                get(|| async { (StatusCode::OK, axum::Json(json!({ "slug": "acme" }))) }),
            )
            .route(
                "/workspaces/missing",
                get(|| async {
                    (
                        StatusCode::NOT_FOUND,
                        axum::Json(json!({ "error": { "message": "not found" } })),
                    )
                }),
            );
        let base = spawn_mock(app).await;

        let ok = test_bitbucket_connection(&base, "acme", "alice", "app-pass")
            .await
            .expect("connection ok");
        assert!(ok.ok);
        assert_eq!(ok.username, "alice");
        assert!(ok.message.contains("acme"));

        let err = test_bitbucket_connection(&base, "missing", "alice", "app-pass")
            .await
            .expect_err("missing workspace");
        assert!(err.to_string().contains("404"));
        assert!(err.to_string().contains("Settings > Bitbucket"));
    }

    #[tokio::test]
    async fn bitbucket_pr_status_create_and_merge_roundtrip() {
        let app = Router::new()
            .route(
                "/repositories/acme/widget/pullrequests",
                get(|| async {
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "values": [{
                                "id": 42,
                                "title": "Add Bitbucket support",
                                "state": "OPEN",
                                "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/42" } },
                                "destination": { "branch": { "name": "main" } },
                                "participants": [
                                    { "approved": true, "user": { "nickname": "bob" } }
                                ]
                            }]
                        })),
                    )
                })
                .post(|| async {
                    (
                        StatusCode::CREATED,
                        axum::Json(json!({
                            "id": 43,
                            "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/43" } }
                        })),
                    )
                }),
            )
            .route(
                "/repositories/acme/widget/pullrequests/42/statuses",
                get(|| async {
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "values": [
                                { "name": "Bitbucket Pipelines #101", "state": "FAILED", "url": "https://bitbucket.org/acme/widget/pipelines/101" },
                                { "name": "Lint", "state": "SUCCESSFUL", "url": "https://bitbucket.org/acme/widget/pipelines/102" }
                            ]
                        })),
                    )
                }),
            )
            .route(
                "/repositories/acme/widget/pullrequests/42/comments",
                get(|| async {
                    (
                        StatusCode::OK,
                        axum::Json(json!({
                            "values": [
                                { "deleted": false, "user": { "nickname": "carol" }, "content": { "raw": "Please add a rate-limit test." }, "resolution": null },
                                { "deleted": true, "user": { "nickname": "ghost" }, "content": { "raw": "deleted" } }
                            ]
                        })),
                    )
                }),
            )
            .route(
                "/repositories/acme/widget/pullrequests/42/merge",
                post(|| async {
                    (
                        StatusCode::OK,
                        axum::Json(json!({ "merge_commit": { "hash": "abc1234" } })),
                    )
                }),
            );

        let base = spawn_mock(app).await;

        let status = bitbucket_pr_status(&base, "acme/widget", "feat/bb", "alice", "app-pass")
            .await
            .expect("pr status");
        let pr = status.existing_pr.expect("existing pr");
        assert_eq!(pr.number, 42);
        assert_eq!(pr.state, "OPEN");
        assert_eq!(pr.base_branch, "main");
        assert_eq!(
            status.approvals.expect("approvals").approved_by,
            vec!["bob"]
        );
        assert_eq!(status.checks.len(), 2);
        assert_eq!(status.checks[0].conclusion, "FAILURE");
        assert_eq!(status.checks[1].conclusion, "SUCCESS");
        assert_eq!(status.reviews.len(), 1);
        assert_eq!(status.reviews[0].author, "carol");

        let created = bitbucket_create_pr(
            &base,
            "acme/widget",
            "alice",
            "app-pass",
            "feat/new",
            "main",
            "New PR",
            "Body",
        )
        .await
        .expect("create pr");
        assert_eq!(
            created,
            "https://bitbucket.org/acme/widget/pull-requests/43"
        );

        let merged = bitbucket_merge_pr(
            &base,
            "acme/widget",
            42,
            "alice",
            "app-pass",
            Some("Merge #42"),
        )
        .await
        .expect("merge pr");
        assert_eq!(merged.commit.as_deref(), Some("abc1234"));
        assert!(!merged.queued);
    }

    #[tokio::test]
    async fn bitbucket_error_mapping_covers_401_403_404_429_and_network() {
        let app = Router::new()
            .route("/e401/user", get(|| async { StatusCode::UNAUTHORIZED }))
            .route(
                "/e403/repositories/acme/widget/pullrequests",
                post(|| async { StatusCode::FORBIDDEN }),
            )
            .route(
                "/e429/repositories/acme/widget/pullrequests",
                get(|| async { StatusCode::TOO_MANY_REQUESTS }),
            );
        let base = spawn_mock(app).await;

        let err_401 = test_bitbucket_connection(&format!("{base}/e401"), "", "alice", "bad")
            .await
            .expect_err("401");
        assert!(err_401.to_string().contains("401"));
        assert!(err_401.to_string().contains("Settings > Bitbucket"));

        let err_403 = bitbucket_create_pr(
            &format!("{base}/e403"),
            "acme/widget",
            "alice",
            "limited",
            "feat/x",
            "main",
            "T",
            "",
        )
        .await
        .expect_err("403");
        assert!(err_403.to_string().contains("write:pullrequest"));

        let err_429 = bitbucket_pr_status(
            &format!("{base}/e429"),
            "acme/widget",
            "feat/x",
            "alice",
            "ok",
        )
        .await
        .expect_err("429");
        assert!(err_429.to_string().contains("429"));
        assert!(err_429.to_string().contains("Wait a minute"));

        let err_net = test_bitbucket_connection("http://127.0.0.1:1", "", "alice", "ok")
            .await
            .expect_err("network down");
        assert!(
            err_net
                .to_string()
                .contains("Could not reach Bitbucket Cloud")
        );
    }

    #[tokio::test]
    async fn bitbucket_merge_202_is_queued_and_400_explains_recovery() {
        let app = Router::new()
            .route(
                "/q/repositories/acme/widget/pullrequests/7/merge",
                post(|| async { (StatusCode::ACCEPTED, axum::Json(json!({}))) }),
            )
            .route(
                "/r/repositories/acme/widget/pullrequests/7/merge",
                post(|| async {
                    (
                        StatusCode::BAD_REQUEST,
                        axum::Json(json!({ "error": { "message": "Needs 1 approval" } })),
                    )
                }),
            );
        let base = spawn_mock(app).await;
        let queued = bitbucket_merge_pr(&format!("{base}/q"), "acme/widget", 7, "a", "t", None)
            .await
            .expect("queued");
        assert!(queued.queued);
        assert!(queued.commit.is_none());
        let err = bitbucket_merge_pr(&format!("{base}/r"), "acme/widget", 7, "a", "t", None)
            .await
            .expect_err("refused");
        let text = err.to_string();
        assert!(text.contains("Needs 1 approval"));
        assert!(text.contains("Open the pull request in Bitbucket"));
    }

    #[tokio::test]
    async fn bitbucket_status_prefers_open_pr_over_older_history() {
        let app = Router::new().route(
            "/repositories/acme/widget/pullrequests",
            get(|axum::extract::RawQuery(q): axum::extract::RawQuery| async move {
                let q = q.unwrap_or_default();
                let only_open = !q.contains("MERGED");
                let values = if only_open {
                    json!([{ "id": 9, "state": "OPEN", "title": "Open one",
                        "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/9" } },
                        "destination": { "branch": { "name": "main" } } }])
                } else {
                    json!([{ "id": 1, "state": "MERGED", "title": "Old" }])
                };
                axum::Json(json!({ "values": values }))
            }),
        );
        let base = spawn_mock(app).await;
        let status = bitbucket_pr_status(&base, "acme/widget", "feat/x", "a", "t")
            .await
            .expect("status");
        assert_eq!(status.existing_pr.expect("pr").number, 9);
    }
}
