//! Git forge abstraction (GitHub via `gh`, GitLab via REST API v4, Bitbucket Cloud via REST API 2.0).
//!
//! Detects the forge from the `origin` remote URL (`github.com`, `gitlab.com`,
//! `bitbucket.org`, or a configured self-hosted host), stores credentials in owner-private
//! files (`noyce_platform::write_private_file`), and implements Bitbucket Cloud
//! Pull Request listing, creation, status/Pipelines checks, comments, and merge.

use crate::worktree_session::{PrCheckItem, PrReviewItem, PrSummary};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::fmt;
use std::path::Path;
use std::time::Duration;
use thiserror::Error;

/// Default Bitbucket Cloud host.
pub(crate) const BITBUCKET_HOST: &str = "bitbucket.org";

/// Default Bitbucket Cloud REST API 2.0 base URL.
pub(crate) const BITBUCKET_API_BASE: &str = "https://api.bitbucket.org/2.0";

/// Default GitLab host.
pub(crate) const DEFAULT_GITLAB_HOST: &str = "gitlab.com";

/// Bitbucket API token scopes Noyce uses, as Atlassian's token screen names them.
pub(crate) const BITBUCKET_TOKEN_SCOPES: &str = "read:repository:bitbucket, read:pullrequest:bitbucket, write:pullrequest:bitbucket, read:pipeline:bitbucket, read:user:bitbucket and read:workspace:bitbucket";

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
    pub(crate) approved_by_me: bool,
    /// Why the signed-in user cannot approve, when the forge already says so.
    pub(crate) blocked_reason: Option<String>,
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
        "Bitbucket credentials are not configured. Noyce needs your Atlassian account email and a Bitbucket API token to access bitbucket.org. Open Noyce on your computer, go to Settings > Bitbucket, enter your credentials, and save."
    )]
    BitbucketMissingCredentials,

    #[error(
        "Bitbucket rejected your credentials (HTTP 401). Your Atlassian email or your API token is wrong, revoked, or expired. API tokens sign in with your Atlassian account email, not your Bitbucket username. Open Settings > Bitbucket, check the email, create a new API token in your Atlassian account, and save it."
    )]
    BitbucketInvalidCredentials,

    #[error(
        "Bitbucket denied this action (HTTP 403). Your API token is missing the {required_scope} scope, or your account cannot do this in the repository. Create a new API token with the scopes {BITBUCKET_TOKEN_SCOPES}, then save it in Settings > Bitbucket."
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

    #[error("{0}")]
    ApprovalRefused(String),

    #[error(
        "Could not save Bitbucket credentials locally. Check file permissions for your Noyce home directory and try again."
    )]
    Persistence,

    #[error(
        "GitLab token is not configured. Noyce needs a Personal Access Token to talk to {host}. Open Settings > GitLab, paste a token with the api scope, and save."
    )]
    GitlabMissingToken { host: String },

    #[error(
        "GitLab rejected your Personal Access Token (HTTP 401). The token may be invalid, revoked, or expired. Open Settings > GitLab, create a new token with the api scope, and save it."
    )]
    GitlabInvalidToken,

    #[error(
        "GitLab denied this action (HTTP 403). Your Personal Access Token is missing the required api scope or lacks project permissions. Create a token with the api scope in GitLab and update it in Settings > GitLab."
    )]
    GitlabMissingScope,
    #[error(
        "Your GitLab token does not have the api scope. GitLab accepted the token, but Noyce needs the api scope to open, approve and update merge requests. Create a personal access token with the api scope in GitLab, then save it in Settings > GitLab."
    )]
    GitlabTokenLacksApiScope,
    #[error(
        "The GitLab host changed from {saved} to {requested}, so the saved token was not kept. A token only goes to the host it was saved for. Paste a personal access token for {requested}, then save."
    )]
    GitlabHostChangedNeedsToken { saved: String, requested: String },
    #[error(
        "This project's origin remote is on {remote_host}, but Settings > GitLab is set to {configured_host}. Noyce only talks to the GitLab host saved there, so it does not know how to open merge requests here. If {remote_host} is your GitLab server, open Settings > GitLab, enter {remote_host} as the GitLab host, paste a token for it, and save."
    )]
    GitlabHostMismatch {
        remote_host: String,
        configured_host: String,
    },

    #[error(
        "GitLab could not find project {project} (HTTP 404). The remote path may be wrong or your token cannot access this repository. Check the origin remote URL and confirm your token has access."
    )]
    GitlabNotFound { project: String },

    #[error(
        "GitLab already has a merge request for this branch (HTTP 409). Noyce cannot open a second one. Open the existing merge request from the dialog, or close it in GitLab and try again."
    )]
    GitlabMrAlreadyExists,

    #[error(
        "Could not reach GitLab at {host}. The server may be offline, blocked by a VPN or firewall, or using an invalid host URL. Check the host in Settings > GitLab and verify your network connection."
    )]
    GitlabUnreachable { host: String },

    #[error(
        "GitLab returned an unexpected error (HTTP {status}): {detail}. Check the GitLab instance status and try again."
    )]
    GitlabApi { status: u16, detail: String },

    #[error(
        "Could not save GitLab credentials locally. Check file permissions for your Noyce home directory and try again."
    )]
    GitlabPersistence,

    #[error("{}", noyce_core::profiles::fail_closed_error(.integration, .profile_name))]
    ProfileNotConfigured {
        integration: String,
        profile_name: String,
    },
}

const BITBUCKET_SECRET_FILE: &str = "bitbucket-forge.json";
const GITLAB_SECRET_FILE: &str = "gitlab-forge.json";

/// Returns a fail-closed missing-credential error for GitLab scoped to a non-default profile.
#[must_use]
pub(crate) fn missing_gitlab_error(
    host: String,
    profile_id: &str,
    profile_name: &str,
) -> ForgeError {
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        ForgeError::GitlabMissingToken { host }
    } else {
        ForgeError::ProfileNotConfigured {
            integration: "GitLab".to_owned(),
            profile_name: profile_name.to_owned(),
        }
    }
}

/// Returns a fail-closed missing-credential error for Bitbucket scoped to a non-default profile.
#[must_use]
pub(crate) fn missing_bitbucket_error(profile_id: &str, profile_name: &str) -> ForgeError {
    if profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID {
        ForgeError::BitbucketMissingCredentials
    } else {
        ForgeError::ProfileNotConfigured {
            integration: "Bitbucket".to_owned(),
            profile_name: profile_name.to_owned(),
        }
    }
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

/// Loads the pasted Bitbucket credentials for `profile_id` (fail closed for non-default
/// profiles). Settings shows and edits these; requests use [`load_bitbucket_config_for_profile`].
#[must_use]
pub(crate) fn load_saved_bitbucket_config_for_profile(profile_id: &str) -> Option<BitbucketConfig> {
    let path =
        crate::profiles::resolve_profile_secret_file_for_read(profile_id, BITBUCKET_SECRET_FILE)?;
    load_bitbucket_config_from(&path)
}

/// The Bitbucket credentials requests use: the signed-in connection when there is one (its
/// token as `oauth:<token>`, see [`ForgeAuth`]), otherwise the pasted API token.
#[must_use]
pub(crate) fn load_bitbucket_config_for_profile(profile_id: &str) -> Option<BitbucketConfig> {
    let saved = load_saved_bitbucket_config_for_profile(profile_id);
    match crate::connections::current_token(profile_id, crate::connections::Provider::Bitbucket) {
        Some(token) => Some(BitbucketConfig {
            workspace: saved.map(|s| s.workspace).unwrap_or_default(),
            // Bearer requests carry no username; the checks only need it to be present.
            username: "oauth".to_owned(),
            token: format!("{}{token}", crate::connections::OAUTH_PREFIX),
        }),
        None => saved,
    }
}

/// Returns non-secret Bitbucket configuration status for `profile_id`.
#[must_use]
pub(crate) fn bitbucket_config_status_for_profile(profile_id: &str) -> BitbucketConfigStatus {
    match load_saved_bitbucket_config_for_profile(profile_id) {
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

#[cfg(test)]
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

#[cfg(test)]
pub(crate) fn save_bitbucket_config_at(
    path: &Path,
    workspace: &str,
    username: &str,
    token: &str,
) -> Result<BitbucketConfigStatus, ForgeError> {
    let trimmed_workspace = workspace.trim().to_owned();
    let saved = load_bitbucket_config_from(path);
    let trimmed_username = match username.trim() {
        "" => saved
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default(),
        typed => typed.to_owned(),
    };
    // An empty token keeps the saved one for the same account, so the workspace can be
    // changed on its own. A different account always needs its own token.
    let trimmed_token = match token.trim() {
        "" => saved
            .filter(|c| c.username.eq_ignore_ascii_case(&trimmed_username))
            .map(|c| c.token)
            .unwrap_or_default(),
        typed => typed.to_owned(),
    };
    if trimmed_username.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }
    let cfg = BitbucketConfig {
        workspace: trimmed_workspace.clone(),
        username: trimmed_username.clone(),
        token: trimmed_token,
    };
    let bytes = serde_json::to_vec(&cfg).map_err(|_| ForgeError::Persistence)?;
    noyce_platform::write_private_file(path, &bytes).map_err(|_| ForgeError::Persistence)?;
    Ok(BitbucketConfigStatus {
        configured: true,
        workspace: trimmed_workspace,
        username: trimmed_username,
    })
}

/// Saves Bitbucket credentials atomically for `profile_id` with owner-only permissions.
pub(crate) fn save_bitbucket_config_for_profile(
    profile_id: &str,
    workspace: &str,
    username: &str,
    token: &str,
) -> Result<BitbucketConfigStatus, ForgeError> {
    let trimmed_workspace = workspace.trim().to_owned();
    let saved = load_saved_bitbucket_config_for_profile(profile_id);
    let trimmed_username = match username.trim() {
        "" => saved
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default(),
        typed => typed.to_owned(),
    };
    let trimmed_token = match token.trim() {
        "" => saved
            .filter(|c| c.username.eq_ignore_ascii_case(&trimmed_username))
            .map(|c| c.token)
            .unwrap_or_default(),
        typed => typed.to_owned(),
    };
    if trimmed_username.is_empty() || trimmed_token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }
    let cfg = BitbucketConfig {
        workspace: trimmed_workspace.clone(),
        username: trimmed_username.clone(),
        token: trimmed_token,
    };
    let bytes = serde_json::to_vec(&cfg).map_err(|_| ForgeError::Persistence)?;
    crate::profiles::write_profile_secret_file(profile_id, BITBUCKET_SECRET_FILE, &bytes)
        .map_err(|_| ForgeError::Persistence)?;
    Ok(BitbucketConfigStatus {
        configured: true,
        workspace: trimmed_workspace,
        username: trimmed_username,
    })
}

/// Removes saved Bitbucket credentials for `profile_id` if present.
pub(crate) fn clear_bitbucket_config_for_profile(
    profile_id: &str,
) -> Result<BitbucketConfigStatus, ForgeError> {
    crate::profiles::remove_profile_secret_file(profile_id, BITBUCKET_SECRET_FILE)
        .map_err(|_| ForgeError::Persistence)?;
    Ok(BitbucketConfigStatus {
        configured: false,
        workspace: String::new(),
        username: String::new(),
    })
}

#[cfg(test)]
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
        let api_base = configured_gitlab_host
            .filter(|raw| bare_host(raw) == DEFAULT_GITLAB_HOST)
            .map(api_base_for_host)
            .unwrap_or_else(|| api_base_for_host(DEFAULT_GITLAB_HOST));
        return RemoteForge {
            kind: ForgeKind::Gitlab,
            host: host_lower,
            project_path,
            api_base,
        };
    }

    if let Some(ref cfg_host) = configured_bare
        && !cfg_host.is_empty()
        && host_lower == *cfg_host
    {
        let api_base = configured_gitlab_host
            .map(api_base_for_host)
            .unwrap_or_else(|| api_base_for_host(&host_lower));
        return RemoteForge {
            kind: ForgeKind::Gitlab,
            host: host_lower,
            project_path,
            api_base,
        };
    }

    RemoteForge {
        kind: ForgeKind::Unknown,
        host: host_lower,
        project_path,
        api_base: String::new(),
    }
}

/// Explains a GitLab project Noyce cannot match to the saved GitLab host.
///
/// Returns an error when the remote is on no host Noyce knows, a GitLab host is saved, and
/// the remote looks like GitLab: its host names GitLab, or the saved host is a self-hosted
/// server. Without this the request would fall through to the GitHub CLI and report a
/// misleading `gh` error.
#[must_use]
pub(crate) fn gitlab_host_mismatch(
    remote_url: &str,
    configured_gitlab_host: Option<&str>,
) -> Option<ForgeError> {
    let configured = configured_gitlab_host?;
    let detected = detect_forge(remote_url, Some(configured));
    if detected.kind != ForgeKind::Unknown || detected.host.is_empty() {
        return None;
    }
    let self_hosted = bare_host(configured) != DEFAULT_GITLAB_HOST;
    if !self_hosted && !detected.host.contains("gitlab") {
        return None;
    }
    Some(ForgeError::GitlabHostMismatch {
        remote_host: detected.host,
        configured_host: normalize_host(configured),
    })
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
        // The ssh port is not the web/API port, so drop it; http(s) keeps it.
        let host = if trimmed.starts_with("ssh://") {
            host.split(':').next().unwrap_or(host)
        } else {
            host
        };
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
pub(crate) fn split_bitbucket_repo(project_path: &str) -> Result<(&str, &str), ForgeError> {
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
pub(crate) fn encode_uri_component(raw: &str) -> String {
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

/// How a forge request proves who it is. A pasted token goes as before (GitLab `PRIVATE-TOKEN`,
/// Bitbucket basic auth with the account email); a signed-in connection's token arrives as
/// `oauth:<token>` and goes as `Authorization: Bearer`.
pub(crate) trait ForgeAuth {
    fn gitlab_auth(self, token: &str) -> Self;
    fn bitbucket_auth(self, user: &str, token: &str) -> Self;
}

impl ForgeAuth for reqwest::RequestBuilder {
    fn gitlab_auth(self, token: &str) -> Self {
        match crate::connections::split_oauth(token) {
            Some(bearer) => self.bearer_auth(bearer),
            None => self.header("PRIVATE-TOKEN", token),
        }
    }

    fn bitbucket_auth(self, user: &str, token: &str) -> Self {
        match crate::connections::split_oauth(token) {
            Some(bearer) => self.bearer_auth(bearer),
            None => self.basic_auth(user, Some(token)),
        }
    }
}

fn http_client() -> Result<reqwest::Client, ForgeError> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })
}

pub(crate) fn map_bitbucket_status_error(
    status: u16,
    body: &str,
    project: &str,
    required_scope: &str,
    action: &str,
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
                .unwrap_or_else(|| match body.lines().next().map(str::trim) {
                    Some(line) if !line.is_empty() => line.to_owned(),
                    _ if matches!(status, 400 | 409) => format!(
                        "Bitbucket gave no reason for refusing to {action}. The pull request may need approvals or have conflicts, or the token may lack the {required_scope} scope. Open the pull request on Bitbucket to see what blocks it"
                    ),
                    _ => "request failed".to_owned(),
                });
            let detail: String = detail.chars().take(260).collect();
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
        .bitbucket_auth(trimmed_user, trimmed_token)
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
            "read:user:bitbucket",
            "check your account",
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
            .bitbucket_auth(trimmed_user, trimmed_token)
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
                "read:workspace:bitbucket",
                "check the workspace",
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
            .bitbucket_auth(trimmed_user, trimmed_token)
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
                "read:pullrequest:bitbucket",
                "read the pull request",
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

    let listed = items
        .iter()
        .find(|p| p.get("state").and_then(Value::as_str) == Some("OPEN"))
        .or_else(|| items.first());

    // The list endpoint can lag behind a merge, so read the pull request itself, which is current.
    let open_id = listed
        .filter(|p| p.get("state").and_then(Value::as_str) == Some("OPEN"))
        .and_then(|p| p.get("id").and_then(Value::as_u64));
    let fresh = match open_id {
        Some(id) => {
            let detail_url = format!("{base}/repositories/{ws}/{repo}/pullrequests/{id}");
            match client
                .get(&detail_url)
                .bitbucket_auth(trimmed_user, trimmed_token)
                .send()
                .await
            {
                Ok(r) if r.status().is_success() => r.json::<Value>().await.ok(),
                _ => None,
            }
        }
        None => None,
    };
    let pr = fresh
        .as_ref()
        .filter(|p| p.get("state").is_some())
        .or(listed);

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
        is_draft: pr.get("draft").and_then(Value::as_bool).unwrap_or(false),
    };

    // Who is asking, so the pane can show "approved by you" (best-effort).
    let viewer_uuid = match client
        .get(format!("{base}/user"))
        .bitbucket_auth(trimmed_user, trimmed_token)
        .send()
        .await
    {
        Ok(r) if r.status().is_success() => r
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v.get("uuid").and_then(Value::as_str).map(str::to_owned)),
        _ => None,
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
            let me_uuid = viewer_uuid.as_deref();
            let is_me = |p: &Value| {
                me_uuid.is_some_and(|me| p.pointer("/user/uuid").and_then(Value::as_str) == Some(me))
            };
            let approved_by_me = participants
                .iter()
                .any(|p| is_me(p) && p.get("approved").and_then(Value::as_bool) == Some(true));
            let blocked_reason = (me_uuid.is_some()
                && pr.pointer("/author/uuid").and_then(Value::as_str) == me_uuid)
                .then(|| {
                    "You opened this pull request, and Bitbucket does not let authors approve their own work.".to_owned()
                });
            PrApprovals {
                approved: approved_count > 0,
                approved_count,
                approvals_required: 0,
                approved_by,
                approved_by_me,
                blocked_reason,
            }
        });

    // Bitbucket Pipelines & commit statuses -> PrCheckItem.
    let checks = {
        let statuses_url =
            format!("{base}/repositories/{ws}/{repo}/pullrequests/{pr_id}/statuses?pagelen=20");
        match client
            .get(&statuses_url)
            .bitbucket_auth(trimmed_user, trimmed_token)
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
            .bitbucket_auth(trimmed_user, trimmed_token)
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
#[cfg_attr(not(test), allow(dead_code))]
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
    bitbucket_create_pr_as(
        api_base,
        project_path,
        (username, token),
        (source_branch, target_branch),
        title,
        description,
        false,
    )
    .await
}

/// [`bitbucket_create_pr`], opening the pull request as a draft when `draft` is set.
pub(crate) async fn bitbucket_create_pr_as(
    api_base: &str,
    project_path: &str,
    (username, token): (&str, &str),
    (source_branch, target_branch): (&str, &str),
    title: &str,
    description: &str,
    draft: bool,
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

    let mut payload = json!({
        "title": title,
        "description": description,
        "source": { "branch": { "name": source_branch } },
        "destination": { "branch": { "name": target_branch } },
    });
    if draft {
        payload["draft"] = json!(true);
    }

    let resp = client
        .post(&url)
        .bitbucket_auth(trimmed_user, trimmed_token)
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
            "write:pullrequest:bitbucket",
            "create the pull request",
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
        .bitbucket_auth(trimmed_user, trimmed_token)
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
            "write:pullrequest:bitbucket",
            "merge the pull request",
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

/// Sets or clears the draft flag of a Bitbucket Cloud pull request.
pub(crate) async fn bitbucket_set_draft(
    api_base: &str,
    project_path: &str,
    pr_id: u64,
    username: &str,
    token: &str,
    draft: bool,
) -> Result<(), ForgeError> {
    let (user, token) = (username.trim(), token.trim());
    if user.is_empty() || token.is_empty() {
        return Err(ForgeError::BitbucketMissingCredentials);
    }
    let (workspace, repo_slug) = split_bitbucket_repo(project_path)?;
    let url = format!(
        "{}/repositories/{}/{}/pullrequests/{pr_id}",
        api_base.trim_end_matches('/'),
        encode_uri_component(workspace),
        encode_uri_component(repo_slug)
    );
    let resp = http_client()?
        .put(&url)
        .bitbucket_auth(user, token)
        .json(&json!({ "draft": draft }))
        .send()
        .await
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })?;
    let status = resp.status().as_u16();
    if status == 200 {
        return Ok(());
    }
    let body = resp.text().await.unwrap_or_default();
    Err(map_bitbucket_status_error(
        status,
        &body,
        project_path,
        "write:pullrequest:bitbucket",
        "change the draft state",
    ))
}

/// Sets or clears the draft state of a GitLab merge request by editing its title prefix.
pub(crate) async fn gitlab_set_draft(
    api_base: &str,
    project_path: &str,
    iid: u64,
    token: &str,
    draft: bool,
) -> Result<(), ForgeError> {
    let token = token.trim();
    if token.is_empty() {
        return Err(ForgeError::GitlabMissingToken {
            host: host_from_api_base(api_base),
        });
    }
    let client = gitlab_http_client()?;
    let url = format!(
        "{}/projects/{}/merge_requests/{iid}",
        api_base.trim_end_matches('/'),
        encode_project_path(project_path)
    );
    let unreachable = || ForgeError::GitlabUnreachable {
        host: host_from_api_base(api_base),
    };
    let current = client
        .get(&url)
        .gitlab_auth(token)
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = current.status().as_u16();
    let body = current.text().await.unwrap_or_default();
    if status != 200 {
        return Err(map_status_error(status, &body, project_path));
    }
    let title = serde_json::from_str::<Value>(&body)
        .ok()
        .and_then(|v| v.get("title").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_default();
    let bare = ["Draft:", "[Draft]", "(Draft)"]
        .iter()
        .find_map(|p| title.strip_prefix(p))
        .unwrap_or(&title)
        .trim_start();
    let new_title = if draft {
        format!("Draft: {bare}")
    } else {
        bare.to_owned()
    };
    let resp = client
        .put(&url)
        .gitlab_auth(token)
        .json(&json!({ "title": new_title }))
        .send()
        .await
        .map_err(|_| unreachable())?;
    let status = resp.status().as_u16();
    if status == 200 {
        return Ok(());
    }
    let body = resp.text().await.unwrap_or_default();
    Err(map_status_error(status, &body, project_path))
}

/// Approves (or, with `revoke`, withdraws approval of) an open Bitbucket Cloud pull request.
pub(crate) async fn bitbucket_approve_pr(
    api_base: &str,
    project_path: &str,
    pr_id: u64,
    username: &str,
    token: &str,
    revoke: bool,
) -> Result<(), ForgeError> {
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
    let url = format!("{base}/repositories/{ws}/{repo}/pullrequests/{pr_id}/approve");
    let request = if revoke {
        client.delete(&url)
    } else {
        client.post(&url)
    };
    let resp = request
        .bitbucket_auth(trimmed_user, trimmed_token)
        .send()
        .await
        .map_err(|_| ForgeError::BitbucketUnreachable {
            host: BITBUCKET_HOST.to_owned(),
        })?;
    let status = resp.status().as_u16();
    if matches!(status, 200 | 201 | 204) {
        return Ok(());
    }
    let body = resp.text().await.unwrap_or_default();
    Err(map_bitbucket_approval_error(
        status,
        &body,
        project_path,
        revoke,
    ))
}

fn map_bitbucket_approval_error(
    status: u16,
    body: &str,
    project_path: &str,
    revoke: bool,
) -> ForgeError {
    let lower = body.to_ascii_lowercase();
    let closed = ["merged", "declined", "superseded", "not open"]
        .iter()
        .any(|word| lower.contains(word));
    match status {
        400 | 409 if closed => closed_refusal("Bitbucket", "pull request"),
        400 | 409 if lower.contains("already") => already_refusal("Bitbucket", revoke),
        400 if !revoke => own_pr_refusal("Bitbucket", "pull request"),
        401 => ForgeError::BitbucketInvalidCredentials,
        403 => ForgeError::BitbucketMissingScope {
            required_scope: "write:pullrequest:bitbucket".to_owned(),
        },
        404 => ForgeError::BitbucketNotFound {
            project: project_path.to_owned(),
        },
        429 => ForgeError::BitbucketRateLimited,
        _ => map_bitbucket_status_error(
            status,
            body,
            project_path,
            "write:pullrequest:bitbucket",
            if revoke {
                "remove your approval"
            } else {
                "approve the pull request"
            },
        ),
    }
}

/// Approves (or, with `revoke`, withdraws approval of) an open GitLab merge request.
pub(crate) async fn gitlab_approve_mr(
    api_base: &str,
    project_path: &str,
    iid: u64,
    token: &str,
    revoke: bool,
) -> Result<(), ForgeError> {
    let trimmed_token = token.trim();
    if trimmed_token.is_empty() {
        return Err(ForgeError::GitlabMissingToken {
            host: host_from_api_base(api_base),
        });
    }
    let client = gitlab_http_client()?;
    let encoded = encode_project_path(project_path);
    let base = api_base.trim_end_matches('/');
    let action = if revoke { "unapprove" } else { "approve" };
    let resp = client
        .post(format!(
            "{base}/projects/{encoded}/merge_requests/{iid}/{action}"
        ))
        .gitlab_auth(trimmed_token)
        .send()
        .await
        .map_err(|_| ForgeError::GitlabUnreachable {
            host: host_from_api_base(base),
        })?;
    let status = resp.status().as_u16();
    if matches!(status, 200 | 201 | 204) {
        return Ok(());
    }
    let body = resp.text().await.unwrap_or_default();
    Err(map_gitlab_approval_error(
        status,
        &body,
        project_path,
        revoke,
    ))
}

fn map_gitlab_approval_error(
    status: u16,
    body: &str,
    project_path: &str,
    revoke: bool,
) -> ForgeError {
    match status {
        401 | 403 if !revoke => ForgeError::ApprovalRefused(format!(
            "GitLab did not accept your approval (HTTP {status}). Either you opened this merge request and project rules stop authors approving it, or your token lacks the api scope. Ask a teammate to approve it, or create a token with the api scope and update it in Settings > GitLab."
        )),
        405 => closed_refusal("GitLab", "merge request"),
        409 => already_refusal("GitLab", revoke),
        429 => rate_limit_refusal("GitLab"),
        _ => map_status_error(status, body, project_path),
    }
}

/// Maps `gh pr review` failure output to an explained refusal. Never echoes `gh` output.
pub(crate) fn github_approval_error(output: &str) -> ForgeError {
    let lower = output.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["own pull request", "your own"]) {
        own_pr_refusal("GitHub", "pull request")
    } else if has(&["already"]) {
        already_refusal("GitHub", false)
    } else if has(&["closed", "merged"]) {
        closed_refusal("GitHub", "pull request")
    } else if has(&["rate limit", "http 429", "secondary rate"]) {
        rate_limit_refusal("GitHub")
    } else if has(&[
        "http 403",
        "resource not accessible",
        "must have",
        "permission",
        "scope",
    ]) {
        ForgeError::ApprovalRefused(
            "GitHub did not accept your approval (HTTP 403). Your GitHub CLI sign-in cannot review this repository: it may lack the repo scope, or you may not have access. Run gh auth refresh -s repo in a terminal, or ask for access to the repository, then try again.".to_owned(),
        )
    } else if has(&["http 401", "auth login", "not logged", "bad credentials"]) {
        ForgeError::ApprovalRefused(
            "GitHub rejected the GitHub CLI sign-in (HTTP 401). The login is missing or expired. Run gh auth login in a terminal, then try again.".to_owned(),
        )
    } else if has(&[
        "could not resolve",
        "dial tcp",
        "error connecting",
        "timeout",
        "timed out",
        "network",
    ]) {
        ForgeError::ApprovalRefused(
            "Could not reach GitHub. Your network connection may be down, or a VPN or firewall is blocking api.github.com. Check your connection and try again.".to_owned(),
        )
    } else {
        ForgeError::ApprovalRefused(
            "GitHub did not accept the approval. The pull request may have changed or been closed since this panel loaded. Refresh the pull request status, or open it on GitHub to approve there.".to_owned(),
        )
    }
}

/// GitHub cannot withdraw an approval through `gh`, so say so instead of guessing.
pub(crate) fn github_unapprove_unsupported() -> ForgeError {
    ForgeError::ApprovalRefused(
        "GitHub does not let Noyce remove an approval. GitHub only supports dismissing a review, which needs repository admin rights. Open the pull request on GitHub and use Dismiss review there.".to_owned(),
    )
}

fn own_pr_refusal(forge: &str, noun: &str) -> ForgeError {
    ForgeError::ApprovalRefused(format!(
        "{forge} did not accept your approval. You opened this {noun}, and {forge} does not let authors approve their own work. Ask a teammate to approve it."
    ))
}

fn already_refusal(forge: &str, revoke: bool) -> ForgeError {
    ForgeError::ApprovalRefused(if revoke {
        format!(
            "{forge} has no approval from you to remove. Refresh the status to see the current approvals."
        )
    } else {
        format!(
            "{forge} already has your approval, so nothing changed. Refresh the status to see the current approvals."
        )
    })
}

fn closed_refusal(forge: &str, noun: &str) -> ForgeError {
    ForgeError::ApprovalRefused(format!(
        "{forge} did not accept the change because this {noun} is no longer open. Approvals only apply to open work. Refresh the status, or reopen it on {forge} if it needs another review."
    ))
}

fn rate_limit_refusal(forge: &str) -> ForgeError {
    ForgeError::ApprovalRefused(format!(
        "{forge} rate limit reached. Too many requests were sent in a short window. Wait a minute and try again."
    ))
}

/// Outcome of a merge request. `queued` means Bitbucket accepted it as a background
/// task, so the merge may still fail and the pull request state must be re-read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BitbucketMergeOutcome {
    pub(crate) commit: Option<String>,
    pub(crate) queued: bool,
}

fn gitlab_http_client() -> Result<reqwest::Client, ForgeError> {
    http_client().map_err(|_| ForgeError::GitlabUnreachable {
        host: DEFAULT_GITLAB_HOST.to_owned(),
    })
}

/// Stored GitLab credentials (host + Personal Access Token).
/// Never implements plain `Debug` of the token.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct GitLabConfig {
    pub(crate) host: String,
    pub(crate) token: String,
}

impl fmt::Debug for GitLabConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitLabConfig")
            .field("host", &self.host)
            .field("token", &"[REDACTED]")
            .finish()
    }
}

/// Non-secret GitLab configuration status returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GitLabConfigStatus {
    pub(crate) configured: bool,
    pub(crate) host: String,
}

/// Result of inspecting a GitLab Merge Request for a branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitLabMrStatus {
    pub(crate) existing_pr: Option<PrSummary>,
    pub(crate) approvals: Option<PrApprovals>,
    pub(crate) checks: Vec<PrCheckItem>,
    pub(crate) reviews: Vec<PrReviewItem>,
}

/// Result of testing a GitLab Personal Access Token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct GitLabTestResult {
    pub(crate) ok: bool,
    pub(crate) username: String,
    pub(crate) host: String,
    pub(crate) message: String,
}

/// Normalizes a user-supplied GitLab host (strips trailing slashes; defaults to `gitlab.com`).
#[must_use]
pub(crate) fn normalize_host(raw: &str) -> String {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        DEFAULT_GITLAB_HOST.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Recovers the display host (`git.corp:8443`) from an API base URL (`https://git.corp:8443/api/v4`).
#[must_use]
pub(crate) fn host_from_api_base(api_base: &str) -> String {
    let trimmed = api_base.trim().trim_end_matches('/');
    let without_api = trimmed.strip_suffix("/api/v4").unwrap_or(trimmed);
    without_api
        .strip_prefix("https://")
        .or_else(|| without_api.strip_prefix("http://"))
        .unwrap_or(without_api)
        .to_owned()
}

/// Picks the host and token for a connection test. A saved token is reused only when the
/// host being tested is the saved host, so it is never sent to a different server.
pub(crate) fn resolve_test_credentials(
    saved: Option<&GitLabConfig>,
    host: &str,
    token: &str,
) -> Result<(String, String), ForgeError> {
    let host = if host.trim().is_empty() {
        saved.map_or_else(|| DEFAULT_GITLAB_HOST.to_owned(), |c| c.host.clone())
    } else {
        normalize_host(host)
    };
    let token = token.trim();
    if !token.is_empty() {
        return Ok((host, token.to_owned()));
    }
    match saved {
        Some(cfg) if same_gitlab_server(&cfg.host, &host) => Ok((host, cfg.token.clone())),
        _ => Err(ForgeError::GitlabMissingToken { host }),
    }
}

/// Builds the GitLab REST API v4 base URL from a configured host or bare hostname.
#[must_use]
pub(crate) fn api_base_for_host(host: &str) -> String {
    let normalized = normalize_host(host);
    if normalized.starts_with("http://") || normalized.starts_with("https://") {
        format!("{normalized}/api/v4")
    } else {
        format!("https://{normalized}/api/v4")
    }
}

/// Loads saved GitLab credentials from `path`, returning `None` if absent or invalid.
#[must_use]
pub(crate) fn load_gitlab_config_from(path: &Path) -> Option<GitLabConfig> {
    let bytes = std::fs::read(path).ok()?;
    let cfg: GitLabConfig = serde_json::from_slice(&bytes).ok()?;
    if cfg.token.trim().is_empty() {
        return None;
    }
    Some(GitLabConfig {
        host: normalize_host(&cfg.host),
        token: cfg.token.trim().to_owned(),
    })
}

/// Loads the pasted GitLab credentials for `profile_id` (fail closed for non-default
/// profiles). Settings shows and edits these; requests use [`load_gitlab_config_for_profile`].
#[must_use]
pub(crate) fn load_saved_gitlab_config_for_profile(profile_id: &str) -> Option<GitLabConfig> {
    let path =
        crate::profiles::resolve_profile_secret_file_for_read(profile_id, GITLAB_SECRET_FILE)?;
    load_gitlab_config_from(&path)
}

/// The GitLab credentials requests use. Signing in covers gitlab.com; a pasted token for a
/// self-hosted server keeps that server. Otherwise the signed-in connection (its token as
/// `oauth:<token>`, see [`ForgeAuth`]) wins over a pasted gitlab.com token.
#[must_use]
pub(crate) fn load_gitlab_config_for_profile(profile_id: &str) -> Option<GitLabConfig> {
    let saved = load_saved_gitlab_config_for_profile(profile_id);
    if saved
        .as_ref()
        .is_some_and(|cfg| !same_gitlab_server(&cfg.host, DEFAULT_GITLAB_HOST))
    {
        return saved;
    }
    match crate::connections::current_token(profile_id, crate::connections::Provider::Gitlab) {
        Some(token) => Some(GitLabConfig {
            host: DEFAULT_GITLAB_HOST.to_owned(),
            token: format!("{}{token}", crate::connections::OAUTH_PREFIX),
        }),
        None => saved,
    }
}

/// Returns non-secret GitLab configuration status for `profile_id`.
#[must_use]
pub(crate) fn gitlab_config_status_for_profile(profile_id: &str) -> GitLabConfigStatus {
    match load_saved_gitlab_config_for_profile(profile_id) {
        Some(cfg) => GitLabConfigStatus {
            configured: true,
            host: cfg.host,
        },
        None => GitLabConfigStatus {
            configured: false,
            host: DEFAULT_GITLAB_HOST.to_owned(),
        },
    }
}

#[cfg(test)]
pub(crate) fn gitlab_config_status_from(path: &Path) -> GitLabConfigStatus {
    match load_gitlab_config_from(path) {
        Some(cfg) => GitLabConfigStatus {
            configured: true,
            host: cfg.host,
        },
        None => GitLabConfigStatus {
            configured: false,
            host: DEFAULT_GITLAB_HOST.to_owned(),
        },
    }
}

#[cfg(test)]
pub(crate) fn save_gitlab_config_at(
    path: &Path,
    host: &str,
    token: &str,
) -> Result<GitLabConfigStatus, ForgeError> {
    let normalized_host = normalize_host(host);
    let trimmed_token = token.trim();
    // An empty token keeps the saved one only for the same server, so a saved token is
    // never paired with, and later sent to, a different address.
    let token_to_save = if trimmed_token.is_empty() {
        match load_gitlab_config_from(path) {
            Some(saved) if !same_gitlab_server(&saved.host, &normalized_host) => {
                return Err(ForgeError::GitlabHostChangedNeedsToken {
                    saved: saved.host,
                    requested: normalized_host,
                });
            }
            saved => saved.map(|c| c.token),
        }
    } else {
        Some(trimmed_token.to_owned())
    };
    let Some(token_to_save) = token_to_save else {
        return Err(ForgeError::GitlabMissingToken {
            host: normalized_host,
        });
    };
    let cfg = GitLabConfig {
        host: normalized_host.clone(),
        token: token_to_save,
    };
    let bytes = serde_json::to_vec(&cfg).map_err(|_| ForgeError::GitlabPersistence)?;
    noyce_platform::write_private_file(path, &bytes).map_err(|_| ForgeError::GitlabPersistence)?;
    Ok(GitLabConfigStatus {
        configured: true,
        host: normalized_host,
    })
}

/// Whether two configured hosts name the same GitLab API address, scheme and port included.
#[must_use]
pub(crate) fn same_gitlab_server(a: &str, b: &str) -> bool {
    api_base_for_host(a).eq_ignore_ascii_case(&api_base_for_host(b))
}

/// Saves GitLab host and PAT atomically for `profile_id` with owner-only file permissions.
pub(crate) fn save_gitlab_config_for_profile(
    profile_id: &str,
    host: &str,
    token: &str,
) -> Result<GitLabConfigStatus, ForgeError> {
    let normalized_host = normalize_host(host);
    let trimmed_token = token.trim();
    let token_to_save = if trimmed_token.is_empty() {
        match load_saved_gitlab_config_for_profile(profile_id) {
            Some(saved) if !same_gitlab_server(&saved.host, &normalized_host) => {
                return Err(ForgeError::GitlabHostChangedNeedsToken {
                    saved: saved.host,
                    requested: normalized_host,
                });
            }
            saved => saved.map(|c| c.token),
        }
    } else {
        Some(trimmed_token.to_owned())
    };
    let Some(token_to_save) = token_to_save else {
        return Err(ForgeError::GitlabMissingToken {
            host: normalized_host,
        });
    };
    let cfg = GitLabConfig {
        host: normalized_host.clone(),
        token: token_to_save,
    };
    let bytes = serde_json::to_vec(&cfg).map_err(|_| ForgeError::GitlabPersistence)?;
    crate::profiles::write_profile_secret_file(profile_id, GITLAB_SECRET_FILE, &bytes)
        .map_err(|_| ForgeError::GitlabPersistence)?;
    Ok(GitLabConfigStatus {
        configured: true,
        host: normalized_host,
    })
}

/// Removes saved GitLab credentials for `profile_id` if present.
pub(crate) fn clear_gitlab_config_for_profile(
    profile_id: &str,
) -> Result<GitLabConfigStatus, ForgeError> {
    crate::profiles::remove_profile_secret_file(profile_id, GITLAB_SECRET_FILE)
        .map_err(|_| ForgeError::GitlabPersistence)?;
    Ok(GitLabConfigStatus {
        configured: false,
        host: DEFAULT_GITLAB_HOST.to_owned(),
    })
}

#[cfg(test)]
pub(crate) fn clear_gitlab_config_at(path: &Path) -> Result<GitLabConfigStatus, ForgeError> {
    if path.exists() {
        std::fs::remove_file(path).map_err(|_| ForgeError::GitlabPersistence)?;
    }
    Ok(GitLabConfigStatus {
        configured: false,
        host: DEFAULT_GITLAB_HOST.to_owned(),
    })
}

/// Percent-encodes a GitLab project path (`group/sub/repo` -> `group%2Fsub%2Frepo`).
#[must_use]
pub(crate) fn encode_project_path(project_path: &str) -> String {
    let mut out = String::with_capacity(project_path.len() + 8);
    for b in project_path.bytes() {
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

pub(crate) fn map_status_error(status: u16, body: &str, project: &str) -> ForgeError {
    match status {
        401 => ForgeError::GitlabInvalidToken,
        403 => ForgeError::GitlabMissingScope,
        404 => ForgeError::GitlabNotFound {
            project: project.to_owned(),
        },
        _ => {
            let detail = serde_json::from_str::<Value>(body)
                .ok()
                .and_then(|v| {
                    v.get("message")
                        .or_else(|| v.get("error"))
                        .map(|m| match m {
                            Value::String(s) => s.clone(),
                            Value::Array(arr) => arr
                                .iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join("; "),
                            other => other.to_string(),
                        })
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| body.lines().next().unwrap_or("request failed").to_owned());
            ForgeError::GitlabApi {
                status,
                detail: detail.chars().take(200).collect(),
            }
        }
    }
}

/// Verifies a GitLab Personal Access Token against `/api/v4/user` and checks token scopes when available.
pub(crate) async fn test_gitlab_connection(
    api_base: &str,
    host: &str,
    token: &str,
) -> Result<GitLabTestResult, ForgeError> {
    let trimmed_token = token.trim();
    if trimmed_token.is_empty() {
        return Err(ForgeError::GitlabMissingToken {
            host: normalize_host(host),
        });
    }
    let client = gitlab_http_client()?;
    let user_url = format!("{}/user", api_base.trim_end_matches('/'));
    let resp = client
        .get(&user_url)
        .gitlab_auth(trimmed_token)
        .send()
        .await
        .map_err(|_| ForgeError::GitlabUnreachable {
            host: normalize_host(host),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(map_status_error(status, &body, host));
    }
    let val: Value = serde_json::from_str(&body).map_err(|_| ForgeError::GitlabApi {
        status,
        detail: "Invalid JSON response from GitLab /user endpoint".to_owned(),
    })?;
    let username = val
        .get("username")
        .and_then(Value::as_str)
        .unwrap_or("gitlab-user")
        .to_owned();

    // Best-effort scope check via /personal_access_tokens/self (GitLab 16+).
    let self_url = format!(
        "{}/personal_access_tokens/self",
        api_base.trim_end_matches('/')
    );
    if let Ok(pat_resp) = client
        .get(&self_url)
        .gitlab_auth(trimmed_token)
        .send()
        .await
        && pat_resp.status().is_success()
        && let Ok(pat_val) = pat_resp.json::<Value>().await
        && let Some(scopes) = pat_val.get("scopes").and_then(Value::as_array)
    {
        let has_api = scopes.iter().filter_map(Value::as_str).any(|s| s == "api");
        if !has_api {
            return Err(ForgeError::GitlabTokenLacksApiScope);
        }
    }

    Ok(GitLabTestResult {
        ok: true,
        username: username.clone(),
        host: normalize_host(host),
        message: format!("Connected to {} as @{username}.", normalize_host(host)),
    })
}

/// Fetches Merge Request status, approvals, pipelines, and comments for `branch`.
pub(crate) async fn gitlab_mr_status(
    api_base: &str,
    project_path: &str,
    branch: &str,
    token: &str,
) -> Result<GitLabMrStatus, ForgeError> {
    let trimmed_token = token.trim();
    if trimmed_token.is_empty() {
        return Err(ForgeError::GitlabMissingToken {
            host: host_from_api_base(api_base),
        });
    }
    let client = gitlab_http_client()?;
    let encoded = encode_project_path(project_path);
    let base = api_base.trim_end_matches('/');

    let encoded_branch = encode_project_path(branch);
    let list_url = format!(
        "{base}/projects/{encoded}/merge_requests?source_branch={encoded_branch}&state=all&order_by=updated_at&sort=desc&per_page=5"
    );
    let resp = client
        .get(&list_url)
        .gitlab_auth(trimmed_token)
        .send()
        .await
        .map_err(|_| ForgeError::GitlabUnreachable {
            host: host_from_api_base(base),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status != 200 {
        return Err(map_status_error(status, &body, project_path));
    }

    let items: Vec<Value> = serde_json::from_str(&body).unwrap_or_default();
    let mr = items
        .iter()
        .find(|m| m.get("state").and_then(Value::as_str) == Some("opened"))
        .or_else(|| items.first());

    let Some(mr) = mr else {
        return Ok(GitLabMrStatus {
            existing_pr: None,
            approvals: None,
            checks: Vec::new(),
            reviews: Vec::new(),
        });
    };

    let iid = mr.get("iid").and_then(Value::as_u64).unwrap_or(0);
    let url = mr
        .get("web_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let raw_state = mr.get("state").and_then(Value::as_str).unwrap_or("opened");
    let state = match raw_state {
        "opened" => "OPEN",
        "merged" => "MERGED",
        "closed" => "CLOSED",
        other => other,
    }
    .to_owned();
    let title: String = mr
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(200)
        .collect();
    let base_branch = mr
        .get("target_branch")
        .and_then(Value::as_str)
        .unwrap_or("main")
        .to_owned();

    let summary = PrSummary {
        number: iid,
        url,
        state,
        title,
        base_branch,
        is_draft: mr
            .get("draft")
            .or_else(|| mr.get("work_in_progress"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
    };

    // Approvals (best-effort; some GitLab editions return 404).
    let approvals = {
        let url = format!("{base}/projects/{encoded}/merge_requests/{iid}/approvals");
        match client
            .get(&url)
            .gitlab_auth(trimmed_token)
            .send()
            .await
        {
            Ok(r) if r.status().is_success() => r.json::<Value>().await.ok().map(|v| {
                let approved_by: Vec<String> = v
                    .get("approved_by")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| {
                                entry
                                    .pointer("/user/username")
                                    .or_else(|| entry.pointer("/user/name"))
                                    .and_then(Value::as_str)
                                    .map(str::to_owned)
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let approved_count = approved_by.len() as u64;
                let approvals_required = v
                    .get("approvals_required")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let approved = v
                    .get("approved")
                    .and_then(Value::as_bool)
                    .unwrap_or(approved_count >= approvals_required && approved_count > 0);
                let approved_by_me = v
                    .get("user_has_approved")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let blocked_reason = (!approved_by_me
                    && v.get("user_can_approve").and_then(Value::as_bool) == Some(false))
                .then(|| {
                    "GitLab says you cannot approve this merge request. You may have opened it, or project rules limit who can approve.".to_owned()
                });
                PrApprovals {
                    approved,
                    approved_count,
                    approvals_required,
                    approved_by,
                    approved_by_me,
                    blocked_reason,
                }
            }),
            _ => None,
        }
    };

    // Pipelines -> PrCheckItem.
    let checks = {
        let url = format!("{base}/projects/{encoded}/merge_requests/{iid}/pipelines?per_page=10");
        match client.get(&url).gitlab_auth(trimmed_token).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<Vec<Value>>()
                .await
                .unwrap_or_default()
                .into_iter()
                .take(20)
                .map(|p| {
                    let id = p.get("id").and_then(Value::as_u64).unwrap_or(0);
                    let raw = p.get("status").and_then(Value::as_str).unwrap_or("unknown");
                    let (check_status, conclusion) = map_pipeline_status(raw);
                    let details_url = p
                        .get("web_url")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    PrCheckItem {
                        name: format!("Pipeline #{id}"),
                        status: check_status.to_owned(),
                        conclusion: conclusion.to_owned(),
                        details_url,
                    }
                })
                .collect(),
            _ => Vec::new(),
        }
    };

    // MR notes/comments -> PrReviewItem (skip system notes).
    let reviews = {
        let url =
            format!("{base}/projects/{encoded}/merge_requests/{iid}/notes?per_page=30&sort=asc");
        match client.get(&url).gitlab_auth(trimmed_token).send().await {
            Ok(r) if r.status().is_success() => r
                .json::<Vec<Value>>()
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|n| !n.get("system").and_then(Value::as_bool).unwrap_or(false))
                .take(30)
                .filter_map(|n| {
                    let body: String = n
                        .get("body")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(600)
                        .collect();
                    if body.is_empty() {
                        return None;
                    }
                    let author = n
                        .pointer("/author/username")
                        .or_else(|| n.pointer("/author/name"))
                        .and_then(Value::as_str)
                        .unwrap_or("reviewer")
                        .to_owned();
                    let resolved = n.get("resolved").and_then(Value::as_bool).unwrap_or(false);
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

    Ok(GitLabMrStatus {
        existing_pr: Some(summary),
        approvals,
        checks,
        reviews,
    })
}

fn map_pipeline_status(raw: &str) -> (&'static str, &'static str) {
    match raw {
        "success" => ("COMPLETED", "SUCCESS"),
        "failed" => ("COMPLETED", "FAILURE"),
        "canceled" | "cancelled" => ("COMPLETED", "CANCELLED"),
        "skipped" => ("COMPLETED", "SKIPPED"),
        "running" | "pending" | "created" | "preparing" | "waiting_for_resource" => {
            ("IN_PROGRESS", "")
        }
        _ => ("QUEUED", ""),
    }
}

/// Creates a GitLab Merge Request via REST API v4 and returns its `web_url`.
pub(crate) async fn gitlab_create_mr(
    api_base: &str,
    project_path: &str,
    token: &str,
    source_branch: &str,
    target_branch: &str,
    title: &str,
    description: &str,
) -> Result<String, ForgeError> {
    let trimmed_token = token.trim();
    if trimmed_token.is_empty() {
        return Err(ForgeError::GitlabMissingToken {
            host: host_from_api_base(api_base),
        });
    }
    let client = gitlab_http_client()?;
    let encoded = encode_project_path(project_path);
    let url = format!(
        "{}/projects/{encoded}/merge_requests",
        api_base.trim_end_matches('/')
    );
    let effective_title = if title.trim().is_empty() {
        source_branch
    } else {
        title.trim()
    };
    let payload = json!({
        "source_branch": source_branch,
        "target_branch": target_branch,
        "title": effective_title,
        "description": description.trim(),
    });
    let resp = client
        .post(&url)
        .gitlab_auth(trimmed_token)
        .json(&payload)
        .send()
        .await
        .map_err(|_| ForgeError::GitlabUnreachable {
            host: host_from_api_base(api_base),
        })?;
    let status = resp.status().as_u16();
    let body = resp.text().await.unwrap_or_default();
    if status == 409 {
        return Err(ForgeError::GitlabMrAlreadyExists);
    }
    if status != 200 && status != 201 {
        return Err(map_status_error(status, &body, project_path));
    }
    let val: Value = serde_json::from_str(&body).map_err(|_| ForgeError::GitlabApi {
        status,
        detail: "Invalid JSON response from GitLab merge_requests endpoint".to_owned(),
    })?;
    val.get("web_url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| ForgeError::GitlabApi {
            status,
            detail: "GitLab did not return a merge request URL".to_owned(),
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::{get, post};
    use axum::{Json, Router, extract::State};
    use std::sync::Arc;
    use tokio::net::TcpListener;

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

    #[test]
    fn bitbucket_workspace_changes_without_the_token_but_a_new_account_needs_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("bitbucket-forge.json");
        assert!(matches!(
            save_bitbucket_config_at(&path, "acme", "alice@example.com", ""),
            Err(ForgeError::BitbucketMissingCredentials)
        ));
        save_bitbucket_config_at(&path, "acme", "alice@example.com", "bb-1").expect("save");

        let moved = save_bitbucket_config_at(&path, "widgets", "", "").expect("workspace only");
        assert_eq!(moved.workspace, "widgets");
        assert_eq!(moved.username, "alice@example.com");
        let kept = load_bitbucket_config_from(&path).expect("load");
        assert_eq!(kept.token, "bb-1");

        assert!(matches!(
            save_bitbucket_config_at(&path, "widgets", "bob@example.com", ""),
            Err(ForgeError::BitbucketMissingCredentials)
        ));
        assert_eq!(
            load_bitbucket_config_from(&path).expect("load").username,
            "alice@example.com"
        );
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

    fn status_route(code: u16, body: Value) -> axum::routing::MethodRouter {
        axum::routing::any(move || {
            let body = body.clone();
            async move {
                (
                    StatusCode::from_u16(code).expect("status"),
                    axum::Json(body),
                )
            }
        })
    }

    #[tokio::test]
    async fn bitbucket_approve_and_revoke_succeed_and_every_refusal_is_explained() {
        let cases: [(u16, Value, &str); 7] = [
            (
                400,
                json!({}),
                "does not let authors approve their own work",
            ),
            (
                400,
                json!({"error": {"message": "pull request is already merged"}}),
                "no longer open",
            ),
            (
                409,
                json!({"error": {"message": "You have already approved"}}),
                "already has your approval",
            ),
            (401, json!({}), "Bitbucket rejected your credentials"),
            (403, json!({}), "write:pullrequest"),
            (404, json!({}), "could not find"),
            (429, json!({}), "rate limit"),
        ];
        let mut app = Router::new()
            .route(
                "/ok/repositories/acme/widget/pullrequests/7/approve",
                status_route(200, json!({"approved": true})),
            )
            .route(
                "/del/repositories/acme/widget/pullrequests/7/approve",
                status_route(204, json!({})),
            );
        for (i, (code, body, _)) in cases.iter().enumerate() {
            app = app.route(
                &format!("/e{i}/repositories/acme/widget/pullrequests/7/approve"),
                status_route(*code, body.clone()),
            );
        }
        let base = spawn_mock(app).await;
        bitbucket_approve_pr(&format!("{base}/ok"), "acme/widget", 7, "a", "t", false)
            .await
            .expect("approve");
        bitbucket_approve_pr(&format!("{base}/del"), "acme/widget", 7, "a", "t", true)
            .await
            .expect("revoke");
        for (i, (_, _, expect)) in cases.iter().enumerate() {
            let text = bitbucket_approve_pr(
                &format!("{base}/e{i}"),
                "acme/widget",
                7,
                "a",
                "secret-token",
                false,
            )
            .await
            .expect_err("refused")
            .to_string();
            assert!(
                text.to_lowercase().contains(&expect.to_lowercase()),
                "{i}: {text}"
            );
            assert!(!text.contains("secret-token"));
        }
        let unreachable =
            bitbucket_approve_pr("http://127.0.0.1:9", "acme/widget", 7, "a", "t", false)
                .await
                .expect_err("network")
                .to_string();
        assert!(
            unreachable.contains("Could not reach Bitbucket"),
            "{unreachable}"
        );
    }

    #[tokio::test]
    async fn gitlab_approve_and_unapprove_succeed_and_every_refusal_is_explained() {
        let cases: [(u16, &str); 7] = [
            (401, "opened this merge request"),
            (403, "token lacks the api scope"),
            (404, "could not find"),
            (405, "no longer open"),
            (409, "already has your approval"),
            (429, "rate limit"),
            (500, "unexpected error"),
        ];
        let mut app = Router::new()
            .route(
                "/ok/projects/{project}/merge_requests/3/approve",
                status_route(201, json!({})),
            )
            .route(
                "/ok/projects/{project}/merge_requests/3/unapprove",
                status_route(201, json!({})),
            );
        for (i, (code, _)) in cases.iter().enumerate() {
            app = app.route(
                &format!("/e{i}/projects/{{project}}/merge_requests/3/approve"),
                status_route(*code, json!({"message": "x"})),
            );
        }
        let base = spawn_mock(app).await;
        gitlab_approve_mr(&format!("{base}/ok"), "group/app", 3, "glpat-secret", false)
            .await
            .expect("approve");
        gitlab_approve_mr(&format!("{base}/ok"), "group/app", 3, "glpat-secret", true)
            .await
            .expect("unapprove");
        for (i, (_, expect)) in cases.iter().enumerate() {
            let text = gitlab_approve_mr(
                &format!("{base}/e{i}"),
                "group/app",
                3,
                "glpat-secret",
                false,
            )
            .await
            .expect_err("refused")
            .to_string();
            assert!(
                text.to_lowercase().contains(&expect.to_lowercase()),
                "{i}: {text}"
            );
            assert!(!text.contains("glpat-secret"));
        }
        let unreachable = gitlab_approve_mr("http://127.0.0.1:9", "group/app", 3, "t", false)
            .await
            .expect_err("network")
            .to_string();
        assert!(
            unreachable.contains("Could not reach GitLab"),
            "{unreachable}"
        );
    }

    #[tokio::test]
    async fn draft_toggle_edits_gitlab_title_and_bitbucket_flag_and_explains_refusals() {
        let app = Router::new()
            .route(
                "/g/projects/{project}/merge_requests/5",
                axum::routing::get(|| async { axum::Json(json!({"title": "Draft: Add thing"})) })
                    .put(|axum::Json(b): axum::Json<Value>| async move {
                        if b["title"] == "Add thing" {
                            StatusCode::OK
                        } else {
                            StatusCode::BAD_REQUEST
                        }
                    }),
            )
            .route(
                "/b/repositories/acme/widget/pullrequests/5",
                axum::routing::put(|axum::Json(b): axum::Json<Value>| async move {
                    if b["draft"] == false {
                        StatusCode::OK
                    } else {
                        StatusCode::FORBIDDEN
                    }
                }),
            );
        let base = spawn_mock(app).await;
        gitlab_set_draft(&format!("{base}/g"), "group/app", 5, "t", false)
            .await
            .expect("ready");
        bitbucket_set_draft(&format!("{base}/b"), "acme/widget", 5, "a", "t", false)
            .await
            .expect("ready");
        let denied = bitbucket_set_draft(&format!("{base}/b"), "acme/widget", 5, "a", "t", true)
            .await
            .expect_err("denied")
            .to_string();
        assert!(denied.contains("write:pullrequest"), "{denied}");
    }

    #[test]
    fn github_approval_failures_are_explained_without_raw_output() {
        let cases = [
            (
                "failed to create review: Can not approve your own pull request (HTTP 422)",
                "does not let authors approve",
            ),
            (
                "Pull request review: pull request is closed",
                "no longer open",
            ),
            (
                "HTTP 403: Resource not accessible by personal access token",
                "gh auth refresh",
            ),
            ("HTTP 429: API rate limit exceeded", "rate limit"),
            (
                "dial tcp: lookup api.github.com: Could not resolve host",
                "Could not reach GitHub",
            ),
            (
                "To get started with GitHub CLI, please run: gh auth login",
                "gh auth login",
            ),
            (
                "weird ghp_secret123 failure",
                "Refresh the pull request status",
            ),
        ];
        for (raw, expect) in cases {
            let text = github_approval_error(raw).to_string();
            assert!(text.contains(expect), "{raw}: {text}");
            assert!(!text.contains("ghp_secret123"));
        }
        assert!(
            github_unapprove_unsupported()
                .to_string()
                .contains("Dismiss review")
        );
    }

    #[tokio::test]
    async fn bitbucket_status_reads_the_current_state_after_a_merge() {
        let app = Router::new()
            .route(
                "/repositories/acme/widget/pullrequests",
                get(|| async {
                    axum::Json(json!({ "values": [{ "id": 1, "state": "OPEN", "title": "T" }] }))
                }),
            )
            .route(
                "/repositories/acme/widget/pullrequests/1",
                get(|| async {
                    axum::Json(json!({
                        "id": 1,
                        "state": "MERGED",
                        "title": "T",
                        "links": { "html": { "href": "https://bitbucket.org/acme/widget/pull-requests/1" } }
                    }))
                }),
            );
        let base = spawn_mock(app).await;
        let status = bitbucket_pr_status(&base, "acme/widget", "feat/x", "alice", "tok")
            .await
            .expect("status");
        assert_eq!(status.existing_pr.expect("pr").state, "MERGED");
    }

    #[test]
    fn bitbucket_empty_refusal_body_explains_each_action() {
        for action in ["merge the pull request", "create the pull request"] {
            let text =
                map_bitbucket_status_error(400, "", "acme/widget", "write:pullrequest", action)
                    .to_string();
            assert!(text.contains(&format!("refusing to {action}")), "{text}");
            assert!(text.contains("write:pullrequest"), "{text}");
            assert!(
                text.contains("Open the pull request on Bitbucket"),
                "{text}"
            );
            assert!(!text.contains("approve their own"), "{text}");
        }
        let read = map_bitbucket_status_error(
            409,
            "",
            "acme/widget",
            "read:pullrequest",
            "read the pull request",
        )
        .to_string();
        assert!(read.contains("read:pullrequest"), "{read}");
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

    #[test]
    fn detects_github_gitlab_and_self_hosted_remotes() {
        let gh_ssh = detect_forge("git@github.com:org/repo.git", None);
        assert_eq!(gh_ssh.kind, ForgeKind::Github);
        assert_eq!(gh_ssh.project_path, "org/repo");

        let gh_https = detect_forge("https://github.com/org/repo.git", None);
        assert_eq!(gh_https.kind, ForgeKind::Github);

        let gl_ssh = detect_forge("git@gitlab.com:group/sub/project.git", None);
        assert_eq!(gl_ssh.kind, ForgeKind::Gitlab);
        assert_eq!(gl_ssh.project_path, "group/sub/project");
        assert_eq!(gl_ssh.api_base, "https://gitlab.com/api/v4");

        let gl_https = detect_forge("https://gitlab.com/group/project", None);
        assert_eq!(gl_https.kind, ForgeKind::Gitlab);
        assert_eq!(gl_https.project_path, "group/project");

        let self_hosted_unconfigured = detect_forge("git@git.corp.example:team/service.git", None);
        assert_eq!(self_hosted_unconfigured.kind, ForgeKind::Unknown);

        let self_hosted = detect_forge(
            "ssh://git@git.corp.example/team/service.git",
            Some("https://git.corp.example"),
        );
        assert_eq!(self_hosted.kind, ForgeKind::Gitlab);
        assert_eq!(self_hosted.host, "git.corp.example");
        assert_eq!(self_hosted.project_path, "team/service");
        assert_eq!(self_hosted.api_base, "https://git.corp.example/api/v4");
    }

    #[test]
    fn saves_loads_clears_config_and_redacts_debug() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("gitlab-forge.json");

        assert!(!gitlab_config_status_from(&path).configured);

        let saved =
            save_gitlab_config_at(&path, "git.corp.example/", "glpat-secret-123").expect("save");
        assert!(saved.configured);
        assert_eq!(saved.host, "git.corp.example");

        let loaded = load_gitlab_config_from(&path).expect("load");
        assert_eq!(loaded.host, "git.corp.example");
        assert_eq!(loaded.token, "glpat-secret-123");

        let debug_str = format!("{loaded:?}");
        assert!(!debug_str.contains("glpat-secret-123"));
        assert!(debug_str.contains("[REDACTED]"));

        let cleared = clear_gitlab_config_at(&path).expect("clear");
        assert!(!cleared.configured);
        assert!(load_gitlab_config_from(&path).is_none());
    }

    #[test]
    fn ssh_port_is_stripped_but_http_port_is_kept() {
        let ssh = detect_forge(
            "ssh://git@git.corp:2222/team/repo.git",
            Some("https://git.corp"),
        );
        assert_eq!(ssh.kind, ForgeKind::Gitlab);
        assert_eq!(ssh.host, "git.corp");
        let https = detect_forge(
            "https://git.corp:8443/team/repo.git",
            Some("https://git.corp:8443"),
        );
        assert_eq!(https.kind, ForgeKind::Gitlab);
        assert_eq!(https.api_base, "https://git.corp:8443/api/v4");
        assert_eq!(host_from_api_base(&https.api_base), "git.corp:8443");
    }

    #[test]
    fn mismatched_gitlab_host_is_named_instead_of_falling_back_to_github() {
        let err = gitlab_host_mismatch(
            "git@git.corp.example:team/app.git",
            Some("gitlab.other.example"),
        )
        .expect("mismatch");
        let text = err.to_string();
        assert!(
            text.contains("git.corp.example") && text.contains("gitlab.other.example"),
            "{text}"
        );
        assert!(text.contains("Settings > GitLab"), "{text}");
        // A remote that names GitLab is caught even when the saved host is gitlab.com.
        assert!(
            gitlab_host_mismatch(
                "https://gitlab.corp.example/team/app.git",
                Some("gitlab.com")
            )
            .is_some()
        );
        // Matching, known or GitHub-looking remotes are left alone.
        assert!(
            gitlab_host_mismatch(
                "git@git.corp.example:team/app.git",
                Some("https://git.corp.example")
            )
            .is_none()
        );
        assert!(
            gitlab_host_mismatch("https://github.com/o/r.git", Some("git.corp.example")).is_none()
        );
        assert!(
            gitlab_host_mismatch("https://ghe.corp.example/o/r.git", Some("gitlab.com")).is_none()
        );
        assert!(gitlab_host_mismatch("https://gitlab.corp.example/o/r.git", None).is_none());
    }

    #[test]
    fn changing_the_host_needs_the_token_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("gitlab-forge.json");
        assert!(matches!(
            save_gitlab_config_at(&path, "git.corp", "  "),
            Err(ForgeError::GitlabMissingToken { .. })
        ));
        save_gitlab_config_at(&path, "gitlab.com", "glpat-keep").expect("save");
        // Same server written another way keeps the token.
        let same = save_gitlab_config_at(&path, "https://gitlab.com/", "").expect("same host");
        assert_eq!(same.host, "https://gitlab.com");
        // A different server, or plain http to the same name, is refused and nothing changes.
        for other in ["git.corp", "http://gitlab.com"] {
            let err = save_gitlab_config_at(&path, other, "").expect_err("host changed");
            assert!(
                matches!(err, ForgeError::GitlabHostChangedNeedsToken { ref requested, .. } if requested == other),
                "{err}"
            );
            assert!(err.to_string().contains("Paste a personal access token"));
            let kept = load_gitlab_config_from(&path).expect("load");
            assert_eq!(kept.host, "https://gitlab.com");
            assert_eq!(kept.token, "glpat-keep");
        }
        // With a token typed for the new host, the change is saved.
        let moved = save_gitlab_config_at(&path, "git.corp", "glpat-new").expect("new host");
        assert_eq!(moved.host, "git.corp");
        assert_eq!(
            load_gitlab_config_from(&path).expect("load").token,
            "glpat-new"
        );
    }

    #[test]
    fn saved_token_is_never_reused_for_a_different_host() {
        let saved = GitLabConfig {
            host: "gitlab.com".into(),
            token: "glpat-secret".into(),
        };
        let (host, token) =
            resolve_test_credentials(Some(&saved), "https://gitlab.com/", "").expect("same host");
        assert_eq!(host, "https://gitlab.com");
        assert_eq!(token, "glpat-secret");
        let err = resolve_test_credentials(Some(&saved), "https://evil.example", "")
            .expect_err("different host");
        assert!(
            matches!(err, ForgeError::GitlabMissingToken { ref host } if host == "https://evil.example")
        );
        assert!(
            resolve_test_credentials(Some(&saved), "http://gitlab.com", "").is_err(),
            "a saved token is never sent over plain http"
        );
        let (_, typed) =
            resolve_test_credentials(Some(&saved), "evil.example", " new ").expect("typed token");
        assert_eq!(typed, "new");
    }

    #[derive(Clone)]
    struct MockState {
        expected_token: String,
        scopes: Vec<String>,
    }

    async fn spawn_mock_gitlab(state: MockState) -> String {
        let app = Router::new()
            .route(
                "/api/v4/user",
                get(|headers: HeaderMap, State(st): State<Arc<MockState>>| async move {
                    let tok = headers
                        .get("PRIVATE-TOKEN")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if tok != st.expected_token {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"message": "401 Unauthorized"})),
                        );
                    }
                    (StatusCode::OK, Json(json!({"username": "alice"})))
                }),
            )
            .route(
                "/api/v4/personal_access_tokens/self",
                get(|headers: HeaderMap, State(st): State<Arc<MockState>>| async move {
                    let tok = headers
                        .get("PRIVATE-TOKEN")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if tok != st.expected_token {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"message": "401 Unauthorized"})),
                        );
                    }
                    (StatusCode::OK, Json(json!({"scopes": st.scopes})))
                }),
            )
            .route(
                "/api/v4/projects/{project}/merge_requests",
                get(|headers: HeaderMap, State(st): State<Arc<MockState>>| async move {
                    let tok = headers
                        .get("PRIVATE-TOKEN")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if tok == "forbidden" {
                        return (
                            StatusCode::FORBIDDEN,
                            Json(json!({"message": "403 Forbidden"})),
                        );
                    }
                    if tok != st.expected_token {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"message": "401 Unauthorized"})),
                        );
                    }
                    (
                        StatusCode::OK,
                        Json(json!([{
                            "iid": 42,
                            "web_url": "https://gitlab.com/group/app/-/merge_requests/42",
                            "state": "opened",
                            "title": "Add GitLab forge support",
                            "target_branch": "main"
                        }])),
                    )
                })
                .post(|headers: HeaderMap, State(st): State<Arc<MockState>>, Json(body): Json<Value>| async move {
                    let tok = headers
                        .get("PRIVATE-TOKEN")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("");
                    if tok != st.expected_token {
                        return (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({"message": "401 Unauthorized"})),
                        );
                    }
                    let title = body.get("title").and_then(Value::as_str).unwrap_or("");
                    (
                        StatusCode::CREATED,
                        Json(json!({
                            "iid": 43,
                            "title": title,
                            "web_url": "https://gitlab.com/group/app/-/merge_requests/43"
                        })),
                    )
                }),
            )
            .route(
                "/api/v4/projects/{project}/merge_requests/{iid}/approvals",
                get(|| async {
                    (
                        StatusCode::OK,
                        Json(json!({
                            "approved": true,
                            "approvals_required": 1,
                            "approved_by": [{ "user": { "username": "bob" } }]
                        })),
                    )
                }),
            )
            .route(
                "/api/v4/projects/{project}/merge_requests/{iid}/pipelines",
                get(|| async {
                    (
                        StatusCode::OK,
                        Json(json!([
                            { "id": 1001, "status": "success", "web_url": "https://gitlab.com/group/app/-/pipelines/1001" },
                            { "id": 1002, "status": "failed", "web_url": "https://gitlab.com/group/app/-/pipelines/1002" }
                        ])),
                    )
                }),
            )
            .route(
                "/api/v4/projects/{project}/merge_requests/{iid}/notes",
                get(|| async {
                    (
                        StatusCode::OK,
                        Json(json!([
                            { "system": true, "body": "assigned to @alice", "author": { "username": "alice" } },
                            { "system": false, "body": "Please add a unit test.", "resolved": false, "author": { "username": "carol" } }
                        ])),
                    )
                }),
            )
            .with_state(Arc::new(state));

        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        format!("http://{addr}/api/v4")
    }

    #[tokio::test]
    async fn mocked_gitlab_connection_status_create_and_errors() {
        let base = spawn_mock_gitlab(MockState {
            expected_token: "good-token".into(),
            scopes: vec!["api".into()],
        })
        .await;

        let ok = test_gitlab_connection(&base, "gitlab.com", "good-token")
            .await
            .expect("ok");
        assert!(ok.ok);
        assert_eq!(ok.username, "alice");

        let bad_tok = test_gitlab_connection(&base, "gitlab.com", "wrong-token")
            .await
            .expect_err("401");
        assert!(matches!(bad_tok, ForgeError::GitlabInvalidToken));
        assert!(bad_tok.to_string().contains("Settings > GitLab"));

        let mr = gitlab_mr_status(&base, "group/app", "feat/gl", "good-token")
            .await
            .expect("mr status");
        let summary = mr.existing_pr.expect("mr summary");
        assert_eq!(summary.number, 42);
        assert_eq!(summary.state, "OPEN");
        let approvals = mr.approvals.expect("approvals");
        assert!(approvals.approved);
        assert_eq!(approvals.approved_by, vec!["bob"]);
        assert_eq!(mr.checks.len(), 2);
        assert_eq!(mr.checks[0].conclusion, "SUCCESS");
        assert_eq!(mr.checks[1].conclusion, "FAILURE");
        assert_eq!(mr.reviews.len(), 1);
        assert_eq!(mr.reviews[0].author, "carol");
        assert_eq!(mr.reviews[0].body, "Please add a unit test.");

        let forbidden = gitlab_mr_status(&base, "group/app", "feat/gl", "forbidden")
            .await
            .expect_err("403");
        assert!(matches!(forbidden, ForgeError::GitlabMissingScope));

        let created = gitlab_create_mr(
            &base,
            "group/app",
            "good-token",
            "feat/gl",
            "main",
            "New MR",
            "Details",
        )
        .await
        .expect("create");
        assert_eq!(created, "https://gitlab.com/group/app/-/merge_requests/43");

        // Missing scope check on /personal_access_tokens/self
        let limited_base = spawn_mock_gitlab(MockState {
            expected_token: "limited-token".into(),
            scopes: vec!["read_user".into()],
        })
        .await;
        let missing_scope = test_gitlab_connection(&limited_base, "gitlab.com", "limited-token")
            .await
            .expect_err("missing scope");
        assert!(matches!(
            missing_scope,
            ForgeError::GitlabTokenLacksApiScope
        ));
        let text = missing_scope.to_string();
        assert!(
            text.contains("api scope") && !text.contains("HTTP 403"),
            "{text}"
        );

        // Unreachable self-hosted server
        let unreachable = test_gitlab_connection(
            "http://127.0.0.1:1/api/v4",
            "git.offline.local",
            "good-token",
        )
        .await
        .expect_err("unreachable");
        assert!(matches!(unreachable, ForgeError::GitlabUnreachable { .. }));
        assert!(unreachable.to_string().contains("git.offline.local"));
    }
}
