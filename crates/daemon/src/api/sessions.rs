//! Session launch, focus, prompt, PTY stream, listing and live snapshot handlers.

use super::*;

/// The part of the app state a launch needs.
struct LaunchDb {
    db: std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
}

/// Query parameters for listing sessions with pagination & filters.
#[derive(Debug, Deserialize, Default)]
pub struct SessionQueryParams {
    /// Exact local project ID; filtering precedes pagination.
    pub project: Option<String>,
    /// 1-indexed page number.
    pub page: Option<usize>,
    /// Limit per page (default 10).
    pub limit: Option<usize>,
    /// Agent slug filter (e.g. `antigravity`, `codex`, `claude-code`, or `all`).
    pub agent: Option<String>,
    /// Status filter (`active`, `idle`, or `all`).
    pub status: Option<String>,
    /// Conversation metadata search, applied before pagination.
    pub search: Option<String>,
    /// Managed Noyce conversations or imported view-only sessions.
    pub source: Option<String>,
    /// Include child agent conversations (off by default).
    pub include_subagents: Option<bool>,
    /// On page 1, also list the chats started in Noyce that are older than the page.
    pub own: Option<bool>,
}

pub(super) async fn focus_session_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let target = state
        .db
        .lock()
        .await
        .get_session_focus_target(&id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let Some(target) = target else {
        return Err(StatusCode::NOT_FOUND);
    };
    let repo_path = target.repo_root.clone();
    let (focused, destination) = tokio::task::spawn_blocking(move || {
        if target.pid.is_some_and(noyce_platform::bring_to_front) {
            return (true, "process");
        }
        if noyce_platform::focus_agent_application(&target.agent, &target.surface) {
            return (true, "application");
        }
        (false, "unavailable")
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(
        json!({ "ok": focused, "focused": focused, "target": destination, "exact_session": false, "repo_path": if focused { None } else { repo_path },
            "message": if focused { "Opened the agent window. Select the session in the app if needed." } else { "The session window could not be opened. Open the agent app to continue." }
        }),
    ))
}

/// Request payload to launch an agent in a workspace.
#[derive(Debug, Deserialize)]
pub struct LaunchSessionRequest {
    /// Agent identifier (e.g. `claude`, `codex`, `antigravity`).
    pub agent: String,
    /// Absolute path to the repository directory.
    pub repo_path: String,
    /// Optional model identifier.
    pub model: Option<String>,
    /// The model's advertised native thinking effort.
    pub effort: Option<String>,
    /// Run the agent in its own git worktree on a new branch (ADR 0051).
    #[serde(default)]
    pub worktree: bool,
    /// Optional branch name for the worktree; defaults to `noyce/<session id>`.
    #[serde(default)]
    pub worktree_branch: Option<String>,
    /// Optional provider account profile identifier.
    #[serde(default)]
    pub profile_id: Option<String>,
    /// A worktree a repository preparation already made for this chat (`repo_prep`): the chat
    /// takes its session id, and no other worktree is made. Never read from a request body.
    #[serde(skip)]
    pub(crate) prepared: Option<crate::worktree_session::WorktreeRecord>,
    /// `prepared` holds work already: it stays when the agent cannot be started.
    #[serde(skip)]
    pub(crate) keep_tree: bool,
}

pub(super) async fn launch_session_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(asked): Json<LaunchBody>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let words = format!("{:?}", asked.launch);
    let work = launch_with_db(state.db.clone(), asked.launch);
    match asked.once.as_deref().and_then(valid_message_id) {
        Some(id) => crate::receipts::http(&state.db, "", id, &words, work).await,
        None => work.await,
    }
}

/// A launch from the console: `once` is an id it made for this one chat, so a launch asked for
/// again after a lost answer gets the chat that was started.
#[derive(Debug, Deserialize)]
pub struct LaunchBody {
    #[serde(default)]
    once: Option<String>,
    #[serde(flatten)]
    launch: LaunchSessionRequest,
}

/// The launch itself, needing only the database, so a prepared repository starts its chat the
/// same way the New chat box does.
pub(crate) async fn launch_with_db(
    db: std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    mut payload: LaunchSessionRequest,
) -> Result<axum::response::Response, StatusCode> {
    let state = LaunchDb { db };
    // A preset from the agent picker with a command of its own starts like a saved profile.
    if let Some(profile) = payload
        .agent
        .strip_prefix("generic-cli:")
        .filter(|id| super::generic_cli::is_preset(id))
    {
        payload.profile_id = Some(profile.to_owned());
        payload.agent = "generic-cli".to_owned();
    }
    if matches!(payload.agent.as_str(), "generic-cli" | "generic-cli-resume") {
        return super::generic_cli::launch_with_db(state.db, payload).await;
    }
    payload.model = match crate::model_catalog::launch_model(
        &payload.agent,
        payload.model.as_deref(),
        &payload.repo_path,
    )
    .await
    {
        Ok(model) => model,
        Err(message) => {
            return Ok((StatusCode::BAD_REQUEST, Json(json!({"message": message}))).into_response());
        }
    };
    if let Some(effort) = &payload.effort
        && !crate::api::allows_effort(
            &payload.agent,
            payload.model.as_deref(),
            Some(&payload.repo_path),
            effort,
        )
        .await
    {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"message": noyce_core::effort::unsupported_message(
                &payload.agent,
                effort,
                noyce_core::effort::EffortPlace::Chat,
            )})),
        )
            .into_response());
    }
    let session_id = payload.prepared.as_ref().map_or_else(
        || format!("{}-{}", payload.agent, crate::unique_id::unique_nanos()),
        |record| record.session_id.clone(),
    );
    let repo = std::path::Path::new(&payload.repo_path);
    let wants_worktree = payload.worktree && payload.prepared.is_none();
    let starting = match crate::wsl_launch::preflight(&payload.agent, repo, wants_worktree).await {
        Ok(starting) => starting,
        Err(crate::wsl_launch::Refusal::BadFolder) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "ok": false,
                    "message": "That folder could not be opened. Check the path and that the drive or distro is available.",
                })),
            )
                .into_response());
        }
        Err(
            crate::wsl_launch::Refusal::Missing(message)
            | crate::wsl_launch::Refusal::Worktree(message),
        ) => {
            return Ok((
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({"ok":false,"message":message})),
            )
                .into_response());
        }
    };
    let prepared = payload.prepared.take();
    let isolated = match match prepared {
        Some(record) => Ok(Some(record)),
        None => {
            crate::worktree_api::prepare_launch(
                repo,
                &session_id,
                payload.worktree,
                payload.worktree_branch.as_deref(),
            )
            .await
        }
    } {
        Ok(record) => record,
        Err(error) => {
            return Ok((
                error.status(),
                Json(json!({"ok":false,"message":error.to_string()})),
            )
                .into_response());
        }
    };
    let cwd = isolated
        .as_ref()
        .map_or_else(|| repo.to_path_buf(), |record| record.cwd.clone().into());
    let (bound_profile_id, env_overrides) = {
        let guard = state.db.lock().await;
        match crate::profiles::resolve_profile_env(
            &guard,
            &payload.agent,
            &cwd,
            payload.profile_id.as_deref(),
        ) {
            Ok(resolved) => resolved,
            Err(message) => {
                if let Some(isolated) = &isolated {
                    crate::worktree_api::abort_launch(isolated).await;
                }
                return Ok((
                    StatusCode::UNPROCESSABLE_ENTITY,
                    Json(json!({"ok": false, "message": message})),
                )
                    .into_response());
            }
        }
    };
    match noyce_pty::launch_session_with_env(
        &session_id,
        &payload.agent,
        &cwd,
        payload.model.as_deref(),
        payload.effort.as_deref(),
        &env_overrides,
    )
    .await
    {
        Ok(record) => {
            let db = state.db.lock().await;
            db.save_conversation_launch(
                &record.session_id,
                &record.agent,
                &record.repo_path,
                record.model.as_deref(),
            )
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if let (Some(model), Some(effort)) =
                (payload.model.as_deref(), payload.effort.as_deref())
            {
                db.save_chat_effort(&record.session_id, &record.agent, model, effort)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            }
            if let Some(pid) = bound_profile_id.as_deref() {
                db.save_conversation_profile(&record.session_id, pid)
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            }
            let mut body =
                serde_json::to_value(&record).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            if let (Some(isolated), Some(fields)) = (&isolated, body.as_object_mut())
                && let Value::Object(extra) = crate::worktree_api::fields(isolated)
            {
                fields.extend(extra);
            }
            crate::wsl_launch::annotate(&mut body, repo, starting);
            Ok(Json(body).into_response())
        }
        Err(error) => {
            if let Some(isolated) = &isolated {
                crate::worktree_api::abort_launch(isolated).await;
            }
            // An agent Noyce does not support, or a folder it cannot use, is the caller's
            // request being wrong, and the person is told which it is.
            let (status, message) = match error {
                noyce_pty::Error::UnsupportedAgent(name) => (
                    StatusCode::BAD_REQUEST,
                    format!(
                        "Noyce 1.0 runs Claude Code, Codex and Antigravity. It cannot launch {name}."
                    ),
                ),
                noyce_pty::Error::SessionNotFound(_) => (
                    StatusCode::BAD_REQUEST,
                    "That folder cannot be used for a session. Choose another one.".to_owned(),
                ),
                noyce_pty::Error::NotInstalled(message) => {
                    (StatusCode::UNPROCESSABLE_ENTITY, message)
                }
                other => (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("The agent could not be started: {other}"),
                ),
            };
            Ok((status, Json(json!({"ok": false, "message": message}))).into_response())
        }
    }
}

/// Registered WSL distros for the "Run in" picker (ADR 0060). Registry only plus the
/// running list; never starts a distro. Empty off Windows or without WSL.
pub(crate) async fn list_wsl_distros() -> Result<Vec<Value>, StatusCode> {
    tokio::task::spawn_blocking(|| {
        let running = noyce_platform::wsl::running_distros();
        noyce_platform::wsl::registered_distros()
            .into_iter()
            .map(|name| {
                let up = running.iter().any(|r| r.eq_ignore_ascii_case(&name));
                // Only a running distro is read; a stopped one stays "unknown".
                let states = if up {
                    noyce_platform::wsl::claude_hook_states(&name)
                } else {
                    Vec::new()
                };
                let hook = if states.is_empty() {
                    "unknown"
                } else if states.iter().all(|(_, hooked)| *hooked) {
                    "integrated"
                } else {
                    "missing"
                };
                json!({"name": name, "label": noyce_core::wsl::distro_label(&name), "running": up, "claude_hook": hook})
            })
            .collect::<Vec<Value>>()
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

/// Registered WSL distros for the "Run in" picker (ADR 0060). Registry only plus the
/// running list; never starts a distro. Empty off Windows or without WSL.
pub(super) async fn wsl_distros_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let distros = list_wsl_distros().await?;
    Ok(Json(json!({ "distros": distros })))
}

/// Body of `POST /api/v1/wsl/integrate`.
#[derive(Debug, Deserialize)]
pub struct WslIntegrateRequest {
    /// Registered distro name.
    pub distro: String,
}

/// "Integrate in WSL": runs `noyce integrate claude` (which backs up first) for every
/// `~/.claude` of a running distro that lacks the hook, writing the interop path of this
/// binary. Never boots a distro; sessions keep working without the hook (fail open).
pub(super) async fn wsl_integrate_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(payload): Json<WslIntegrateRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let distro = payload.distro;
    let result = tokio::task::spawn_blocking(move || {
        // The tag becomes a file name and a status-line argument; refuse a name that cannot be kept
        // apart rather than let this distro's limits land on the host's card.
        if !noyce_core::wsl::valid_origin(&format!("wsl:{distro}")) {
            return Err(format!("Noyce cannot keep Claude limits apart for \"{distro}\": a WSL distro name may use only letters, digits, dot, dash and underscore, up to 64 characters. Rename it with `wsl --export` and `wsl --import`, then set it up again."));
        }
        let exe = noyce_platform::executables::own_program().map_err(|error| error.to_string())?;
        let interop = noyce_platform::wsl::windows_to_wsl_path(&exe.to_string_lossy())
            .ok_or_else(|| "Noyce is not on a drive WSL can reach".to_owned())?;
        let states = noyce_platform::wsl::claude_hook_states(&distro);
        if states.is_empty() {
            return Err(format!("{distro} is not running or has no Claude settings yet. Start Claude there once, then retry."));
        }
        let mut done = 0;
        // Re-running is safe and upgrades older hooks to tag readings with this distro.
        for (dir, _) in states {
            let mut command = std::process::Command::new(&exe);
            command
                .args(["integrate", "claude"])
                .env("CLAUDE_CONFIG_DIR", &dir)
                .env("NOYCE_HOOK_EXE", &interop)
                .env("NOYCE_STATUS_ORIGIN", format!("wsl:{distro}"))
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                command.creation_flags(0x0800_0000);
            }
            let output = command
                .output()
                .map_err(|_| format!("Noyce could not start its setup for {distro}. Restart Noyce, then try again."))?;
            if !output.status.success() {
                let why = String::from_utf8_lossy(&output.stderr);
                let why = why.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("").trim().trim_start_matches("Error: ");
                return Err(if why.is_empty() {
                    format!("Setup failed in {distro}. Run `{interop} integrate claude` there to see why.")
                } else {
                    format!("Setup failed in {distro}: {why}")
                });
            }
            // Hooks are in, but a status line of the person's own was kept, so limits cannot be read.
            if String::from_utf8_lossy(&output.stdout).contains("Limits status line skipped") {
                return Err(format!("Hooks are set up in {distro}, but Claude Code there already uses its own status line, so Noyce cannot read its limits. Remove \"statusLine\" from {} in {distro}, then set it up again.", dir.join("settings.json").display()));
            }
            done += 1;
        }
        Ok(format!("Set up in {distro} ({done} profile(s)). Its Claude limits appear in Limits after Claude Code there next updates its status line."))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(match result {
        Ok(message) => Json(json!({"ok": true, "message": message})),
        Err(message) => Json(json!({"ok": false, "message": message})),
    })
}

static WORKSPACE_TERMINAL_LAUNCH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The id prefix shared by every workspace shell of one chat and folder.
async fn workspace_terminal_base(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
) -> Result<(String, String), (StatusCode, String)> {
    let repo = crate::workspace_files::session_workspace(db, id)
        .await
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|message| (StatusCode::BAD_REQUEST, message.to_owned()))?;
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(format!("{id}:{repo}").as_bytes());
    let hash = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok((format!("workspace-terminal-{hash}"), repo))
}

/// The running workspace shells of a chat, oldest first.
pub(crate) async fn list_workspace_terminals(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
) -> Result<Vec<noyce_pty::SessionRecord>, (StatusCode, String)> {
    let (base, _) = workspace_terminal_base(db, id).await?;
    let mut shells: Vec<_> = noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|record| {
            record.session_id == base || record.session_id.starts_with(&format!("{base}-"))
        })
        .collect();
    shells.sort_by(|a, b| a.started_at.cmp(&b.started_at));
    Ok(shells)
}

/// Finds the chat's first workspace shell, or starts one; with `fresh`, always starts another.
/// The desktop and Remote (`workspace_terminal`) share these shells.
pub(crate) async fn ensure_workspace_terminal(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
    fresh: bool,
    shell: Option<&str>,
) -> Result<noyce_pty::SessionRecord, (StatusCode, String)> {
    let _launch = WORKSPACE_TERMINAL_LAUNCH.lock().await;
    let (base, repo) = workspace_terminal_base(db, id).await?;
    let running = list_workspace_terminals(db, id).await?;
    // The shell asked for, else the project's saved default while it is still installed.
    let shell = match shell {
        Some(shell) => Some(shell.to_owned()),
        None => {
            let saved = db.lock().await.terminal_shell_default(&repo).ok().flatten();
            let folder = std::path::PathBuf::from(&repo);
            match saved {
                Some(saved) => tokio::task::spawn_blocking(move || {
                    noyce_platform::shells::terminal_shells(&folder)
                        .into_iter()
                        .any(|installed| installed.id == saved)
                        .then_some(saved)
                })
                .await
                .ok()
                .flatten(),
                None => None,
            }
        }
    };
    let env: Vec<(String, String)> = shell
        .map(|shell| (noyce_pty::TERMINAL_SHELL_ENV.to_owned(), shell))
        .into_iter()
        .collect();
    let launch = |session: String| {
        let repo = repo.clone();
        let env = env.clone();
        async move {
            noyce_pty::launch_session_with_env(
                &session,
                "terminal",
                std::path::Path::new(&repo),
                None,
                None,
                &env,
            )
            .await
            .map_err(|err| (StatusCode::BAD_GATEWAY, err.to_string()))
        }
    };
    if !fresh {
        if let Some(first) = running.into_iter().next() {
            return Ok(first);
        }
        return launch(base).await;
    }
    if running.len() >= 8 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Close a terminal first; a chat can have 8.".into(),
        ));
    }
    let taken: Vec<String> = running.into_iter().map(|r| r.session_id).collect();
    let next = std::iter::once(base.clone())
        .chain((2..=9).map(|n| format!("{base}-{n}")))
        .find(|candidate| !taken.contains(candidate))
        .unwrap_or_else(|| format!("{base}-9"));
    launch(next).await
}

/// The shells a chat's workspace terminal can start, the project's default, and whether that
/// default was chosen by the user.
pub(crate) async fn terminal_shell_choices(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
) -> Result<serde_json::Value, (StatusCode, String)> {
    let (_, repo) = workspace_terminal_base(db, id).await?;
    let saved = db.lock().await.terminal_shell_default(&repo).ok().flatten();
    let folder = std::path::PathBuf::from(&repo);
    let shells =
        tokio::task::spawn_blocking(move || noyce_platform::shells::terminal_shells(&folder))
            .await
            .unwrap_or_default();
    let chosen = saved.filter(|saved| shells.iter().any(|shell| &shell.id == saved));
    let default = chosen
        .clone()
        .or_else(|| shells.first().map(|shell| shell.id.clone()));
    Ok(json!({
        "shells": shells.iter().map(|shell| json!({"id": shell.id, "label": shell.label})).collect::<Vec<_>>(),
        "default": default,
        "chosen": chosen.is_some(),
    }))
}

/// Saves the shell new workspace terminals of the chat's project start. Running shells stay.
pub(crate) async fn set_terminal_shell_default(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
    shell: &str,
) -> Result<(), (StatusCode, String)> {
    let (_, repo) = workspace_terminal_base(db, id).await?;
    let folder = std::path::PathBuf::from(&repo);
    let wanted = shell.to_owned();
    let installed = tokio::task::spawn_blocking(move || {
        noyce_platform::shells::terminal_shells(&folder)
            .iter()
            .any(|shell| shell.id == wanted)
    })
    .await
    .unwrap_or(false);
    if !installed {
        return Err((
            StatusCode::BAD_REQUEST,
            noyce_platform::shells::missing_message(shell),
        ));
    }
    db.lock()
        .await
        .set_terminal_shell_default(&repo, Some(shell))
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Noyce could not save the default shell. Try again.".to_owned(),
            )
        })
}

pub(super) async fn workspace_terminal_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    validate_auth(&headers, &state.bearer_token).map_err(|status| {
        (
            status,
            Json(json!({"ok": false, "message": "Unauthorized."})),
        )
    })?;
    ensure_workspace_terminal(&state.db, &id, false, None)
        .await
        .map(Json)
        .map_err(|(status, message)| (status, Json(json!({"ok": false, "message": message}))))
}

#[derive(Debug, Default, Deserialize)]
pub(super) struct DeleteConversationQuery {
    #[serde(default)]
    delete_everywhere: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct DeleteConversationBody {
    #[serde(default)]
    delete_everywhere: bool,
}

fn truthy_flag(raw: Option<&str>) -> bool {
    matches!(
        raw.map(str::trim).map(str::to_ascii_lowercase).as_deref(),
        Some("1" | "true" | "yes")
    )
}

/// `DELETE /api/v1/sessions/{id}`: removes a conversation from Noyce (see
/// [`delete_conversation`]). Deleting a chat that is already gone succeeds, so a second press
/// or a second device never shows an error for work already done.
pub(super) async fn delete_conversation_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<DeleteConversationQuery>,
    State(state): State<AppState>,
    body: axum::body::Bytes,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let body_everywhere = (!body.is_empty())
        .then(|| serde_json::from_slice::<DeleteConversationBody>(&body).ok())
        .flatten()
        .is_some_and(|parsed| parsed.delete_everywhere);
    let delete_everywhere = body_everywhere || truthy_flag(query.delete_everywhere.as_deref());
    // One hold across stop and delete, so no prompt delivery or restart can start the agent
    // again in between.
    let _control = crate::CONVERSATION_CONTROL.lock().await;
    Ok(
        match delete_conversation_with_options(&state.db, &id, delete_everywhere).await {
            Ok(()) => Json(json!({
                "ok": true,
                "session_id": id,
                "delete_everywhere": delete_everywhere
            }))
            .into_response(),
            Err(_) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "ok": false, "message": DELETE_FAILED })),
            )
                .into_response(),
        },
    )
}

/// What a person sees when a chat could not be deleted; nothing was removed in that case.
pub(crate) const DELETE_FAILED: &str = "Noyce could not delete this chat because it could not update its records. The chat is unchanged. Try again; if it keeps happening, restart Noyce.";

/// Removes a conversation from Noyce, from the desktop or a paired device alike. Stops the
/// agent Noyce hosts for it and its workspace shells, erases Noyce's own stored copy of the
/// chat and its schedules, and hides the row for good, so the next history scan or a restart
/// never brings it back. The agent's own history files, the repository and any worktree are
/// left untouched. The caller holds [`crate::CONVERSATION_CONTROL`].
///
fn transcript_paths_for_delete(
    db: &noyce_store::Database,
    id: &str,
    native: &str,
) -> Vec<std::path::PathBuf> {
    let mut raw_ids = std::collections::BTreeSet::new();
    for sid in [id, native] {
        let raw = sid.split_once(':').map_or(sid, |(_, rest)| rest);
        if !raw.is_empty() {
            raw_ids.insert(raw.to_owned());
        }
    }
    let mut paths = std::collections::BTreeSet::new();
    for raw in raw_ids {
        if let Ok(found) = db.source_files_naming(&raw, 16) {
            for p in found {
                paths.insert(std::path::PathBuf::from(p));
            }
        }
    }
    paths.into_iter().collect()
}

/// Removes a conversation from Noyce, and when `delete_everywhere` is true, also deletes the
/// agent's local transcript files on disk (best-effort, fail-open if already gone).
pub(crate) async fn delete_conversation_with_options(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
    delete_everywhere: bool,
) -> Result<(), noyce_store::Error> {
    stop_conversation_hosts(db, id).await;
    let hosted = noyce_pty::list_active_sessions();
    let native = {
        let db = db.lock().await;
        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        crate::remote::active_conversation_id(&db, id, &sessions, &hosted)?
    };
    let shell_prefixes = [
        format!("workspace-terminal-{id}"),
        format!("workspace-terminal-{native}"),
    ];
    for record in &hosted {
        if shell_prefixes.iter().any(|prefix| {
            record.session_id == *prefix
                || record
                    .session_id
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with('-'))
        }) {
            let _ = noyce_pty::stop_session(&record.session_id).await;
        }
    }
    let (attachment_ids, transcript_paths) = {
        let db = db.lock().await;
        let transcripts = if delete_everywhere {
            transcript_paths_for_delete(&db, id, &native)
        } else {
            Vec::new()
        };
        let ids = crate::attachments::chat_attachment_ids(&db, id, &native);
        db.hide_conversation(id)
            .and_then(|()| db.hide_conversation(&native))
            .and_then(|()| db.delete_session_chat_with_host(&native, id))?;
        crate::hibernation::forget_hibernated(&db, &[id, &native]);
        crate::jira::forget_session_link(&db, id);
        crate::jira::forget_session_link(&db, &native);
        (ids, transcripts)
    };
    crate::attachments::remove_chat_attachments_everywhere(attachment_ids).await;
    for path in transcript_paths {
        if tokio::fs::symlink_metadata(&path)
            .await
            .is_ok_and(|meta| meta.is_file())
        {
            let _ = tokio::fs::remove_file(&path).await;
        }
    }
    Ok(())
}

/// How long Stop waits for a prompt delivery or restart already under way for any chat. Kept
/// under the desktop app's five-second request timeout so the answer always arrives.
const STOP_WAIT: std::time::Duration = std::time::Duration::from_secs(4);

pub(super) async fn stop_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(stop_conversation(&state, &id, STOP_WAIT).await)
}

/// Stops the chat's agent once no prompt delivery, restart, switch or interrupt is in progress
/// (they all hold the chat's [`crate::CONVERSATION_CONTROL`]), so a message being sent reaches the agent
/// before it stops and nothing restarts the agent mid-stop.
async fn stop_conversation(
    state: &AppState,
    id: &str,
    wait: std::time::Duration,
) -> axum::response::Response {
    let control = crate::CONVERSATION_CONTROL.for_conversation(&state.db, id);
    stop_serialized(control, id, wait, || async {
        if stop_conversation_locked(state, id).await {
            return StopOutcome::Stopped;
        }
        let db = state.db.lock().await;
        let known = db.session_exists(id).unwrap_or(false)
            || matches!(db.conversation_target(id), Ok(Some(_)));
        if known {
            StopOutcome::AlreadyStopped
        } else {
            StopOutcome::Unknown
        }
    })
    .await
}

/// What Stop found: an agent it stopped, a known chat whose agent had already stopped (a second
/// press, or a chat that ended on its own), or a chat Noyce does not know.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum StopOutcome {
    Stopped,
    AlreadyStopped,
    Unknown,
}

/// Runs `stop` under the chat's hold (`control` acquires it), waiting at most `wait` for work
/// already under way. The hold is kept for whole starts and switches, so when the wait runs out Stop
/// goes ahead anyway: a start that hangs must never make the agent unstoppable. Only when
/// nothing could be stopped while still busy does it ask the user to try again. Stopping a chat
/// whose agent already stopped succeeds, so a second press is harmless.
async fn stop_serialized<C, G, F, Fut>(
    control: C,
    id: &str,
    wait: std::time::Duration,
    stop: F,
) -> axum::response::Response
where
    C: std::future::Future<Output = G>,
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = StopOutcome>,
{
    let held = tokio::time::timeout(wait, control).await.ok();
    let busy = held.is_none();
    let outcome = stop().await;
    drop(held);
    if outcome == StopOutcome::Stopped {
        Json(json!({ "ok": true, "session_id": id })).into_response()
    } else if outcome == StopOutcome::AlreadyStopped && !busy {
        Json(json!({ "ok": true, "session_id": id, "already_stopped": true })).into_response()
    } else if busy {
        (
            StatusCode::CONFLICT,
            Json(json!({
                "ok": false,
                "status": "busy",
                "message": "The agent was not stopped because Noyce is still sending it a message or starting it. Wait a few seconds, then press Stop again.",
            })),
        )
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

/// Stops every host of the chat; the caller normally holds [`crate::CONVERSATION_CONTROL`]. Returns
/// whether any host was stopped (a host that had already exited counts as stopped).
async fn stop_conversation_locked(state: &AppState, id: &str) -> bool {
    stop_conversation_hosts(&state.db, id).await
}

/// Stops every host of the chat; the caller holds [`crate::CONVERSATION_CONTROL`].
async fn stop_conversation_hosts(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    id: &str,
) -> bool {
    let id = id.to_owned();
    let target_ids = {
        let db = db.lock().await;
        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let mut ids = Vec::new();
        if let Ok(Some(record)) = crate::remote::conversation_host(&db, &id, &sessions, &hosted) {
            ids.push(record.session_id.clone());
        }
        if let Ok(Some((host, _, _))) = db.conversation_target(&id)
            && !ids.iter().any(|existing| existing == &host)
        {
            ids.push(host);
        }
        if !ids.iter().any(|existing| existing == &id) {
            ids.push(id.clone());
        }
        ids
    };
    let mut stopped_any = false;
    for target in &target_ids {
        // A standing approval grant ends with the session it was given to.
        crate::approvals::global().revoke(target);
        // A chat on an SSH machine ends its agent and tmux session there too, so none is left
        // running with no chat. A host that does not answer keeps it listed under the machine.
        if crate::ssh_remote::find_session(db, target)
            .await
            .is_some_and(|(session, _)| session.state != "ended")
        {
            let _ = crate::ssh_host::end_remote(db, target).await;
        }
        if noyce_pty::stop_session(target).await.is_ok() {
            stopped_any = true;
        }
    }
    stopped_any
}

pub(super) async fn list_hosted_sessions_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    // Listing hosts reads their files, and the rows below read and save bindings: all of it
    // runs on a worker thread, never on the async threads that serve every other request.
    let db = Arc::clone(&state.db);
    tokio::task::spawn_blocking(move || {
        let hosted = noyce_pty::list_active_sessions();
        if hosted.is_empty() {
            // Nothing Noyce hosts: no rows and no bindings, so no reason to wait for the lock.
            return Ok(Json(json!({ "sessions": [] })));
        }
        let fast = crate::reads::read_blocking(&db, |read_db| {
            let sessions =
                crate::remote::binding_sessions(read_db, &[], &hosted).unwrap_or_default();
            if crate::remote::needs_conversation_binding_sync(read_db, &sessions, &hosted) {
                Ok(None)
            } else {
                hosted_session_rows_readonly(read_db, &sessions, &hosted).map(Some)
            }
        })?;
        if let Some(rows) = fast {
            return Ok(Json(rows));
        }
        hosted_session_rows(&db.blocking_lock(), &hosted).map(Json)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
}

/// The `/api/v1/sessions/hosted` rows for `hosted`, saving any binding newly observed.
fn hosted_session_rows(
    db: &noyce_store::Database,
    hosted: &[noyce_pty::SessionRecord],
) -> Result<serde_json::Value, StatusCode> {
    let sessions = crate::remote::binding_sessions(db, &[], hosted).unwrap_or_default();
    crate::remote::sync_conversation_bindings(db, &sessions, hosted)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    hosted_session_rows_readonly(db, &sessions, hosted)
}

fn hosted_session_rows_readonly(
    db: &noyce_store::Database,
    sessions: &[noyce_core::Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<serde_json::Value, StatusCode> {
    let bindings = crate::remote::session_bindings(sessions, hosted);
    let worker_labels = crate::workers::chat_labels(db);
    let by_jake = db.jake_runs().unwrap_or_default();
    let private = db
        .private_chat_ids()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let jake_folder = crate::jake::folder();
    let records: Vec<serde_json::Value> = hosted
        .iter()
        .filter(|record| {
            !private.contains(&record.session_id)
                && std::path::Path::new(&record.repo_path) != jake_folder
        })
        .filter(|record| !crate::ssh_remote::is_machine_terminal(&record.session_id))
        .filter(|record| {
            db.conversation_target(&record.session_id)
                .ok()
                .flatten()
                .is_none_or(|(host, _, _)| host == record.session_id)
        })
        .map(|r| {
            let root = db
                .conversation_id(&r.session_id)
                .unwrap_or_else(|_| r.session_id.clone());
            let saved_native = db
                .conversation_target(&r.session_id)
                .ok()
                .flatten()
                .and_then(|(_, native, _)| native);
            let native = bindings
                .iter()
                .find(|(_, record)| record.session_id == r.session_id)
                .map(|(session, _)| *session)
                .or_else(|| {
                    sessions
                        .iter()
                        .find(|session| Some(session.id.as_str()) == saved_native.as_deref())
                });
            let observed = native.and_then(|session| session.model.as_ref());
            let shown = db
                .shown_model(&root, native.map(|session| session.id.as_str()))
                .ok()
                .flatten();
            let alias_ids = db.conversation_member_ids(&root).unwrap_or_default();
            let worker_label = crate::workers::label_for_conversation(
                &worker_labels,
                &root,
                &r.session_id,
                &alias_ids,
            );
            let title = worker_label
                .map(str::to_owned)
                .or_else(|| crate::conversation_title(db, &root))
                .or_else(|| {
                    native.and_then(|session| {
                        noyce_core::chat_title::clean_title(session.title.as_deref())
                    })
                })
                .unwrap_or_else(|| {
                    std::path::Path::new(&r.repo_path).file_name().map_or_else(
                        || "New conversation".to_owned(),
                        |name| name.to_string_lossy().into_owned(),
                    )
                });
            let mut row = json!({
                "session_id": root,
                "conversation_id": root,
                "alias_ids": alias_ids,
                "agent": r.agent,
                "title": title,
                "is_worker": worker_label.is_some(),
                "by_jake": by_jake.contains(&root) || alias_ids.iter().any(|id| by_jake.contains(id)),
                "worker_label": worker_label,
                "repo_path": r.repo_path,
                "model": shown.as_ref().or(r.model.as_ref()),
                "model_observed": observed.is_some() && shown.as_ref() == observed,
                // The same rule as the listed rows: OpenCode and terminal agents keep theirs.
                "can_switch_model": crate::agent_for_model("@default", Some(r.agent.as_str())).is_some(),
                "started_at": r.started_at,
                "child_pid": r.child_pid,
                // The agent's own chat once it exists, so a list shows one row, not two.
                "native_id": native.map(|session| session.id.clone()),
                // A question in the agent's terminal, so a new chat with no history yet shows
                // as needing you rather than working.
                "waiting": crate::host_watch::waiting(&r.session_id),
            });
            crate::tidy::describe(db, &root, &mut row);
            row
        })
        .collect();
    Ok(json!({ "sessions": records }))
}

/// Request payload to deliver a prompt to an active session.
#[derive(Debug, Deserialize)]
pub struct PromptSessionRequest {
    /// Prompt text to submit.
    pub text: String,
    /// Optional client-generated idempotency key for deduplicated immediate or queued delivery.
    #[serde(default)]
    pub id: Option<String>,
    /// When true, queue the prompt for the next confirmed safe turn boundary if the session is busy or not ready.
    #[serde(default)]
    pub queue_if_busy: Option<bool>,
    /// True when `text` is a `!` shell command typed in the chat box. The daemon asks the agent
    /// to run it under the agent's own sandbox and approvals; it is never sent as raw `!` text.
    #[serde(default)]
    pub shell: Option<bool>,
}

/// Request payload to update a pending queued prompt.
#[derive(Debug, Deserialize)]
pub struct UpdateQueuedPromptRequest {
    /// Updated prompt text.
    pub text: String,
}

pub(crate) fn validate_prompt_text(raw: &str) -> Result<&str, &'static str> {
    let text = raw.trim();
    if text.is_empty() {
        return Err("Message cannot be empty.");
    }
    if text.encode_utf16().count() > 100_000 {
        return Err("Message is too long (max 100,000 characters).");
    }
    if text
        .chars()
        .any(|character| character.is_control() && !matches!(character, '\n' | '\t' | '\r'))
        || text.split('\r').skip(1).any(|line| !line.starts_with('\n'))
    {
        return Err("Message contains unsupported control characters.");
    }
    // Slash commands go through: delivery routes each one by how the chat is hosted
    // (`slash_command_prompt`) and refuses the ones that cannot run there with a way out.
    // Exiting would close the agent Noyce hosts; Stop in the chat ends it cleanly.
    if let Some((name, _)) = noyce_core::slash_commands::parse(text)
        && matches!(name, "exit" | "quit")
    {
        return Err("This would close the agent. Use Stop in the chat to end the session.");
    }
    Ok(text)
}

pub(crate) fn valid_message_id(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    (!trimmed.is_empty()
        && trimmed.len() <= 96
        && trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b':')))
    .then_some(trimmed)
}

pub(super) async fn prompt_session_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
    Json(payload): Json<PromptSessionRequest>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let text = match validate_prompt_text(&payload.text) {
        Ok(text) => text,
        Err(msg) => {
            return Ok((StatusCode::BAD_REQUEST, Json(json!({ "message": msg }))).into_response());
        }
    };
    let Some(raw_id) = payload.id.as_deref() else {
        return deliver_prompt(state, id, payload).await;
    };
    let Some(msg_id) = valid_message_id(raw_id).map(str::to_owned) else {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({ "message": "Invalid prompt delivery id" })),
        )
            .into_response());
    };
    let words = crate::receipts::message_words(text, payload.shell == Some(true));
    let db = Arc::clone(&state.db);
    let work = deliver_prompt(state, id.clone(), payload);
    crate::receipts::http(&db, &id, &msg_id, &words, work).await
}

/// Sends a checked prompt, or queues it.
async fn deliver_prompt(
    state: AppState,
    id: String,
    payload: PromptSessionRequest,
) -> Result<axum::response::Response, StatusCode> {
    let text = payload.text.trim();
    if let Some(msg_id) = payload.id.as_deref().and_then(valid_message_id) {
        let existing = {
            let db = state.db.lock().await;
            db.get_scheduled_message(&id, msg_id)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        };
        if let Some(item) = existing {
            let status = crate::receipts::message_status(&item.status);
            return Ok(Json(json!({
                "type": "prompt_ack",
                "ok": matches!(status, "queued" | "sending" | "sent"),
                "status": status,
                "id": item.id,
                "session_id": id,
                "deduplicated": true,
            }))
            .into_response());
        }
    }

    // Observed external sessions without a managed launch must never silently become managed.
    let (exists, is_managed) = {
        let db = state.db.lock().await;
        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let exists = sessions.iter().any(|s| s.id == id)
            || crate::remote::conversation_host(&db, &id, &sessions, &hosted)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .is_some();
        let managed = db
            .conversation_launch(&id)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .is_some()
            || crate::remote::conversation_host(&db, &id, &sessions, &hosted)
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .is_some();
        (exists, managed)
    };
    if exists && !is_managed {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({
                "status": "observed_read_only",
                "message": "Observed external session is read-only. Use Continue here in Actions to start a managed session."
            })),
        )
            .into_response());
    }

    // A hibernated chat wakes automatically; the fresh-start notice is returned to the caller.
    let woke = match crate::hibernation::wake_for_prompt(&state.db, &id).await {
        Ok(woke) => woke,
        Err((status, message)) => {
            return Ok((status, Json(json!({ "ok": false, "message": message }))).into_response());
        }
    };
    let is_hibernated = woke.is_some();
    let wake_notice: Option<String> = woke.flatten();

    let shell = payload.shell == Some(true);
    // Queued or retried, a shell request is held as the rewritten prompt, never as raw text.
    let rewritten = match crate::shell_aware_text(text, shell) {
        Ok(rewritten) => rewritten,
        Err(error) => {
            return Ok((
                StatusCode::BAD_REQUEST,
                Json(json!({ "message": error.to_string() })),
            )
                .into_response());
        }
    };
    let text = rewritten.as_str();
    let queued_first = payload.queue_if_busy == Some(true)
        && crate::automation::others_go_first(&state.db, &id).await;
    let mut delivered = if queued_first {
        Err(crate::HandoffError::Busy)
    } else {
        crate::deliver_conversation_prompt(&state.db, &id, text).await
    };
    // A freshly woken or freshly launched CLI needs a moment before it accepts input (its
    // banner is drawn before the input box); wait for its prompt instead of queueing the first
    // message, which nothing would then send.
    let just_started = matches!(delivered, Err(crate::HandoffError::NotReady))
        && !is_hibernated
        && host_started_within(&state.db, &id, FRESH_HOST_SECS).await;
    if is_hibernated || just_started {
        for _ in 0..20 {
            if !matches!(delivered, Err(crate::HandoffError::NotReady)) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            delivered = crate::deliver_conversation_prompt(&state.db, &id, text).await;
        }
    }
    // The person wrote again after a Stop: the messages they had queued may follow.
    if delivered.is_ok() {
        crate::automation::release_hold_for(&state.db, &id).await;
    }
    match delivered {
        Ok(()) => Ok(Json(json!({
            "type": "prompt_ack",
            "ok": true,
            "status": "sent",
            "id": payload.id,
            "session_id": id,
            "woke": is_hibernated,
            "notice": wake_notice,
        }))
        .into_response()),
        Err(error @ (crate::HandoffError::Busy | crate::HandoffError::NotReady))
            if payload.queue_if_busy == Some(true) =>
        {
            let msg_id = payload
                .id
                .as_deref()
                .and_then(valid_message_id)
                .map(ToOwned::to_owned)
                .unwrap_or_else(|| format!("q-{}", uuid_like_id()));
            let db = state.db.lock().await;
            match db.schedule_message(&msg_id, &id, text, 0) {
                Ok(_) => Ok(Json(json!({
                    "type": "prompt_ack",
                    "ok": true,
                    "status": "queued",
                    "id": msg_id,
                    "session_id": id,
                    "reason": match error {
                        crate::HandoffError::Busy => "Agent is busy; queued for next safe turn boundary.",
                        _ => "Agent is not at prompt yet; queued for next safe turn boundary.",
                    }
                }))
                .into_response()),
                Err(_) => Ok(handoff_error_response(error)),
            }
        }
        Err(error) => Ok(handoff_error_response(error)),
    }
}

/// How long after its host starts a chat counts as just launched for the first-prompt wait.
const FRESH_HOST_SECS: i64 = 90;

/// Whether the host running `id` started within `secs` seconds.
async fn host_started_within(db: &Arc<Mutex<Database>>, id: &str, secs: i64) -> bool {
    let guard = db.lock().await;
    let sessions = guard.list_active_sessions(usize::MAX).unwrap_or_default();
    let hosted = noyce_pty::list_active_sessions();
    crate::remote::conversation_host(&guard, id, &sessions, &hosted)
        .ok()
        .flatten()
        .and_then(|host| chrono::DateTime::parse_from_rfc3339(&host.started_at).ok())
        .is_some_and(|started| {
            started_recently(started.timestamp(), chrono::Utc::now().timestamp(), secs)
        })
}

fn started_recently(started: i64, now: i64, secs: i64) -> bool {
    (0..=secs).contains(&(now - started))
}

fn uuid_like_id() -> String {
    format!(
        "{:x}-{}",
        crate::unique_id::unique_nanos(),
        std::process::id()
    )
}

pub(super) async fn queue_get_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let session_id = id.clone();
    let items = crate::reads::read(&state.db, move |db| db.scheduled_messages(&session_id))
        .await
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "session_id": id, "items": items })))
}

pub(super) async fn queue_patch_handler(
    headers: HeaderMap,
    Path((id, msg_id)): Path<(String, String)>,
    State(state): State<AppState>,
    Json(payload): Json<UpdateQueuedPromptRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let text = match validate_prompt_text(&payload.text) {
        Ok(text) => text,
        Err(msg) => {
            return Ok((StatusCode::BAD_REQUEST, Json(json!({ "message": msg }))).into_response());
        }
    };
    let db = state.db.lock().await;
    let updated = db
        .update_scheduled_message(&id, &msg_id, text)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !updated {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({ "message": "Queued prompt can no longer be edited." })),
        )
            .into_response());
    }
    Ok(Json(json!({ "ok": true, "id": msg_id, "status": "queued" })).into_response())
}

pub(super) async fn queue_delete_handler(
    headers: HeaderMap,
    Path((id, msg_id)): Path<(String, String)>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let cancelled = db
        .cancel_message(&id, &msg_id)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !cancelled {
        return Ok((
            StatusCode::CONFLICT,
            Json(json!({ "message": "Queued prompt can no longer be cancelled." })),
        )
            .into_response());
    }
    Ok(Json(json!({ "ok": true, "id": msg_id, "status": "cancelled" })).into_response())
}

/// Query parameters for PTY streaming WebSocket.
#[derive(Debug, Deserialize)]
pub struct PtyStreamQuery {
    /// Bearer authentication token.
    pub token: Option<String>,
}

pub(super) async fn pty_stream_handler(
    headers: HeaderMap,
    Query(query): Query<PtyStreamQuery>,
    Path(id): Path<String>,
    State(state): State<AppState>,
    ws: axum::extract::ws::WebSocketUpgrade,
) -> Result<impl IntoResponse, StatusCode> {
    validate_pty_auth(&headers, query.token.as_deref(), &state.bearer_token)?;

    let hosted = noyce_pty::list_active_sessions();
    let db = state.db.lock().await;
    let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
    // This loopback, token-authenticated stream also serves the local workspace shell, which
    // `conversation_host` filters out because shells are never reachable over Remote.
    let record = match hosted
        .iter()
        .find(|record| record.session_id == id && record.agent == "terminal")
    {
        Some(shell) => shell,
        None => crate::remote::conversation_host(&db, &id, &sessions, &hosted)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
            .ok_or(StatusCode::NOT_FOUND)?,
    };

    let backend_url = format!(
        "ws://127.0.0.1:{}/stream?token={}",
        record.port, record.token
    );
    drop(db);

    Ok(ws.on_upgrade(move |client_ws| async move {
        proxy_pty_ws(client_ws, backend_url).await;
    }))
}

pub(super) fn validate_pty_auth(
    headers: &HeaderMap,
    query_token: Option<&str>,
    expected: &str,
) -> Result<(), StatusCode> {
    match validate_auth(headers, expected) {
        Err(StatusCode::UNAUTHORIZED) if query_token == Some(expected) => {
            let mut authenticated = headers.clone();
            let value = format!("Bearer {expected}")
                .parse()
                .map_err(|_| StatusCode::UNAUTHORIZED)?;
            authenticated.insert("authorization", value);
            validate_auth(&authenticated, expected)
        }
        result => result,
    }
}

pub(super) async fn proxy_pty_ws(client_ws: axum::extract::ws::WebSocket, backend_url: String) {
    use futures_util::{SinkExt, StreamExt};
    let Ok((backend_ws, _)) = tokio_tungstenite::connect_async(&backend_url).await else {
        return;
    };
    let (mut backend_write, mut backend_read) = backend_ws.split();
    let (mut client_write, mut client_read) = client_ws.split();

    let client_to_backend = async {
        while let Some(Ok(msg)) = client_read.next().await {
            match msg {
                axum::extract::ws::Message::Text(t) => {
                    let _ = backend_write
                        .send(tokio_tungstenite::tungstenite::Message::Text(
                            t.as_str().into(),
                        ))
                        .await;
                }
                axum::extract::ws::Message::Binary(b) => {
                    let _ = backend_write
                        .send(tokio_tungstenite::tungstenite::Message::Binary(b))
                        .await;
                }
                axum::extract::ws::Message::Close(_) => {
                    let _ = backend_write
                        .send(tokio_tungstenite::tungstenite::Message::Close(None))
                        .await;
                    break;
                }
                _ => {}
            }
        }
    };

    let backend_to_client = async {
        while let Some(Ok(msg)) = backend_read.next().await {
            match msg {
                tokio_tungstenite::tungstenite::Message::Text(t) => {
                    if client_write
                        .send(axum::extract::ws::Message::Text(t.as_str().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                tokio_tungstenite::tungstenite::Message::Binary(b) => {
                    if client_write
                        .send(axum::extract::ws::Message::Binary(b))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
                tokio_tungstenite::tungstenite::Message::Close(_) => {
                    let _ = client_write
                        .send(axum::extract::ws::Message::Close(None))
                        .await;
                    break;
                }
                _ => {}
            }
        }
    };

    tokio::select! {
        _ = client_to_backend => {},
        _ = backend_to_client => {},
    }
}

/// The rows and counts of one chat list page, read on `db` (a read connection).
type SessionPage = (Vec<serde_json::Value>, usize, crate::TraySessionCounts);

fn list_session_rows(
    db: &noyce_store::Database,
    params: &SessionQueryParams,
    offset: usize,
    limit: usize,
) -> Result<SessionPage, noyce_store::Error> {
    let live_hosted = crate::remote::live_hosted_native_ids(db);
    let own = if params.own == Some(true) && offset == 0 {
        crate::remote::OWN_CHATS
    } else {
        0
    };
    let (mut sessions, total_count) = db.list_sessions_and_own(
        params.agent.as_deref(),
        params.status.as_deref(),
        params.project.as_deref().filter(|value| !value.is_empty()),
        &live_hosted,
        chrono::Utc::now(),
        offset,
        limit,
        own,
    )?;

    let host = noyce_platform::hostname();
    let hibernated = crate::hibernation::load_hibernated(db);
    let worker_labels = crate::workers::chat_labels(db);
    let by_jake = db.jake_runs().unwrap_or_default();
    for s in &mut sessions {
        s.title = crate::conversation_title(db, &s.id)
            .or_else(|| noyce_core::chat_title::clean_title(s.title.as_deref()));
        if s.device_name.is_none() {
            s.device_name = Some(host.clone());
        }
    }
    let shared = db.remote_exposed_conversations().unwrap_or_default();
    // Each row says whether Noyce can send to it, by the same rule the phone's rows use. A
    // conversation that moved to another agent is one chat: only its current member is listed.
    let sessions: Vec<serde_json::Value> = sessions
        .into_iter()
        .filter(|s| {
            !db.conversation_target(&s.id)
                .ok()
                .flatten()
                .is_some_and(|(host, native, _)| {
                    host != s.id && native.as_deref() != Some(s.id.as_str())
                })
        })
        .map(|s| {
            let launch = db.conversation_launch(&s.id).ok().flatten();
            let managed = crate::remote::chat_is_managed(
                live_hosted.contains(&s.id),
                launch.is_some(),
                &s.surface,
            );
            let mut row = serde_json::to_value(&s).unwrap_or_default();
            // Where the chat runs, also when its agent has stopped: it names the computer (a WSL
            // distribution is part of the path) and decides whose limits and models are shown.
            if s.repo_path.is_none() {
                row["repo_path"] = serde_json::json!(launch.map(|launch| launch.repo));
            }
            // Grouped by the project the chat runs in, never by its attachment folder (some
            // agents report that folder as their working folder).
            if let Some((project, repo)) =
                crate::remote::attachment_folder_chat_project(db, &s.id, &s.project_name)
            {
                row["project_name"] = serde_json::json!(project.name);
                row["project_id"] = serde_json::json!(project.id);
                row["repo_path"] = serde_json::json!(repo);
            }
            row["managed"] = serde_json::json!(managed);
            // The same rule as the phone's rows, so Continue offers only chats Noyce can carry on.
            row["can_continue_here"] =
                serde_json::json!(!managed && crate::continue_here::possible(db, &s.id));
            // One id for the chat whichever id the row is listed under (its host before the
            // agent writes a transcript, the agent's own after), so a console keys it once.
            let root = db.conversation_id(&s.id).unwrap_or_else(|_| s.id.clone());
            row["conversation_id"] = serde_json::json!(root);
            if let Ok(model) = db.shown_model(&s.id, None) {
                row["model"] = serde_json::json!(model);
            }
            // The agents a chat can change model or agent in (not OpenCode or terminal agents).
            row["can_switch_model"] = serde_json::json!(
                crate::agent_for_model("@default", Some(s.agent.as_str())).is_some()
            );
            let aliases = if let Ok(mut aliases) = db.conversation_member_ids(&s.id) {
                aliases.retain(|id| id != &s.id);
                row["alias_ids"] = serde_json::json!(aliases);
                aliases
            } else {
                Vec::new()
            };
            if by_jake.contains(&root) || aliases.iter().any(|id| by_jake.contains(id)) {
                row["by_jake"] = serde_json::json!(true);
            }
            if let Some(label) =
                crate::workers::label_for_conversation(&worker_labels, &root, &s.id, &aliases)
            {
                row["is_worker"] = serde_json::json!(true);
                row["worker_label"] = serde_json::json!(label);
                row["title"] = serde_json::json!(label);
            }
            crate::tidy::describe(db, &root, &mut row);
            let remote_exposed = if s.parent_session_id.is_some() {
                db.is_conversation_remote_exposed(&s.id).unwrap_or(false)
            } else {
                shared.contains(&root)
            };
            row["remote_exposed"] = serde_json::json!(remote_exposed);
            if let Some(subagents) = row
                .get_mut("subagents")
                .and_then(serde_json::Value::as_array_mut)
            {
                for sub in subagents {
                    let sub_exposed = remote_exposed
                        || sub
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .is_some_and(|id| {
                                db.is_conversation_remote_exposed(id).unwrap_or(false)
                            });
                    sub["remote_exposed"] = serde_json::json!(sub_exposed);
                }
            }
            if let Some(hib) = hibernated.get(&s.id) {
                row["hibernated"] = serde_json::json!(true);
                row["freed_memory_bytes"] = serde_json::json!(hib.freed_memory_bytes);
            } else {
                row["hibernated"] = serde_json::json!(false);
            }
            row
        })
        .collect();

    let hosted = noyce_pty::try_list_active_sessions().unwrap_or_default();
    let counts =
        crate::tray_session_counts_with_hosts(db, &live_hosted, &hosted).unwrap_or_default();
    Ok((sessions, total_count, counts))
}

pub(super) async fn list_sessions_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<SessionQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let page = params.page.unwrap_or(1).max(1);
    let limit = params.limit.unwrap_or(10).clamp(1, 100);
    let offset = (page - 1).saturating_mul(limit);

    // A read connection of its own, off the async workers: the list never waits behind the
    // shared database lock, and the host listing and folder checks inside never hold it.
    let (sessions, total_count, counts) = crate::reads::read(&state.db, move |db| {
        list_session_rows(db, &params, offset, limit)
    })
    .await
    .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    #[derive(Serialize)]
    struct PaginatedResponse {
        sessions: Vec<serde_json::Value>,
        total_count: usize,
        page: usize,
        limit: usize,
        total_pages: usize,
        active_count: usize,
        ongoing_count: usize,
        awaiting_approval_count: usize,
        worker_count: usize,
    }

    let total_pages = total_count.div_ceil(limit);

    Ok(Json(PaginatedResponse {
        sessions,
        total_count,
        page,
        limit,
        total_pages: total_pages.max(1),
        active_count: counts.active_count,
        ongoing_count: counts.ongoing_count,
        awaiting_approval_count: counts.awaiting_approval_count,
        worker_count: counts.worker_count,
    }))
}

#[derive(Debug, Deserialize, Default)]
pub(super) struct LiveQueryParams {
    range: Option<String>,
    from: Option<String>,
    to: Option<String>,
    agent: Option<String>,
    status: Option<String>,
    page: Option<usize>,
    limit: Option<usize>,
}

pub(super) async fn live_snapshot_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<LiveQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let range = params.range.as_deref().unwrap_or("all");
    let page = params.page.unwrap_or(1).max(1);
    let limit = params.limit.unwrap_or(10).clamp(1, 100);
    let offset = (page - 1).saturating_mul(limit);

    let query_range = range.to_owned();
    let from = params.from.clone();
    let to = params.to.clone();
    let agent_filter = params.agent.clone();
    let status_filter = params.status.clone();
    let (report, user_profile, mut sessions, total_count, tray_counts, quota, custom_pricing) =
        crate::reads::read(&state.db, move |db| {
            let report =
                db.generate_usage_report_timeline(&query_range, from.as_deref(), to.as_deref())?;
            let user_profile = db.get_user_profile()?;
            let live_hosted = crate::remote::live_hosted_native_ids(db);
            let (sessions, total_count) = db.list_sessions_paginated_with_hosts(
                agent_filter.as_deref(),
                status_filter.as_deref(),
                &live_hosted,
                offset,
                limit,
            )?;
            let hosted = noyce_pty::try_list_active_sessions().unwrap_or_default();
            let tray_counts = crate::tray_session_counts_with_hosts(db, &live_hosted, &hosted)
                .unwrap_or_default();
            let quota = db.get_latest_quota_snapshots()?;
            let custom_pricing = db.get_custom_model_pricings()?;
            Ok::<_, noyce_store::Error>((
                report,
                user_profile,
                sessions,
                total_count,
                tray_counts,
                quota,
                custom_pricing,
            ))
        })
        .await
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let host = noyce_platform::hostname();
    for s in &mut sessions {
        if s.device_name.is_none() {
            s.device_name = Some(host.clone());
        }
    }

    let mut roi_by_provider = Vec::new();
    let mut combined_plan = 0.0;
    let get_spend = |prov_names: &[&str]| -> f64 {
        report
            .providers
            .iter()
            .find(|p| {
                prov_names
                    .iter()
                    .any(|name| p.provider.eq_ignore_ascii_case(name))
            })
            .map_or(0.0, |p| p.total_cost_usd)
    };

    let (time_factor, period_label): (f64, &str) = match range {
        "today" | "24h" => (1.0 / 30.0, "day"),
        "7d" => (7.0 / 30.0, "7d"),
        "30d" => (1.0, "mo"),
        _ => {
            if let (Some(early_s), Some(late_s)) = (&report.earliest_at, &report.latest_at) {
                if let (Ok(e_dt), Ok(l_dt)) = (
                    chrono::DateTime::parse_from_rfc3339(early_s),
                    chrono::DateTime::parse_from_rfc3339(late_s),
                ) {
                    let days = (l_dt - e_dt).num_days().max(1) as f64;
                    (days / 30.0, "period")
                } else {
                    (1.0, "period")
                }
            } else {
                (1.0, "period")
            }
        }
    };

    let claude_spend = get_spend(&["Claude Code", "Anthropic", "Anthropic (Claude)"]);
    let openai_spend = get_spend(&["OpenAI Codex", "OpenAI", "OpenAI (Codex)"]);
    let google_spend = get_spend(&["Google Antigravity", "Google", "Google (Antigravity)"]);

    if user_profile.claude_plan_usd > 0.0 && claude_spend > 0.0 {
        let eff_plan = user_profile.claude_plan_usd * time_factor;
        combined_plan += eff_plan;
        let roi = noyce_core::pricing::calculate_plan_roi(claude_spend, eff_plan);
        roi_by_provider.push(json!({
            "provider": "Claude Code",
            "plan_usd": eff_plan,
            "monthly_plan_usd": user_profile.claude_plan_usd,
            "spend_usd": claude_spend,
            "multiplier": roi.multiplier,
            "net_savings_usd": roi.net_savings_usd,
            "period_label": period_label,
        }));
    }

    if user_profile.openai_plan_usd > 0.0 && openai_spend > 0.0 {
        let eff_plan = user_profile.openai_plan_usd * time_factor;
        combined_plan += eff_plan;
        let roi = noyce_core::pricing::calculate_plan_roi(openai_spend, eff_plan);
        roi_by_provider.push(json!({
            "provider": "OpenAI Codex",
            "plan_usd": eff_plan,
            "monthly_plan_usd": user_profile.openai_plan_usd,
            "spend_usd": openai_spend,
            "multiplier": roi.multiplier,
            "net_savings_usd": roi.net_savings_usd,
            "period_label": period_label,
        }));
    }

    if user_profile.google_plan_usd > 0.0 && google_spend > 0.0 {
        let eff_plan = user_profile.google_plan_usd * time_factor;
        combined_plan += eff_plan;
        let roi = noyce_core::pricing::calculate_plan_roi(google_spend, eff_plan);
        roi_by_provider.push(json!({
            "provider": "Google Antigravity",
            "plan_usd": eff_plan,
            "monthly_plan_usd": user_profile.google_plan_usd,
            "spend_usd": google_spend,
            "multiplier": roi.multiplier,
            "net_savings_usd": roi.net_savings_usd,
            "period_label": period_label,
        }));
    }

    let combined_roi_calc =
        noyce_core::pricing::calculate_plan_roi(report.total_cost_usd, combined_plan);
    let combined_roi = json!({
        "provider": "All Plans (Combined)",
        "plan_usd": combined_plan,
        "monthly_plan_usd": user_profile.claude_plan_usd
            + user_profile.openai_plan_usd
            + user_profile.google_plan_usd,
        "spend_usd": report.total_cost_usd,
        "multiplier": combined_roi_calc.multiplier,
        "net_savings_usd": combined_roi_calc.net_savings_usd,
        "period_label": period_label,
    });

    let total_pages = total_count.div_ceil(limit);
    Ok((
        cors_headers(),
        Json(json!({
            "timeline": report,
            "user_profile": user_profile,
            "roi_by_provider": roi_by_provider,
            "combined_roi": combined_roi,
            "quota": quota,
            "sessions": sessions,
            "total_count": total_count,
            "page": page,
            "limit": limit,
            "total_pages": total_pages.max(1),
            "active_count": tray_counts.active_count,
            "ongoing_count": tray_counts.ongoing_count,
            "awaiting_approval_count": tray_counts.awaiting_approval_count,
            "worker_count": tray_counts.worker_count,
            "custom_pricing": custom_pricing,
        })),
    ))
}

#[cfg(test)]
mod tests {
    #[test]
    fn hosted_switch_row_can_be_opened_by_the_previous_native_id() {
        let db = Database::open_in_memory().expect("db");
        db.bind_conversation_host("source-host", "claude-code:old")
            .expect("source");
        db.continue_conversation("claude-code:old", "target-host")
            .expect("switch");
        let folder = tempfile::tempdir().expect("workspace");
        let host = noyce_pty::SessionRecord {
            session_id: "target-host".into(),
            agent: "codex".into(),
            repo_path: folder.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 0,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        let rows = super::hosted_session_rows(&db, &[host]).expect("rows");
        let row = &rows["sessions"][0];
        assert_eq!(row["session_id"], "source-host");
        assert!(
            row["alias_ids"]
                .as_array()
                .expect("aliases")
                .iter()
                .any(|id| id == "claude-code:old")
        );
    }

    /// #703 and #710: every list a console reads (desktop, its hosted rows, the phone) shows a
    /// model switch at once, with no turn run, and keys the chat by one conversation id.
    #[tokio::test]
    async fn a_model_switch_shows_on_every_list_before_the_next_turn() {
        if !crate::isolated_home(
            "api::sessions::tests::a_model_switch_shows_on_every_list_before_the_next_turn",
        ) {
            return;
        }
        #[derive(Clone, Copy, Debug)]
        enum Switch {
            /// The agent's own `/model` in its running host (Claude Code, Codex).
            InPlace,
            /// "Default": the same agent reopened with no model (shown as not known yet).
            Default,
            /// Antigravity reopens the same conversation with the new model.
            Resume,
            /// Another agent continues the chat; it has no transcript yet.
            OtherAgent,
        }
        let workspace = tempfile::tempdir().expect("repo");
        let local = workspace.path().to_string_lossy().into_owned();
        let wsl = r"\\wsl.localhost\Ubuntu\home\dev\app".to_owned();
        for (agent, slug, old, pick, switch, repo) in [
            (
                noyce_core::AgentId::ClaudeCode,
                "claude",
                "claude-sonnet-4-5",
                Some("opus"),
                Switch::InPlace,
                &local,
            ),
            (
                noyce_core::AgentId::Codex,
                "codex",
                "gpt-5.1-codex",
                Some("gpt-5.1-codex-max"),
                Switch::InPlace,
                &wsl,
            ),
            (
                noyce_core::AgentId::ClaudeCode,
                "claude",
                "claude-opus-4-5",
                None,
                Switch::Default,
                &local,
            ),
            (
                noyce_core::AgentId::Antigravity,
                "agy",
                "gemini-3-pro",
                Some("gemini-3-flash"),
                Switch::Resume,
                &local,
            ),
            (
                noyce_core::AgentId::ClaudeCode,
                "claude",
                "claude-sonnet-4-5",
                Some("gpt-5.1-codex"),
                Switch::OtherAgent,
                &wsl,
            ),
        ] {
            let case = format!("{agent:?} {switch:?}");
            let mut db = Database::open_in_memory().expect("db");
            let then = chrono::Utc::now() - chrono::Duration::seconds(60);
            let project = noyce_core::Project::from_origin(None, repo, None);
            let native = format!("{}:abc", agent.as_str());
            let host = format!("launch-{}", agent.as_str());
            let transcript = |model: &str, at| noyce_core::Session {
                id: native.clone(),
                agent,
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: Some(model.into()),
                title: Some("Fix the login".into()),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: then,
                last_event_at: at,
            };
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: format!("/fixture/{native}.jsonl"),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: then,
            };
            db.commit_batch(
                std::slice::from_ref(&project),
                &[transcript(old, then)],
                &[],
                &[],
                &[],
                &checkpoint,
            )
            .expect("seed");
            let pid = std::process::id();
            let record = |id: &str, slug: &str, model: Option<&str>, native: Option<&str>| {
                noyce_pty::SessionRecord {
                    session_id: id.into(),
                    agent: slug.into(),
                    repo_path: repo.clone(),
                    model: model.map(str::to_owned),
                    host_pid: pid,
                    child_pid: pid,
                    port: 1,
                    token: "fixture".into(),
                    started_at: (then - chrono::Duration::seconds(10)).to_rfc3339(),
                    native_id: native.map(str::to_owned),
                    first_input_at: None,
                }
            };
            let first = record(&host, slug, Some(old), Some(&native));
            noyce_pty::save_session_record(&first).expect("host");
            db.bind_conversation_host(&host, &native).expect("bind");
            db.save_conversation_launch(&host, slug, repo, Some(old))
                .expect("launch");
            // What `/switch` runs after the agent took the new model (execute_switch, then
            // persist_model_change, which stops a replaced host).
            let target = match switch {
                Switch::InPlace => record(&host, slug, pick, Some(&native)),
                Switch::Default | Switch::Resume => record("resume-1", slug, pick, Some(&native)),
                Switch::OtherAgent => record("switch-1", "codex", pick, None),
            };
            if target.session_id != host {
                noyce_pty::remove_session_record(&host);
            }
            noyce_pty::save_session_record(&target).expect("target");
            crate::remote::record_model_change(&db, &host, &target).expect("switch");
            let reads = |db: &Database| {
                let (rows, ..) =
                    super::list_session_rows(db, &SessionQueryParams::default(), 0, 50)
                        .expect("rows");
                let hosted = super::hosted_session_rows(db, std::slice::from_ref(&target))
                    .expect("hosted")["sessions"][0]
                    .clone();
                (
                    rows.into_iter().find(|row| row["id"] == native.as_str()),
                    hosted,
                )
            };
            let shown = serde_json::json!(pick);
            let (desktop, hosted) = reads(&db);
            assert_eq!(hosted["model"], shown, "{case}: hosted row");
            assert_eq!(
                hosted["conversation_id"],
                host.as_str(),
                "{case}: hosted id"
            );
            match desktop {
                // Another agent's chat is listed from its hosted row until it writes.
                None => assert!(matches!(switch, Switch::OtherAgent), "{case}: listed"),
                Some(row) => {
                    assert_eq!(row["model"], shown, "{case}: desktop row");
                    assert_eq!(row["conversation_id"], host.as_str(), "{case}: desktop id");
                }
            }
            let shared = Arc::new(Mutex::new(db));
            let phone = crate::remote::dispatch(
                &shared,
                serde_json::json!({"type":"sessions","page":1,"limit":50}),
            )
            .await;
            let row = &phone["sessions"][0];
            assert_eq!(row["model"], shown, "{case}: phone row");
            assert_eq!(row["conversation_id"], host.as_str(), "{case}: phone id");
            // A later change in the transcript (a `/model` typed in the agent's terminal) wins.
            if !matches!(switch, Switch::OtherAgent) {
                let mut db = shared.lock().await;
                let later = chrono::Utc::now() + chrono::Duration::seconds(1);
                db.commit_batch(
                    std::slice::from_ref(&project),
                    &[transcript("later-model", later)],
                    &[],
                    &[],
                    &[],
                    &checkpoint,
                )
                .expect("later");
                let (desktop, hosted) = reads(&db);
                assert_eq!(hosted["model"], "later-model", "{case}: hosted later");
                assert_eq!(
                    desktop.expect("row")["model"],
                    "later-model",
                    "{case}: desktop later"
                );
            }
            noyce_pty::remove_session_record(&target.session_id);
        }
    }

    /// The desktop list and the phone list say alike which chats Continue here can move into
    /// Noyce: a terminal chat with a folder can, an IDE chat cannot, and a chat Noyce runs is
    /// `managed` (the console offers those under Continue too).
    #[tokio::test]
    async fn every_chat_list_says_which_chats_can_continue_here() {
        if !crate::isolated_home(
            "api::sessions::tests::every_chat_list_says_which_chats_can_continue_here",
        ) {
            return;
        }
        let workspace = tempfile::tempdir().expect("repo");
        let repo = workspace.path().to_string_lossy().into_owned();
        let mut db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, &repo, None);
        let session = |id: &str, agent, surface| noyce_core::Session {
            id: id.into(),
            agent,
            surface,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some(id.into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        use noyce_core::{AgentId, Surface};
        let sessions = [
            session("claude-code:term", AgentId::ClaudeCode, Surface::Cli),
            session("codex:term", AgentId::Codex, Surface::Cli),
            session("antigravity:ide", AgentId::Antigravity, Surface::Ide),
            session("codex:mine", AgentId::Codex, Surface::Cli),
        ];
        let mut sessions = sessions;
        sessions[3].last_event_at = now - chrono::Duration::days(3);
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/fixture/continue.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            &sessions,
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("seed");
        for s in &sessions {
            db.record_session_cwd(&s.id, &repo).expect("cwd");
        }
        db.save_conversation_launch("codex:mine", "codex", &repo, None)
            .expect("managed");
        let expected = [
            ("claude-code:term", false, true),
            ("codex:term", false, true),
            ("antigravity:ide", false, false),
            ("codex:mine", true, false),
        ];
        let (rows, ..) =
            super::list_session_rows(&db, &SessionQueryParams::default(), 0, 50).expect("rows");
        let shared = Arc::new(Mutex::new(db));
        let phone = crate::remote::dispatch(
            &shared,
            serde_json::json!({"type":"sessions","page":1,"limit":50}),
        )
        .await;
        // Newer sessions from elsewhere fill the page; the chat started in Noyce is listed after it.
        for own in [false, true] {
            let params = SessionQueryParams {
                own: Some(own),
                ..Default::default()
            };
            let (desktop, total, _) =
                super::list_session_rows(&*shared.lock().await, &params, 0, 1).expect("rows");
            let phone = crate::remote::dispatch(
                &shared,
                serde_json::json!({"type":"sessions","page":1,"limit":1,"own":own}),
            )
            .await;
            let phone = phone["sessions"].as_array().cloned().unwrap_or_default();
            for (list, rows) in [("desktop", desktop), ("phone", phone)] {
                let mine = |row: &serde_json::Value| {
                    row["id"] == "codex:mine" || row["conversation_id"] == "codex:mine"
                };
                assert_eq!(
                    rows.iter().filter(|row| mine(row)).count(),
                    usize::from(own),
                    "{list}: own {own}"
                );
                assert_eq!(
                    rows.iter().filter(|row| !mine(row)).count(),
                    1,
                    "{list}: one other"
                );
            }
            assert_eq!(total, 4);
        }
        for (list, rows) in [
            ("desktop", rows),
            (
                "phone",
                phone["sessions"].as_array().cloned().unwrap_or_default(),
            ),
        ] {
            for (id, managed, can) in expected {
                let row = rows
                    .iter()
                    .find(|row| row["id"] == id || row["conversation_id"] == id)
                    .cloned()
                    .unwrap_or_default();
                assert_eq!(row["managed"], managed, "{list}: {id} managed");
                assert_eq!(row["can_continue_here"], can, "{list}: {id} can continue");
            }
        }
    }

    /// A chat just started, listed from its hosted row before its transcript lands, offers a
    /// model or agent switch only when its agent has one (not OpenCode or a terminal agent).
    #[test]
    fn hosted_rows_say_whether_the_chat_can_switch_model() {
        let db = Database::open_in_memory().expect("db");
        let record = |agent: &str| noyce_pty::SessionRecord {
            session_id: format!("host-{agent}"),
            agent: agent.into(),
            repo_path: "/work/app".into(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        for (agent, can) in [
            ("claude", true),
            ("codex", true),
            ("agy", true),
            ("opencode", false),
            ("generic-cli:aider", false),
        ] {
            let rows =
                super::hosted_session_rows_readonly(&db, &[], &[record(agent)]).expect("rows");
            assert_eq!(rows["sessions"][0]["can_switch_model"], can, "{agent}");
        }
    }

    /// The shell Settings > Machines opens runs like a terminal agent, and was listed as a chat
    /// named after its folder ("~").
    #[test]
    fn a_machines_terminal_is_no_chat() {
        let db = Database::open_in_memory().expect("db");
        let record = |id: &str| noyce_pty::SessionRecord {
            session_id: id.into(),
            agent: "generic-cli".into(),
            repo_path: "ssh://box/~".into(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        let hosted = [record("machine-terminal-57a32e25e89063a6"), record("ssh-1")];
        let rows = super::hosted_session_rows_readonly(&db, &[], &hosted).expect("rows");
        let listed: Vec<_> = rows["sessions"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["session_id"].as_str().expect("id"))
            .collect();
        assert_eq!(listed, ["ssh-1"]);
    }

    #[test]
    fn slash_commands_reach_delivery_which_routes_them_by_host() {
        assert_eq!(super::validate_prompt_text(" /compact "), Ok("/compact"));
        assert_eq!(
            super::validate_prompt_text("/prompts:review src"),
            Ok("/prompts:review src")
        );
        assert!(super::validate_prompt_text("  ").is_err());
        assert!(super::validate_prompt_text("/exit").is_err());
        assert!(super::validate_prompt_text("/quit now").is_err());
    }

    #[test]
    fn only_a_host_started_moments_ago_waits_for_its_first_prompt() {
        assert!(super::started_recently(1_000, 1_030, 90));
        assert!(super::started_recently(1_000, 1_090, 90));
        assert!(!super::started_recently(1_000, 1_091, 90));
        assert!(
            !super::started_recently(1_000, 990, 90),
            "clock skew is not fresh"
        );
    }

    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[test]
    fn pty_query_token_does_not_bypass_host_or_origin_validation() {
        let mut headers = axum::http::HeaderMap::new();
        headers.insert("host", "attacker.example".parse().expect("host"));
        assert_eq!(
            super::validate_pty_auth(&headers, Some("secret"), "secret"),
            Err(StatusCode::FORBIDDEN)
        );
        headers.insert("host", "127.0.0.1".parse().expect("host"));
        headers.insert(
            "origin",
            "https://attacker.example".parse().expect("origin"),
        );
        assert_eq!(
            super::validate_pty_auth(&headers, Some("secret"), "secret"),
            Err(StatusCode::FORBIDDEN)
        );
        headers.insert("origin", "http://127.0.0.1:3000".parse().expect("origin"));
        assert_eq!(
            super::validate_pty_auth(&headers, Some("secret"), "secret"),
            Ok(())
        );
        assert_eq!(
            super::validate_pty_auth(&headers, Some("wrong"), "secret"),
            Err(StatusCode::UNAUTHORIZED)
        );
    }

    #[tokio::test]
    async fn stop_runs_after_a_delivery_in_progress_and_never_refuses_a_stuck_one() {
        use std::sync::Mutex as StdMutex;
        let control = tokio::sync::Mutex::new(());
        let log = Arc::new(StdMutex::new(Vec::<&str>::new()));

        // A delivery that finishes in time: Stop runs only after it, under the hold.
        let delivering = control.lock().await;
        let stop = super::stop_serialized(
            control.lock(),
            "stop-unit",
            std::time::Duration::from_secs(30),
            || {
                let log = log.clone();
                async move {
                    log.lock().expect("log").push("stop");
                    super::StopOutcome::Stopped
                }
            },
        );
        let delivery = async {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            log.lock().expect("log").push("delivered");
            drop(delivering);
        };
        let (stopped, ()) = tokio::join!(stop, delivery);
        assert_eq!(stopped.status(), StatusCode::OK);
        assert_eq!(*log.lock().expect("log"), vec!["delivered", "stop"]);

        // A start or switch that hangs past the wait: Stop still stops the agent.
        let stuck = control.lock().await;
        let forced = super::stop_serialized(
            control.lock(),
            "stop-unit",
            std::time::Duration::from_millis(50),
            || async { super::StopOutcome::Stopped },
        )
        .await;
        assert_eq!(forced.status(), StatusCode::OK);

        // Nothing could be stopped while still busy: explain what to do.
        let busy = super::stop_serialized(
            control.lock(),
            "stop-unit",
            std::time::Duration::from_millis(50),
            || async { super::StopOutcome::Unknown },
        )
        .await;
        drop(stuck);
        assert_eq!(busy.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(busy.into_body(), 4096)
            .await
            .expect("body");
        let body = String::from_utf8_lossy(&body);
        assert!(
            body.contains("still sending it a message") && body.contains("press Stop again"),
            "{body}"
        );

        // Not busy and nothing hosted: not found.
        let missing = super::stop_serialized(
            control.lock(),
            "stop-unit",
            std::time::Duration::from_millis(50),
            || async { super::StopOutcome::Unknown },
        )
        .await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        // A second Stop on a known chat whose agent already stopped: it succeeds.
        let again = super::stop_serialized(
            control.lock(),
            "stop-unit",
            std::time::Duration::from_millis(50),
            || async { super::StopOutcome::AlreadyStopped },
        )
        .await;
        assert_eq!(again.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn private_snapshot_and_pairing_require_authentication() {
        let db = Database::open_in_memory().expect("in-memory db");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "secret-test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for path in [
            "/api/v1/live",
            "/api/v1/projects",
            "/api/v1/auth/session",
            "/api/v1/supabase-config",
            "/api/v1/sync/status",
            "/api/v1/remote/devices",
            "/api/v1/reconcile",
        ] {
            let mut builder = Request::builder();
            if path == "/api/v1/reconcile" {
                builder = builder.method("POST");
            }
            let request = builder
                .uri(path)
                .header("Host", "127.0.0.1:41738")
                .body(Body::empty())
                .expect("request");
            let response = app.clone().oneshot(request).await.expect("response");
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{path}");
        }
    }

    #[tokio::test]
    async fn focus_requires_auth_and_never_claims_an_unknown_session_opened() {
        for (authorized, expected) in [
            (false, StatusCode::UNAUTHORIZED),
            (true, StatusCode::NOT_FOUND),
        ] {
            let app = build_router(AppState {
                db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
                bearer_token: "focus-unit".to_owned(),
                orchestrator: None,
                remote: Arc::new(crate::remote::RemoteManager::new()),
            });
            let mut request = Request::builder()
                .method("POST")
                .uri("/api/v1/sessions/missing/focus")
                .header("Host", "127.0.0.1");
            if authorized {
                request = request.header("Authorization", "Bearer focus-unit");
            }
            let response = app
                .oneshot(request.body(Body::empty()).expect("request"))
                .await
                .expect("response");
            assert_eq!(response.status(), expected);
        }
    }

    #[tokio::test]
    async fn unavailable_focus_returns_a_local_copy_path_without_claiming_success() {
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "/workspace/focus-test", None);
        let session = Session {
            id: "codex:focus-unit".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now(),
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/fixture".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "unit".to_owned(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("fixture");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "focus-unit".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/codex:focus-unit/focus")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer focus-unit")
            .body(Body::empty())
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        let value: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(value["focused"], false);
        assert_eq!(value["exact_session"], false);
        assert_eq!(value["repo_path"], "/workspace/focus-test");
    }

    #[tokio::test]
    async fn launch_endpoint_rejects_missing_directory_and_requires_auth() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "launch-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // 1. Missing auth
        let unauth = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/launch")
            .header("Host", "127.0.0.1")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"agent":"claude","repo_path":"."}"#))
            .expect("request");
        let res = app.clone().oneshot(unauth).await.expect("response");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        // 2. Non-existent directory
        let bad_dir = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/launch")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer launch-token")
            .header("Content-Type", "application/json")
            .body(Body::from(
                r#"{"agent":"claude","repo_path":"nonexistent_dir_12345"}"#,
            ))
            .expect("request");
        let res = app.oneshot(bad_dir).await.expect("response");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn prompt_resolution_waits_for_database_instead_of_reporting_missing() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let guard = db.lock().await;
        let app = build_router(AppState {
            db: db.clone(),
            bearer_token: "prompt-test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/missing/prompt")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-test")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"text":"Hello"}"#))
            .expect("request");
        let task = tokio::spawn(async move { app.oneshot(request).await.expect("response") });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(
            !task.is_finished(),
            "database contention must not become a missing session"
        );
        drop(guard);
        assert_eq!(task.await.expect("task").status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn multiline_prompt_is_validated_before_host_lookup() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "prompt-test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let request = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/missing/prompt")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-test")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"text":"Review auth\nThen run tests"}"#))
            .expect("request");
        assert_eq!(
            app.oneshot(request).await.expect("response").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn hosted_and_prompt_endpoints_require_auth_and_validate_input() {
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("database"))),
            bearer_token: "prompt-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let unauth = Request::builder()
            .method("GET")
            .uri("/api/v1/sessions/hosted")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("request");
        let res = app.clone().oneshot(unauth).await.expect("response");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

        let auth = Request::builder()
            .method("GET")
            .uri("/api/v1/sessions/hosted")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-token")
            .body(Body::empty())
            .expect("request");
        let res = app.clone().oneshot(auth).await.expect("response");
        assert_eq!(res.status(), StatusCode::OK);

        let bad_prompt = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/nonexistent/prompt")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"text":"/exit"}"#))
            .expect("request");
        let res = app.clone().oneshot(bad_prompt).await.expect("response");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        let unknown = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/nonexistent/prompt")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"text":"hello world"}"#))
            .expect("request");
        let res = app.clone().oneshot(unknown).await.expect("response");
        assert_eq!(res.status(), StatusCode::NOT_FOUND);

        let agents_req = Request::builder()
            .method("GET")
            .uri("/api/v1/agents/installed")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-token")
            .body(Body::empty())
            .expect("request");
        let res = app.clone().oneshot(agents_req).await.expect("response");
        assert_eq!(res.status(), StatusCode::OK);

        let missing_terminal = Request::builder()
            .method("POST")
            .uri("/api/v1/sessions/nonexistent/terminal")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer prompt-token")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(missing_terminal).await.expect("response");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("json error");
        assert_eq!(json["ok"], false);
        assert!(json["message"].as_str().is_some_and(|m| !m.is_empty()));
    }

    #[tokio::test]
    async fn delete_everywhere_removes_local_transcript_file_while_default_keeps_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let now = chrono::Utc::now();
        let db = Arc::new(Mutex::new(
            Database::open_in_memory().expect("in-memory database"),
        ));
        let keep_path = dir.path().join("claude-keep-12345678.jsonl");
        let drop_query_path = dir.path().join("claude-dropq-12345678.jsonl");
        let drop_body_path = dir.path().join("claude-dropb-12345678.jsonl");
        std::fs::write(&keep_path, "{}\n").expect("write keep");
        std::fs::write(&drop_query_path, "{}\n").expect("write dropq");
        std::fs::write(&drop_body_path, "{}\n").expect("write dropb");

        {
            let mut guard = db.lock().await;
            let project =
                noyce_core::Project::from_origin(None, &dir.path().to_string_lossy(), None);
            for (sid, path) in [
                ("claude-code:claude-keep-12345678", &keep_path),
                ("claude-code:claude-dropq-12345678", &drop_query_path),
                ("claude-code:claude-dropb-12345678", &drop_body_path),
            ] {
                let session = noyce_core::Session {
                    id: sid.into(),
                    agent: noyce_core::AgentId::ClaudeCode,
                    surface: noyce_core::Surface::Cli,
                    project_id: project.id.clone(),
                    parent_session_id: None,
                    model: None,
                    title: Some("Test".into()),
                    state: noyce_core::SessionState::Idle,
                    pid: None,
                    started_at: now,
                    last_event_at: now,
                };
                let cp = noyce_store::SourceCheckpoint {
                    file_path: path.to_string_lossy().into_owned(),
                    last_read_offset: 3,
                    file_size: 3,
                    fingerprint: "1:3".into(),
                    last_ingested_at: now,
                };
                guard
                    .commit_batch(
                        std::slice::from_ref(&project),
                        &[session],
                        &[],
                        &[],
                        &[],
                        &cp,
                    )
                    .expect("commit");
            }
        }

        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "del-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // 1. Default delete keeps the transcript file on disk.
        let req1 = Request::builder()
            .method("DELETE")
            .uri("/api/v1/sessions/claude-code:claude-keep-12345678")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer del-token")
            .body(Body::empty())
            .expect("req1");
        let res1 = app.clone().oneshot(req1).await.expect("res1");
        assert_eq!(res1.status(), StatusCode::OK);
        assert!(
            keep_path.exists(),
            "default delete must keep transcript file"
        );

        // 2. ?delete_everywhere=1 removes the transcript file on disk.
        let req2 = Request::builder()
            .method("DELETE")
            .uri("/api/v1/sessions/claude-code:claude-dropq-12345678?delete_everywhere=1")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer del-token")
            .body(Body::empty())
            .expect("req2");
        let res2 = app.clone().oneshot(req2).await.expect("res2");
        assert_eq!(res2.status(), StatusCode::OK);
        assert!(
            !drop_query_path.exists(),
            "?delete_everywhere=1 must remove transcript file"
        );

        // 3. JSON body {"delete_everywhere": true} removes the transcript file on disk.
        let req3 = Request::builder()
            .method("DELETE")
            .uri("/api/v1/sessions/claude-code:claude-dropb-12345678")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer del-token")
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"delete_everywhere":true}"#))
            .expect("req3");
        let res3 = app.clone().oneshot(req3).await.expect("res3");
        assert_eq!(res3.status(), StatusCode::OK);
        assert!(
            !drop_body_path.exists(),
            "JSON delete_everywhere must remove transcript file"
        );

        // 4. Re-deleting when file is already gone fails open (200 OK).
        let req4 = Request::builder()
            .method("DELETE")
            .uri("/api/v1/sessions/claude-code:claude-dropb-12345678?delete_everywhere=1")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer del-token")
            .body(Body::empty())
            .expect("req4");
        let res4 = app.oneshot(req4).await.expect("res4");
        assert_eq!(res4.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn list_sessions_returns_remote_exposed_for_shared_unshared_and_subagent() {
        let now = chrono::Utc::now();
        let db = Arc::new(Mutex::new(
            Database::open_in_memory().expect("in-memory database"),
        ));
        {
            let mut guard = db.lock().await;
            let project = noyce_core::Project::from_origin(None, "/work/remote-proj", None);
            let session = |id: &str, parent: Option<&str>| noyce_core::Session {
                id: id.into(),
                agent: noyce_core::AgentId::ClaudeCode,
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: parent.map(str::to_owned),
                model: None,
                title: Some(id.into()),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            };
            let sessions = [
                session("claude-code:shared", None),
                session("claude-code:unshared", None),
                session("claude-code:sub-of-shared", Some("claude-code:shared")),
                session("claude-code:sub-of-unshared", Some("claude-code:unshared")),
            ];
            let cp = noyce_store::SourceCheckpoint {
                file_path: "/fixture/remote-exposed.jsonl".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: now,
            };
            guard
                .commit_batch(
                    std::slice::from_ref(&project),
                    &sessions,
                    &[],
                    &[],
                    &[],
                    &cp,
                )
                .expect("seed");
            guard
                .set_conversation_remote_exposed("claude-code:shared", true)
                .expect("mark shared");
        }

        let app = build_router(AppState {
            db,
            bearer_token: "remote-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/sessions?page=1&limit=50")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer remote-token")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(req).await.expect("response");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .expect("body");
        let json: serde_json::Value = serde_json::from_slice(&body).expect("json");
        let rows = json["sessions"].as_array().expect("sessions array");

        for (id, expected, sub_id) in [
            ("claude-code:shared", true, "claude-code:sub-of-shared"),
            ("claude-code:unshared", false, "claude-code:sub-of-unshared"),
        ] {
            let row = rows
                .iter()
                .find(|row| row["id"] == id)
                .cloned()
                .unwrap_or_default();
            assert_eq!(row["id"], id, "missing row for {id}");
            assert_eq!(
                row["remote_exposed"], expected,
                "unexpected remote_exposed for {id}"
            );
            let subagents = row["subagents"].as_array().cloned().unwrap_or_default();
            let sub = subagents
                .iter()
                .find(|s| s["id"] == sub_id)
                .cloned()
                .unwrap_or_default();
            assert_eq!(sub["id"], sub_id, "missing nested subagent {sub_id}");
            assert_eq!(
                sub["remote_exposed"], expected,
                "unexpected remote_exposed for nested subagent {sub_id}"
            );
        }
    }

    #[tokio::test]
    async fn list_sessions_tray_counts_exclude_running_workers_but_keep_attention() {
        let now = chrono::Utc::now();
        let mut raw_db = Database::open_in_memory().expect("db");
        let mut insert_session =
            |id: &str, agent: noyce_core::AgentId, state: noyce_core::SessionState, repo: &str| {
                let project = noyce_core::Project::from_origin(None, repo, None);
                let session = noyce_core::Session {
                    id: id.to_owned(),
                    agent,
                    surface: noyce_core::Surface::Cli,
                    project_id: project.id.clone(),
                    parent_session_id: None,
                    model: None,
                    title: Some(id.to_owned()),
                    state,
                    pid: None,
                    started_at: now,
                    last_event_at: now,
                };
                let cp = noyce_store::SourceCheckpoint {
                    file_path: format!("{repo}/{id}.log"),
                    last_read_offset: 1,
                    file_size: 1,
                    fingerprint: format!("fp-{id}"),
                    last_ingested_at: now,
                };
                raw_db
                    .commit_batch(&[project], &[session], &[], &[], &[], &cp)
                    .expect("commit");
            };

        insert_session(
            "claude-code:user-1",
            noyce_core::AgentId::ClaudeCode,
            noyce_core::SessionState::Thinking,
            "/repo/user",
        );
        let mut workers = Vec::new();
        for idx in 0..10 {
            let host = format!("w-host-{idx}");
            let native = format!("codex:w-native-{idx}");
            insert_session(
                &native,
                noyce_core::AgentId::Codex,
                noyce_core::SessionState::Tool,
                &format!("/repo/w{idx}"),
            );
            workers
                .push(json!({ "id": format!("w{idx}"), "session_id": host, "state": "running" }));
        }
        for idx in 0..10 {
            raw_db
                .bind_conversation_host(&format!("w-host-{idx}"), &format!("codex:w-native-{idx}"))
                .expect("bind");
        }
        raw_db
            .conn_execute_pref(
                "agent_workers",
                &serde_json::Value::Array(workers).to_string(),
            )
            .expect("save workers");

        let db = Arc::new(Mutex::new(raw_db));
        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "tray-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let req = Request::builder()
            .method("GET")
            .uri("/api/v1/sessions?status=ongoing&limit=1")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer tray-token")
            .body(Body::empty())
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let body: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(res.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json");
        assert_eq!(body["ongoing_count"], 1);
        assert_eq!(body["awaiting_approval_count"], 0);
        assert_eq!(body["worker_count"], 10);

        // One running worker blocks on approval -> both ongoing_count and awaiting_approval_count rise.
        {
            let mut guard = db.lock().await;
            let now = chrono::Utc::now();
            let session = noyce_core::Session {
                id: "codex:w-native-0".to_owned(),
                project_id: "p-codex:w-native-0".to_owned(),
                agent: noyce_core::AgentId::Codex,
                model: None,
                title: Some("codex:w-native-0".to_owned()),
                state: noyce_core::SessionState::AwaitingApproval,
                pid: None,
                started_at: now,
                last_event_at: now,
                parent_session_id: None,
                surface: noyce_core::Surface::Cli,
            };
            let cp = noyce_store::SourceCheckpoint {
                file_path: "/repo/w0/codex:w-native-0.log".to_owned(),
                last_read_offset: 1,
                file_size: 1,
                fingerprint: "fp-codex:w-native-0".to_owned(),
                last_ingested_at: now,
            };
            guard
                .commit_batch(&[], &[session], &[], &[], &[], &cp)
                .expect("update state");
        }
        let req2 = Request::builder()
            .method("GET")
            .uri("/api/v1/sessions?status=ongoing&limit=1")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer tray-token")
            .body(Body::empty())
            .expect("req2");
        let res2 = app.oneshot(req2).await.expect("res2");
        assert_eq!(res2.status(), StatusCode::OK);
        let body2: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(res2.into_body(), usize::MAX)
                .await
                .expect("bytes"),
        )
        .expect("json2");
        assert_eq!(body2["ongoing_count"], 2);
        assert_eq!(body2["awaiting_approval_count"], 1);
        assert_eq!(body2["worker_count"], 9);
    }
}
