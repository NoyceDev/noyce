//! Unified workspace/client identity profiles, legacy provider profiles, and launch env resolution.
//!
//! Enforces fail-closed credential and config isolation per profile (`Cycle 2026-12-13`).

use crate::api::{AppState, validate_auth};
use axum::{
    Json,
    extract::{Path as AxumPath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use noyce_core::profiles::{
    AccountMode, AgentAccountConfig, DEFAULT_PROFILE_COLOR, DEFAULT_PROFILE_ID,
    PROFILE_ALL_SECRET_KEYS, PROFILE_BOTS_CHAT_PREF_SCOPES, PROFILE_BOTS_CHAT_SECRET_KEYS,
    PROFILE_ENV_VAR, PROFILE_GIT_FORGE_PREF_SCOPES, PROFILE_GIT_FORGE_SECRET_FILES,
    PROFILE_ISSUE_TRACKER_PREF_SCOPES, PROFILE_ISSUE_TRACKER_SECRET_FILES,
    PROFILE_ISSUE_TRACKER_SECRET_KEYS, PROFILE_MCP_PREF_SCOPES, PROFILE_MCP_SECRET_KEYS, Profile,
    ProfileCopyOptions, ProfileResolution, ProfileResolutionInput, secret_key,
    validate_profile_color, validate_profile_id,
};
use noyce_core::{ProfileSignInState, ProviderProfile, canonical_profile_agent, provider_env_var};
use noyce_store::Database;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Resolved `(profile_id, env_overrides)` pair for launching an agent.
pub(crate) type ResolvedProfileEnv = (Option<String>, Vec<(String, String)>);

/// Abstraction over OS secret storage so copy-over and cleanup can be unit tested without touching
/// the host keyring or DPAPI vault.
pub(crate) trait ProfileSecretStore: Sync {
    fn load(&self, name: &str) -> Result<Option<String>, String>;
    fn save(&self, name: &str, value: &str) -> Result<(), String>;
    fn delete(&self, name: &str) -> Result<(), String>;
}

/// Live OS secret store backed by `noyce_platform::secrets`.
pub(crate) struct OsProfileSecretStore;

impl ProfileSecretStore for OsProfileSecretStore {
    fn load(&self, name: &str) -> Result<Option<String>, String> {
        noyce_platform::secrets::load_secret(name).map_err(|e| e.to_string())
    }

    fn save(&self, name: &str, value: &str) -> Result<(), String> {
        noyce_platform::secrets::save_secret(name, value).map_err(|e| e.to_string())
    }

    fn delete(&self, name: &str) -> Result<(), String> {
        noyce_platform::secrets::delete_secret(name).map_err(|e| e.to_string())
    }
}

/// The secret store the integration settings handlers (MCP servers, Slack) use. Tests get a
/// shared in-memory store, so no test can reach the real keyring.
#[cfg(not(test))]
pub(crate) fn integration_secrets() -> &'static dyn ProfileSecretStore {
    &OsProfileSecretStore
}

/// The secret store the integration settings handlers use: in tests, [`test_secrets::STORE`].
#[cfg(test)]
pub(crate) fn integration_secrets() -> &'static dyn ProfileSecretStore {
    &*test_secrets::STORE
}

/// An in-memory secret store shared by handler tests. Entry names carry the profile id, so a
/// test that uses its own profile id is isolated from the others.
#[cfg(test)]
pub(crate) mod test_secrets {
    use super::ProfileSecretStore;
    use std::collections::{HashMap, HashSet};
    use std::sync::{LazyLock, Mutex};
    use std::time::Duration;

    /// Fake store with failure and delay injection by entry-name substring.
    #[derive(Default)]
    pub(crate) struct FakeSecretStore {
        map: Mutex<HashMap<String, String>>,
        fail_saves: Mutex<HashSet<String>>,
        slow_loads: Mutex<HashSet<String>>,
    }

    /// The store [`super::integration_secrets`] returns in tests.
    pub(crate) static STORE: LazyLock<FakeSecretStore> = LazyLock::new(FakeSecretStore::default);

    fn matches(set: &Mutex<HashSet<String>>, name: &str) -> bool {
        set.lock()
            .expect("lock")
            .iter()
            .any(|part| name.contains(part.as_str()))
    }

    impl FakeSecretStore {
        /// Makes saves and deletes of names containing `part` fail (or succeed again).
        pub(crate) fn fail_saves(&self, part: &str, fail: bool) {
            let mut set = self.fail_saves.lock().expect("lock");
            if fail {
                set.insert(part.to_owned());
            } else {
                set.remove(part);
            }
        }

        /// Makes loads of names containing `part` take a while, widening race windows.
        pub(crate) fn slow_loads(&self, part: &str) {
            self.slow_loads
                .lock()
                .expect("lock")
                .insert(part.to_owned());
        }

        /// Stores `value` under `name` directly.
        pub(crate) fn put(&self, name: &str, value: &str) {
            self.map
                .lock()
                .expect("lock")
                .insert(name.to_owned(), value.to_owned());
        }

        /// The value under `name`.
        pub(crate) fn get(&self, name: &str) -> Option<String> {
            self.map.lock().expect("lock").get(name).cloned()
        }
    }

    /// A file-backed database with a saved non-default profile `profile_id`, plus the state
    /// that serves it and request headers that pass authorization.
    pub(crate) fn state_with_profile(
        dir: &std::path::Path,
        profile_id: &str,
    ) -> (crate::api::AppState, axum::http::HeaderMap) {
        let db = noyce_store::Database::open(&dir.join("state.db")).expect("database");
        db.save_profile(&noyce_core::profiles::Profile {
            id: profile_id.to_owned(),
            name: profile_id.to_owned(),
            is_default: false,
            ..noyce_core::profiles::Profile::default_personal("2026-12-15T00:00:00Z")
        })
        .expect("profile");
        let state = crate::api::AppState {
            db: std::sync::Arc::new(tokio::sync::Mutex::new(db)),
            bearer_token: "integration-test-token".to_owned(),
            orchestrator: None,
            remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
        };
        let mut headers = axum::http::HeaderMap::new();
        headers.insert(
            "authorization",
            "Bearer integration-test-token".parse().expect("header"),
        );
        (state, headers)
    }

    /// Makes every settings write whose key contains `needle` fail in the database at
    /// `dir/state.db`, the way a full disk or a read-only data folder would.
    pub(crate) fn fail_pref_writes(dir: &std::path::Path, needle: &str) {
        let conn = rusqlite::Connection::open(dir.join("state.db")).expect("second connection");
        conn.execute_batch(&format!(
            "CREATE TRIGGER fail_insert BEFORE INSERT ON desktop_preferences WHEN instr(NEW.key, '{needle}') > 0 BEGIN SELECT RAISE(ABORT, 'disk full'); END;
             CREATE TRIGGER fail_update BEFORE UPDATE ON desktop_preferences WHEN instr(NEW.key, '{needle}') > 0 BEGIN SELECT RAISE(ABORT, 'disk full'); END;"
        ))
        .expect("trigger");
    }

    impl ProfileSecretStore for FakeSecretStore {
        fn load(&self, name: &str) -> Result<Option<String>, String> {
            if matches(&self.slow_loads, name) {
                std::thread::sleep(Duration::from_millis(60));
            }
            Ok(self.get(name))
        }
        fn save(&self, name: &str, value: &str) -> Result<(), String> {
            if matches(&self.fail_saves, name) {
                return Err("secure storage refused the write".to_owned());
            }
            self.put(name, value);
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), String> {
            if matches(&self.fail_saves, name) {
                return Err("secure storage refused the write".to_owned());
            }
            self.map.lock().expect("lock").remove(name);
            Ok(())
        }
    }
}

/// Validates explicit `requested` profile id against DB or falls back to `active_profile_id`.
pub(crate) fn effective_profile_id(
    db: &Database,
    requested: Option<&str>,
) -> Result<String, String> {
    if let Some(pid) = requested.map(str::trim).filter(|s| !s.is_empty()) {
        if db
            .get_profile(pid)
            .map_err(|e| format!("Could not read profile '{pid}': {e}"))?
            .is_some()
        {
            return Ok(pid.to_owned());
        }
        return Err(format!("Profile '{pid}' was not found."));
    }
    db.active_profile_id()
        .map_err(|e| format!("Could not read active profile: {e}"))
}

/// Returns the human-readable display name for `profile_id` (falling back to the ID itself).
#[must_use]
pub(crate) fn profile_display_name(db: &Database, profile_id: &str) -> String {
    db.get_profile(profile_id)
        .ok()
        .flatten()
        .map_or_else(|| profile_id.to_owned(), |p| p.name)
}

/// Resolves `(profile_id, profile_name)` for a session and/or workspace path.
#[must_use]
pub(crate) fn session_or_workspace_profile(
    db: &Database,
    session_id: Option<&str>,
    workspace: Option<&Path>,
) -> (String, String) {
    if let Some(sid) = session_id {
        if let Ok(Some(pid)) = db.conversation_profile(sid) {
            let name = profile_display_name(db, &pid);
            return (pid, name);
        }
        if let Ok(pid) = db.resolved_conversation_profile_id(sid)
            && pid != DEFAULT_PROFILE_ID
        {
            let name = profile_display_name(db, &pid);
            return (pid, name);
        }
    }
    if let Ok(resolved) = resolve_workspace_profile(db, workspace, None) {
        let name = profile_display_name(db, &resolved.profile_id);
        return (resolved.profile_id, name);
    }
    (
        DEFAULT_PROFILE_ID.to_owned(),
        noyce_core::profiles::DEFAULT_PROFILE_NAME.to_owned(),
    )
}

/// Resolves the active unified profile for an optional explicit ID or workspace path.
pub(crate) fn resolve_workspace_profile(
    db: &Database,
    repo: Option<&Path>,
    explicit_profile_id: Option<&str>,
) -> Result<ProfileResolution, String> {
    let profiles = db
        .list_profiles()
        .map_err(|e| format!("Could not read profiles: {e}"))?;
    let active_id = db.active_profile_id().ok();
    let remote_url = repo.and_then(|p| noyce_platform::resolve_git_repo_and_remote(p).1);
    let folder_str = repo.map(|p| p.to_string_lossy().into_owned());
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    noyce_core::profiles::resolve_profile(
        &profiles,
        &ProfileResolutionInput {
            explicit_profile_id,
            repo_remote_url: remote_url.as_deref(),
            folder_path: folder_str.as_deref(),
            active_profile_id: active_id.as_deref(),
            home_dir: Some(&home),
        },
    )
    .map_err(|e| e.to_string())
}

/// Resolves a profile-scoped OS secret strictly (failing closed for non-default profiles).
///
/// Only when `profile_id == "default"` does this check the legacy unnamespaced `key` if the
/// profile-namespaced secret is absent.
pub(crate) fn load_profile_secret_with(
    store: &dyn ProfileSecretStore,
    profile_id: &str,
    key: &str,
) -> Result<Option<String>, String> {
    if let Some(val) = store.load(&secret_key(profile_id, key))? {
        return Ok(Some(val));
    }
    if profile_id == DEFAULT_PROFILE_ID {
        return store.load(key);
    }
    Ok(None)
}

/// Saves a profile-scoped OS secret (mirroring legacy unnamespaced `key` for `"default"`).
pub(crate) fn save_profile_secret_with(
    store: &dyn ProfileSecretStore,
    profile_id: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
    store.save(&secret_key(profile_id, key), value)?;
    if profile_id == DEFAULT_PROFILE_ID {
        store.save(key, value)?;
    }
    Ok(())
}

/// Deletes a profile-scoped OS secret (also deleting legacy `key` for `"default"`).
pub(crate) fn delete_profile_secret_with(
    store: &dyn ProfileSecretStore,
    profile_id: &str,
    key: &str,
) -> Result<(), String> {
    store.delete(&secret_key(profile_id, key))?;
    if profile_id == DEFAULT_PROFILE_ID {
        store.delete(key)?;
    }
    Ok(())
}

/// Reads a profile-scoped secret from the OS secret store (fail closed for non-default profiles).
pub(crate) fn load_profile_secret(profile_id: &str, key: &str) -> Result<Option<String>, String> {
    load_profile_secret_with(&OsProfileSecretStore, profile_id, key)
}

/// Saves a profile-scoped secret to the OS secret store.
pub(crate) fn save_profile_secret(profile_id: &str, key: &str, value: &str) -> Result<(), String> {
    save_profile_secret_with(&OsProfileSecretStore, profile_id, key, value)
}

/// Deletes a profile-scoped secret from the OS secret store.
pub(crate) fn delete_profile_secret(profile_id: &str, key: &str) -> Result<(), String> {
    delete_profile_secret_with(&OsProfileSecretStore, profile_id, key)
}

/// Returns the readable private credential file path under `base` for `(profile_id, file_name)`.
///
/// Only `"default"` falls back to `<base>/<file_name>` if the profile-scoped file does not exist.
#[must_use]
pub(crate) fn resolve_profile_secret_file_for_read_in(
    base: &Path,
    profile_id: &str,
    file_name: &str,
) -> Option<PathBuf> {
    let scoped = noyce_platform::profile_secret_file_in(base, profile_id, file_name).ok()?;
    if scoped.exists() {
        return Some(scoped);
    }
    if profile_id == DEFAULT_PROFILE_ID {
        let legacy = base.join(file_name);
        if legacy.exists() {
            return Some(legacy);
        }
    }
    None
}

/// Returns the readable private credential file path under `noyce_home` for `(profile_id, file_name)`.
#[must_use]
pub(crate) fn resolve_profile_secret_file_for_read(
    profile_id: &str,
    file_name: &str,
) -> Option<PathBuf> {
    resolve_profile_secret_file_for_read_in(&noyce_platform::noyce_home(), profile_id, file_name)
}

/// Writes an owner-private credential file for `profile_id` under `base` (mirroring legacy root file for `"default"`).
pub(crate) fn write_profile_secret_file_in(
    base: &Path,
    profile_id: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    let scoped = noyce_platform::profile_secret_file_in(base, profile_id, file_name)?;
    noyce_platform::write_private_file(&scoped, bytes).map_err(|e| e.to_string())?;
    if profile_id == DEFAULT_PROFILE_ID {
        let legacy = base.join(file_name);
        noyce_platform::write_private_file(&legacy, bytes).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Writes an owner-private credential file for `profile_id` under `noyce_home`.
pub(crate) fn write_profile_secret_file(
    profile_id: &str,
    file_name: &str,
    bytes: &[u8],
) -> Result<(), String> {
    write_profile_secret_file_in(&noyce_platform::noyce_home(), profile_id, file_name, bytes)
}

/// Removes an owner-private credential file for `profile_id` under `noyce_home`.
pub(crate) fn remove_profile_secret_file(profile_id: &str, file_name: &str) -> Result<(), String> {
    let home = noyce_platform::noyce_home();
    let scoped = noyce_platform::profile_secret_file_in(&home, profile_id, file_name)?;
    remove_file_if_present(&scoped)?;
    if profile_id == DEFAULT_PROFILE_ID {
        remove_file_if_present(&home.join(file_name))?;
    }
    Ok(())
}

fn remove_file_if_present(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err.to_string()),
    }
}

/// Ensures isolated agent home directories exist for any agent configured with `AccountMode::Isolated`.
pub(crate) fn provision_isolated_agent_homes_in(
    base: &Path,
    profile: &Profile,
) -> Result<(), String> {
    for (agent, cfg) in &profile.agents {
        if cfg.enabled && cfg.account_mode == AccountMode::Isolated {
            noyce_platform::ensure_profile_agent_home_in(base, &profile.id, agent)?;
        }
    }
    Ok(())
}

/// Copies selected non-secret prefs and secret files from `source` to `target` (never copying runtime state).
pub(crate) fn copy_non_keyring_profile_domains_in(
    db: &Database,
    home: &Path,
    target: &mut Profile,
    opts: &ProfileCopyOptions,
) -> Result<(), String> {
    if opts.source_profile_id.trim() == target.id {
        return Err("Cannot copy a profile onto itself.".to_owned());
    }
    let source = db
        .get_profile(&opts.source_profile_id)
        .map_err(|e| format!("Could not read source profile: {e}"))?
        .ok_or_else(|| {
            format!(
                "Source profile '{}' does not exist.",
                opts.source_profile_id
            )
        })?;

    // Read every selected credential file before changing anything, so an unreadable one
    // stops the copy instead of leaving a profile that looks configured but has no credentials.
    let forge_files = if opts.git_forges {
        read_secret_files_in(home, &source.id, PROFILE_GIT_FORGE_SECRET_FILES)?
    } else {
        Vec::new()
    };
    let tracker_files = if opts.issue_trackers {
        read_secret_files_in(home, &source.id, PROFILE_ISSUE_TRACKER_SECRET_FILES)?
    } else {
        Vec::new()
    };

    if opts.agents {
        target.agents = source.agents.clone();
    }
    if opts.git_forges {
        db.copy_profile_prefs(&source.id, &target.id, PROFILE_GIT_FORGE_PREF_SCOPES)
            .map_err(|e| format!("Could not copy git forge preferences: {e}"))?;
        write_secret_files_in(home, &target.id, &forge_files)?;
    }
    if opts.issue_trackers {
        db.copy_profile_prefs(&source.id, &target.id, PROFILE_ISSUE_TRACKER_PREF_SCOPES)
            .map_err(|e| format!("Could not copy issue tracker preferences: {e}"))?;
        write_secret_files_in(home, &target.id, &tracker_files)?;
    }
    if opts.bots_and_chat {
        db.copy_profile_prefs(&source.id, &target.id, PROFILE_BOTS_CHAT_PREF_SCOPES)
            .map_err(|e| format!("Could not copy bot and chat preferences: {e}"))?;
    }
    if opts.mcp_servers {
        db.copy_profile_prefs(&source.id, &target.id, PROFILE_MCP_PREF_SCOPES)
            .map_err(|e| format!("Could not copy MCP server list: {e}"))?;
    }
    Ok(())
}

/// The contents of each of `files` the source profile has. A file that is absent (or was
/// removed after it was found) is skipped; one that exists but can't be read is an error.
fn read_secret_files_in<'a>(
    home: &Path,
    from_id: &str,
    files: &[&'a str],
) -> Result<Vec<(&'a str, Vec<u8>)>, String> {
    let mut found = Vec::new();
    for file_name in files {
        let Some(src) = resolve_profile_secret_file_for_read_in(home, from_id, file_name) else {
            continue;
        };
        match std::fs::read(&src) {
            Ok(bytes) => found.push((*file_name, bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(format!(
                    "Noyce could not read the saved credentials file {file_name} of profile '{from_id}' ({e}), so nothing was copied. Check that the file in the Noyce data folder is readable, or turn off copying that integration and sign in to it in the new profile instead."
                ));
            }
        }
    }
    Ok(found)
}

fn write_secret_files_in(
    home: &Path,
    to_id: &str,
    files: &[(&str, Vec<u8>)],
) -> Result<(), String> {
    for (file_name, bytes) in files {
        write_profile_secret_file_in(home, to_id, file_name, bytes)?;
    }
    Ok(())
}

/// Copies selected OS keyring secret entries from `source_profile_id` to `target_profile_id`.
pub(crate) fn copy_keyring_secrets_with(
    store: &dyn ProfileSecretStore,
    target_id: &str,
    opts: &ProfileCopyOptions,
) -> Result<(), String> {
    let mut keys: Vec<&'static str> = Vec::new();
    if opts.issue_trackers {
        keys.extend_from_slice(PROFILE_ISSUE_TRACKER_SECRET_KEYS);
    }
    if opts.bots_and_chat {
        keys.extend_from_slice(PROFILE_BOTS_CHAT_SECRET_KEYS);
    }
    if opts.mcp_servers {
        keys.extend_from_slice(PROFILE_MCP_SECRET_KEYS);
    }
    for key in keys {
        if let Some(val) = load_profile_secret_with(store, &opts.source_profile_id, key)? {
            save_profile_secret_with(store, target_id, key, &val)?;
        }
    }
    Ok(())
}

/// Resolves the environment overrides for a launch bound to optional `profile_id`, `agent`, and `repo`.
///
/// # Errors
/// Returns a user-facing refusal message if an explicit `profile_id` is missing, the agent is
/// disabled in the profile, or the credential root is unavailable / crosses a Windows-WSL boundary.
pub(crate) fn resolve_profile_env(
    db: &Database,
    agent: &str,
    repo: &Path,
    profile_id: Option<&str>,
) -> Result<ResolvedProfileEnv, String> {
    resolve_profile_env_in(db, &noyce_platform::noyce_home(), agent, repo, profile_id)
}

/// Testable implementation of [`resolve_profile_env`] taking explicit `home` directory for isolated roots.
pub(crate) fn resolve_profile_env_in(
    db: &Database,
    home: &Path,
    agent: &str,
    repo: &Path,
    profile_id: Option<&str>,
) -> Result<ResolvedProfileEnv, String> {
    let explicit = profile_id.map(str::trim).filter(|s| !s.is_empty());
    if let Some(pid) = explicit {
        if let Some(unified) = db
            .get_profile(pid)
            .map_err(|e| format!("Could not read profile '{pid}': {e}"))?
        {
            return resolve_unified_profile_env(&unified, home, agent, repo, true);
        }
        // Fallback for legacy single-agent ProviderProfiles created before v19 migration.
        let legacy = db
            .get_provider_profile(pid)
            .map_err(|e| format!("Could not read profile '{pid}': {e}"))?
            .ok_or_else(|| {
                format!("Profile '{pid}' was not found; refusing to launch under default identity.")
            })?;
        let Some(canonical) = canonical_profile_agent(agent) else {
            return Err(format!("Profiles are not supported for agent '{agent}'."));
        };
        if legacy.agent != canonical {
            return Err(format!(
                "Profile '{}' is for {}, not {canonical}.",
                legacy.label, legacy.agent
            ));
        }
        let resolved_root =
            noyce_platform::validate_profile_root(&legacy.agent, &legacy.config_root, Some(repo))?;
        let env_var = provider_env_var(&legacy.agent)
            .ok_or_else(|| format!("No environment override defined for {}", legacy.agent))?;
        return Ok((
            Some(legacy.id),
            vec![
                (env_var.to_owned(), resolved_root),
                (PROFILE_ENV_VAR.to_owned(), pid.to_owned()),
            ],
        ));
    }

    let resolution = resolve_workspace_profile(db, Some(repo), None)?;
    let profile = db
        .get_profile(&resolution.profile_id)
        .map_err(|e| format!("Could not read profile '{}': {e}", resolution.profile_id))?
        .ok_or_else(|| {
            format!(
                "Resolved profile '{}' does not exist.",
                resolution.profile_id
            )
        })?;
    resolve_unified_profile_env(&profile, home, agent, repo, false)
}

fn resolve_unified_profile_env(
    profile: &Profile,
    home: &Path,
    agent: &str,
    repo: &Path,
    explicit: bool,
) -> Result<ResolvedProfileEnv, String> {
    let mut env = vec![(PROFILE_ENV_VAR.to_owned(), profile.id.clone())];
    if let Some(canonical) = canonical_profile_agent(agent) {
        let cfg = profile.agent_config(canonical);
        if !cfg.enabled {
            let label = noyce_pty::mcp_servers::agent_label(canonical);
            return Err(format!(
                "{label} is disabled in the '{}' profile. Enable it in Settings > Profiles.",
                profile.name
            ));
        }
        let env_var = provider_env_var(canonical)
            .ok_or_else(|| format!("No environment override defined for {canonical}"))?;
        match &cfg.account_mode {
            AccountMode::Shared => {}
            AccountMode::Isolated => {
                let repo_str = repo.to_string_lossy();
                if noyce_core::wsl::distro_of(&repo_str).is_some()
                    || (cfg!(windows) && repo_str.starts_with('/'))
                {
                    return Err(format!(
                        "Isolated home for '{}' cannot cross Windows/WSL boundaries. Use a WSL Custom path for WSL workspaces.",
                        profile.name
                    ));
                }
                let isolated =
                    noyce_platform::ensure_profile_agent_home_in(home, &profile.id, canonical)?;
                env.push((env_var.to_owned(), isolated.to_string_lossy().into_owned()));
            }
            AccountMode::CustomPath { path } => {
                let resolved = noyce_platform::validate_profile_root(canonical, path, Some(repo))?;
                env.push((env_var.to_owned(), resolved));
            }
        }
    }

    let bound_id = if explicit || profile.id != DEFAULT_PROFILE_ID {
        Some(profile.id.clone())
    } else {
        None
    };
    Ok((bound_id, env))
}

fn probe_agent_sign_in_in(
    home: &Path,
    profile_id: &str,
    agent: &str,
    cfg: &AgentAccountConfig,
) -> Value {
    let resolved_root = match &cfg.account_mode {
        AccountMode::Shared => noyce_platform::default_profile_root(agent)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        AccountMode::Isolated => noyce_platform::profile_agent_home_in(home, profile_id, agent)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        AccountMode::CustomPath { path } => path.clone(),
    };
    let sign_in = if resolved_root.is_empty() {
        ProfileSignInState::Unavailable
    } else {
        noyce_platform::probe_profile_sign_in(agent, &resolved_root)
    };
    json!({
        "enabled": cfg.enabled,
        "account_mode": cfg.account_mode,
        "default_model": cfg.default_model,
        "resolved_root": resolved_root,
        "sign_in": sign_in,
    })
}

pub(crate) fn serialize_unified_profile(profile: &Profile) -> Value {
    let home = noyce_platform::noyce_home();
    let mut agent_statuses = serde_json::Map::new();
    for &agent in noyce_core::profiles::KNOWN_PROFILE_AGENTS {
        let cfg = profile.agent_config(agent);
        agent_statuses.insert(
            agent.to_owned(),
            probe_agent_sign_in_in(&home, &profile.id, agent, &cfg),
        );
    }
    json!({
        "id": profile.id,
        "name": profile.name,
        "color": profile.color,
        "is_default": profile.is_default,
        "repo_rules": profile.repo_rules,
        "folder_rules": profile.folder_rules,
        "agents": profile.agents,
        "agent_statuses": Value::Object(agent_statuses),
        "browser_partition": profile.browser_partition,
        "created_at": profile.created_at,
        "updated_at": profile.updated_at,
    })
}

fn serialize_profile(profile: &ProviderProfile) -> Value {
    let sign_in = noyce_platform::probe_profile_sign_in(&profile.agent, &profile.config_root);
    let status = match sign_in {
        ProfileSignInState::Unavailable => "unavailable",
        _ => "ready",
    };
    json!({
        "id": profile.id,
        "label": profile.label,
        "agent": profile.agent,
        "config_root": profile.config_root,
        "env_var": provider_env_var(&profile.agent).unwrap_or_default(),
        "status": status,
        "sign_in": sign_in,
    })
}

fn default_roots_json() -> Vec<Value> {
    ["claude-code", "codex", "antigravity", "opencode"]
        .into_iter()
        .filter_map(|agent| {
            let root = noyce_platform::default_profile_root(agent)?;
            let root_str = root.to_string_lossy().into_owned();
            let sign_in = noyce_platform::probe_profile_sign_in(agent, &root_str);
            Some(json!({
                "agent": agent,
                "config_root": root_str,
                "env_var": provider_env_var(agent).unwrap_or_default(),
                "sign_in": sign_in,
            }))
        })
        .collect()
}

fn validate_save_root(agent: &str, config_root: &str) -> Result<String, String> {
    let trimmed = config_root.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == b'\0') {
        return Err("Profile config root cannot be empty or contain control characters".to_owned());
    }
    if Path::new(trimmed)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Profile config root cannot contain '..' segments".to_owned());
    }
    if noyce_core::wsl::unc_to_linux(trimmed).is_some() || trimmed.starts_with('/') {
        return Ok(trimmed.to_owned());
    }
    noyce_platform::validate_profile_root(agent, trimmed, None)
}

fn make_profile_id(label: &str, taken: impl Fn(&str) -> bool) -> String {
    let slug: String = label
        .chars()
        .filter_map(|c| {
            if c.is_ascii_alphanumeric() {
                Some(c.to_ascii_lowercase())
            } else if c == ' ' || c == '-' || c == '_' {
                Some('-')
            } else {
                None
            }
        })
        .take(24)
        .collect();
    let slug = slug.trim_matches('-');
    let prefix = if slug.is_empty() { "profile" } else { slug };
    crate::unique_id::short_id(prefix, taken)
}

fn normalize_agents_map(
    raw: Option<BTreeMap<String, AgentAccountConfig>>,
) -> Result<BTreeMap<String, AgentAccountConfig>, String> {
    let map = match raw {
        Some(m) => m,
        None => Profile::default_personal("").agents,
    };
    let mut normalized = BTreeMap::new();
    for (agent_key, mut cfg) in map {
        let canonical = canonical_profile_agent(&agent_key)
            .ok_or_else(|| format!("Unsupported agent '{agent_key}'."))?;
        if let AccountMode::CustomPath { path } = &cfg.account_mode {
            let valid = validate_save_root(canonical, path)?;
            cfg.account_mode = AccountMode::CustomPath { path: valid };
        }
        normalized.insert(canonical.to_owned(), cfg);
    }
    for &known in noyce_core::profiles::KNOWN_PROFILE_AGENTS {
        normalized.entry(known.to_owned()).or_default();
    }
    Ok(normalized)
}

// --- Unified Profile HTTP Handlers & Payloads ---

#[derive(Debug, Deserialize)]
pub(crate) struct SaveUnifiedProfileRequest {
    #[serde(default)]
    id: Option<String>,
    name: String,
    #[serde(default)]
    color: Option<String>,
    #[serde(default)]
    repo_rules: Vec<String>,
    #[serde(default)]
    folder_rules: Vec<String>,
    #[serde(default)]
    agents: Option<BTreeMap<String, AgentAccountConfig>>,
    #[serde(default)]
    copy: Option<ProfileCopyOptions>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct DeleteProfileQuery {
    #[serde(default)]
    delete_isolated_homes: bool,
}

#[derive(Debug, Deserialize)]
pub(crate) struct ResolveProfileRequest {
    #[serde(default)]
    explicit_profile_id: Option<String>,
    #[serde(default)]
    repo_path: Option<String>,
    #[serde(default)]
    repo_remote_url: Option<String>,
}

fn json_error(status: StatusCode, message: impl Into<String>) -> Response {
    (
        status,
        Json(json!({ "ok": false, "message": message.into() })),
    )
        .into_response()
}

/// Core save operation used by both HTTP (`POST/PUT /api/v1/profiles`) and remote commands.
pub(crate) async fn save_unified_profile_op(
    db: &Arc<Mutex<Database>>,
    forced_id: Option<String>,
    req: SaveUnifiedProfileRequest,
) -> Result<(Profile, String), (StatusCode, String)> {
    let color = validate_profile_color(req.color.as_deref().unwrap_or(DEFAULT_PROFILE_COLOR))
        .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    let name = req.name.trim().to_owned();
    if name.is_empty() {
        return Err((
            StatusCode::BAD_REQUEST,
            "Profile name cannot be empty.".to_owned(),
        ));
    }
    let agents = normalize_agents_map(req.agents).map_err(|e| (StatusCode::BAD_REQUEST, e))?;

    let home = noyce_platform::noyce_home();
    let (mut profile, active_id) = {
        let guard = db.lock().await;
        let id = match forced_id.or(req.id) {
            Some(raw) if !raw.trim().is_empty() => {
                let clean = raw.trim().to_owned();
                validate_profile_id(&clean).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
                clean
            }
            _ => guard
                .allocate_profile_id(&name)
                .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?,
        };
        let is_default = id == DEFAULT_PROFILE_ID;
        let existing_created = guard
            .get_profile(&id)
            .ok()
            .flatten()
            .map(|p| p.created_at)
            .unwrap_or_default();
        let mut draft = Profile {
            id: id.clone(),
            name,
            color,
            is_default,
            repo_rules: req.repo_rules,
            folder_rules: req.folder_rules,
            agents,
            browser_partition: noyce_core::profiles::browser_partition_for(&id),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: existing_created,
            updated_at: String::new(),
        };
        if let Some(copy_opts) = req.copy.as_ref() {
            copy_non_keyring_profile_domains_in(&guard, &home, &mut draft, copy_opts)
                .map_err(|e| (StatusCode::BAD_REQUEST, e))?;
        }
        provision_isolated_agent_homes_in(&home, &draft)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let saved = guard
            .save_profile(&draft)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let active_id = guard
            .active_profile_id()
            .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
        (saved, active_id)
    };

    if let Some(copy_opts) = req.copy
        && (copy_opts.issue_trackers || copy_opts.bots_and_chat || copy_opts.mcp_servers)
    {
        let target_id = profile.id.clone();
        tokio::task::spawn_blocking(move || {
            copy_keyring_secrets_with(&OsProfileSecretStore, &target_id, &copy_opts)
        })
        .await
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))
        .and_then(|copied| copied.map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e)))
        .map_err(|(status, e)| {
            (
                status,
                format!(
                    "The profile was saved, but Noyce could not copy all of its saved credentials from your system's secure storage ({e}). Make sure secure storage is available and unlocked, then copy again, or enter the missing credentials in this profile's settings."
                ),
            )
        })?;
    }
    profile.browser_partition = noyce_core::profiles::browser_partition_for(&profile.id);
    Ok((profile, active_id))
}

/// Core delete operation used by both HTTP (`DELETE /api/v1/profiles/{id}`) and remote commands.
pub(crate) async fn delete_unified_profile_op(
    db: &Arc<Mutex<Database>>,
    id: &str,
    delete_isolated_homes: bool,
) -> Result<bool, (StatusCode, String)> {
    validate_profile_id(id).map_err(|e| (StatusCode::BAD_REQUEST, e))?;
    if id == DEFAULT_PROFILE_ID {
        return Err((
            StatusCode::BAD_REQUEST,
            "Cannot delete the built-in default Personal profile.".to_owned(),
        ));
    }
    let deleted = {
        let mut guard = db.lock().await;
        guard.delete_profile(id).map_err(|e| match e {
            noyce_store::Error::InvalidInput(msg) => (StatusCode::BAD_REQUEST, msg),
            other => (StatusCode::INTERNAL_SERVER_ERROR, other.to_string()),
        })?
    };
    if deleted {
        crate::bot_lease::reset_profile(id);
        crate::bot_inbound::clear_profile_status(id);
        crate::claude_token::clear_profile_tokens(db, id).await;
        noyce_platform::remove_profile_files(id, delete_isolated_homes)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
        let owned_id = id.to_owned();
        let _ = tokio::task::spawn_blocking(move || {
            for key in PROFILE_ALL_SECRET_KEYS {
                let _ = delete_profile_secret_with(&OsProfileSecretStore, &owned_id, key);
            }
        })
        .await;
    }
    Ok(deleted)
}

#[derive(Debug, Deserialize)]
pub(crate) struct SetAgentEnabledRequest {
    enabled: bool,
}

#[derive(Debug, Default, Deserialize)]
pub(crate) struct UnlinkAgentRequest {
    #[serde(default)]
    origin: Option<String>,
    #[serde(default)]
    delete_isolated_home: bool,
}

fn remove_isolated_agent_home(profile_id: &str, canonical_agent: &str) -> Result<(), String> {
    let profile_dir = noyce_platform::profile_dir(profile_id)?;
    if let Ok(meta) = std::fs::symlink_metadata(&profile_dir)
        && meta.file_type().is_symlink()
    {
        return Err("Refusing to remove symlinked profile directory.".to_owned());
    }
    let home_dir = noyce_platform::profile_agent_home(profile_id, canonical_agent)?;
    match std::fs::symlink_metadata(&home_dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err("Refusing to remove symlinked agent directory.".to_owned());
            }
            std::fs::remove_dir_all(&home_dir)
                .map_err(|e| format!("Could not remove isolated agent directory: {e}"))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("Could not inspect isolated agent directory: {err}")),
    }
}

/// Toggles whether `agent` is enabled within `profile_id`.
pub(crate) async fn set_profile_agent_enabled_op(
    db: &Arc<Mutex<Database>>,
    profile_id: &str,
    agent: &str,
    enabled: bool,
) -> Result<(Profile, String), (StatusCode, String)> {
    let canonical = canonical_profile_agent(agent).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("Unsupported agent '{agent}'."),
        )
    })?;
    let (saved, active_id) = {
        let guard = db.lock().await;
        let mut profile = guard
            .get_profile(profile_id)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    format!("Profile '{profile_id}' was not found."),
                )
            })?;
        profile
            .agents
            .entry(canonical.to_owned())
            .or_default()
            .enabled = enabled;
        let saved = guard
            .save_profile(&profile)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let active_id = guard
            .active_profile_id()
            .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
        (saved, active_id)
    };
    crate::changes::notify(&["profiles", "limits"], Vec::new());
    Ok((saved, active_id))
}

/// Unlinks/removes an agent binding in `profile_id` and immediately clears cached quota snapshots.
pub(crate) async fn unlink_profile_agent_op(
    db: &Arc<Mutex<Database>>,
    profile_id: &str,
    agent: &str,
    origin: Option<&str>,
    delete_isolated_home: bool,
) -> Result<(Profile, String, usize), (StatusCode, String)> {
    let canonical = canonical_profile_agent(agent).ok_or_else(|| {
        (
            StatusCode::BAD_REQUEST,
            format!("Unsupported agent '{agent}'."),
        )
    })?;
    let (saved, active_id, cleared_snapshots) = {
        let guard = db.lock().await;
        let mut profile = guard
            .get_profile(profile_id)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
            .ok_or_else(|| {
                (
                    StatusCode::NOT_FOUND,
                    format!("Profile '{profile_id}' was not found."),
                )
            })?;
        let entry = profile.agents.entry(canonical.to_owned()).or_default();
        entry.enabled = false;
        entry.account_mode = AccountMode::Shared;
        let saved = guard
            .save_profile(&profile)
            .map_err(|e| (StatusCode::BAD_REQUEST, e.to_string()))?;
        let cleared = guard
            .clear_quota_snapshots(canonical, origin)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let active_id = guard
            .active_profile_id()
            .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
        (saved, active_id, cleared)
    };
    if canonical == "claude-code" {
        crate::claude_token::clear_profile_tokens(db, profile_id).await;
    }
    crate::vendor_limits::clear_provider_state(canonical, origin);
    if delete_isolated_home {
        remove_isolated_agent_home(profile_id, canonical)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e))?;
    }
    crate::changes::notify(&["profiles", "limits"], Vec::new());
    Ok((saved, active_id, cleared_snapshots))
}

/// `POST /api/v1/profiles/{id}/agents/{agent}/enabled`
pub(crate) async fn set_profile_agent_enabled_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath((id, agent)): AxumPath<(String, String)>,
    Json(req): Json<SetAgentEnabledRequest>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    match set_profile_agent_enabled_op(&state.db, &id, &agent, req.enabled).await {
        Ok((profile, active_id)) => Json(json!({
            "ok": true,
            "profile": serialize_unified_profile(&profile),
            "active_profile_id": active_id,
        }))
        .into_response(),
        Err((status, msg)) => json_error(status, msg),
    }
}

/// `POST /api/v1/profiles/{id}/agents/{agent}/unlink`
pub(crate) async fn unlink_profile_agent_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath((id, agent)): AxumPath<(String, String)>,
    body: Option<Json<UnlinkAgentRequest>>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let req = body.map(|Json(v)| v).unwrap_or_default();
    let origin = req
        .origin
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    match unlink_profile_agent_op(&state.db, &id, &agent, origin, req.delete_isolated_home).await {
        Ok((profile, active_id, cleared_snapshots)) => Json(json!({
            "ok": true,
            "profile": serialize_unified_profile(&profile),
            "active_profile_id": active_id,
            "cleared_snapshots": cleared_snapshots,
        }))
        .into_response(),
        Err((status, msg)) => json_error(status, msg),
    }
}

/// `GET /api/v1/profiles`
pub(crate) async fn list_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let guard = state.db.lock().await;
    let profiles = match guard.list_profiles() {
        Ok(p) => p,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let active_id = guard
        .active_profile_id()
        .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
    Json(json!({
        "ok": true,
        "profiles": profiles.iter().map(serialize_unified_profile).collect::<Vec<_>>(),
        "active_profile_id": active_id,
    }))
    .into_response()
}

/// `POST /api/v1/profiles`
pub(crate) async fn create_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<SaveUnifiedProfileRequest>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    match save_unified_profile_op(&state.db, None, req).await {
        Ok((profile, active_id)) => Json(json!({
            "ok": true,
            "profile": serialize_unified_profile(&profile),
            "active_profile_id": active_id,
        }))
        .into_response(),
        Err((status, msg)) => json_error(status, msg),
    }
}

/// `GET /api/v1/profiles/{id}`
pub(crate) async fn get_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let guard = state.db.lock().await;
    match guard.get_profile(&id) {
        Ok(Some(profile)) => Json(json!({
            "ok": true,
            "profile": serialize_unified_profile(&profile),
        }))
        .into_response(),
        Ok(None) => json_error(
            StatusCode::NOT_FOUND,
            format!("Profile '{id}' was not found."),
        ),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

/// `PUT /api/v1/profiles/{id}`
pub(crate) async fn update_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Json(req): Json<SaveUnifiedProfileRequest>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    match save_unified_profile_op(&state.db, Some(id), req).await {
        Ok((profile, active_id)) => Json(json!({
            "ok": true,
            "profile": serialize_unified_profile(&profile),
            "active_profile_id": active_id,
        }))
        .into_response(),
        Err((status, msg)) => json_error(status, msg),
    }
}

/// `DELETE /api/v1/profiles/{id}`
pub(crate) async fn delete_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
    Query(query): Query<DeleteProfileQuery>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    match delete_unified_profile_op(&state.db, &id, query.delete_isolated_homes).await {
        Ok(deleted) => Json(json!({
            "ok": true,
            "id": id,
            "deleted": deleted,
        }))
        .into_response(),
        Err((status, msg)) => json_error(status, msg),
    }
}

/// `POST /api/v1/profiles/{id}/activate`
pub(crate) async fn activate_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    AxumPath(id): AxumPath<String>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let guard = state.db.lock().await;
    match guard.set_active_profile_id(&id) {
        Ok(()) => {
            crate::connections::use_profile_for_gh(&id);
            Json(json!({
            "ok": true,
            "active_profile_id": id,
            }))
            .into_response()
        }
        Err(noyce_store::Error::InvalidInput(msg)) => json_error(StatusCode::NOT_FOUND, msg),
        Err(err) => json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    }
}

/// `POST /api/v1/profiles/resolve`
pub(crate) async fn resolve_unified_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(req): Json<ResolveProfileRequest>,
) -> Response {
    if let Err(status) = validate_auth(&headers, &state.bearer_token) {
        return status.into_response();
    }
    let guard = state.db.lock().await;
    let profiles = match guard.list_profiles() {
        Ok(p) => p,
        Err(err) => return json_error(StatusCode::INTERNAL_SERVER_ERROR, err.to_string()),
    };
    let active_id = guard.active_profile_id().ok();
    let repo_remote = req.repo_remote_url.or_else(|| {
        req.repo_path
            .as_deref()
            .and_then(|p| noyce_platform::resolve_git_repo_and_remote(Path::new(p)).1)
    });
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    let resolution = match noyce_core::profiles::resolve_profile(
        &profiles,
        &ProfileResolutionInput {
            explicit_profile_id: req.explicit_profile_id.as_deref(),
            repo_remote_url: repo_remote.as_deref(),
            folder_path: req.repo_path.as_deref(),
            active_profile_id: active_id.as_deref(),
            home_dir: Some(&home),
        },
    ) {
        Ok(res) => res,
        Err(err) => return json_error(StatusCode::BAD_REQUEST, err.to_string()),
    };
    let profile = profiles.iter().find(|p| p.id == resolution.profile_id);
    Json(json!({
        "ok": true,
        "resolution": resolution,
        "profile": profile.map(serialize_unified_profile),
    }))
    .into_response()
}

/// Handles legacy (`profiles`, `save_profile`, `delete_profile`) and unified profile remote commands.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("profiles") => {
            let db = db.lock().await;
            match db.list_provider_profiles() {
                Ok(profiles) => json!({
                    "type": "profiles",
                    "profiles": profiles.iter().map(serialize_profile).collect::<Vec<_>>(),
                    "defaults": default_roots_json(),
                }),
                Err(_) => json!({"type": "error", "message": "Could not load provider profiles"}),
            }
        }
        Some("save_profile") => {
            let Some(label) = request
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
            else {
                return json!({"type": "error", "message": "Profile label must be 1 to 64 characters"});
            };
            let Some(raw_agent) = request.get("agent").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing agent"});
            };
            let Some(agent) = canonical_profile_agent(raw_agent) else {
                return json!({"type": "error", "message": format!("Unsupported agent: {raw_agent}")});
            };
            let Some(raw_root) = request.get("config_root").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing config_root"});
            };
            let config_root = match validate_save_root(agent, raw_root) {
                Ok(root) => root,
                Err(msg) => return json!({"type": "error", "message": msg}),
            };
            let db = db.lock().await;
            let known = db.list_provider_profiles().unwrap_or_default();
            let taken = |id: &str| known.iter().any(|it| it.id == id);
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
                .map_or_else(|| make_profile_id(label, taken), ToOwned::to_owned);
            let profile = ProviderProfile {
                id,
                label: label.to_owned(),
                agent: agent.to_owned(),
                config_root,
            };
            match db.save_provider_profile(profile) {
                Ok(saved) => json!({
                    "type": "save_profile_ack",
                    "profile": serialize_profile(&saved),
                }),
                Err(_) => json!({"type": "error", "message": "Could not save provider profile"}),
            }
        }
        Some("delete_profile") => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing profile id"});
            };
            let db = db.lock().await;
            match db.delete_provider_profile(id) {
                Ok(deleted) => json!({
                    "type": "delete_profile_ack",
                    "id": id,
                    "deleted": deleted,
                }),
                Err(_) => json!({"type": "error", "message": "Could not delete provider profile"}),
            }
        }
        Some("unified_profiles") => {
            let guard = db.lock().await;
            match guard.list_profiles() {
                Ok(profiles) => {
                    let active_id = guard
                        .active_profile_id()
                        .unwrap_or_else(|_| DEFAULT_PROFILE_ID.to_owned());
                    json!({
                        "type": "unified_profiles",
                        "profiles": profiles.iter().map(serialize_unified_profile).collect::<Vec<_>>(),
                        "active_profile_id": active_id,
                    })
                }
                Err(_) => json!({"type": "error", "message": "Could not load profiles."}),
            }
        }
        Some("unified_profile_save") => {
            let req: SaveUnifiedProfileRequest = match serde_json::from_value(request.clone()) {
                Ok(parsed) => parsed,
                Err(err) => {
                    return json!({"type": "error", "message": format!("Invalid profile payload: {err}")});
                }
            };
            match save_unified_profile_op(db, None, req).await {
                Ok((profile, active_id)) => json!({
                    "type": "unified_profile_save_ack",
                    "profile": serialize_unified_profile(&profile),
                    "active_profile_id": active_id,
                }),
                Err((_, msg)) => json!({"type": "error", "message": msg}),
            }
        }
        Some("unified_profile_delete") => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing profile id."});
            };
            let delete_isolated_homes = request
                .get("delete_isolated_homes")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match delete_unified_profile_op(db, id, delete_isolated_homes).await {
                Ok(deleted) => json!({
                    "type": "unified_profile_delete_ack",
                    "id": id,
                    "deleted": deleted,
                }),
                Err((_, msg)) => json!({"type": "error", "message": msg}),
            }
        }
        Some("unified_profile_activate") => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing profile id."});
            };
            let guard = db.lock().await;
            match guard.set_active_profile_id(id) {
                Ok(()) => {
                    crate::connections::use_profile_for_gh(id);
                    json!({
                    "type": "unified_profile_activate_ack",
                    "active_profile_id": id,
                    })
                }
                Err(err) => json!({"type": "error", "message": err.to_string()}),
            }
        }
        Some("unified_profile_resolve") => {
            let guard = db.lock().await;
            let explicit = request.get("explicit_profile_id").and_then(Value::as_str);
            let repo_path = request
                .get("repo_path")
                .and_then(Value::as_str)
                .map(Path::new);
            match resolve_workspace_profile(&guard, repo_path, explicit) {
                Ok(res) => json!({
                    "type": "unified_profile_resolve",
                    "resolution": res,
                }),
                Err(msg) => json!({"type": "error", "message": msg}),
            }
        }
        Some("unified_profile_agent_enabled") => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing profile id."});
            };
            let Some(agent) = request
                .get("agent")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing agent."});
            };
            let Some(enabled) = request.get("enabled").and_then(Value::as_bool) else {
                return json!({"type": "error", "message": "Missing enabled boolean."});
            };
            match set_profile_agent_enabled_op(db, id, agent, enabled).await {
                Ok((profile, active_id)) => json!({
                    "type": "unified_profile_save_ack",
                    "profile": serialize_unified_profile(&profile),
                    "active_profile_id": active_id,
                }),
                Err((_, msg)) => json!({"type": "error", "message": msg}),
            }
        }
        Some("unified_profile_agent_unlink") => {
            let Some(id) = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing profile id."});
            };
            let Some(agent) = request
                .get("agent")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return json!({"type": "error", "message": "Missing agent."});
            };
            let origin = request
                .get("origin")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let delete_isolated_home = request
                .get("delete_isolated_home")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match unlink_profile_agent_op(db, id, agent, origin, delete_isolated_home).await {
                Ok((profile, active_id, cleared_snapshots)) => json!({
                    "type": "unified_profile_save_ack",
                    "profile": serialize_unified_profile(&profile),
                    "active_profile_id": active_id,
                    "cleared_snapshots": cleared_snapshots,
                }),
                Err((_, msg)) => json!({"type": "error", "message": msg}),
            }
        }
        _ => json!({"type": "error", "message": "Unsupported profile command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use std::collections::HashMap;
    use tower::ServiceExt as _;

    #[derive(Default)]
    struct MemorySecretStore {
        map: std::sync::Mutex<HashMap<String, String>>,
    }

    impl ProfileSecretStore for MemorySecretStore {
        fn load(&self, name: &str) -> Result<Option<String>, String> {
            Ok(self.map.lock().expect("lock").get(name).cloned())
        }
        fn save(&self, name: &str, value: &str) -> Result<(), String> {
            self.map
                .lock()
                .expect("lock")
                .insert(name.to_owned(), value.to_owned());
            Ok(())
        }
        fn delete(&self, name: &str) -> Result<(), String> {
            self.map.lock().expect("lock").remove(name);
            Ok(())
        }
    }

    #[tokio::test]
    async fn profiles_crud_and_sign_in_visibility() {
        let dir = tempfile::tempdir().expect("tempdir");
        let work = dir.path().join("claude-work");
        let personal = dir.path().join("claude-personal");
        std::fs::create_dir_all(&work).expect("work");
        std::fs::create_dir_all(&personal).expect("personal");
        std::fs::write(work.join(".credentials.json"), "{}").expect("cred");

        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("db"),
        ));

        let r1 = remote_command(
            &db,
            &json!({"type": "save_profile", "label": "Work", "agent": "claude", "config_root": work}),
        )
        .await;
        assert_eq!(r1["type"], "save_profile_ack");
        assert_eq!(r1["profile"]["agent"], "claude-code");
        assert_eq!(r1["profile"]["sign_in"], "signed_in");
        let work_id = r1["profile"]["id"].as_str().unwrap().to_owned();

        let r2 = remote_command(
            &db,
            &json!({"type": "save_profile", "label": "Personal", "agent": "claude-code", "config_root": personal}),
        )
        .await;
        assert_eq!(r2["profile"]["sign_in"], "signed_out");

        let list = remote_command(&db, &json!({"type": "profiles"})).await;
        assert_eq!(list["profiles"].as_array().unwrap().len(), 2);

        let del = remote_command(&db, &json!({"type": "delete_profile", "id": work_id})).await;
        assert_eq!(del["deleted"], true);
        let list2 = remote_command(&db, &json!({"type": "profiles"})).await;
        assert_eq!(list2["profiles"].as_array().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn resume_refuses_silent_identity_switch_when_bound_profile_unavailable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        let prof_dir = dir.path().join("codex-work");
        std::fs::create_dir_all(&repo).expect("repo");
        std::fs::create_dir_all(&prof_dir).expect("prof_dir");

        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("db"),
        ));
        {
            let guard = db.lock().await;
            guard
                .save_provider_profile(ProviderProfile {
                    id: "work-codex".to_owned(),
                    label: "Work".to_owned(),
                    agent: "codex".to_owned(),
                    config_root: prof_dir.to_string_lossy().into_owned(),
                })
                .expect("save profile");
            guard
                .save_conversation_launch("codex-1", "codex", &repo.to_string_lossy(), None)
                .expect("save launch");
            guard
                .save_conversation_profile("codex-1", "work-codex")
                .expect("bind profile");
        }

        // Remove the profile directory -> resume must fail, never silently fall back to default.
        std::fs::remove_dir_all(&prof_dir).expect("remove profile dir");
        let reply = crate::remote::dispatch(
            &db,
            json!({"type": "resume_session", "session_id": "codex-1"}),
        )
        .await;
        assert_eq!(reply["type"], "error");
        let msg = reply["message"].as_str().unwrap();
        assert!(
            msg.contains("unavailable") || msg.contains("Profile"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn copy_over_refuses_an_unreadable_credential_file_before_changing_anything() {
        let home = tempfile::tempdir().expect("home");
        let db = Database::open(&home.path().join("state.db")).expect("db");
        db.set_profile_pref(
            DEFAULT_PROFILE_ID,
            "jira_config",
            r#"{"site_url":"https://personal.atlassian.net"}"#,
        )
        .expect("jira pref");
        // A credential file that exists but can't be read as a file (a directory stands in for
        // permission denial in a way that behaves the same on every OS).
        let unreadable = noyce_platform::profile_secret_file_in(
            home.path(),
            DEFAULT_PROFILE_ID,
            PROFILE_GIT_FORGE_SECRET_FILES[0],
        )
        .expect("path");
        std::fs::create_dir_all(&unreadable).expect("unreadable credential");

        let mut work = Profile::default_personal("2026-12-13T00:00:00Z");
        work.id = "work".to_owned();
        work.is_default = false;
        let opts = ProfileCopyOptions {
            source_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            agents: false,
            git_forges: true,
            issue_trackers: true,
            bots_and_chat: false,
            mcp_servers: false,
        };
        let refused = copy_non_keyring_profile_domains_in(&db, home.path(), &mut work, &opts)
            .expect_err("an unreadable credential stops the copy");
        assert!(
            refused.contains(PROFILE_GIT_FORGE_SECRET_FILES[0]),
            "{refused}"
        );
        assert_eq!(
            db.get_profile_pref("work", "jira_config").expect("jira"),
            None
        );

        // An absent credential file is optional and the rest copies.
        std::fs::remove_dir(&unreadable).expect("remove");
        copy_non_keyring_profile_domains_in(&db, home.path(), &mut work, &opts).expect("copy");
        assert!(
            db.get_profile_pref("work", "jira_config")
                .expect("jira")
                .is_some()
        );
    }

    #[test]
    fn copy_over_clones_checked_domains_only_and_enforces_fail_closed_secrets() {
        let home = tempfile::tempdir().expect("home");
        let db = Database::open(&home.path().join("state.db")).expect("db");
        let secrets = MemorySecretStore::default();

        // Populate Personal ("default") with GitLab, Jira, Linear, Slack, MCP, plus ephemeral inbox.
        write_profile_secret_file_in(
            home.path(),
            DEFAULT_PROFILE_ID,
            "gitlab-forge.json",
            br#"{"host":"gitlab.com","token":"glpat-personal"}"#,
        )
        .expect("write gitlab");
        db.set_profile_pref(
            DEFAULT_PROFILE_ID,
            "jira_config",
            r#"{"site_url":"https://personal.atlassian.net"}"#,
        )
        .expect("jira pref");
        db.set_profile_pref(DEFAULT_PROFILE_ID, "mcp_servers", r#"[{"id":"m1"}]"#)
            .expect("mcp pref");
        db.set_profile_pref(DEFAULT_PROFILE_ID, "bot_inbox", r#"[{"id":"t1"}]"#)
            .expect("bot inbox");

        save_profile_secret_with(
            &secrets,
            DEFAULT_PROFILE_ID,
            "linear_api_key",
            "lin_personal",
        )
        .expect("linear secret");
        save_profile_secret_with(&secrets, DEFAULT_PROFILE_ID, "mcp_server_values", "{}")
            .expect("mcp secret");

        let mut work = Profile::default_personal("2026-12-13T00:00:00Z");
        work.id = "work".to_owned();
        work.name = "Work".to_owned();
        work.is_default = false;
        work.browser_partition = noyce_core::profiles::browser_partition_for("work");
        db.save_profile(&work).expect("save work");

        let opts = ProfileCopyOptions {
            source_profile_id: DEFAULT_PROFILE_ID.to_owned(),
            agents: false,
            git_forges: true,
            issue_trackers: true,
            bots_and_chat: false,
            mcp_servers: false,
        };
        copy_non_keyring_profile_domains_in(&db, home.path(), &mut work, &opts)
            .expect("copy prefs");
        copy_keyring_secrets_with(&secrets, "work", &opts).expect("copy secrets");

        // Checked domains copied:
        assert!(
            resolve_profile_secret_file_for_read_in(home.path(), "work", "gitlab-forge.json")
                .is_some()
        );
        assert_eq!(
            db.get_profile_pref("work", "jira_config")
                .expect("jira")
                .as_deref(),
            Some(r#"{"site_url":"https://personal.atlassian.net"}"#)
        );
        assert_eq!(
            load_profile_secret_with(&secrets, "work", "linear_api_key")
                .expect("linear")
                .as_deref(),
            Some("lin_personal")
        );

        // Unchecked domain (MCP) and ephemeral state (bot_inbox) NOT copied and strictly fail closed:
        assert_eq!(
            db.get_profile_pref("work", "mcp_servers").expect("mcp"),
            None
        );
        assert_eq!(
            db.get_profile_pref("work", "bot_inbox").expect("inbox"),
            None
        );
        assert_eq!(
            load_profile_secret_with(&secrets, "work", "mcp_server_values").expect("mcp sec"),
            None
        );
        assert_eq!(
            load_profile_secret_with(&secrets, "work", "slack_credential").expect("slack sec"),
            None
        );
    }

    #[test]
    fn unified_resolve_env_enforces_disabled_agents_and_auto_matches_repo_and_folder_rules() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open(&dir.path().join("state.db")).expect("db");
        let work_repo = dir.path().join("acme-service");
        std::fs::create_dir_all(work_repo.join(".git")).expect("git");
        std::fs::write(
            work_repo.join(".git").join("config"),
            "[remote \"origin\"]\n\turl = git@github.com:acme/service.git\n",
        )
        .expect("git config");

        let mut agents = BTreeMap::new();
        agents.insert(
            "codex".to_owned(),
            AgentAccountConfig {
                enabled: false,
                account_mode: AccountMode::Shared,
                default_model: None,
            },
        );
        agents.insert(
            "claude-code".to_owned(),
            AgentAccountConfig {
                enabled: true,
                account_mode: AccountMode::Isolated,
                default_model: None,
            },
        );
        let work = Profile {
            id: "work".to_owned(),
            name: "Work".to_owned(),
            color: "#10b981".to_owned(),
            is_default: false,
            repo_rules: vec!["github.com/acme/*".to_owned()],
            folder_rules: vec![],
            agents,
            browser_partition: noyce_core::profiles::browser_partition_for("work"),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: String::new(),
            updated_at: String::new(),
        };
        db.save_profile(&work).expect("save work");

        // Disabled agent in matched Work profile fails closed instead of falling back to default.
        let err = resolve_profile_env_in(&db, dir.path(), "codex", &work_repo, None)
            .expect_err("disabled agent refused");
        assert!(err.contains("disabled"));

        // Enabled isolated agent receives isolated home under profiles/work/agents/claude-code and NOYCE_PROFILE_ID=work.
        let (bound, env) = resolve_profile_env_in(&db, dir.path(), "claude-code", &work_repo, None)
            .expect("isolated agent resolved");
        assert_eq!(bound.as_deref(), Some("work"));
        assert!(env.iter().any(|(k, v)| k == PROFILE_ENV_VAR && v == "work"));
        let config_dir = env
            .iter()
            .find(|(k, _)| k == "CLAUDE_CONFIG_DIR")
            .expect("CLAUDE_CONFIG_DIR");
        assert!(Path::new(&config_dir.1).is_dir());
    }

    #[tokio::test]
    async fn unified_profiles_http_crud_refuses_default_delete_and_resolves() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("db"),
        ));
        let app = crate::api::build_router(AppState {
            db,
            bearer_token: "prof-tok".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let req = |method: &str, uri: &str, body: Option<Value>| {
            Request::builder()
                .method(method)
                .uri(uri)
                .header("Host", "127.0.0.1:41738")
                .header("Authorization", "Bearer prof-tok")
                .header("Content-Type", "application/json")
                .body(match body {
                    Some(v) => Body::from(v.to_string()),
                    None => Body::empty(),
                })
                .expect("req")
        };

        // Create Work profile with isolated Claude & folder rule.
        let res = app
            .clone()
            .oneshot(req(
                "POST",
                "/api/v1/profiles",
                Some(json!({
                    "name": "Client Acme",
                    "color": "#10b981",
                    "folder_rules": ["/tmp/acme"],
                })),
            ))
            .await
            .expect("create");
        assert_eq!(res.status(), StatusCode::OK);
        let created: Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(created["profile"]["id"], "client-acme");

        // Refuse deleting Personal ("default").
        let del_default = app
            .clone()
            .oneshot(req("DELETE", "/api/v1/profiles/default", None))
            .await
            .expect("delete default");
        assert_eq!(del_default.status(), StatusCode::BAD_REQUEST);

        // Delete Client Acme cleanly.
        let del_acme = app
            .oneshot(req("DELETE", "/api/v1/profiles/client-acme", None))
            .await
            .expect("delete acme");
        assert_eq!(del_acme.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn fail_closed_integrations_isolate_jira_mcp_slack_linear_and_forge_errors() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("db"),
        ));
        {
            let guard = db.lock().await;
            let work = Profile {
                id: "work".to_owned(),
                name: "Work".to_owned(),
                color: "#10b981".to_owned(),
                is_default: false,
                repo_rules: Vec::new(),
                folder_rules: Vec::new(),
                agents: BTreeMap::new(),
                browser_partition: noyce_core::profiles::browser_partition_for("work"),
                primary_bot_host_id: None,
                bot_lease_epoch: 0,
                created_at: String::new(),
                updated_at: String::new(),
            };
            guard.save_profile(&work).expect("save work");

            // Populate "default" (Personal) integrations in SQLite.
            guard
                .set_profile_pref(
                    DEFAULT_PROFILE_ID,
                    "jira_config",
                    r#"{"site_url":"https://personal.atlassian.net","email":"me@personal.test","project_transitions":{}}"#,
                )
                .expect("default jira");
            guard
                .set_profile_pref(
                    DEFAULT_PROFILE_ID,
                    "mcp_servers",
                    r#"[{"id":"m1","name":"personal-mcp","enabled":true,"transport":{"type":"stdio","command":"echo","args":[],"env_keys":[]}}]"#,
                )
                .expect("default mcp");
            guard
                .save_slack_settings_for_profile(
                    DEFAULT_PROFILE_ID,
                    &noyce_store::SlackSettings {
                        enabled: true,
                        ..Default::default()
                    },
                )
                .expect("default slack");

            // Slack must fail closed for Work.
            assert!(
                !guard
                    .get_slack_settings_for_profile("work")
                    .expect("work slack")
                    .enabled
            );
        }

        // Linear must never read host LINEAR_API_KEY env var for non-default profiles.
        let secrets = MemorySecretStore::default();
        assert_eq!(
            crate::tasks::resolve_linear_api_key_with(&secrets, "work", Some("lin_env_personal")),
            None
        );
        assert_eq!(
            crate::tasks::resolve_linear_api_key_with(
                &secrets,
                DEFAULT_PROFILE_ID,
                Some("lin_env_personal")
            )
            .as_deref(),
            Some("lin_env_personal")
        );

        // GitLab / Bitbucket missing credentials fail closed with profile-scoped message.
        assert!(
            crate::forge::missing_gitlab_error("gitlab.com".to_owned(), "work", "Work")
                .to_string()
                .contains("'Work' profile")
        );
        assert!(
            crate::forge::missing_bitbucket_error("work", "Work")
                .to_string()
                .contains("'Work' profile")
        );

        // Jira and MCP HTTP endpoints isolate Work from Personal.
        let app = crate::api::build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "iso-tok".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let get_req = |uri: &str| {
            Request::builder()
                .method("GET")
                .uri(uri)
                .header("Host", "127.0.0.1:41738")
                .header("Authorization", "Bearer iso-tok")
                .body(Body::empty())
                .expect("req")
        };

        let jira_work = app
            .clone()
            .oneshot(get_req("/api/v1/jira/config?profile_id=work"))
            .await
            .expect("jira cfg");
        let jira_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(jira_work.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(jira_body["site_url"], "");
        assert_eq!(jira_body["has_token"], false);

        let jira_issues_work = app
            .clone()
            .oneshot(get_req("/api/v1/jira/issues?profile_id=work"))
            .await
            .expect("jira issues");
        assert_eq!(jira_issues_work.status(), StatusCode::BAD_REQUEST);
        let jira_err: Value = serde_json::from_slice(
            &axum::body::to_bytes(jira_issues_work.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert!(
            jira_err["error"]
                .as_str()
                .unwrap_or("")
                .contains("'Work' profile")
        );

        let mcp_default = app
            .clone()
            .oneshot(get_req("/api/v1/settings/mcp-servers?profile_id=default"))
            .await
            .expect("mcp default");
        let mcp_default_json: Value = serde_json::from_slice(
            &axum::body::to_bytes(mcp_default.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(
            mcp_default_json["servers"].as_array().map(Vec::len),
            Some(1)
        );

        let mcp_work = app
            .oneshot(get_req("/api/v1/settings/mcp-servers?profile_id=work"))
            .await
            .expect("mcp work");
        let mcp_work_json: Value = serde_json::from_slice(
            &axum::body::to_bytes(mcp_work.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(mcp_work_json["servers"].as_array().map(Vec::len), Some(0));

        // Linear remote task command for Work returns profile-scoped error message.
        let linear_reply = crate::tasks::remote_command(
            &db,
            &json!({"type": "tasks", "provider": "linear", "profile_id": "work"}),
        )
        .await;
        assert!(
            linear_reply["unavailable"]
                .as_str()
                .unwrap_or("")
                .contains("'Work' profile")
        );
    }

    #[tokio::test]
    async fn agent_enabled_toggle_and_unlink_clear_cached_quota_and_block_launches() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let now = chrono::Utc::now();
        {
            let mut guard = db.lock().await;
            guard
                .save_profile(&Profile {
                    id: "work".into(),
                    name: "Work".into(),
                    color: "#22c55e".into(),
                    is_default: false,
                    repo_rules: Vec::new(),
                    folder_rules: Vec::new(),
                    agents: Default::default(),
                    browser_partition: noyce_core::profiles::browser_partition_for("work"),
                    primary_bot_host_id: None,
                    bot_lease_epoch: 0,
                    created_at: String::new(),
                    updated_at: String::new(),
                })
                .expect("save profile");
            let snap = noyce_core::QuotaSnapshot {
                provider: "codex".into(),
                limit_id: "codex".into(),
                window: noyce_core::QuotaWindow::Weekly,
                used_pct: 29.0,
                resets_at: Some(now + chrono::Duration::days(2)),
                plan: None,
                basis: noyce_core::TrustLevel::Exact,
                observed_at: now,
                origin: String::new(),
            };
            guard
                .commit_batch(
                    &[],
                    &[],
                    &[],
                    &[],
                    &[snap],
                    &noyce_store::SourceCheckpoint {
                        file_path: "unlink-test".into(),
                        last_read_offset: 0,
                        file_size: 0,
                        fingerprint: "fp".into(),
                        last_ingested_at: now,
                    },
                )
                .expect("commit snap");
        }
        crate::vendor_limits::record_auth_issue(
            "codex",
            "",
            noyce_core::quota::ProviderAuthState::Expired,
            "Codex subscription expired".to_owned(),
        );

        let app = crate::api::build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "life-tok".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // Disable Codex in Work -> launch resolution fails closed and overview hides it.
        let toggle_res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/profiles/work/agents/codex/enabled")
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer life-tok")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{"enabled":false}"#))
                    .expect("toggle req"),
            )
            .await
            .expect("toggle res");
        assert_eq!(toggle_res.status(), StatusCode::OK);
        let err = resolve_profile_env(&*db.lock().await, "codex", Path::new("."), Some("work"))
            .expect_err("disabled agent cannot launch");
        assert!(err.contains("disabled"));

        // Re-enable, then unlink -> disables agent, clears SQLite snapshots & vendor_limits auth state.
        set_profile_agent_enabled_op(&db, "work", "codex", true)
            .await
            .expect("re-enable");
        let unlink_res = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/api/v1/profiles/work/agents/codex/unlink")
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer life-tok")
                    .header("Content-Type", "application/json")
                    .body(Body::from(r#"{}"#))
                    .expect("unlink req"),
            )
            .await
            .expect("unlink res");
        assert_eq!(unlink_res.status(), StatusCode::OK);
        let unlink_json: Value = serde_json::from_slice(
            &axum::body::to_bytes(unlink_res.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(unlink_json["cleared_snapshots"], 1);
        assert_eq!(unlink_json["profile"]["agents"]["codex"]["enabled"], false);
        assert_eq!(crate::vendor_limits::auth_state("codex", ""), None);
        assert!(
            db.lock()
                .await
                .get_latest_quota_snapshots()
                .expect("latest")
                .is_empty()
        );
    }
}
