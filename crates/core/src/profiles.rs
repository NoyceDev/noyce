//! Unified workspace/client identity profiles and fail-closed scoping (`Cycle 2026-12-13`).
//!
//! Pure domain types, validation, key derivation, and resolution rules. No I/O, no async.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Built-in default profile identifier (`Personal`).
pub const DEFAULT_PROFILE_ID: &str = "default";

/// Default display name of the built-in personal profile.
pub const DEFAULT_PROFILE_NAME: &str = "Personal";

/// Default hex accent color of the built-in personal profile.
pub const DEFAULT_PROFILE_COLOR: &str = "#3b82f6";

/// Maximum length of a profile identifier.
///
/// Secret store entry names follow `p_<id>__<secret>`, which must fit within the 64-byte
/// limit enforced by `noyce_platform::secrets`. Keeping profile IDs at or below 28 bytes
/// leaves room for up to 32-byte secret key names.
pub const MAX_PROFILE_ID_LEN: usize = 28;

/// Environment variable passed to PTY and protocol hosts to identify the active profile.
pub const PROFILE_ENV_VAR: &str = "NOYCE_PROFILE_ID";

/// Canonical agent identifiers that support profile account configuration.
pub const KNOWN_PROFILE_AGENTS: &[&str] = &["claude-code", "codex", "antigravity", "opencode"];

/// Preference keys belonging to Git Forge configuration for a profile.
pub const PROFILE_GIT_FORGE_PREF_SCOPES: &[&str] = &["pr_watch_config"];

/// Owner-private JSON credential files belonging to Git Forges for a profile.
pub const PROFILE_GIT_FORGE_SECRET_FILES: &[&str] = &["gitlab-forge.json", "bitbucket-forge.json"];

/// Preference keys belonging to issue tracker configuration for a profile.
pub const PROFILE_ISSUE_TRACKER_PREF_SCOPES: &[&str] = &["jira_config"];

/// Owner-private JSON credential files belonging to issue trackers for a profile.
pub const PROFILE_ISSUE_TRACKER_SECRET_FILES: &[&str] = &["jira-credentials.json"];

/// Secret-store keys belonging to issue trackers for a profile.
pub const PROFILE_ISSUE_TRACKER_SECRET_KEYS: &[&str] = &["linear_api_key"];

/// Preference keys belonging to Slack/Discord notifications and bots for a profile.
pub const PROFILE_BOTS_CHAT_PREF_SCOPES: &[&str] = &[
    "slack_settings",
    "discord_notifications",
    "bot_connectors",
    "bot_defaults",
];

/// Secret-store keys belonging to Slack/Discord/GitHub bots for a profile.
pub const PROFILE_BOTS_CHAT_SECRET_KEYS: &[&str] = &[
    "slack_credential",
    "slack_app_token",
    "discord_bot_token",
    "github_bot_token",
];

/// Preference keys belonging to MCP server configuration for a profile.
pub const PROFILE_MCP_PREF_SCOPES: &[&str] = &["mcp_servers"];

/// Secret-store keys belonging to MCP server headers/env vars for a profile.
pub const PROFILE_MCP_SECRET_KEYS: &[&str] = &["mcp_server_values"];

/// All profile-scoped SQLite preference names (configuration plus ephemeral runtime state).
pub const PROFILE_ALL_PREF_SCOPES: &[&str] = &[
    "pr_watch_config",
    "jira_config",
    "slack_settings",
    "discord_notifications",
    "bot_connectors",
    "bot_defaults",
    "mcp_servers",
    "jira_session_links",
    "connections",
    "bot_inbox",
    "bot_seen_events",
    "bot_memory_meta",
    "bot_github_cursor",
    "bot_trigger_cursor",
    "bot_linear_cursor",
    "bot_slack_listening_until",
    "bot_discord_listening_until",
    "claude_token",
    "k8s_monitor_config",
    "agent_tool_policy",
];

/// All profile-scoped OS secret-store keys.
pub const PROFILE_ALL_SECRET_KEYS: &[&str] = &[
    "slack_credential",
    "slack_app_token",
    "discord_bot_token",
    "github_bot_token",
    "linear_api_key",
    "mcp_server_values",
    "claude-oauth-token",
    "conn_github",
    "conn_gitlab",
    "conn_linear",
    "conn_jira",
    "conn_bitbucket",
];

/// All profile-scoped owner-private JSON credential files.
pub const PROFILE_ALL_SECRET_FILES: &[&str] = &[
    "gitlab-forge.json",
    "bitbucket-forge.json",
    "jira-credentials.json",
];

/// How an agent locates its CLI-owned credentials and home directory within a profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum AccountMode {
    /// Inherit the host's standard user home (e.g. `~/.claude`, `~/.codex`).
    #[default]
    Shared,
    /// Use an isolated Noyce-managed home under `profiles/<id>/agents/<agent>`.
    Isolated,
    /// Use an explicit user-supplied CLI config directory path.
    CustomPath {
        /// Path passed to the agent's config environment variable (`CLAUDE_CONFIG_DIR`, etc.).
        path: String,
    },
}

fn default_true() -> bool {
    true
}

/// Per-agent availability and credential isolation inside a [`Profile`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentAccountConfig {
    /// Whether this agent may be launched under this profile.
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Credential directory strategy for this agent in this profile.
    #[serde(default)]
    pub account_mode: AccountMode,
    /// Optional default model selected when launching this agent in this profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
}

impl Default for AgentAccountConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            account_mode: AccountMode::Shared,
            default_model: None,
        }
    }
}

/// Unified workspace and client identity profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable lowercase identifier (`default` for built-in `Personal`, or `<= 28` char slug).
    pub id: String,
    /// Display name (e.g. `"Personal"`, `"Work"`, `"Client Acme"`).
    pub name: String,
    /// Hex color accent (`#rrggbb`).
    pub color: String,
    /// Whether this is the non-deletable built-in fallback profile.
    #[serde(default)]
    pub is_default: bool,
    /// Glob patterns against normalized repository remote URLs (`github.com/org/*`).
    #[serde(default)]
    pub repo_rules: Vec<String>,
    /// Folder paths or globs (`~/work`, `C:/src/client/*`) that automatically select this profile.
    #[serde(default)]
    pub folder_rules: Vec<String>,
    /// Per-agent enablement, credential isolation, and default model keyed by canonical agent id.
    #[serde(default)]
    pub agents: BTreeMap<String, AgentAccountConfig>,
    /// Browser cookie/session partition (`persist:noyce-profile-<id>`).
    #[serde(default)]
    pub browser_partition: String,
    /// Host ID (`bot_lease::host_id`) that currently owns bot leases for this profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_bot_host_id: Option<String>,
    /// Monotonic bot lease epoch for split-brain prevention across hosts.
    #[serde(default)]
    pub bot_lease_epoch: u64,
    /// UTC RFC 3339 creation timestamp.
    #[serde(default)]
    pub created_at: String,
    /// UTC RFC 3339 last modification timestamp.
    #[serde(default)]
    pub updated_at: String,
}

impl Profile {
    /// Builds the built-in default `Personal` profile.
    #[must_use]
    pub fn default_personal(now: &str) -> Self {
        let mut agents = BTreeMap::new();
        for agent in KNOWN_PROFILE_AGENTS {
            agents.insert((*agent).to_owned(), AgentAccountConfig::default());
        }
        Self {
            id: DEFAULT_PROFILE_ID.to_owned(),
            name: DEFAULT_PROFILE_NAME.to_owned(),
            color: DEFAULT_PROFILE_COLOR.to_owned(),
            is_default: true,
            repo_rules: Vec::new(),
            folder_rules: Vec::new(),
            agents,
            browser_partition: browser_partition_for(DEFAULT_PROFILE_ID),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: now.to_owned(),
            updated_at: now.to_owned(),
        }
    }

    /// Returns the configuration for `agent`, canonicalizing aliases (`claude` -> `claude-code`).
    #[must_use]
    pub fn agent_config(&self, agent: &str) -> AgentAccountConfig {
        let key = crate::canonical_profile_agent(agent).unwrap_or(agent);
        self.agents.get(key).cloned().unwrap_or_default()
    }
}

/// Optional selective copy-over specification when creating a new profile.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileCopyOptions {
    /// Existing profile identifier to copy selected settings/credentials from.
    pub source_profile_id: String,
    /// Copy per-agent enablement, account modes, and default models.
    #[serde(default)]
    pub agents: bool,
    /// Copy GitLab/Bitbucket credentials and PR watch settings.
    #[serde(default)]
    pub git_forges: bool,
    /// Copy Jira credentials/config and Linear API key.
    #[serde(default)]
    pub issue_trackers: bool,
    /// Copy Slack/Discord settings & tokens and bot connector configs/tokens.
    #[serde(default)]
    pub bots_and_chat: bool,
    /// Copy MCP server definitions and secrets.
    #[serde(default)]
    pub mcp_servers: bool,
}

/// Reason a profile was selected by [`resolve_profile`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileMatchSource {
    /// Caller supplied `explicit_profile_id`.
    Explicit,
    /// Normalized git remote URL matched `Profile::repo_rules`.
    RepoRule,
    /// Normalized workspace folder path matched `Profile::folder_rules`.
    FolderRule,
    /// No rule matched; used the currently active UI profile.
    ActiveUi,
    /// No rule or active profile matched; fell back to the default `Personal` profile.
    Default,
}

/// Inputs evaluated by [`resolve_profile`] to determine the active workspace profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProfileResolutionInput<'a> {
    /// Explicit profile requested by the caller (checked first; fails closed if unknown).
    pub explicit_profile_id: Option<&'a str>,
    /// Git `origin` remote URL of the workspace, if any.
    pub repo_remote_url: Option<&'a str>,
    /// Workspace directory path, if any.
    pub folder_path: Option<&'a str>,
    /// Currently selected profile in the UI (`active_profile_id`), if any.
    pub active_profile_id: Option<&'a str>,
    /// User home directory used to expand `~/` in folder rules.
    pub home_dir: Option<&'a str>,
}

/// Outcome of resolving a workspace profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileResolution {
    /// Identifier of the selected profile.
    pub profile_id: String,
    /// Stage of the precedence chain that selected the profile.
    pub source: ProfileMatchSource,
    /// Exact repo or folder rule that matched, when applicable.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub matched_rule: Option<String>,
}

/// Error returned when [`resolve_profile`] cannot satisfy a fail-closed lookup.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProfileResolveError {
    /// Caller specified a profile identifier that does not exist.
    #[error("Profile '{0}' was not found; refusing to fall back to default.")]
    UnknownExplicitProfile(String),
    /// Store contained no default profile at all.
    #[error("No default profile exists.")]
    NoDefaultProfile,
}

/// Validates a unified profile identifier (`1..=28` chars, lowercase ASCII alphanumeric,
/// `-`, or `_`, starting with ASCII alphanumeric, never containing `"__"`).
///
/// # Errors
/// Returns a plain-English explanation if the identifier is invalid.
pub fn validate_profile_id(id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_PROFILE_ID_LEN {
        return Err(format!(
            "Profile id must be 1-{MAX_PROFILE_ID_LEN} characters long."
        ));
    }
    let bytes = id.as_bytes();
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return Err("Profile id must start with a lowercase letter or digit.".to_owned());
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-' || *b == b'_')
    {
        return Err(
            "Profile id may contain only lowercase letters, digits, '-' and '_'.".to_owned(),
        );
    }
    if id.contains("__") {
        return Err("Profile id must not contain double underscores ('__').".to_owned());
    }
    Ok(())
}

/// Converts an arbitrary display name into a base profile slug (`<= 20` chars).
#[must_use]
pub fn slugify_profile_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= 20 {
            break;
        }
    }
    let trimmed = slug.trim_matches(['-', '_']).to_owned();
    if trimmed.is_empty() {
        "profile".to_owned()
    } else {
        trimmed
    }
}

/// Validates and normalizes a `#rrggbb` hex color string to lowercase.
///
/// # Errors
/// Returns a plain-English error if `color` is not `#` followed by 6 ASCII hex digits.
pub fn validate_profile_color(color: &str) -> Result<String, String> {
    let trimmed = color.trim();
    let hex = trimmed
        .strip_prefix('#')
        .ok_or_else(|| "Profile color must be a hex code like #3b82f6.".to_owned())?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Profile color must be # followed by 6 hex digits.".to_owned());
    }
    Ok(format!("#{}", hex.to_ascii_lowercase()))
}

/// Returns the deterministic Electron session partition name for `profile_id`.
#[must_use]
pub fn browser_partition_for(profile_id: &str) -> String {
    format!("persist:noyce-profile-{profile_id}")
}

/// Returns the namespaced SQLite preference key for `(profile_id, scope)`.
#[must_use]
pub fn pref_key(profile_id: &str, scope: &str) -> String {
    format!("profile:{profile_id}:{scope}")
}

/// Returns the namespaced OS secret-store key for `(profile_id, name)`.
#[must_use]
pub fn secret_key(profile_id: &str, name: &str) -> String {
    format!("p_{profile_id}__{name}")
}

/// Formats the canonical fail-closed error message when an integration is unconfigured.
#[must_use]
pub fn fail_closed_error(integration: &str, profile_name: &str) -> String {
    format!(
        "{integration} is not configured in the '{profile_name}' profile. Configure it in Settings > {integration} for this profile."
    )
}

/// Normalizes git remote URLs (`git@host:org/repo.git`, `ssh://git@host:22/org/repo.git`,
/// `https://user@host/org/sub/repo.git`) to lowercase `host/org/repo` (without `.git`).
#[must_use]
pub fn canonical_repo_id(remote_url: &str) -> Option<String> {
    let raw = remote_url.trim();
    if raw.is_empty() {
        return None;
    }

    let host_and_path = if let Some((_, rest)) = raw.split_once("://") {
        let trimmed = rest.trim_start_matches('/');
        let without_auth = trimmed.split_once('@').map_or(trimmed, |(_, after)| after);
        if let Some((host_port, path)) = without_auth.split_once('/') {
            let host = strip_numeric_port(host_port);
            format!("{host}/{path}")
        } else {
            return None;
        }
    } else if let Some((left, path)) = raw.split_once(':') {
        // SCP-like syntax (`git@github.com:org/repo.git`), avoid Windows `C:\path`.
        if left.len() <= 1 || path.starts_with('\\') || path.starts_with('/') {
            if left.len() == 1 {
                return None;
            }
            let host = left.split_once('@').map_or(left, |(_, after)| after);
            format!("{host}/{}", path.trim_start_matches('/'))
        } else {
            let host = left.split_once('@').map_or(left, |(_, after)| after);
            format!("{host}/{path}")
        }
    } else {
        // Already normalized form such as `github.com/org/repo`.
        if !raw.contains('/') || raw.starts_with('/') || raw.starts_with('.') {
            return None;
        }
        raw.to_owned()
    };

    let normalized_slashes = host_and_path.replace('\\', "/");
    let trimmed = normalized_slashes.trim_matches('/');
    let without_git =
        if trimmed.len() >= 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".git") {
            &trimmed[..trimmed.len() - 4]
        } else {
            trimmed
        };
    let final_str = without_git.trim_end_matches('/').to_ascii_lowercase();
    if final_str.is_empty() || !final_str.contains('/') {
        None
    } else {
        Some(final_str)
    }
}

fn strip_numeric_port(host_port: &str) -> &str {
    match host_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        _ => host_port,
    }
}

fn normalize_repo_rule(rule: &str) -> Option<String> {
    let trimmed = rule.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(canonical) = canonical_repo_id(trimmed) {
        return Some(canonical);
    }
    // Rules like `github.com/org/*` or `*acme*` that don't carry a scheme or `/`
    let mut s = trimmed.replace('\\', "/");
    while s.ends_with('/') {
        s.pop();
    }
    if s.len() >= 4 && s[s.len() - 4..].eq_ignore_ascii_case(".git") {
        s.truncate(s.len() - 4);
    }
    let lowered = s.trim_start_matches('/').to_ascii_lowercase();
    if lowered.is_empty() {
        None
    } else {
        Some(lowered)
    }
}

/// Normalizes a filesystem folder path for comparison (`/` separators, no trailing slash
/// except `/` or `c:/`, lowercase on Windows drive letters and UNC paths).
#[must_use]
pub fn normalize_folder_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let bytes = trimmed.as_bytes();
    let is_windows = trimmed.contains('\\')
        || trimmed.starts_with("//")
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':');
    let mut out = trimmed.replace('\\', "/");
    while out.len() > 1 && out.ends_with('/') {
        // Keep `C:/` root slash intact.
        if out.len() == 3 && out.as_bytes().get(1) == Some(&b':') {
            break;
        }
        out.pop();
    }
    if is_windows {
        out.make_ascii_lowercase();
    }
    out
}

fn expand_home_prefix(rule: &str, home_dir: Option<&str>) -> String {
    let trimmed = rule.trim();
    let Some(home) = home_dir.map(str::trim).filter(|h| !h.is_empty()) else {
        return trimmed.to_owned();
    };
    let clean_home = home.trim_end_matches(['/', '\\']);
    if trimmed == "~" {
        clean_home.to_owned()
    } else if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
    {
        format!("{clean_home}/{rest}")
    } else {
        trimmed.to_owned()
    }
}

/// Matches a glob pattern containing `*` (0+ chars) and `?` (single char) against `text`.
#[must_use]
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_pi: Option<usize> = None;
    let mut match_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_pi = Some(pi);
            match_ti = ti;
            pi += 1;
        } else if let Some(sp) = star_pi {
            pi = sp + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Specificity {
    exact: bool,
    literal_prefix: usize,
    total_len: usize,
}

fn rule_specificity(normalized_rule: &str) -> Specificity {
    let first_wild = normalized_rule.find(['*', '?']);
    Specificity {
        exact: first_wild.is_none(),
        literal_prefix: first_wild.unwrap_or(normalized_rule.len()),
        total_len: normalized_rule.len(),
    }
}

fn better_candidate<'a>(
    current: Option<(Specificity, &'a Profile, String)>,
    spec: Specificity,
    profile: &'a Profile,
    raw_rule: &str,
) -> Option<(Specificity, &'a Profile, String)> {
    match current {
        None => Some((spec, profile, raw_rule.to_owned())),
        Some((best_spec, best_prof, best_rule)) => {
            let replace = if spec != best_spec {
                spec > best_spec
            } else if profile.is_default != best_prof.is_default {
                !profile.is_default
            } else {
                profile.id < best_prof.id
            };
            if replace {
                Some((spec, profile, raw_rule.to_owned()))
            } else {
                Some((best_spec, best_prof, best_rule))
            }
        }
    }
}

/// Resolves the active profile for a launch or workspace according to strict precedence:
///
/// 1. Explicit `explicit_profile_id` (fails closed with [`ProfileResolveError::UnknownExplicitProfile`] if missing)
/// 2. Best matching `repo_rules` against normalized `repo_remote_url`
/// 3. Best matching `folder_rules` against normalized `folder_path` (with `~/` expansion)
/// 4. `active_profile_id` from the UI if it exists in `profiles`
/// 5. Default profile (`is_default == true` or `id == "default"`)
///
/// # Errors
/// Returns [`ProfileResolveError`] if an explicit profile id does not exist or no default exists.
pub fn resolve_profile(
    profiles: &[Profile],
    input: &ProfileResolutionInput<'_>,
) -> Result<ProfileResolution, ProfileResolveError> {
    if let Some(explicit) = input
        .explicit_profile_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return profiles
            .iter()
            .find(|p| p.id == explicit)
            .map(|p| ProfileResolution {
                profile_id: p.id.clone(),
                source: ProfileMatchSource::Explicit,
                matched_rule: None,
            })
            .ok_or_else(|| ProfileResolveError::UnknownExplicitProfile(explicit.to_owned()));
    }

    if let Some(remote) = input.repo_remote_url.and_then(canonical_repo_id) {
        let mut best: Option<(Specificity, &Profile, String)> = None;
        for profile in profiles {
            for rule in &profile.repo_rules {
                let Some(norm_rule) = normalize_repo_rule(rule) else {
                    continue;
                };
                if glob_match(&norm_rule, &remote) {
                    best = better_candidate(best, rule_specificity(&norm_rule), profile, rule);
                }
            }
        }
        if let Some((_, profile, matched_rule)) = best {
            return Ok(ProfileResolution {
                profile_id: profile.id.clone(),
                source: ProfileMatchSource::RepoRule,
                matched_rule: Some(matched_rule),
            });
        }
    }

    if let Some(folder) = input
        .folder_path
        .map(normalize_folder_path)
        .filter(|s| !s.is_empty())
    {
        let mut best: Option<(Specificity, &Profile, String)> = None;
        for profile in profiles {
            for rule in &profile.folder_rules {
                let expanded = expand_home_prefix(rule, input.home_dir);
                let norm_rule = normalize_folder_path(&expanded);
                if norm_rule.is_empty() {
                    continue;
                }
                let matches = if norm_rule.contains(['*', '?']) {
                    glob_match(&norm_rule, &folder)
                } else if norm_rule == "/" {
                    folder.starts_with('/')
                } else if norm_rule.ends_with('/') {
                    folder.starts_with(&norm_rule)
                } else {
                    folder == norm_rule || folder.starts_with(&format!("{norm_rule}/"))
                };
                if matches {
                    best = better_candidate(best, rule_specificity(&norm_rule), profile, rule);
                }
            }
        }
        if let Some((_, profile, matched_rule)) = best {
            return Ok(ProfileResolution {
                profile_id: profile.id.clone(),
                source: ProfileMatchSource::FolderRule,
                matched_rule: Some(matched_rule),
            });
        }
    }

    if let Some(active) = input
        .active_profile_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && let Some(profile) = profiles.iter().find(|p| p.id == active)
    {
        return Ok(ProfileResolution {
            profile_id: profile.id.clone(),
            source: ProfileMatchSource::ActiveUi,
            matched_rule: None,
        });
    }

    profiles
        .iter()
        .find(|p| p.is_default || p.id == DEFAULT_PROFILE_ID)
        .map(|p| ProfileResolution {
            profile_id: p.id.clone(),
            source: ProfileMatchSource::Default,
            matched_rule: None,
        })
        .ok_or(ProfileResolveError::NoDefaultProfile)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profiles() -> Vec<Profile> {
        let mut personal = Profile::default_personal("2026-12-13T00:00:00Z");
        personal.folder_rules = vec!["~/projects".to_owned()];

        let mut work = Profile::default_personal("2026-12-13T00:00:00Z");
        work.id = "work".to_owned();
        work.name = "Work".to_owned();
        work.color = "#10b981".to_owned();
        work.is_default = false;
        work.browser_partition = browser_partition_for("work");
        work.repo_rules = vec!["github.com/acme/*".to_owned()];
        work.folder_rules = vec!["~/projects/work".to_owned(), "C:\\Clients\\Acme".to_owned()];

        let mut urgent = Profile::default_personal("2026-12-13T00:00:00Z");
        urgent.id = "acme-sec".to_owned();
        urgent.name = "Acme Security".to_owned();
        urgent.is_default = false;
        urgent.browser_partition = browser_partition_for("acme-sec");
        urgent.repo_rules = vec!["github.com/acme/security-core".to_owned()];

        vec![personal, work, urgent]
    }

    #[test]
    fn validates_profile_ids_and_secret_key_length_bounds() {
        assert!(validate_profile_id("default").is_ok());
        assert!(validate_profile_id("work-client_1").is_ok());
        assert!(validate_profile_id(&"a".repeat(MAX_PROFILE_ID_LEN)).is_ok());
        assert!(validate_profile_id(&"a".repeat(MAX_PROFILE_ID_LEN + 1)).is_err());
        assert!(validate_profile_id("").is_err());
        assert!(validate_profile_id("-work").is_err());
        assert!(validate_profile_id("Work").is_err());
        assert!(validate_profile_id("work__1").is_err());
        assert!(validate_profile_id("work/1").is_err());

        for key in PROFILE_ALL_SECRET_KEYS {
            let full = secret_key(&"a".repeat(MAX_PROFILE_ID_LEN), key);
            assert!(
                full.len() <= 64,
                "secret key '{full}' exceeds 64 chars ({})",
                full.len()
            );
        }
    }

    #[test]
    fn validates_and_normalizes_colors_and_slugs() {
        assert_eq!(validate_profile_color("#3B82F6").expect("hex"), "#3b82f6");
        assert!(validate_profile_color("3b82f6").is_err());
        assert!(validate_profile_color("#12345").is_err());
        assert!(validate_profile_color("#gggggg").is_err());

        assert_eq!(slugify_profile_id("Client Acme Inc."), "client-acme-inc");
        assert_eq!(slugify_profile_id("   "), "profile");
    }

    #[test]
    fn normalizes_git_remote_urls_across_protocols() {
        assert_eq!(
            canonical_repo_id("git@github.com:Acme/Web-App.git").as_deref(),
            Some("github.com/acme/web-app")
        );
        assert_eq!(
            canonical_repo_id("ssh://git@gitlab.corp.com:22/team/sub/service.git/").as_deref(),
            Some("gitlab.corp.com/team/sub/service")
        );
        assert_eq!(
            canonical_repo_id("https://token@bitbucket.org/Acme/Core.git").as_deref(),
            Some("bitbucket.org/acme/core")
        );
        assert_eq!(canonical_repo_id("C:\\Users\\Me\\repo"), None);
        assert_eq!(canonical_repo_id("/tmp/local-repo"), None);
    }

    #[test]
    fn resolves_profile_with_strict_precedence_and_specificity() {
        let profiles = sample_profiles();
        let home = Some("/home/dev");

        // 1. Explicit wins over matching repo/folder rules.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                explicit_profile_id: Some("default"),
                repo_remote_url: Some("git@github.com:acme/security-core.git"),
                folder_path: Some("/home/dev/projects/work/app"),
                active_profile_id: Some("work"),
                home_dir: home,
            },
        )
        .expect("explicit");
        assert_eq!(r.profile_id, "default");
        assert_eq!(r.source, ProfileMatchSource::Explicit);

        // 2. Unknown explicit fails closed rather than falling back to default.
        let err = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                explicit_profile_id: Some("nonexistent"),
                ..Default::default()
            },
        )
        .expect_err("unknown explicit");
        assert!(matches!(
            err,
            ProfileResolveError::UnknownExplicitProfile(_)
        ));

        // 3. Exact repo rule beats wildcard repo rule even if work matches wildcard.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                repo_remote_url: Some("https://github.com/acme/security-core.git"),
                folder_path: Some("/home/dev/projects/work/sec"),
                active_profile_id: Some("default"),
                home_dir: home,
                ..Default::default()
            },
        )
        .expect("exact repo");
        assert_eq!(r.profile_id, "acme-sec");
        assert_eq!(r.source, ProfileMatchSource::RepoRule);

        // 4. More specific folder rule (~/projects/work) beats broader ~/projects.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                folder_path: Some("/home/dev/projects/work/api"),
                active_profile_id: Some("default"),
                home_dir: home,
                ..Default::default()
            },
        )
        .expect("folder specificity");
        assert_eq!(r.profile_id, "work");
        assert_eq!(r.source, ProfileMatchSource::FolderRule);

        // 5. Windows case-insensitive folder rule match.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                folder_path: Some("c:/clients/acme/service"),
                home_dir: Some("C:\\Users\\Dev"),
                ..Default::default()
            },
        )
        .expect("windows folder");
        assert_eq!(r.profile_id, "work");
        assert_eq!(r.source, ProfileMatchSource::FolderRule);

        // 6. Active UI profile when no rule matches.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                folder_path: Some("/tmp/other"),
                active_profile_id: Some("work"),
                home_dir: home,
                ..Default::default()
            },
        )
        .expect("active ui");
        assert_eq!(r.profile_id, "work");
        assert_eq!(r.source, ProfileMatchSource::ActiveUi);

        // 7. Default fallback when active is unknown or unset.
        let r = resolve_profile(
            &profiles,
            &ProfileResolutionInput {
                active_profile_id: Some("deleted-id"),
                ..Default::default()
            },
        )
        .expect("default fallback");
        assert_eq!(r.profile_id, "default");
        assert_eq!(r.source, ProfileMatchSource::Default);
    }
}
