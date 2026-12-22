//! Provider overview handlers and view builders.

use super::*;

/// Recorded spend for one provider (SPEC 3.9); an estimate unless every turn was priced.
#[derive(Serialize)]
pub(crate) struct ProviderCost {
    today_usd: f64,
    last_30_days_usd: f64,
    basis: noyce_core::TrustLevel,
}

/// One provider card on the Limits view: windows, state and, when empty, how to turn them on.
#[derive(Serialize)]
pub(crate) struct ProviderOverview {
    /// Provider slug, e.g. `claude-code`.
    provider: String,
    display_name: String,
    /// First non-empty plan among the provider's windows.
    plan: Option<String>,
    /// Worst window by severity; unknown when there are no windows.
    state: noyce_core::quota::QuotaState,
    /// Sorted: session, weekly, monthly, then label.
    windows: Vec<QuotaPoolView>,
    /// Index into `windows` of the tightest window: highest severity, ties by lowest
    /// remaining percentage. `None` when there are no windows.
    headline_window: Option<usize>,
    updated_at: Option<chrono::DateTime<chrono::Utc>>,
    /// "Local logs", "Status line", "Provider API", "Native limits" or "Off".
    source_label: String,
    /// Shown when `windows` is empty.
    enable_hint: Option<String>,
    enable_command: Option<String>,
    /// `None` when nothing was recorded in the last 30 days.
    cost: Option<ProviderCost>,
    /// Why the opt-in live source is not refreshing this provider's readings.
    #[serde(skip_serializing_if = "Option::is_none")]
    source_issue: Option<String>,
    /// Running WSL distros that also hold this agent's logs (`WSL: Ubuntu`). Limits are per
    /// signed-in account: readings from Windows and a distro merge only when both are signed
    /// in as the same account; otherwise each account gets its own card.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wsl_sources: Vec<String>,
    /// Account label (email, else where it lives). Set only when the provider has more than one
    /// account, so single-account output is unchanged.
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    /// Quota origins (`""` for this computer, `wsl:<distro>`, `ssh:<address>`) this card covers; so a
    /// client can pick the card matching a conversation's origin.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    origins: Vec<String>,
    /// Non-transient subscription or credential failure (`expired` or `auth_required`).
    #[serde(skip_serializing_if = "Option::is_none")]
    auth_state: Option<noyce_core::quota::ProviderAuthState>,
    /// Whether this provider is enabled in the selected/active profile.
    enabled: bool,
}

fn wsl_root_has_logs(root: &std::path::Path) -> bool {
    fn scan(dir: &std::path::Path, depth: u8) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return false;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("jsonl" | "pb" | "json")
                ) {
                    return true;
                }
            } else if depth < 2 && path.is_dir() && scan(&path, depth + 1) {
                return true;
            }
        }
        false
    }
    scan(root, 0)
}

/// Distro labels whose running share holds logs for `slug` (ADR 0060). Cached discovery.
fn wsl_sources(slug: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for root in noyce_platform::wsl::discover_wsl_roots() {
        if !root.exists || root.agent.as_str() != slug || !wsl_root_has_logs(&root.path) {
            continue;
        }
        if let Some(distro) = noyce_core::wsl::distro_of(&root.path.to_string_lossy()) {
            let label = noyce_core::wsl::distro_label(distro);
            if !out.contains(&label) {
                out.push(label);
            }
        }
    }
    out
}

pub(super) const CORE_PROVIDERS: [&str; 3] = ["claude-code", "codex", "antigravity"];

/// Sums recorded spend per agent slug. `ProviderReport.provider` is a display label
/// ("Claude Code", "OpenAI Codex"), so spend is keyed on `ModelReport.agent`, the same
/// slug quota snapshots use for `provider`.
pub(super) fn provider_costs(
    today: &[noyce_store::ProviderReport],
    last_30_days: &[noyce_store::ProviderReport],
) -> std::collections::HashMap<String, ProviderCost> {
    use std::collections::HashMap;
    fn per_agent(providers: &[noyce_store::ProviderReport]) -> HashMap<String, (f64, u64)> {
        let mut sums: HashMap<String, (f64, u64)> = HashMap::new();
        for model in providers.iter().flat_map(|p| &p.models) {
            let entry = sums.entry(model.agent.to_lowercase()).or_default();
            entry.0 += model.cost_usd;
            entry.1 += model.unpriced_turns;
        }
        sums
    }
    let today = per_agent(today);
    per_agent(last_30_days)
        .into_iter()
        .filter(|(_, (spend, _))| *spend > 0.0)
        .map(|(agent, (month_usd, unpriced))| {
            let today_usd = today.get(&agent).map_or(0.0, |(spend, _)| *spend);
            let basis = if unpriced > 0 {
                noyce_core::TrustLevel::Unknown
            } else {
                noyce_core::TrustLevel::Estimated
            };
            (
                agent,
                ProviderCost {
                    today_usd,
                    last_30_days_usd: month_usd,
                    basis,
                },
            )
        })
        .collect()
}

/// Display name, hint and enable command for a provider without readings.
pub(super) fn provider_empty_state(
    slug: &str,
    claude_api: bool,
    claude_statusline: bool,
    antigravity_api: bool,
) -> (String, String, Option<String>) {
    let enable = |name: &str| Some(format!("noyce limits enable {name}"));
    match slug {
        "claude-code" if claude_api || claude_statusline => (
            "Claude Code".into(),
            "Waiting for the first Claude reading.".into(),
            None,
        ),
        "claude-code" => (
            "Claude Code".into(),
            "Limits are off for Claude Code.".into(),
            enable("claude"),
        ),
        "codex" => (
            "Codex".into(),
            "Appears after your next Codex request.".into(),
            None,
        ),
        "antigravity" if antigravity_api => (
            "Antigravity".into(),
            "Start an Antigravity agent to read limits.".into(),
            None,
        ),
        "antigravity" => (
            "Antigravity".into(),
            "Limits are off for Antigravity.".into(),
            enable("antigravity"),
        ),
        other => (pool_display_name(other), "No reading yet.".into(), None),
    }
}

pub(super) fn provider_display_name(slug: &str) -> String {
    match slug {
        "claude-code" => "Claude Code".into(),
        "codex" => "Codex".into(),
        "antigravity" => "Antigravity".into(),
        other => pool_display_name(other),
    }
}

fn claude_statusline_enabled() -> bool {
    claude_statusline_enabled_in(
        &noyce_platform::noyce_home(),
        &crate::vendor_limits::claude_config_dir(),
    )
}

/// Whether Noyce's status line feeds Claude limits: a reading was received or the status line
/// is installed, and its program has not moved (a moved one fails and never sends another).
fn claude_statusline_enabled_in(
    noyce_home: &std::path::Path,
    claude_dir: &std::path::Path,
) -> bool {
    let check = crate::doctor::check_claude_integration(claude_dir, None);
    let installed = check
        .details
        .as_ref()
        .and_then(|d| d.get("status_line_installed"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    !crate::doctor::check_moved(&check)
        && (installed || noyce_home.join(noyce_ingest::CLAUDE_LIMITS_FILE).is_file())
}

fn resolve_live_auth(
    slug: &str,
    origins: &[String],
) -> Option<(noyce_core::quota::ProviderAuthState, String)> {
    for origin in origins {
        if let Some(st) = crate::vendor_limits::auth_state(slug, origin) {
            let reason = crate::vendor_limits::origin_issue(slug, origin).unwrap_or_default();
            return Some((st, reason));
        }
    }
    if origins.is_empty() {
        return crate::vendor_limits::any_auth_issue(slug);
    }
    None
}

/// Builds overviews from already-derived quota views: one card per provider, or one per signed-in
/// account when a provider has readings from several accounts.
pub(super) fn provider_overviews(
    views: Vec<QuotaPoolView>,
    costs: std::collections::HashMap<String, ProviderCost>,
    claude_api: bool,
    claude_statusline: bool,
    antigravity_api: bool,
) -> Vec<ProviderOverview> {
    provider_overviews_with_resolvers(
        views,
        costs,
        claude_api,
        claude_statusline,
        antigravity_api,
        &crate::accounts::account_for,
        &resolve_live_auth,
    )
}

/// One provider's readings for a single account: its label (set only when the provider has
/// several accounts), the origins it covers and the windows.
type AccountGroup = (Option<String>, Vec<String>, Vec<QuotaPoolView>);

/// Splits one provider's windows into per-account groups. A single origin or a
/// single resolved account yields one group, with duplicate pools from several origins reduced
/// to the freshest reading. The resolver is only consulted when several origins exist.
fn account_groups(
    slug: &str,
    windows: Vec<QuotaPoolView>,
    resolve: &dyn Fn(&str, &str) -> crate::accounts::Account,
) -> Vec<AccountGroup> {
    let mut origins: Vec<String> = Vec::new();
    for w in &windows {
        if !origins.contains(&w.snapshot.origin) {
            origins.push(w.snapshot.origin.clone());
        }
    }
    if origins.len() <= 1 {
        return vec![(None, origins, windows)];
    }
    origins.sort();
    let mut groups: Vec<(String, String, Vec<String>, Vec<QuotaPoolView>)> = Vec::new();
    for origin in &origins {
        let account = resolve(slug, origin);
        let slot = match groups.iter().position(|(key, _, _, _)| *key == account.key) {
            Some(index) => index,
            None => {
                groups.push((account.key, account.label, Vec::new(), Vec::new()));
                groups.len() - 1
            }
        };
        groups[slot].2.push(origin.clone());
        groups[slot].3.extend(
            windows
                .iter()
                .filter(|w| w.snapshot.origin == *origin)
                .cloned(),
        );
    }
    let several = groups.len() > 1;
    // One email can hold two accounts (personal and team): say where each is signed in.
    let labels: Vec<String> = groups.iter().map(|group| group.1.clone()).collect();
    for group in &mut groups {
        if labels.iter().filter(|label| **label == group.1).count() > 1 {
            let place = crate::accounts::account_from(None, &group.2[0]).label;
            group.1 = format!("{} ({place})", group.1);
        }
    }
    groups
        .into_iter()
        .map(|(_, label, origins, mut group)| {
            // Same account seen from two places: keep the freshest reading per pool and window.
            group.sort_by_key(|a| std::cmp::Reverse(a.snapshot.observed_at));
            let mut seen = std::collections::HashSet::new();
            group.retain(|w| seen.insert((w.snapshot.limit_id.clone(), w.snapshot.window)));
            if several {
                (Some(label), origins, group)
            } else {
                (None, origins, group)
            }
        })
        .collect()
}

/// [`provider_overviews`] with an injectable account resolver `(provider, origin)`.
#[cfg(test)]
pub(super) fn provider_overviews_with(
    views: Vec<QuotaPoolView>,
    costs: std::collections::HashMap<String, ProviderCost>,
    claude_api: bool,
    claude_statusline: bool,
    antigravity_api: bool,
    resolve: &dyn Fn(&str, &str) -> crate::accounts::Account,
) -> Vec<ProviderOverview> {
    provider_overviews_with_resolvers(
        views,
        costs,
        claude_api,
        claude_statusline,
        antigravity_api,
        resolve,
        &|_, _| None,
    )
}

pub(super) type AuthIssueResolver<'a> =
    &'a dyn Fn(&str, &[String]) -> Option<(noyce_core::quota::ProviderAuthState, String)>;

/// [`provider_overviews`] with injectable account and auth-issue resolvers so unit tests run
/// deterministically without sharing process-wide auth state.
pub(super) fn provider_overviews_with_resolvers(
    views: Vec<QuotaPoolView>,
    mut costs: std::collections::HashMap<String, ProviderCost>,
    claude_api: bool,
    claude_statusline: bool,
    antigravity_api: bool,
    resolve: &dyn Fn(&str, &str) -> crate::accounts::Account,
    resolve_auth: AuthIssueResolver<'_>,
) -> Vec<ProviderOverview> {
    use noyce_core::TrustLevel;
    let mut by_provider: std::collections::BTreeMap<String, Vec<QuotaPoolView>> =
        std::collections::BTreeMap::new();
    for provider in CORE_PROVIDERS {
        by_provider.entry(provider.to_owned()).or_default();
    }
    for view in views {
        by_provider
            .entry(view.snapshot.provider.clone())
            .or_default()
            .push(view);
    }
    let mut order: Vec<String> = CORE_PROVIDERS.iter().map(|p| (*p).to_owned()).collect();
    order.extend(
        by_provider
            .keys()
            .filter(|slug| !CORE_PROVIDERS.contains(&slug.as_str()))
            .cloned(),
    );
    order
        .into_iter()
        .filter_map(|slug| {
            let windows = by_provider.remove(&slug)?;
            Some(
                account_groups(&slug, windows, resolve)
                    .into_iter()
                    .map(|(account, origins, windows)| (slug.clone(), account, origins, windows))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .map(|(slug, account, origins, mut windows)| {
            windows.sort_by(|a, b| {
                (window_rank(a.snapshot.window), &a.label)
                    .cmp(&(window_rank(b.snapshot.window), &b.label))
            });
            let has_exact = windows
                .iter()
                .any(|w| w.snapshot.basis == TrustLevel::Exact);
            let source_label = match slug.as_str() {
                "claude-code" if claude_api => "Provider API",
                "claude-code" if has_exact || claude_statusline => "Status line",
                "claude-code" => "Off",
                "antigravity" if antigravity_api => "Native limits",
                "antigravity" => "Off",
                _ => "Local logs",
            };
            let auth_info = resolve_auth(&slug, &origins);
            let (
                headline_window,
                state,
                source_issue,
                auth_state,
                display_name,
                enable_hint,
                enable_command,
                windows,
            ) = if let Some((auth, auth_msg)) = auth_info {
                windows.clear();
                let hint = match auth {
                    noyce_core::quota::ProviderAuthState::Expired => {
                        "Subscription or sign-in expired.".to_owned()
                    }
                    noyce_core::quota::ProviderAuthState::AuthRequired => {
                        "Sign in required.".to_owned()
                    }
                };
                let issue_msg = if auth_msg.is_empty() {
                    crate::vendor_limits::issue(&slug)
                } else {
                    Some(auth_msg)
                };
                (
                    None,
                    noyce_core::quota::QuotaState::Expired,
                    issue_msg,
                    Some(auth),
                    provider_display_name(&slug),
                    Some(hint),
                    None,
                    windows,
                )
            } else {
                let (display_name, enable_hint, enable_command) = if windows.is_empty() {
                    let (name, hint, command) =
                        provider_empty_state(&slug, claude_api, claude_statusline, antigravity_api);
                    (name, Some(hint), command)
                } else {
                    (provider_display_name(&slug), None, None)
                };
                (
                    headline_window(&windows),
                    provider_state(&windows),
                    crate::vendor_limits::issue(&slug),
                    None,
                    display_name,
                    enable_hint,
                    enable_command,
                    windows,
                )
            };
            ProviderOverview {
                headline_window,
                plan: windows.iter().find_map(|w| w.snapshot.plan.clone()),
                state,
                updated_at: windows.iter().map(|w| w.snapshot.observed_at).max(),
                cost: costs.remove(&slug),
                source_issue,
                auth_state,
                enabled: true,
                wsl_sources: wsl_sources(&slug),
                provider: slug,
                display_name,
                windows,
                source_label: source_label.to_owned(),
                enable_hint,
                enable_command,
                account,
                origins,
            }
        })
        .collect()
}

fn is_multi_pool(windows: &[QuotaPoolView]) -> bool {
    let mut distinct = std::collections::HashSet::new();
    for w in windows {
        distinct.insert(w.pool.as_deref().unwrap_or(&w.snapshot.limit_id));
        if distinct.len() > 1 {
            return true;
        }
    }
    false
}

/// Provider card state: for multi-pool providers, `Exhausted` only when all pools are exhausted
/// and `Low` when at least one pool is exhausted while another still has capacity; otherwise
/// highest window severity.
pub(super) fn provider_state(windows: &[QuotaPoolView]) -> noyce_core::quota::QuotaState {
    use noyce_core::quota::QuotaState;
    if windows.is_empty() {
        return QuotaState::Unknown;
    }
    if is_multi_pool(windows) {
        if windows.iter().all(|w| w.state == QuotaState::Exhausted) {
            return QuotaState::Exhausted;
        }
        let some_exhausted = windows.iter().any(|w| w.state == QuotaState::Exhausted);
        let some_available = windows
            .iter()
            .any(|w| matches!(w.state, QuotaState::Ok | QuotaState::Low));
        if some_exhausted && some_available {
            return QuotaState::Low;
        }
    }
    windows
        .iter()
        .map(|w| w.state)
        .max_by_key(|state| state.severity())
        .unwrap_or(QuotaState::Unknown)
}

/// Index of the window with the highest severity, preferring non-exhausted windows on multi-pool
/// providers when capacity remains and windows that have a current reading. Within a severity the
/// window with the least left leads (a full session must not hide a half-used week), and an exact
/// tie goes to the shorter window.
pub(super) fn headline_window(windows: &[QuotaPoolView]) -> Option<usize> {
    use noyce_core::quota::QuotaState;
    let skip_exhausted = is_multi_pool(windows)
        && windows
            .iter()
            .any(|w| matches!(w.state, QuotaState::Ok | QuotaState::Low));
    // A window whose reset passed (or that never reported) has no number to show; prefer one
    // that does, so a healthy account still gets a headline instead of a blank.
    let current = |w: &QuotaPoolView| !w.reset_passed && w.remaining_pct.is_some();
    let any_current = windows.iter().any(current);
    windows
        .iter()
        .enumerate()
        .filter(|(_, w)| !skip_exhausted || w.state != QuotaState::Exhausted)
        .filter(|(_, w)| !any_current || current(w))
        .min_by(|(_, a), (_, b)| {
            b.state.severity().cmp(&a.state.severity()).then_with(|| {
                let left = |w: &QuotaPoolView| w.remaining_pct.unwrap_or(f64::INFINITY);
                // The window closest to running out leads; on a tie the shorter one does.
                left(a).total_cmp(&left(b)).then_with(|| {
                    window_rank(a.snapshot.window).cmp(&window_rank(b.snapshot.window))
                })
            })
        })
        .map(|(index, _)| index)
}

pub(super) fn window_rank(window: noyce_core::QuotaWindow) -> u8 {
    match window {
        noyce_core::QuotaWindow::FiveHour => 0,
        noyce_core::QuotaWindow::Weekly => 1,
        noyce_core::QuotaWindow::Monthly => 2,
    }
}

fn apply_profile_filter(
    overviews: &mut Vec<ProviderOverview>,
    profile: Option<&noyce_core::profiles::Profile>,
    include_disabled: bool,
) {
    if let Some(profile) = profile {
        for card in overviews.iter_mut() {
            card.enabled = profile.agent_config(&card.provider).enabled;
        }
        if !include_disabled {
            overviews.retain(|card| card.enabled);
        }
    }
}

/// Provider usage scoped to `profile_id` (or the active UI profile when `None`).
///
/// # Errors
/// Returns an error if `profile_id` is missing or DB queries fail.
pub(crate) fn provider_usage_overviews_for_profile(
    db: &noyce_store::Database,
    now: chrono::DateTime<chrono::Utc>,
    profile_id: Option<&str>,
    include_disabled: bool,
) -> Result<Vec<ProviderOverview>, String> {
    let effective_pid = crate::profiles::effective_profile_id(db, profile_id)?;
    let profile = db.get_profile(&effective_pid).map_err(|e| e.to_string())?;
    let quota = db
        .get_quota_snapshots_everywhere()
        .map_err(|e| e.to_string())?;
    let today = db
        .usage_report_providers("today", None, None)
        .map_err(|e| e.to_string())?;
    let last_30_days = db
        .usage_report_providers("30d", None, None)
        .map_err(|e| e.to_string())?;
    let mut overviews = provider_overviews(
        super::quota::quota_views_from_db(db, quota, now).map_err(|e| e.to_string())?,
        provider_costs(&today, &last_30_days),
        crate::vendor_limits::enabled("claude"),
        claude_statusline_enabled(),
        crate::vendor_limits::enabled("antigravity"),
    );
    apply_profile_filter(&mut overviews, profile.as_ref(), include_disabled);
    Ok(overviews)
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct ProvidersOverviewQuery {
    #[serde(default)]
    profile_id: Option<String>,
    #[serde(default)]
    include_disabled: Option<bool>,
}

pub(super) async fn providers_overview_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<ProvidersOverviewQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let requested = query
        .profile_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let include_disabled = query.include_disabled.unwrap_or(false);
    // A read connection of its own: the cards never wait behind the shared database lock.
    let spend = |range: &'static str| {
        crate::reads::kept(&state.db, format!("provider spend {range}"), move |db| {
            db.usage_report_providers(range, None, None)
        })
    };
    let (today, last_30_days) = match (spend("today").await, spend("30d").await) {
        (Some(Ok(today)), Some(Ok(last_30_days))) => (today, last_30_days),
        _ => return Err(StatusCode::INTERNAL_SERVER_ERROR),
    };
    let (views, profile, missing_requested) = crate::reads::read(&state.db, move |db| {
        let (profile, missing) = if let Some(pid) = requested.as_deref() {
            match db.get_profile(pid)? {
                Some(p) => (Some(p), false),
                None => (None, true),
            }
        } else {
            let active = db
                .active_profile_id()
                .ok()
                .and_then(|id| db.get_profile(&id).ok().flatten());
            (active, false)
        };
        Ok::<_, noyce_store::Error>((
            super::quota::quota_views_from_db(
                db,
                db.get_quota_snapshots_everywhere()?,
                chrono::Utc::now(),
            )?,
            profile,
            missing,
        ))
    })
    .await
    .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if missing_requested {
        return Err(StatusCode::NOT_FOUND);
    }
    // Account lookup reads files, so keep it off the async worker threads.
    let overviews = tokio::task::spawn_blocking(move || {
        let mut overviews = provider_overviews(
            views,
            provider_costs(&today, &last_30_days),
            crate::vendor_limits::enabled("claude"),
            claude_statusline_enabled(),
            crate::vendor_limits::enabled("antigravity"),
        );
        apply_profile_filter(&mut overviews, profile.as_ref(), include_disabled);
        overviews
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(overviews))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_status_line_whose_noyce_moved_is_not_a_limits_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (home, claude) = (dir.path().join("home"), dir.path().join("claude"));
        std::fs::create_dir_all(&home).expect("home");
        std::fs::create_dir_all(&claude).expect("claude");
        let program = dir.path().join("noyce");
        std::fs::write(&program, "").expect("program");
        let write = |program: &std::path::Path| {
            let command = format!("\"{}\" statusline", program.display());
            std::fs::write(
                claude.join("settings.json"),
                serde_json::json!({"statusLine": {"type": "command", "command": command}})
                    .to_string(),
            )
            .expect("settings");
        };
        assert!(!claude_statusline_enabled_in(&home, &claude));
        write(&program);
        assert!(claude_statusline_enabled_in(&home, &claude));
        // An old reading does not keep a moved status line counted as on.
        std::fs::write(home.join(noyce_ingest::CLAUDE_LIMITS_FILE), "{}").expect("reading");
        write(&dir.path().join("gone").join("noyce"));
        assert!(!claude_statusline_enabled_in(&home, &claude));
    }
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use serde_json::json;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    fn overviews(
        snapshots: Vec<noyce_core::QuotaSnapshot>,
        now: chrono::DateTime<chrono::Utc>,
        claude_api: bool,
        antigravity_api: bool,
    ) -> Vec<super::ProviderOverview> {
        super::provider_overviews_with_resolvers(
            super::quota_views_at(snapshots, now),
            std::collections::HashMap::new(),
            claude_api,
            false,
            antigravity_api,
            &crate::accounts::account_for,
            &|_, _| None,
        )
    }

    #[test]
    fn overview_cards_carry_the_source_issue() {
        let quota: noyce_core::QuotaSnapshot = serde_json::from_value(json!({
            "provider": "overview-issue-test", "limit_id": "claude", "window": "weekly", "used_pct": 2.0,
            "resets_at": null, "plan": null, "basis": "exact", "observed_at": "2026-11-12T03:37:17Z"
        })).expect("quota");
        crate::vendor_limits::record_issue(
            "overview-issue-test",
            Some("Claude sign-in expired".to_owned()),
        );
        let list = overviews(vec![quota], chrono::Utc::now(), true, false);
        crate::vendor_limits::record_issue("overview-issue-test", None);
        let card = list
            .iter()
            .find(|o| o.provider == "overview-issue-test")
            .expect("card");
        assert_eq!(card.source_issue.as_deref(), Some("Claude sign-in expired"));
        let json = serde_json::to_value(card).expect("json");
        assert_eq!(json["source_issue"], "Claude sign-in expired");
        assert!(
            serde_json::to_value(&list[1])
                .expect("json")
                .get("source_issue")
                .is_none()
        );
    }

    #[test]
    fn overview_lists_core_providers_without_data() {
        let list = overviews(Vec::new(), chrono::Utc::now(), false, false);
        let slugs: Vec<_> = list.iter().map(|o| o.provider.as_str()).collect();
        assert_eq!(slugs, ["claude-code", "codex", "antigravity"]);
        assert!(list.iter().all(|o| o.windows.is_empty()));
        assert!(
            list.iter()
                .all(|o| o.state == noyce_core::quota::QuotaState::Unknown)
        );
        assert!(
            list.iter()
                .all(|o| o.cost.is_none() && o.updated_at.is_none())
        );
        assert_eq!(list[0].display_name, "Claude Code");
        assert_eq!(
            list[0].enable_hint.as_deref(),
            Some("Limits are off for Claude Code.")
        );
        assert_eq!(
            list[0].enable_command.as_deref(),
            Some("noyce limits enable claude")
        );
        assert_eq!(list[0].source_label, "Off");
        assert_eq!(list[1].enable_command, None);
        assert_eq!(list[1].source_label, "Local logs");
        assert_eq!(
            list[2].enable_command.as_deref(),
            Some("noyce limits enable antigravity")
        );
    }

    fn origin_pool(origin: &str, used: f64, now: chrono::DateTime<chrono::Utc>) -> QuotaPoolView {
        use noyce_core::{QuotaWindow, TrustLevel};
        let mut snap = pool(
            "codex",
            "codex",
            QuotaWindow::FiveHour,
            used,
            Some(now + chrono::Duration::hours(2)),
            TrustLevel::Exact,
            now,
        );
        snap.origin = origin.to_owned();
        quota_views_at(vec![snap], now).remove(0)
    }

    fn codex_cards(
        views: Vec<QuotaPoolView>,
        resolve: &dyn Fn(&str, &str) -> crate::accounts::Account,
    ) -> Vec<ProviderOverview> {
        provider_overviews_with(
            views,
            std::collections::HashMap::new(),
            false,
            false,
            false,
            resolve,
        )
        .into_iter()
        .filter(|o| o.provider == "codex")
        .collect()
    }

    #[test]
    fn two_accounts_make_two_labelled_cards() {
        let now = chrono::Utc::now();
        let views = vec![
            origin_pool("", 10.0, now),
            origin_pool("wsl:Ubuntu", 60.0, now),
        ];
        let cards = codex_cards(views, &|_, origin| {
            crate::accounts::account_from(
                Some(if origin.is_empty() {
                    "a@x.com"
                } else {
                    "b@x.com"
                }),
                origin,
            )
        });
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].account.as_deref(), Some("a@x.com"));
        assert_eq!(cards[1].account.as_deref(), Some("b@x.com"));
        assert_eq!(cards[1].origins, ["wsl:Ubuntu"]);
        assert_eq!(cards[0].windows.len(), 1);
        assert_eq!(cards[1].windows[0].snapshot.used_pct, 60.0);
    }

    #[test]
    fn two_accounts_with_one_email_are_told_apart_by_place() {
        let now = chrono::Utc::now();
        let views = vec![
            origin_pool("", 10.0, now),
            origin_pool("wsl:Ubuntu", 60.0, now),
        ];
        let cards = codex_cards(views, &|_, origin| crate::accounts::Account {
            key: format!("id-{origin}"),
            label: "a@x.com".into(),
        });
        let labels: Vec<_> = cards.iter().filter_map(|c| c.account.as_deref()).collect();
        assert_eq!(labels, ["a@x.com (This computer)", "a@x.com (WSL: Ubuntu)"]);
    }

    #[test]
    fn same_email_on_both_origins_merges_into_one_unlabelled_card() {
        let now = chrono::Utc::now();
        let older = now - chrono::Duration::minutes(5);
        let views = vec![
            origin_pool("", 10.0, older),
            origin_pool("wsl:Ubuntu", 60.0, now),
        ];
        let cards = codex_cards(views, &|_, origin| {
            crate::accounts::account_from(Some("Same@x.com"), origin)
        });
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].account, None);
        assert_eq!(cards[0].origins, ["", "wsl:Ubuntu"]);
        assert_eq!(cards[0].windows.len(), 1);
        assert_eq!(cards[0].windows[0].snapshot.used_pct, 60.0);
        let json = serde_json::to_value(&cards[0]).expect("json");
        assert!(json.get("account").is_none());
    }

    #[test]
    fn overview_state_is_worst_window() {
        use noyce_core::quota::QuotaState;
        use noyce_core::{QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let reset = Some(now + chrono::Duration::days(3));
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    10.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    90.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(list[1].state, QuotaState::Low);
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    100.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    90.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(list[1].state, QuotaState::Exhausted);
        assert_eq!(list[1].updated_at, Some(now));
    }

    #[test]
    fn a_full_session_does_not_hide_a_half_used_week() {
        use noyce_core::{QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let reset = Some(now + chrono::Duration::days(3));
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    0.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    33.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(list[1].headline_window, Some(1));
    }

    #[test]
    fn headline_skips_a_window_whose_reset_passed() {
        use noyce_core::{QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let reset = Some(now + chrono::Duration::days(3));
        let mut views = super::quota_views_at(
            vec![
                pool(
                    "claude-code",
                    "claude",
                    QuotaWindow::FiveHour,
                    0.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "claude-code",
                    "claude",
                    QuotaWindow::Weekly,
                    8.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
        );
        // The session's reset passed: its old reading is no number to show ("Not reported").
        views[0].reset_passed = true;
        assert_eq!(super::headline_window(&views), Some(1));
        // With nothing current at all, a headline is still chosen rather than none.
        views[1].reset_passed = true;
        assert!(super::headline_window(&views).is_some());
    }

    #[test]
    fn overview_headline_window_is_tightest_by_severity_then_remaining() {
        use noyce_core::{QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let reset = Some(now + chrono::Duration::days(3));
        let at = |list: &[super::ProviderOverview]| list[1].headline_window;
        // No windows: none.
        assert_eq!(
            overviews(Vec::new(), now, false, false)[1].headline_window,
            None
        );
        // Windows sort session, weekly, monthly. Weekly (index 1) is low; the others are ok.
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    10.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    90.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Monthly,
                    20.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(at(&list), Some(1));
        // All healthy: the weekly window has less left, so it leads over a fuller session.
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    30.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    50.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(at(&list), Some(1));
        // Two low windows: the one with less left wins.
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    85.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    95.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(at(&list), Some(1));
        // Exhausted outranks low even when listed later.
        let list = overviews(
            vec![
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::FiveHour,
                    95.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "codex",
                    "codex",
                    QuotaWindow::Weekly,
                    100.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        assert_eq!(at(&list), Some(1));
    }

    #[test]
    fn overview_hint_changes_when_source_enabled() {
        let now = chrono::Utc::now();
        let list = overviews(Vec::new(), now, true, true);
        assert_eq!(
            list[0].enable_hint.as_deref(),
            Some("Waiting for the first Claude reading.")
        );
        assert_eq!(list[0].enable_command, None);
        assert_eq!(list[0].source_label, "Provider API");
        assert_eq!(
            list[2].enable_hint.as_deref(),
            Some("Start an Antigravity agent to read limits.")
        );
        assert_eq!(list[2].enable_command, None);
        assert_eq!(list[2].source_label, "Native limits");
    }

    #[test]
    fn overview_windows_sorted_session_first() {
        use noyce_core::{QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let reset = Some(now + chrono::Duration::days(3));
        let list = overviews(
            vec![
                pool(
                    "claude-code",
                    "claude",
                    QuotaWindow::Monthly,
                    1.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "claude-code",
                    "claude",
                    QuotaWindow::Weekly,
                    1.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "claude-code",
                    "claude",
                    QuotaWindow::FiveHour,
                    1.0,
                    reset,
                    TrustLevel::Exact,
                    now,
                ),
                pool(
                    "zed",
                    "zed",
                    QuotaWindow::Weekly,
                    1.0,
                    reset,
                    TrustLevel::Estimated,
                    now,
                ),
            ],
            now,
            false,
            false,
        );
        let labels: Vec<_> = list[0].windows.iter().map(|w| w.label.as_str()).collect();
        assert_eq!(labels, ["Session", "Weekly", "Monthly"]);
        assert_eq!(list[0].source_label, "Status line");
        // Unlisted providers with readings follow the core three, titled from their slug.
        let slugs: Vec<_> = list.iter().map(|o| o.provider.as_str()).collect();
        assert_eq!(slugs, ["claude-code", "codex", "antigravity", "zed"]);
        assert_eq!(list[3].display_name, "Zed");
        assert_eq!(list[3].source_label, "Local logs");
    }

    #[test]
    fn overview_costs_key_on_agent_slug_not_display_label() {
        // `ProviderReport.provider` is a display label ("Claude Code"); `ModelReport.agent`
        // is the slug that matches `QuotaSnapshot.provider`.
        let db = Database::open_in_memory().expect("in-memory db");
        let mut today = db
            .generate_usage_report_timeline("today", None, None)
            .expect("report");
        let mut month = db
            .generate_usage_report_timeline("30d", None, None)
            .expect("report");
        let model = |agent: &str, cost: f64, unpriced: u64| noyce_store::ModelReport {
            priced_turns: 1,
            unpriced_turns: unpriced,
            model: "m".into(),
            agent: agent.into(),
            input_tokens: 0,
            cache_read_tokens: 0,
            output_tokens: 0,
            cost_usd: cost,
            cache_savings_usd: 0.0,
            turn_count: 1,
        };
        let provider = |label: &str, models| noyce_store::ProviderReport {
            priced_turns: 1,
            unpriced_turns: 0,
            provider: label.into(),
            total_cost_usd: 0.0,
            total_cache_savings_usd: 0.0,
            pct_of_spend: 0.0,
            models,
        };
        today.providers = vec![provider("Claude Code", vec![model("claude-code", 1.5, 0)])];
        month.providers = vec![
            provider("Claude Code", vec![model("claude-code", 12.0, 0)]),
            provider("OpenAI Codex", vec![model("codex", 4.0, 2)]),
            provider("Google Antigravity", vec![model("antigravity", 0.0, 0)]),
        ];
        assert_ne!(month.providers[0].provider, "claude-code");
        let costs = super::provider_costs(&today.providers, &month.providers);
        let claude = costs.get("claude-code").expect("claude cost");
        assert_eq!(claude.today_usd, 1.5);
        assert_eq!(claude.last_30_days_usd, 12.0);
        assert_eq!(claude.basis, noyce_core::TrustLevel::Estimated);
        let codex = costs.get("codex").expect("codex cost");
        assert_eq!(codex.today_usd, 0.0);
        assert_eq!(codex.basis, noyce_core::TrustLevel::Unknown);
        assert!(!costs.contains_key("antigravity"), "no spend means no cost");
        let list = super::provider_overviews_with_resolvers(
            Vec::new(),
            costs,
            false,
            false,
            false,
            &crate::accounts::account_for,
            &|_, _| None,
        );
        assert!(list[0].cost.is_some() && list[1].cost.is_some() && list[2].cost.is_none());
    }

    #[tokio::test]
    async fn providers_overview_requires_authentication() {
        let db = Database::open_in_memory().expect("in-memory db");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "secret-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .uri("/api/v1/providers/overview")
            .header("Host", "127.0.0.1:41738")
            .body(Body::empty())
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[test]
    fn multi_pool_provider_is_low_when_capacity_remains_and_exhausted_only_when_all_out() {
        use noyce_core::{QuotaSnapshot, QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let make_pool = |pool: &str, used_pct: f64| {
            super::super::quota::quota_views_at(
                vec![QuotaSnapshot {
                    provider: "antigravity".into(),
                    limit_id: format!("antigravity:{pool}"),
                    window: QuotaWindow::FiveHour,
                    used_pct,
                    resets_at: Some(now + chrono::Duration::hours(2)),
                    observed_at: now,
                    basis: TrustLevel::Exact,
                    plan: None,
                    origin: String::new(),
                }],
                now,
            )
            .into_iter()
            .next()
            .expect("view")
        };

        let mixed = vec![
            make_pool("Claude Models", 100.0),
            make_pool("Gemini Models", 87.0),
        ];
        let mixed_cards = super::provider_overviews_with_resolvers(
            mixed,
            std::collections::HashMap::new(),
            false,
            false,
            true,
            &crate::accounts::account_for,
            &|_, _| None,
        );
        let ag_mixed = mixed_cards
            .iter()
            .find(|c| c.provider == "antigravity")
            .expect("antigravity");
        assert_eq!(ag_mixed.state, noyce_core::quota::QuotaState::Low);
        assert_eq!(ag_mixed.headline_window, Some(1));

        let all_out = vec![
            make_pool("Claude Models", 100.0),
            make_pool("Gemini Models", 100.0),
        ];
        let all_out_cards = super::provider_overviews_with_resolvers(
            all_out,
            std::collections::HashMap::new(),
            false,
            false,
            true,
            &crate::accounts::account_for,
            &|_, _| None,
        );
        let ag_out = all_out_cards
            .iter()
            .find(|c| c.provider == "antigravity")
            .expect("antigravity");
        assert_eq!(ag_out.state, noyce_core::quota::QuotaState::Exhausted);
    }

    #[test]
    fn claude_statusline_reports_active_source_without_exact_windows() {
        let cards = super::provider_overviews_with_resolvers(
            Vec::new(),
            std::collections::HashMap::new(),
            false,
            true,
            false,
            &crate::accounts::account_for,
            &|_, _| None,
        );
        let claude = cards
            .iter()
            .find(|c| c.provider == "claude-code")
            .expect("claude-code");
        assert_eq!(claude.source_label, "Status line");
        assert_eq!(
            claude.enable_hint.as_deref(),
            Some("Waiting for the first Claude reading.")
        );
        assert!(claude.enable_command.is_none());
    }

    #[test]
    fn expired_auth_state_clears_stale_windows_and_surfaces_expired() {
        use noyce_core::{QuotaSnapshot, QuotaWindow, TrustLevel};
        let now = chrono::Utc::now();
        let snap = QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "claude".into(),
            window: QuotaWindow::Weekly,
            used_pct: 71.0,
            resets_at: Some(now + chrono::Duration::days(2)),
            observed_at: now,
            basis: TrustLevel::Api,
            plan: None,
            origin: String::new(),
        };
        let cards = super::provider_overviews_with_resolvers(
            super::quota_views_at(vec![snap], now),
            std::collections::HashMap::new(),
            true,
            false,
            false,
            &crate::accounts::account_for,
            &|slug, _| {
                (slug == "claude-code").then(|| {
                    (
                        noyce_core::quota::ProviderAuthState::Expired,
                        "Claude subscription or sign-in expired.".to_owned(),
                    )
                })
            },
        );

        let claude = cards
            .iter()
            .find(|c| c.provider == "claude-code")
            .expect("claude-code");
        assert!(
            claude.windows.is_empty(),
            "stale windows must be cleared when expired"
        );
        assert_eq!(claude.headline_window, None);
        assert_eq!(claude.state, noyce_core::quota::QuotaState::Expired);
        assert_eq!(
            claude.auth_state,
            Some(noyce_core::quota::ProviderAuthState::Expired)
        );
        assert_eq!(
            claude.source_issue.as_deref(),
            Some("Claude subscription or sign-in expired.")
        );
    }

    #[tokio::test]
    async fn providers_overview_filters_disabled_agents_by_profile() {
        let db = Database::open_in_memory().expect("db");
        let mut agents = std::collections::BTreeMap::new();
        agents.insert(
            "codex".to_owned(),
            noyce_core::profiles::AgentAccountConfig {
                enabled: false,
                account_mode: noyce_core::profiles::AccountMode::Shared,
                default_model: None,
            },
        );
        db.save_profile(&noyce_core::profiles::Profile {
            id: "work".into(),
            name: "Work".into(),
            color: "#10b981".into(),
            is_default: false,
            repo_rules: Vec::new(),
            folder_rules: Vec::new(),
            agents,
            browser_partition: noyce_core::profiles::browser_partition_for("work"),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: String::new(),
            updated_at: String::new(),
        })
        .expect("save work");

        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "tok".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/providers/overview?profile_id=work")
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer tok")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("body");
        let cards: Vec<serde_json::Value> = serde_json::from_slice(&bytes).expect("json");
        assert!(
            cards.iter().all(|c| c["provider"] != "codex"),
            "disabled agent must be hidden by default"
        );

        let res_all = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/providers/overview?profile_id=work&include_disabled=true")
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer tok")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("res_all");
        assert_eq!(res_all.status(), StatusCode::OK);
        let bytes_all = axum::body::to_bytes(res_all.into_body(), usize::MAX)
            .await
            .expect("body_all");
        let all_cards: Vec<serde_json::Value> = serde_json::from_slice(&bytes_all).expect("json");
        let codex = all_cards
            .iter()
            .find(|c| c["provider"] == "codex")
            .expect("codex present when include_disabled=true");
        assert_eq!(codex["enabled"], false);

        let missing = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/providers/overview?profile_id=nonexistent")
                    .header("Host", "127.0.0.1:41738")
                    .header("Authorization", "Bearer tok")
                    .body(Body::empty())
                    .expect("req"),
            )
            .await
            .expect("missing");
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
    }
}
