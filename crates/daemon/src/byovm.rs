//! BYOVM (Bring-Your-Own-VM) host coordination, readiness checks, repo mapping,
//! host affinity storage, and passphrase-encrypted profile transfer bundles.

use crate::profiles::{
    OsProfileSecretStore, ProfileSecretStore, load_profile_secret_with,
    provision_isolated_agent_homes_in, save_profile_secret_with,
};
use noyce_core::byovm::{
    AffinityOfflinePolicy, EncryptedProfileBundle, HostAffinity, MIN_FREE_DISK_BYTES,
    ProfileBundlePayload, check_min_disk_space, normalize_repo_id, open_profile_bundle,
    resolve_repo_local_path, seal_profile_bundle,
};
use noyce_core::canonical_profile_agent;
use noyce_core::profiles::{
    DEFAULT_PROFILE_ID, PROFILE_ALL_PREF_SCOPES, PROFILE_ALL_SECRET_KEYS, Profile, secret_key,
};
use noyce_platform::executables::executable_available;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;

const HOST_REPO_MAP_KEY: &str = "byovm_host_repo_map";
const AUTO_CLONE_PREF_KEY: &str = "byovm_auto_clone_enabled";
const HOST_AFFINITY_PREF_KEY: &str = "byovm_host_affinity";

static HEADLESS_MODE: AtomicBool = AtomicBool::new(false);

/// Sets whether this daemon process was explicitly started in `--headless` server mode.
pub fn set_headless_mode(enabled: bool) {
    HEADLESS_MODE.store(enabled, Ordering::Relaxed);
}

/// Returns whether this daemon is running headless (`--headless` flag or `NOYCE_HEADLESS=1`).
#[must_use]
pub fn is_headless_mode() -> bool {
    HEADLESS_MODE.load(Ordering::Relaxed)
        || noyce_core::env::var_os("HEADLESS").is_some_and(|v| v == "1")
}

/// Stored affinity policy per scope (`repo_id` or `automation_id`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopedAffinityRule {
    /// Target host preference.
    pub affinity: HostAffinity,
    /// Action to take if no matching host is currently online.
    #[serde(default)]
    pub offline_policy: AffinityOfflinePolicy,
}

pub(crate) fn agent_cli_binary(canonical: &str) -> Option<&'static str> {
    match canonical {
        "claude-code" => Some("claude"),
        "codex" => Some("codex"),
        "antigravity" => Some("agy"),
        "opencode" => Some("opencode"),
        _ => None,
    }
}

/// Detects locally installed canonical agent CLIs for `host_capabilities`.
#[must_use]
pub(crate) fn available_agents() -> Vec<String> {
    ["claude-code", "codex", "antigravity", "opencode"]
        .into_iter()
        .filter(|canonical| agent_cli_binary(canonical).is_some_and(executable_available))
        .map(str::to_owned)
        .collect()
}

/// Builds the full `host_capabilities` response preserving existing fields and BYOVM flags.
#[must_use]
pub(crate) fn host_capabilities() -> Value {
    let headless = is_headless_mode();
    let has_gui = !headless && noyce_platform::has_gui_environment();
    let has_docker = executable_available("docker");
    let agents = available_agents();
    json!({
        "type": "host_capabilities",
        "version": env!("CARGO_PKG_VERSION"),
        "platform": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "loopback_only": true,
        "headless_ready": true,
        "headless": headless,
        "has_gui": has_gui,
        "has_docker": has_docker,
        "available_agents": agents,
        "features": {
            "files": true,
            "diffs": true,
            "approvals": true,
            "terminal": true,
            "terminal_push": true,
            "shell_mode": true,
            "worktrees": true,
            "desktop_qa": has_gui,
            "ios_simulators": cfg!(target_os = "macos") && has_gui,
            "android_adb": true,
        }
    })
}

fn load_repo_map(db: &Database) -> BTreeMap<String, String> {
    db.conn_query_pref(HOST_REPO_MAP_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_repo_map(db: &Database, map: &BTreeMap<String, String>) -> Result<(), String> {
    let raw = serde_json::to_string(map).map_err(|e| format!("Could not encode repo map: {e}"))?;
    db.conn_execute_pref(HOST_REPO_MAP_KEY, &raw)
        .map_err(|e| format!("Could not save host repo map: {e}"))
}

fn load_affinity_map(db: &Database) -> BTreeMap<String, ScopedAffinityRule> {
    db.conn_query_pref(HOST_AFFINITY_PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn auto_clone_enabled(db: &Database) -> bool {
    db.conn_query_pref(AUTO_CLONE_PREF_KEY)
        .ok()
        .flatten()
        .is_some_and(|v| v == "true" || v == "1")
}

fn safe_clone_folder(
    workspace_root: &Path,
    profile_id: &str,
    normalized_repo_id: &str,
) -> Result<PathBuf, String> {
    let slug: String = normalized_repo_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = slug.trim_matches('-');
    if trimmed.is_empty() {
        return Err("Repository ID produced an empty folder name.".to_owned());
    }
    let profile_dir = workspace_root.join(profile_id);
    std::fs::create_dir_all(&profile_dir)
        .map_err(|e| format!("Could not create clone folder: {e}"))?;
    Ok(profile_dir.join(trimmed))
}

/// Resolves a repository on this host by canonical `repo_id`, optionally auto-cloning when opted in.
///
/// # Errors
/// Returns a plain-English error when missing locally without remote/opt-in, disk `< 2 GiB`, or clone fails.
pub(crate) fn resolve_or_clone_repo(
    db: &Database,
    profile_id: &str,
    repo_id: &str,
    remote_url: Option<&str>,
    workspace_root: &Path,
) -> Result<PathBuf, String> {
    if db
        .get_profile(profile_id)
        .map_err(|e| format!("Could not read profile '{profile_id}': {e}"))?
        .is_none()
    {
        return Err(format!("Profile '{profile_id}' was not found."));
    }
    let norm_id =
        normalize_repo_id(repo_id).ok_or_else(|| "Repository identifier is invalid.".to_owned())?;
    let mut map = load_repo_map(db);
    if let Some(existing) = resolve_repo_local_path(&norm_id, &map) {
        let p = PathBuf::from(&existing);
        if p.is_dir() {
            return Ok(p);
        }
    }
    let Some(remote) = remote_url.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err("Repo only exists on another host (offline).".to_owned());
    };
    if !auto_clone_enabled(db) {
        return Err(
            "Repository is not cloned on this host and automatic cloning is turned off.".to_owned(),
        );
    }
    if remote.starts_with('-')
        || remote.chars().any(char::is_control)
        || normalize_repo_id(remote).is_none()
    {
        return Err("Remote clone URL is unsupported or unsafe.".to_owned());
    }
    check_min_disk_space(
        noyce_platform::disk_free_bytes(workspace_root),
        "clone repository",
    )?;
    let dest = safe_clone_folder(workspace_root, profile_id, &norm_id)?;
    let out = noyce_platform::executables::background_command("git")
        .args(["clone", "--", remote, &dest.to_string_lossy()])
        .output()
        .map_err(|e| format!("Could not invoke git to clone repository: {e}"))?;
    if !out.status.success() {
        let stderr = noyce_core::redact::redact_summary("", &String::from_utf8_lossy(&out.stderr));
        return Err(format!("Could not clone repository cleanly: {stderr}"));
    }
    map.insert(norm_id, dest.to_string_lossy().into_owned());
    save_repo_map(db, &map)?;
    crate::project_trust::note_clone(db, &dest.to_string_lossy());
    Ok(dest)
}

/// Pre-flight check before launching a headless/remote task for `(profile_id, agent)`.
///
/// # Errors
/// Fails fast when the profile does not exist, the agent is disabled/missing, or credentials are signed out.
pub(crate) fn preflight_agent(db: &Database, profile_id: &str, agent: &str) -> Result<(), String> {
    let profile = db
        .get_profile(profile_id)
        .map_err(|e| format!("Could not read profile '{profile_id}': {e}"))?
        .ok_or_else(|| format!("Profile '{profile_id}' was not found."))?;
    let canonical = canonical_profile_agent(agent)
        .ok_or_else(|| format!("Profiles do not support agent '{agent}'."))?;
    let cfg = profile.agent_config(canonical);
    if !cfg.enabled {
        return Err(format!(
            "Agent '{canonical}' is disabled in profile '{}'.",
            profile.name
        ));
    }
    let Some(bin) = agent_cli_binary(canonical) else {
        return Err(format!("Unknown agent binary for '{canonical}'."));
    };
    if !executable_available(bin) {
        return Err(format!(
            "Agent CLI '{bin}' is not installed or on PATH on this host."
        ));
    }
    if let Ok((_, env_pairs)) =
        crate::profiles::resolve_profile_env(db, canonical, Path::new("."), Some(profile_id))
        && let Some((_, root)) = env_pairs.iter().find(|(k, _)| {
            matches!(
                k.as_str(),
                "CLAUDE_CONFIG_DIR" | "CODEX_HOME" | "GEMINI_HOME" | "OPENCODE_HOME"
            )
        })
    {
        let state = noyce_platform::probe_profile_sign_in(canonical, root);
        let has_oauth_token = canonical == "claude-code"
            && (load_profile_secret_with(&OsProfileSecretStore, profile_id, "claude-oauth-token")
                .ok()
                .flatten()
                .is_some()
                || db
                    .get_profile_pref(profile_id, "claude_token")
                    .ok()
                    .flatten()
                    .is_some_and(|v| !v.trim().is_empty()));
        if matches!(state, noyce_core::ProfileSignInState::SignedOut) && !has_oauth_token {
            return Err(format!(
                "{canonical} is not signed in for profile '{}' on this host.",
                profile.name
            ));
        }
    }
    Ok(())
}

/// Reports per-profile agent readiness and configured secret presence (never secret values).
#[must_use]
pub(crate) fn host_readiness_with(
    db: &Database,
    store: &dyn ProfileSecretStore,
    home: &Path,
) -> Value {
    let profiles = db.list_profiles().unwrap_or_default();
    let free = noyce_platform::disk_free_bytes(home);
    let rows: Vec<Value> = profiles
        .iter()
        .map(|profile| {
            let mut secrets = BTreeMap::new();
            for key in PROFILE_ALL_SECRET_KEYS {
                let present = load_profile_secret_with(store, &profile.id, key)
                    .ok()
                    .flatten()
                    .is_some_and(|v| !v.is_empty());
                secrets.insert((*key).to_owned(), present);
            }
            json!({
                "profile_id": profile.id,
                "name": profile.name,
                "secrets": secrets,
            })
        })
        .collect();
    json!({
        "type": "host_readiness",
        "headless": is_headless_mode(),
        "secret_backend": noyce_platform::secrets::secret_backend_label(),
        "disk_free_bytes": free,
        "min_disk_bytes": MIN_FREE_DISK_BYTES,
        "disk_ok_2gb": check_min_disk_space(free, "run host").is_ok(),
        "has_docker": executable_available("docker"),
        "available_agents": available_agents(),
        "profiles": rows,
    })
}

/// Saves a profile-scoped integration secret from E2EE Remote Settings (fail-closed on profile/key).
///
/// # Errors
/// Rejects unknown profiles, disallowed secret keys, or empty values; never logs or returns the secret.
pub(crate) fn set_profile_secret_with(
    db: &Database,
    store: &dyn ProfileSecretStore,
    profile_id: &str,
    key: &str,
    value: &str,
) -> Result<(), String> {
    if db
        .get_profile(profile_id)
        .map_err(|e| format!("Could not read profile '{profile_id}': {e}"))?
        .is_none()
    {
        return Err(format!("Profile '{profile_id}' was not found."));
    }
    if !PROFILE_ALL_SECRET_KEYS.contains(&key) {
        return Err(format!("Unsupported profile secret key '{key}'."));
    }
    if value.trim().is_empty() {
        return Err("Secret value cannot be empty.".to_owned());
    }
    save_profile_secret_with(store, profile_id, key, value)
}

/// Builds and seals a [`ProfileBundlePayload`] using injected store and home directory.
///
/// # Errors
/// Fails when the profile does not exist, passphrase is too weak, or random generation/writing fails.
pub(crate) fn export_profile_bundle_with(
    db: &Database,
    store: &dyn ProfileSecretStore,
    profile_id: &str,
    out_path: &Path,
    passphrase: &str,
) -> Result<(), String> {
    let profile = db
        .get_profile(profile_id)
        .map_err(|e| format!("Could not read profile '{profile_id}': {e}"))?
        .ok_or_else(|| format!("Profile '{profile_id}' was not found."))?;
    let mut secrets = BTreeMap::new();
    for key in PROFILE_ALL_SECRET_KEYS {
        if let Some(val) = load_profile_secret_with(store, profile_id, key)?
            && !val.is_empty()
        {
            secrets.insert((*key).to_owned(), val);
        }
    }
    let mut prefs = BTreeMap::new();
    for scope in PROFILE_ALL_PREF_SCOPES {
        if let Ok(Some(val)) = db.get_profile_pref(profile_id, scope) {
            prefs.insert((*scope).to_owned(), val);
        }
    }
    let payload = ProfileBundlePayload {
        profile,
        secrets,
        prefs,
        exported_at: chrono::Utc::now().to_rfc3339(),
    };
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|_| "Could not generate KDF salt.".to_owned())?;
    getrandom::fill(&mut nonce).map_err(|_| "Could not generate encryption nonce.".to_owned())?;
    let sealed = seal_profile_bundle(&payload, passphrase, salt, nonce)?;
    let encoded = serde_json::to_vec_pretty(&sealed)
        .map_err(|e| format!("Could not serialize bundle: {e}"))?;
    noyce_platform::write_private_file(out_path, &encoded)
        .map_err(|e| format!("Could not write encrypted profile bundle: {e}"))
}

/// Opens and imports an [`EncryptedProfileBundle`] using injected store and isolated home directory.
///
/// # Errors
/// Fails on wrong passphrase, tampered bundle, existing profile without `overwrite`, or store errors.
pub(crate) fn import_profile_bundle_with(
    db: &Database,
    store: &dyn ProfileSecretStore,
    home: &Path,
    bundle_path: &Path,
    passphrase: &str,
    overwrite: bool,
) -> Result<Profile, String> {
    let bytes = std::fs::read(bundle_path)
        .map_err(|e| format!("Could not read encrypted profile bundle: {e}"))?;
    let sealed: EncryptedProfileBundle = serde_json::from_slice(&bytes)
        .map_err(|_| "File is not a valid encrypted profile bundle.".to_owned())?;
    let payload = open_profile_bundle(&sealed, passphrase)?;
    noyce_core::profiles::validate_profile_id(&payload.profile.id)?;
    let existing = db
        .get_profile(&payload.profile.id)
        .map_err(|e| format!("Could not query profile database: {e}"))?;
    if existing.is_some() && !overwrite {
        return Err(format!(
            "Profile '{}' already exists on this host. Re-run with --overwrite to replace it.",
            payload.profile.id
        ));
    }
    let mut profile = payload.profile;
    if profile.id == DEFAULT_PROFILE_ID {
        profile.is_default = true;
    }
    db.save_profile(&profile)
        .map_err(|e| format!("Could not save imported profile: {e}"))?;
    provision_isolated_agent_homes_in(home, &profile)?;
    for (scope, value) in &payload.prefs {
        if PROFILE_ALL_PREF_SCOPES.contains(&scope.as_str()) {
            db.set_profile_pref(&profile.id, scope, value)
                .map_err(|e| format!("Could not save imported preference '{scope}': {e}"))?;
        }
    }
    for (key, value) in &payload.secrets {
        if PROFILE_ALL_SECRET_KEYS.contains(&key.as_str()) && !value.is_empty() {
            let full_key = secret_key(&profile.id, key);
            store.save(&full_key, value)?;
            if profile.id == DEFAULT_PROFILE_ID {
                let _ = store.save(key, value);
            }
        }
    }
    Ok(profile)
}

/// Exports `profile_id` and its secrets/prefs to an encrypted bundle file for VM provisioning.
///
/// # Errors
/// Returns a plain-English error if the DB, profile, passphrase, or file write fails.
pub fn export_profile_bundle_file(
    db_path: &Path,
    profile_id: &str,
    out_path: &Path,
    passphrase: &str,
) -> Result<(), String> {
    let db = Database::open(db_path).map_err(|e| format!("Could not open database: {e}"))?;
    export_profile_bundle_with(&db, &OsProfileSecretStore, profile_id, out_path, passphrase)
}

/// Imports an encrypted profile bundle file created by [`export_profile_bundle_file`].
///
/// # Errors
/// Returns a plain-English error on wrong passphrase, tampered data, or collision without `overwrite`.
pub fn import_profile_bundle_file(
    db_path: &Path,
    bundle_path: &Path,
    passphrase: &str,
    overwrite: bool,
) -> Result<Profile, String> {
    let db = Database::open(db_path).map_err(|e| format!("Could not open database: {e}"))?;
    let home = noyce_platform::noyce_home();
    import_profile_bundle_with(
        &db,
        &OsProfileSecretStore,
        &home,
        bundle_path,
        passphrase,
        overwrite,
    )
}

/// Handles BYOVM remote commands over E2EE Remote or loopback API.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let err = |msg: String| json!({ "type": "error", "message": msg });
    let kind = request["type"].as_str().unwrap_or_default().to_owned();
    let req = request.clone();
    let db_arc = Arc::clone(db);
    let reply = tokio::task::spawn_blocking(move || {
        let guard = db_arc.blocking_lock();
        match kind.as_str() {
            "host_readiness" => {
                host_readiness_with(&guard, &OsProfileSecretStore, &noyce_platform::noyce_home())
            }
            "set_profile_secret" => {
                let Some(profile_id) = req["profile_id"].as_str().map(str::trim) else {
                    return err("profile_id is required.".to_owned());
                };
                let Some(key) = req["key"].as_str().map(str::trim) else {
                    return err("Secret key is required.".to_owned());
                };
                let Some(value) = req["value"].as_str() else {
                    return err("Secret value is required.".to_owned());
                };
                match set_profile_secret_with(&guard, &OsProfileSecretStore, profile_id, key, value)
                {
                    Ok(()) => json!({
                        "type": "set_profile_secret_ack",
                        "profile_id": profile_id,
                        "key": key,
                        "saved": true,
                    }),
                    Err(msg) => err(msg),
                }
            }
            "host_repo_map_get" => json!({
                "type": "host_repo_map",
                "mappings": load_repo_map(&guard),
                "auto_clone_enabled": auto_clone_enabled(&guard),
            }),
            "host_repo_map_set" => {
                let Some(raw_id) = req["repo_id"].as_str() else {
                    return err("repo_id is required.".to_owned());
                };
                let Some(norm) = normalize_repo_id(raw_id) else {
                    return err("Invalid repository identifier.".to_owned());
                };
                let local_path = req["local_path"].as_str().map(str::trim).unwrap_or("");
                let mut map = load_repo_map(&guard);
                if local_path.is_empty() {
                    map.remove(&norm);
                } else {
                    map.insert(norm, local_path.to_owned());
                }
                match save_repo_map(&guard, &map) {
                    Ok(()) => json!({ "type": "host_repo_map", "mappings": map }),
                    Err(msg) => err(msg),
                }
            }
            "host_affinity_get" => json!({
                "type": "host_affinity",
                "rules": load_affinity_map(&guard),
            }),
            "host_affinity_set" => {
                let Some(scope) = req["scope"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 256)
                else {
                    return err("scope is required.".to_owned());
                };
                let Ok(affinity) = serde_json::from_value::<HostAffinity>(req["affinity"].clone())
                else {
                    return err("Invalid host affinity configuration.".to_owned());
                };
                let offline_policy =
                    serde_json::from_value::<AffinityOfflinePolicy>(req["offline_policy"].clone())
                        .unwrap_or_default();
                let mut map = load_affinity_map(&guard);
                map.insert(
                    scope.to_owned(),
                    ScopedAffinityRule {
                        affinity,
                        offline_policy,
                    },
                );
                let encoded = match serde_json::to_string(&map) {
                    Ok(s) => s,
                    Err(e) => return err(format!("Could not encode host affinity rules: {e}")),
                };
                match guard.conn_execute_pref(HOST_AFFINITY_PREF_KEY, &encoded) {
                    Ok(()) => json!({ "type": "host_affinity", "rules": map }),
                    Err(e) => err(format!("Could not save host affinity rules: {e}")),
                }
            }
            "byovm_auto_clone_set" => {
                let enabled = req["enabled"] == true;
                match guard
                    .conn_execute_pref(AUTO_CLONE_PREF_KEY, if enabled { "true" } else { "false" })
                {
                    Ok(()) => json!({
                        "type": "byovm_auto_clone",
                        "enabled": enabled,
                    }),
                    Err(e) => err(format!("Could not update auto-clone preference: {e}")),
                }
            }
            "preflight_agent" => {
                let Some(profile_id) = req["profile_id"].as_str().map(str::trim) else {
                    return err("profile_id is required.".to_owned());
                };
                let Some(agent) = req["agent"].as_str().map(str::trim) else {
                    return err("agent is required.".to_owned());
                };
                match preflight_agent(&guard, profile_id, agent) {
                    Ok(()) => json!({ "type": "preflight_agent", "ready": true }),
                    Err(msg) => err(msg),
                }
            }
            "resolve_or_clone_repo" => {
                let Some(profile_id) = req["profile_id"].as_str().map(str::trim) else {
                    return err("profile_id is required.".to_owned());
                };
                let Some(repo_id) = req["repo_id"].as_str().map(str::trim) else {
                    return err("repo_id is required.".to_owned());
                };
                let remote_url = req["remote_url"].as_str();
                let workspace_root = req["workspace_root"]
                    .as_str()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| noyce_platform::noyce_home().join("repos"));
                match resolve_or_clone_repo(
                    &guard,
                    profile_id,
                    repo_id,
                    remote_url,
                    &workspace_root,
                ) {
                    Ok(path) => json!({
                        "type": "resolve_or_clone_repo",
                        "path": path.to_string_lossy(),
                    }),
                    Err(msg) => err(msg),
                }
            }
            _ => err("Unknown BYOVM command.".to_owned()),
        }
    })
    .await;
    reply.unwrap_or_else(|_| err("BYOVM command task stopped unexpectedly.".to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::profiles::AccountMode;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct MemorySecretStore {
        entries: StdMutex<BTreeMap<String, String>>,
    }

    impl ProfileSecretStore for MemorySecretStore {
        fn load(&self, name: &str) -> Result<Option<String>, String> {
            Ok(self.entries.lock().expect("lock").get(name).cloned())
        }

        fn save(&self, name: &str, value: &str) -> Result<(), String> {
            self.entries
                .lock()
                .expect("lock")
                .insert(name.to_owned(), value.to_owned());
            Ok(())
        }

        fn delete(&self, name: &str) -> Result<(), String> {
            self.entries.lock().expect("lock").remove(name);
            Ok(())
        }
    }

    #[test]
    fn encrypted_bundle_exports_and_imports_profile_with_secrets_and_isolated_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let source_home = dir.path().join("src-home");
        let dest_home = dir.path().join("dest-home");
        let src_db = Database::open_in_memory().expect("src db");
        let dst_db = Database::open_in_memory().expect("dst db");
        let src_store = MemorySecretStore::default();
        let dst_store = MemorySecretStore::default();

        let mut work = Profile::default_personal("2026-12-13T00:00:00Z");
        work.id = "work".into();
        work.name = "Work".into();
        work.is_default = false;
        if let Some(claude) = work.agents.get_mut("claude-code") {
            claude.account_mode = AccountMode::Isolated;
        }
        src_db.save_profile(&work).expect("save profile");
        src_db
            .set_profile_pref("work", "jira_config", r#"{"site":"acme.atlassian.net"}"#)
            .expect("pref");
        save_profile_secret_with(&src_store, "work", "linear_api_key", "lin_secret_999")
            .expect("secret");
        let _ = &source_home;

        let bundle_path = dir.path().join("work.noyce-profile");
        export_profile_bundle_with(&src_db, &src_store, "work", &bundle_path, "passphrase-42")
            .expect("export");
        let raw_bundle = std::fs::read_to_string(&bundle_path).expect("read bundle");
        assert!(!raw_bundle.contains("lin_secret_999"));
        assert!(!raw_bundle.contains("acme.atlassian.net"));

        assert!(
            import_profile_bundle_with(
                &dst_db,
                &dst_store,
                &dest_home,
                &bundle_path,
                "wrong-pass",
                false
            )
            .is_err()
        );
        let imported = import_profile_bundle_with(
            &dst_db,
            &dst_store,
            &dest_home,
            &bundle_path,
            "passphrase-42",
            false,
        )
        .expect("import");
        assert_eq!(imported.id, "work");
        assert_eq!(
            dst_db
                .get_profile_pref("work", "jira_config")
                .expect("pref"),
            Some(r#"{"site":"acme.atlassian.net"}"#.to_owned())
        );
        assert_eq!(
            load_profile_secret_with(&dst_store, "work", "linear_api_key").expect("secret"),
            Some("lin_secret_999".to_owned())
        );
        assert!(
            dest_home
                .join("profiles")
                .join("work")
                .join("agents")
                .join("claude-code")
                .is_dir()
        );

        // Collision fails unless --overwrite is requested.
        assert!(
            import_profile_bundle_with(
                &dst_db,
                &dst_store,
                &dest_home,
                &bundle_path,
                "passphrase-42",
                false
            )
            .is_err()
        );
        assert!(
            import_profile_bundle_with(
                &dst_db,
                &dst_store,
                &dest_home,
                &bundle_path,
                "passphrase-42",
                true
            )
            .is_ok()
        );
    }

    #[test]
    fn readiness_secret_setter_repo_mapping_and_affinity_enforce_fail_closed_rules() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = Database::open_in_memory().expect("db");
        let store = MemorySecretStore::default();

        assert!(set_profile_secret_with(&db, &store, "missing", "linear_api_key", "val").is_err());
        assert!(set_profile_secret_with(&db, &store, "default", "not_allowed_key", "val").is_err());
        assert!(set_profile_secret_with(&db, &store, "default", "linear_api_key", "  ").is_err());
        set_profile_secret_with(&db, &store, "default", "linear_api_key", "lin-ok").expect("save");

        let readiness = host_readiness_with(&db, &store, dir.path());
        assert_eq!(readiness["type"], "host_readiness");
        assert!(readiness.get("lin-ok").is_none());
        let json_str = readiness.to_string();
        assert!(!json_str.contains("lin-ok"));
        assert_eq!(readiness["profiles"][0]["secrets"]["linear_api_key"], true);

        // Missing repo without remote fails fast.
        let err = resolve_or_clone_repo(
            &db,
            "default",
            "github.com/acme/local-only",
            None,
            dir.path(),
        )
        .expect_err("local only");
        assert!(err.contains("another host"));

        // Opt-in clone defaults to off even with a remote URL.
        let err = resolve_or_clone_repo(
            &db,
            "default",
            "github.com/acme/app",
            Some("https://github.com/acme/app.git"),
            dir.path(),
        )
        .expect_err("auto clone off");
        assert!(err.contains("automatic cloning is turned off"));
    }
}
