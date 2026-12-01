//! Provider account profile management and launch environment resolution (`SPEC` / IDE Step 11).
//!
//! Profiles store only labels and validated config-root references (`CLAUDE_CONFIG_DIR`,
//! `CODEX_HOME`, `GEMINI_HOME`, `OPENCODE_HOME`). Gnomcode never stores credentials or
//! modifies provider-owned config files.

use gnomcode_core::{
    ProfileSignInState, ProviderProfile, canonical_profile_agent, provider_env_var,
};
use gnomcode_store::Database;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Resolved `(profile_id, env_overrides)` pair for launching an agent.
pub(crate) type ResolvedProfileEnv = (Option<String>, Vec<(String, String)>);

/// Resolves the environment overrides for an optional `profile_id` bound to `agent` and `repo`.
///
/// # Errors
/// Returns a user-facing refusal message if `profile_id` is missing, targets another agent,
/// or points to an unavailable or cross-boundary config root.
pub(crate) fn resolve_profile_env(
    db: &Database,
    agent: &str,
    repo: &Path,
    profile_id: Option<&str>,
) -> Result<ResolvedProfileEnv, String> {
    let Some(pid) = profile_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((None, Vec::new()));
    };
    let profile = db
        .get_provider_profile(pid)
        .map_err(|e| format!("Could not read profile '{pid}': {e}"))?
        .ok_or_else(|| {
            format!("Profile '{pid}' was not found; refusing to launch under default identity.")
        })?;
    let Some(canonical) = canonical_profile_agent(agent) else {
        return Err(format!("Profiles are not supported for agent '{agent}'."));
    };
    if profile.agent != canonical {
        return Err(format!(
            "Profile '{}' is for {}, not {canonical}.",
            profile.label, profile.agent
        ));
    }
    let resolved_root =
        gnomcode_platform::validate_profile_root(&profile.agent, &profile.config_root, Some(repo))?;
    let env_var = provider_env_var(&profile.agent)
        .ok_or_else(|| format!("No environment override defined for {}", profile.agent))?;
    Ok((Some(profile.id), vec![(env_var.to_owned(), resolved_root)]))
}

fn serialize_profile(profile: &ProviderProfile) -> Value {
    let sign_in = gnomcode_platform::probe_profile_sign_in(&profile.agent, &profile.config_root);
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
            let root = gnomcode_platform::default_profile_root(agent)?;
            let root_str = root.to_string_lossy().into_owned();
            let sign_in = gnomcode_platform::probe_profile_sign_in(agent, &root_str);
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
    if gnomcode_core::wsl::unc_to_linux(trimmed).is_some() || trimmed.starts_with('/') {
        return Ok(trimmed.to_owned());
    }
    gnomcode_platform::validate_profile_root(agent, trimmed, None)
}

fn make_profile_id(label: &str) -> String {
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
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() % 1_000_000)
        .unwrap_or(0);
    format!("{prefix}-{nanos:06}")
}

/// Handles `profiles`, `save_profile`, and `delete_profile` remote commands.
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
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.len() <= 64)
                .map_or_else(|| make_profile_id(label), ToOwned::to_owned);
            let profile = ProviderProfile {
                id,
                label: label.to_owned(),
                agent: agent.to_owned(),
                config_root,
            };
            let db = db.lock().await;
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
        _ => json!({"type": "error", "message": "Unsupported profile command"}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
