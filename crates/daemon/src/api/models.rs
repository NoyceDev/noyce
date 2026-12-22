//! Model catalog, installed agent and routing policy handlers.

use super::*;

/// Provider-reported effort choices. Values are kept in native order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReasoningEffort {
    /// Native effort values accepted by the model.
    pub levels: Vec<String>,
    /// Native default when supplied and present in the advertised choices.
    pub default: Option<String>,
}

fn codex_reasoning_effort(entry: &serde_json::Value) -> Option<ReasoningEffort> {
    let mut seen = std::collections::HashSet::new();
    let levels: Vec<String> = entry
        .get("supported_reasoning_levels")?
        .as_array()?
        .iter()
        .filter_map(|row| row.get("effort")?.as_str())
        .filter(|level| {
            !level.is_empty()
                && level.len() <= 32
                && level
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                && seen.insert(*level)
        })
        .map(str::to_owned)
        .collect();
    if levels.is_empty() {
        return None;
    }
    let default = entry
        .get("default_reasoning_level")
        .and_then(serde_json::Value::as_str)
        .filter(|value| levels.iter().any(|level| level == value))
        .map(str::to_owned);
    Some(ReasoningEffort { levels, default })
}

/// A model reported by an installed CLI catalog, with optional pricing metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogItem {
    /// Agent identifier.
    pub agent: String,
    /// Model identifier.
    pub model: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Effort options explicitly advertised by the installed CLI.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
    /// Provider name.
    pub provider: String,
    /// Context window size in tokens.
    pub context_window: Option<u64>,
    /// Estimated remaining quota percentage.
    pub remaining_pct: Option<u32>,
    /// Input cost per 1M tokens in USD.
    pub input_cost_per_mtok: Option<f64>,
    /// Output cost per 1M tokens in USD.
    pub output_cost_per_mtok: Option<f64>,
    /// Where the CLI reported the model; this is not a pricing catalog.
    pub availability_source: String,
    /// Time the official CLI refreshed its model catalog.
    pub observed_at: String,
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ProfileFilterQuery {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    include_disabled: Option<bool>,
    /// `wsl:<distro>` for the catalog of a WSL distro's CLIs; this computer otherwise.
    #[serde(default)]
    origin: Option<String>,
    /// Look again instead of answering from the cache (after installing an agent).
    #[serde(default)]
    refresh: Option<bool>,
}

fn resolve_filter_profile(
    db: &noyce_store::Database,
    profile_id: Option<&str>,
) -> Result<Option<noyce_core::profiles::Profile>, StatusCode> {
    if let Some(pid) = profile_id.map(str::trim).filter(|s| !s.is_empty()) {
        return db
            .get_profile(pid)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)
            .map(Some);
    }
    Ok(db
        .active_profile_id()
        .ok()
        .and_then(|id| db.get_profile(&id).ok().flatten()))
}

fn agent_enabled_in_profile(profile: Option<&noyce_core::profiles::Profile>, agent: &str) -> bool {
    let Some(profile) = profile else {
        return true;
    };
    noyce_core::canonical_profile_agent(agent)
        .is_none_or(|canon| profile.agent_config(canon).enabled)
}

/// The install command for an agent on this computer, from the shared table.
fn install_here(provider: &str) -> Option<&'static str> {
    noyce_core::agent_cli::find(provider)
        .map(|cli| cli.install_command(noyce_platform::executables::current_os()))
}

/// Local agent installation status, filtered through the selected or active profile.
pub(crate) async fn list_installed_agents(
    db: &Arc<tokio::sync::Mutex<Database>>,
    profile_id: Option<&str>,
    include_disabled: bool,
) -> Result<Vec<Value>, StatusCode> {
    let profile = {
        let guard = db.lock().await;
        resolve_filter_profile(&guard, profile_id)?
    };
    tokio::task::spawn_blocking(move || {
        let mut agents = vec![
            json!({
                "id": "claude",
                "name": "Claude Code",
                "installed": noyce_platform::executables::executable_available("claude"),
                "enabled": agent_enabled_in_profile(profile.as_ref(), "claude"),
                "install_command": install_here("claude"),
                "login_command": "claude auth login"
            }),
            json!({
                "id": "codex",
                "name": "OpenAI Codex",
                "installed": noyce_platform::executables::executable_available("codex"),
                "enabled": agent_enabled_in_profile(profile.as_ref(), "codex"),
                "install_command": install_here("codex"),
                "login_command": "codex login"
            }),
            json!({
                "id": "antigravity",
                "name": "Google Antigravity",
                "installed": noyce_platform::executables::executable_available("antigravity"),
                "enabled": agent_enabled_in_profile(profile.as_ref(), "antigravity"),
                "install_command": install_here("antigravity"),
                "login_command": "agy"
            }),
            json!({
                "id": "opencode",
                "name": "OpenCode",
                "installed": noyce_platform::executables::executable_available("opencode"),
                "enabled": agent_enabled_in_profile(profile.as_ref(), "opencode"),
                "install_command": install_here("opencode"),
                "login_command": "opencode auth login"
            }),
            json!({
                "id": "terminal",
                "name": "Terminal Shell",
                "installed": true,
                "enabled": true,
                "install_command": serde_json::Value::Null,
                "login_command": serde_json::Value::Null
            }),
        ];
        if !include_disabled {
            agents.retain(|a| a["enabled"].as_bool().unwrap_or(true));
        }
        agents
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

pub(super) async fn installed_agents_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileFilterQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let agents = list_installed_agents(
        &state.db,
        query.profile_id.as_deref(),
        query.include_disabled.unwrap_or(false),
    )
    .await?;
    Ok(Json(json!({ "agents": agents })))
}

pub(super) fn codex_models_from_cache(
    bytes: &[u8],
    now: chrono::DateTime<chrono::Utc>,
) -> Vec<ModelCatalogItem> {
    let Ok(cache) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return Vec::new();
    };
    let Some(observed) = cache
        .get("fetched_at")
        .and_then(serde_json::Value::as_str)
        .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
    else {
        return Vec::new();
    };
    let age = now.signed_duration_since(observed);
    if age < chrono::Duration::minutes(-5) {
        return Vec::new();
    }
    let Some(models) = cache.get("models").and_then(serde_json::Value::as_array) else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    models
        .iter()
        .filter_map(|entry| {
            if entry.get("visibility").and_then(serde_json::Value::as_str) != Some("list") {
                return None;
            }
            let model = entry.get("slug")?.as_str()?;
            if model.is_empty()
                || model.len() > 128
                || model.starts_with('-')
                || !model
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/".contains(&byte))
                || !seen.insert(model)
            {
                return None;
            }
            let pricing = noyce_core::pricing::all_model_pricings()
                .iter()
                .find(|price| price.family.eq_ignore_ascii_case(model));
            Some(ModelCatalogItem {
                agent: "codex".into(),
                model: model.into(),
                display_name: entry
                    .get("display_name")
                    .and_then(serde_json::Value::as_str)
                    .filter(|name| !name.trim().is_empty())
                    .unwrap_or(model)
                    .into(),
                reasoning_effort: codex_reasoning_effort(entry),
                provider: "openai".into(),
                context_window: entry
                    .get("context_window")
                    .and_then(serde_json::Value::as_u64)
                    .filter(|value| *value > 0)
                    .or_else(|| pricing.map(|price| price.context_window)),
                remaining_pct: None,
                input_cost_per_mtok: pricing.map(|price| price.input_per_mtok_usd),
                output_cost_per_mtok: pricing.map(|price| price.output_per_mtok_usd),
                availability_source: "codex_cli_cache".into(),
                observed_at: observed.to_rfc3339(),
            })
        })
        .collect()
}

/// Reads fresh, visible CLI model metadata without reading provider credentials.
#[must_use]
pub fn available_models() -> Vec<ModelCatalogItem> {
    use std::io::Read as _;
    if !noyce_platform::executables::executable_available("codex") {
        return Vec::new();
    }
    let cache = noyce_platform::discover_agent_roots()
        .into_iter()
        .find(|root| root.agent == noyce_core::AgentId::Codex)
        .and_then(|root| {
            root.path
                .parent()
                .map(|path| path.join("models_cache.json"))
        });
    let Some(path) = cache else {
        return Vec::new();
    };
    let Ok(file) = noyce_platform::open_shared_read(&path) else {
        return Vec::new();
    };
    let mut bytes = Vec::new();
    if file
        .take(8 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > 8 * 1024 * 1024
    {
        return Vec::new();
    }
    codex_models_from_cache(&bytes, chrono::Utc::now())
}

/// Codex models from a WSL distro's own `~/.codex/models_cache.json` (its sign-in and catalog
/// are separate from Windows). Empty when no home in the distro has one.
pub fn wsl_codex_models(distro: &str) -> Vec<ModelCatalogItem> {
    use std::io::Read as _;
    for home in noyce_platform::wsl::distro_homes(&noyce_platform::wsl::distro_share(distro)) {
        let path = home.join(".codex").join("models_cache.json");
        let Ok(file) = noyce_platform::open_shared_read(&path) else {
            continue;
        };
        let mut bytes = Vec::new();
        if file
            .take(8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .is_ok()
            && bytes.len() <= 8 * 1024 * 1024
        {
            let models = codex_models_from_cache(&bytes, chrono::Utc::now());
            if !models.is_empty() {
                return models;
            }
        }
    }
    Vec::new()
}

/// Effort levels the model catalog reports for this agent's model where a chat in `repo` runs
/// (a WSL distro has its own CLIs and sign-ins), or `None` when that catalog does not list the
/// model, says nothing about its effort, or there is none to read (an SSH machine).
pub(crate) async fn effort_levels(
    agent: &str,
    model: Option<&str>,
    repo: Option<&str>,
) -> Option<Vec<String>> {
    let model = model.filter(|model| !model.is_empty())?;
    let repo = repo.unwrap_or_default();
    if repo.starts_with("ssh://") {
        return None;
    }
    let origin = noyce_core::wsl::origin_of(repo);
    let providers = crate::model_catalog::discover_for(Some(&origin)).await;
    crate::model_catalog::effort_levels_in(&providers, agent, model)
}

/// Whether a chat in `repo` may ask this agent and model for `effort`: the shared check in
/// `noyce_core::effort`, against the levels the composer offers for the model there, or the
/// agent's own levels when that catalog has no reading for it.
pub(crate) async fn allows_effort(
    agent: &str,
    model: Option<&str>,
    repo: Option<&str>,
    effort: &str,
) -> bool {
    let levels = effort_levels(agent, model, repo).await;
    noyce_core::effort::supports(agent, levels.as_deref(), effort)
}

pub(super) async fn models_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let models = tokio::task::spawn_blocking(available_models)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(models))
}

/// Provider-reported model catalog shared by HTTP and MCP discovery.
pub(crate) async fn list_model_catalog(
    db: &Arc<tokio::sync::Mutex<Database>>,
    profile_id: Option<&str>,
    include_disabled: bool,
    origin: Option<&str>,
    refresh: bool,
) -> Result<Value, StatusCode> {
    let profile = {
        let guard = db.lock().await;
        resolve_filter_profile(&guard, profile_id)?
    };
    if refresh {
        crate::model_catalog::forget(origin);
    }
    let mut providers = crate::model_catalog::discover_for(origin).await;
    // Asked before the profile filters the list: an agent turned off in a profile is still there.
    let agent_found = crate::model_catalog::agent_found(origin, &providers).await;
    if !include_disabled {
        providers.retain(|p| agent_enabled_in_profile(profile.as_ref(), &p.agent));
    }
    Ok(json!({"providers": providers, "agent_found": agent_found}))
}

pub(super) async fn model_catalog_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProfileFilterQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let catalog = list_model_catalog(
        &state.db,
        query.profile_id.as_deref(),
        query.include_disabled.unwrap_or(false),
        query.origin.as_deref(),
        query.refresh == Some(true),
    )
    .await?;
    Ok(Json(catalog))
}

/// Query for the routing policy: `current` asks which agent to suggest if it runs out.
#[derive(Debug, Deserialize)]
pub struct RoutingPolicyQuery {
    current: Option<String>,
}

pub(super) async fn routing_policy_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<RoutingPolicyQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let policy = db
        .get_routing_policy()
        .unwrap_or(noyce_core::RoutingPolicy::AskFirst);
    let order = db.get_fallback_order().unwrap_or_default();
    let models = db.get_fallback_models().unwrap_or_default();
    let handoff_summary = db.get_handoff_summary_mode().unwrap_or_default();
    let handoff_brief_tokens = db.handoff_brief_budget().unwrap_or_default();
    let suggestion = query
        .current
        .as_deref()
        .and_then(|current| switch_target(&db, current).0);
    Ok(Json(
        json!({ "policy": policy.as_str(), "fallback_order": order, "fallback_models": models, "handoff_summary": handoff_summary.as_str(), "handoff_brief_tokens": handoff_brief_tokens, "suggestion": suggestion }),
    ))
}

/// Where a chat on `current` should switch to: the first agent in the user's fallback order
/// with enough left, and the model the user picked for that agent (none means its default).
pub(crate) fn switch_target(
    db: &noyce_store::Database,
    current: &str,
) -> (Option<String>, Option<String>) {
    let profile = db
        .active_profile_id()
        .ok()
        .and_then(|id| db.get_profile(&id).ok().flatten());
    let order: Vec<String> = db
        .get_fallback_order()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| agent_enabled_in_profile(profile.as_ref(), a))
        .collect();
    let now = chrono::Utc::now();
    let mut left: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    for snap in db.get_latest_quota_snapshots().unwrap_or_default() {
        if !agent_enabled_in_profile(profile.as_ref(), &snap.provider) {
            continue;
        }
        if let Some(pct) = noyce_core::quota::remaining_pct(&snap, now) {
            let entry = left.entry(snap.provider.clone()).or_insert(pct);
            *entry = entry.min(pct);
        }
    }
    let agent = noyce_core::quota::suggest_fallback(current, &order, &left);
    let model = agent
        .as_ref()
        .and_then(|a| db.get_fallback_models().ok()?.get(a).cloned());
    (agent, model)
}

/// Payload for updating global routing policy.
#[derive(Debug, Deserialize)]
pub struct UpdateRoutingPolicyRequest {
    /// Policy string: `ask_first`, `automatic`, `deny_cross_provider`.
    pub policy: String,
    /// Providers to fall back to, most preferred first; unchanged when absent.
    pub fallback_order: Option<Vec<String>>,
    /// The model to switch to per agent; an empty value clears it. Unchanged when absent.
    pub fallback_models: Option<std::collections::BTreeMap<String, String>>,
    /// How Noyce summarizes long chats on handoff (`ask`, `ai`, `noyce`); unchanged when absent.
    pub handoff_summary: Option<String>,
    /// Size of a handoff brief in tokens; 0 goes back to the default. Unchanged when absent.
    pub handoff_brief_tokens: Option<u32>,
}

/// The exact-limits rows for Settings, the same fields for every provider.
pub(super) async fn limits_view_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(Json(json!({ "providers": crate::vendor_limits::view() })))
}

/// Turns the opt-in exact limits reading on or off for any provider in `vendor_limits::SOURCES`
/// (what `noyce limits enable <provider>` does). Off by default (invariant 4). Turning one on
/// reads it once straight away, so the row shows a reading or the signed-out reason.
pub(super) async fn limits_changed_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    crate::changes::notify(&["limits"], Vec::new());
    Ok(Json(json!({"ok": true})))
}

pub(super) async fn limits_toggle_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    axum::extract::Path(provider): axum::extract::Path<String>,
    Json(payload): Json<Value>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let source = crate::vendor_limits::source(&provider).ok_or(StatusCode::BAD_REQUEST)?;
    let on = payload["enabled"]
        .as_bool()
        .ok_or(StatusCode::BAD_REQUEST)?;
    crate::vendor_limits::set_enabled(source.id, on)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if on && source.cli_refresh {
        crate::vendor_limits::set_refresh_enabled(true)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    if on {
        crate::vendor_limits::refresh_now(&state.db, source.id).await;
    } else {
        crate::vendor_limits::record_issue(source.id, None);
    }
    Ok(Json(json!({
        "ok": true,
        "provider": source.id,
        "enabled": on,
        "providers": crate::vendor_limits::view(),
    })))
}

pub(super) async fn routing_policy_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<UpdateRoutingPolicyRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let Some(policy) = noyce_core::RoutingPolicy::parse_policy(&payload.policy) else {
        return Err(StatusCode::BAD_REQUEST);
    };
    let handoff_mode = match payload.handoff_summary.as_deref() {
        Some(raw) => Some(
            noyce_core::handoff::HandoffSummaryMode::parse_mode(raw)
                .ok_or(StatusCode::BAD_REQUEST)?,
        ),
        None => None,
    };

    let _control = crate::CONVERSATION_CONTROL.lock().await;
    let db = state.db.lock().await;
    db.save_routing_policy(policy)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Some(order) = payload.fallback_order {
        let order: Vec<String> = order
            .into_iter()
            .filter(|p| matches!(p.as_str(), "claude-code" | "codex" | "antigravity"))
            .take(8)
            .collect();
        db.save_fallback_order(&order)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    if let Some(models) = payload.fallback_models {
        let models: std::collections::BTreeMap<String, String> = models
            .into_iter()
            .filter(|(agent, model)| {
                matches!(agent.as_str(), "claude-code" | "codex" | "antigravity")
                    && !model.trim().is_empty()
                    && model.len() <= 200
            })
            .collect();
        db.save_fallback_models(&models)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    if let Some(tokens) = payload.handoff_brief_tokens {
        db.save_handoff_brief_budget((tokens > 0).then_some(tokens))
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    if let Some(mode) = handoff_mode {
        db.save_handoff_summary_mode(mode)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }

    Ok(Json(json!({ "ok": true, "policy": policy.as_str() })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    /// Live test: a WSL Claude chat was refused "medium" because the check read the Windows
    /// catalog, where Claude was signed out. A catalog with no reading for the model leaves
    /// the agent's own levels; an SSH machine has no catalog here at all.
    #[tokio::test]
    async fn effort_without_a_catalog_reading_uses_the_agents_own_levels() {
        // No agent CLI is found in a test, so this computer's catalog lists no models.
        for repo in [None, Some("ssh://dev@box/srv/app")] {
            for agent in ["claude", "claude-code", "codex"] {
                assert!(allows_effort(agent, Some("some-model"), repo, "medium").await);
                assert!(!allows_effort(agent, Some("some-model"), repo, "loud").await);
            }
            assert!(!allows_effort("antigravity", Some("some-model"), repo, "medium").await);
        }
        assert_eq!(
            effort_levels("claude", Some("opus"), Some("ssh://dev@box/srv/app")).await,
            None
        );
    }

    #[test]
    fn model_picker_keeps_visible_cli_models_from_an_older_cache() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-10-29T05:00:00Z")
            .expect("time")
            .with_timezone(&chrono::Utc);
        let bytes = br#"{"fetched_at":"2026-10-29T04:00:00Z","models":[{"slug":"gpt-test-visible","display_name":"Visible CLI model","visibility":"list"},{"slug":"gpt-test-hidden","visibility":"hide"},{"slug":"--yolo","visibility":"list"},{"slug":"gpt-no-visibility"},{"slug":"gpt-test-visible","visibility":"list"}]}"#;
        let items = super::codex_models_from_cache(bytes, now);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].model, "gpt-test-visible");
        assert_eq!(items[0].display_name, "Visible CLI model");
        assert_eq!(items[0].availability_source, "codex_cli_cache");
        assert_eq!(items[0].input_cost_per_mtok, None);
        assert_eq!(items[0].context_window, None);
        let older = super::codex_models_from_cache(bytes, now + chrono::Duration::days(2));
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].model, items[0].model);
        assert!(super::codex_models_from_cache(bytes, now - chrono::Duration::hours(2)).is_empty());
        assert!(super::codex_models_from_cache(b"broken", now).is_empty());
        assert!(super::codex_models_from_cache(br#"{"models":[]}"#, now).is_empty());
    }

    #[tokio::test]
    async fn routing_policy_endpoints_get_and_set() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "policy-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // 1. GET default policy
        let req_get = Request::builder()
            .uri("/api/v1/routing/policy")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer policy-token")
            .body(Body::empty())
            .expect("request");
        let res_get = app.clone().oneshot(req_get).await.expect("res");
        assert_eq!(res_get.status(), StatusCode::OK);

        // 2. POST update policy
        let req_post = Request::builder()
            .method("POST")
            .uri("/api/v1/routing/policy")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer policy-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"policy":"automatic"}"#))
            .expect("request");
        let res_post = app.clone().oneshot(req_post).await.expect("res");
        assert_eq!(res_post.status(), StatusCode::OK);

        // 3. POST invalid policy -> 400 Bad Request
        let req_bad = Request::builder()
            .method("POST")
            .uri("/api/v1/routing/policy")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer policy-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"policy":"invalid_policy_name"}"#))
            .expect("request");
        let res_bad = app.oneshot(req_bad).await.expect("res");
        assert_eq!(res_bad.status(), StatusCode::BAD_REQUEST);
    }
}

#[cfg(test)]
mod reasoning_catalog_tests {
    #[test]
    fn catalog_preserves_only_supported_native_effort_values() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-11-30T10:00:00Z")
            .unwrap()
            .to_utc();
        let bytes = br#"{"fetched_at":"2026-11-30T10:00:00Z","models":[
            {"slug":"gpt-6.2-sol","visibility":"list","default_reasoning_level":"low",
             "supported_reasoning_levels":[{"effort":"low"},{"effort":"high"},{"effort":"low"},{"effort":"bad value"}]},
            {"slug":"other","visibility":"list","default_reasoning_level":"high"}
        ]}"#;
        let models = super::codex_models_from_cache(bytes, now);
        let model = serde_json::to_value(&models[0]).unwrap();
        assert_eq!(
            model["reasoning_effort"]["levels"],
            serde_json::json!(["low", "high"])
        );
        assert_eq!(model["reasoning_effort"]["default"], "low");
        assert!(serde_json::to_value(&models[1]).unwrap()["reasoning_effort"].is_null());
    }
}
