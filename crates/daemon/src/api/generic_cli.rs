//! Local profiles for terminal-only coding agents.

use super::*;
use noyce_adapters::generic_cli::Profile;
use noyce_pty::{GenericLaunch, LaunchCommand};
use std::path::{Component, Path as FsPath, PathBuf};

const STORE_ERROR: &str =
    "Could not access CLI profiles because local storage did not respond. Restart Noyce and retry.";

/// Why an agent that speaks ACP is not run where nobody sees its permission questions.
pub(crate) const ACP_NEEDS_A_CHAT: &str = "This agent speaks the Agent Client Protocol and asks for its permissions in a chat, so it cannot run here on its own. Pick another agent, or leave the acp part out of its command.";

/// Whether `generic-cli:<id>` names an agent whose whole command Noyce knows: a plugin's, or one
/// that speaks ACP.
pub(crate) fn is_preset(id: &str) -> bool {
    id.starts_with("plugin:") || noyce_core::acp::known(id).is_some()
}

fn message(status: StatusCode, text: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"message": text})))
}

fn command(program: &str, args: &[String]) -> Result<LaunchCommand, &'static str> {
    check_command(program, args)?;
    let path = noyce_platform::executables::resolve_terminal_executable(program)
        .ok_or("The command could not be found or is not executable. Install the CLI on PATH or enter the full executable path.")?;
    Ok(LaunchCommand {
        executable: path.to_string_lossy().into_owned(),
        arguments: args.to_vec(),
    })
}

/// The command and arguments are well formed and ask for no permission bypass. Where the
/// program is (this computer or a WSL distro) is checked at launch.
fn check_command(program: &str, args: &[String]) -> Result<(), &'static str> {
    if program.is_empty()
        || program.contains('\0')
        || args.iter().any(|arg| {
            arg.contains('\0')
                || matches!(
                    arg.split('=')
                        .next()
                        .unwrap_or_default()
                        .to_ascii_lowercase()
                        .as_str(),
                    "--dangerously-skip-permissions"
                        | "--dangerously-bypass-approvals-and-sandbox"
                        | "--yolo"
                        | "--allow-all"
                        | "--approve-all"
                )
        })
    {
        return Err(
            "The command or arguments are invalid or bypass permissions. Enter an executable and remove invalid arguments or bypass flags.",
        );
    }
    Ok(())
}

pub(crate) fn validate(profile: &Profile) -> Result<(), &'static str> {
    if profile.name.trim().is_empty()
        || profile.name.chars().count() > 80
        || profile.icon.chars().count() > 4
    {
        return Err(
            "The profile name or icon is invalid. Enter a name of 1 to 80 characters and an optional mark of up to 4 characters.",
        );
    }
    let directory = profile.directory.replace('\\', "/");
    if FsPath::new(&directory)
        .components()
        .any(|part| !matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return Err(
            "The working directory must stay inside the workspace. Enter a relative folder without parent segments.",
        );
    }
    if profile.env.iter().any(|(key, value)| {
        key.is_empty()
            || key.contains(['=', '\0'])
            || value.contains('\0')
            || ["NOYCE_", "GNOMCODE_"]
                .iter()
                .any(|prefix| key.to_ascii_uppercase().starts_with(prefix))
    }) {
        return Err(
            "An environment override is invalid or reserved. Use a nonempty variable name without equals signs and remove reserved NOYCE variables.",
        );
    }
    if !profile.mcp_config_flag.is_empty()
        && !noyce_pty::agent_tools::valid_mcp_flag(&profile.mcp_config_flag)
    {
        return Err(
            "The MCP config option is invalid. Enter one option such as --mcp-config, or leave it empty.",
        );
    }
    check_command(&profile.command, &profile.args)?;
    if let Some((program, args)) = profile.resume.split_first() {
        check_command(program, args)?;
    }
    Ok(())
}

/// Keeps the automation report at the worktree root when a profile starts in a subfolder.
pub(crate) fn automation_prompt(profile: &Profile, prompt: &str) -> String {
    let depth = profile
        .directory
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .count();
    if depth == 0 {
        return prompt.to_owned();
    }
    format!(
        "{prompt}\n\nThis CLI profile starts in a subfolder. Write the automation summary to {}{} relative to this working folder (the worktree root).",
        "../".repeat(depth),
        crate::automation_runs::MACHINE_REPORT
    )
}

/// Saved CLI profiles and locally installed presets shared by HTTP and MCP discovery.
pub(crate) async fn list_profiles_and_presets(
    db: &Arc<tokio::sync::Mutex<Database>>,
) -> Result<(Vec<Value>, Vec<Value>), &'static str> {
    let profiles = db
        .lock()
        .await
        .generic_cli_profiles()
        .map_err(|_| STORE_ERROR)?;
    // Blocking: PATH lookups, so off the async workers.
    let presets = tokio::task::spawn_blocking(|| {
        noyce_pty::discover_generic_clis().into_iter().map(|preset| {
            json!({"id": preset.id, "name": preset.name, "binary": preset.binary,
                "args": noyce_core::acp::known(&preset.binary).map_or(&[][..], |agent| agent.args),
                "installed": noyce_platform::executables::resolve_terminal_executable(&preset.binary).is_some()})
        }).collect::<Vec<_>>()
    })
    .await
    .map_err(|_| STORE_ERROR)?;
    Ok((profiles, presets))
}

pub(super) async fn get_profiles(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token).map_err(|s| message(s, "Could not open CLI profiles because the console is unauthorized. Reopen the desktop console."))?;
    let (profiles, presets) = list_profiles_and_presets(&state.db)
        .await
        .map_err(|err| message(StatusCode::INTERNAL_SERVER_ERROR, err))?;
    Ok(Json(json!({"profiles": profiles, "presets": presets})))
}

pub(super) async fn save_profile(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(mut profile): Json<Profile>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token).map_err(|s| message(s, "Could not save the profile because the console is unauthorized. Reopen the desktop console."))?;
    validate(&profile).map_err(|error| message(StatusCode::BAD_REQUEST, error))?;
    // Without WSL the program must be on this computer. With WSL distros it may be installed in
    // one of them instead; each launch looks for it where its folder is.
    // Blocking: `reg.exe` and PATH lookups, so off the async workers.
    let has_remote = !crate::ssh::load_targets(&*state.db.lock().await).is_empty();
    let checking = profile.clone();
    tokio::task::spawn_blocking(move || {
        if has_remote || !noyce_platform::wsl::registered_distros().is_empty() {
            return Ok(());
        }
        command(&checking.command, &checking.args).and_then(|_| {
            match checking.resume.split_first() {
                Some((program, args)) => command(program, args).map(|_| ()),
                None => Ok(()),
            }
        })
    })
    .await
    .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?
    .map_err(|error| message(StatusCode::BAD_REQUEST, error))?;
    let db = state.db.lock().await;
    let mut rows = db
        .generic_cli_profiles()
        .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    if profile.id.is_empty() {
        profile.id = format!("cli-{}", crate::unique_id::unique_nanos());
        rows.push(
            serde_json::to_value(&profile)
                .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?,
        );
    } else {
        let row = rows.iter_mut().find(|row| row["id"] == profile.id).ok_or_else(|| message(StatusCode::NOT_FOUND, "Could not update the profile because it no longer exists. Reload Settings and create a new profile."))?;
        *row = serde_json::to_value(&profile)
            .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    }
    db.save_generic_cli_profiles(&rows)
        .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    Ok(Json(json!(profile)))
}

pub(crate) fn load(db: &Database, id: Option<&str>) -> Result<Profile, &'static str> {
    // A plugin's agent preset: only while the plugin is on and its command is the approved one.
    if let Some(plugin_agent) = id.filter(|id| id.starts_with("plugin:")) {
        return crate::plugins::agent_profile(plugin_agent).ok_or(
            "This plugin agent is turned off or changed since you approved it. Open Settings > Plugins, turn the plugin on and review it, then try again.",
        );
    }
    if let Some(agent) = id.and_then(noyce_core::acp::known) {
        return Ok(Profile {
            id: agent.program.to_owned(),
            name: agent.name.to_owned(),
            command: agent.program.to_owned(),
            args: agent.args.iter().map(|arg| (*arg).to_owned()).collect(),
            ..Profile::default()
        });
    }
    let rows = db.generic_cli_profiles().map_err(|_| STORE_ERROR)?;
    let row = rows
        .into_iter()
        .find(|row| row["id"].as_str() == id)
        .ok_or("The CLI profile is missing. Select a saved profile in Settings and try again.")?;
    serde_json::from_value(row).map_err(
        |_| "The saved CLI profile is invalid. Create a new profile in Settings and try again.",
    )
}

pub(crate) fn prepare(
    profile: Profile,
    workspace: &FsPath,
    resume: bool,
) -> Result<GenericLaunch, String> {
    prepare_with(profile, workspace, resume, |distro, program| {
        noyce_platform::wsl::find_programs(distro, &[program])
    })
}

/// [`prepare`] with the distro lookup given, so a WSL launch can be tested without `wsl.exe`.
/// In a WSL folder the profile runs inside the distro: its program is found there (by name or
/// Linux path, in the login shell's PATH and the install folders) and started by absolute path
/// with its folder on PATH (first when the login PATH lacks it), in the profile's folder as a Linux path, with its arguments
/// and environment.
fn prepare_with(
    profile: Profile,
    workspace: &FsPath,
    resume: bool,
    find: impl FnOnce(&str, &str) -> Option<noyce_core::agent_cli::CliScan>,
) -> Result<GenericLaunch, String> {
    validate(&profile)?;
    let acp =
        noyce_core::acp::speaks(&profile.command, &profile.args).then(|| noyce_pty::AcpAgent {
            name: profile.name.trim().to_owned(),
            profile: profile.id.clone(),
        });
    let (program, args) = if resume && acp.is_none() {
        let (program, args) = profile.resume.split_first().ok_or(
            "This profile has no resume command. Add one in Settings or start a new session.",
        )?;
        (program.as_str(), args)
    } else {
        (profile.command.as_str(), profile.args.as_slice())
    };
    let mcp = if profile.mcp_config_flag.is_empty() {
        noyce_pty::agent_tools::GenericMcp::Unsupported
    } else {
        noyce_pty::agent_tools::GenericMcp::ConfigFlag(profile.mcp_config_flag.clone())
    };
    let env: Vec<(String, String)> = profile.env.into_iter().collect();
    let Some((distro, root)) = noyce_pty::wsl::target(workspace) else {
        let cwd = working_folder(workspace, &profile.directory)
            .ok_or("The working directory is unavailable or outside the workspace. Check the profile folder and try again.")?;
        return Ok(GenericLaunch {
            command: command(program, args)?,
            cwd,
            env,
            mcp,
            screen_agent: None,
            acp,
        });
    };
    if is_windows_program(program) {
        return Err(format!(
            "This profile points at a Windows program ({program}), which cannot run inside {distro}. Enter the program's Linux path or its name as installed in {distro}, then try again."
        ));
    }
    let folder: Vec<&str> = profile
        .directory
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    if folder.contains(&"..") {
        return Err("The working directory must stay inside the workspace. Enter a relative folder without parent segments.".into());
    }
    let linux_cwd = std::iter::once(root.trim_end_matches('/'))
        .chain(folder.iter().copied())
        .collect::<Vec<_>>()
        .join("/");
    let scan = find(&distro, program).filter(|scan| scan.get(program).is_some()).ok_or_else(|| {
        format!(
            "{program} was not found in {distro}. Install it there, or enter its full Linux path in the profile, then try again."
        )
    })?;
    let inner = LaunchCommand {
        executable: program.to_owned(),
        arguments: args.to_vec(),
    };
    let command = noyce_pty::wsl::wrap_resolved(&distro, &linux_cwd, &inner, &env, Some(&scan))
        .map_err(|_| "The working directory is outside the workspace. Check the profile folder and try again.".to_owned())?;
    Ok(GenericLaunch {
        command,
        // The share path: the launch keeps `wsl.exe --cd` and attaches Noyce's tools the WSL way.
        cwd: folder
            .iter()
            .fold(workspace.to_path_buf(), |path, part| path.join(part)),
        env: Vec::new(),
        mcp,
        screen_agent: None,
        acp,
    })
}

/// A Windows program path (`C:\tool.exe`, `\\server\share\tool`, or `/mnt/c/...` from inside
/// WSL): it cannot run as the profile's program inside a distro.
pub(crate) fn is_windows_program(program: &str) -> bool {
    let bytes = program.as_bytes();
    (bytes.len() > 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || program.starts_with("\\\\")
        || noyce_core::agent_cli::windows_drive_mount(program)
}

fn working_folder(workspace: &FsPath, relative: &str) -> Option<PathBuf> {
    let root = workspace.canonicalize().ok()?;
    let cwd = root.join(relative).canonicalize().ok()?;
    (cwd.starts_with(&root) && cwd.is_dir()).then_some(cwd)
}

// The same session ID identifies the PTY, conversation and workspace activity.
/// The launch itself, needing only the database so lead-chat workers use the same path.
pub(crate) async fn launch_with_db(
    db: std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    request: super::LaunchSessionRequest,
) -> Result<axum::response::Response, StatusCode> {
    use noyce_core::{
        ActivityEvent, ActivityKind, AgentId, Project, Session, SessionState, Surface,
    };
    let repo = FsPath::new(&request.repo_path);
    let refuse = |text: &str| message(StatusCode::UNPROCESSABLE_ENTITY, text).into_response();
    // A WSL folder is checked by `wsl.exe --cd`; probing the share here could boot the distro.
    if !repo.is_absolute() || (noyce_pty::wsl::target(repo).is_none() && !repo.is_dir()) {
        return Ok(refuse(
            "The workspace folder is unavailable to the native CLI. Choose an existing folder.",
        ));
    }
    let profile = match load(&*db.lock().await, request.profile_id.as_deref()) {
        Ok(profile) => profile,
        Err(error) => return Ok(refuse(error)),
    };
    let resume = request.agent == "generic-cli-resume";
    let stamp = chrono::Utc::now();
    let (id, prepared) = match request.prepared.clone() {
        Some(record) => (record.session_id.clone(), Some(record)),
        None => (
            format!("generic-cli-{}", crate::unique_id::unique_nanos()),
            None,
        ),
    };
    let isolated = match match prepared {
        Some(record) => Ok(Some(record)),
        None => {
            crate::worktree_api::prepare_launch(
                repo,
                &id,
                request.worktree,
                request.worktree_branch.as_deref(),
            )
            .await
        }
    } {
        Ok(record) => record,
        Err(error) => return Ok(message(error.status(), &error.to_string()).into_response()),
    };
    let workspace = isolated
        .as_ref()
        .map_or(repo, |tree| FsPath::new(&tree.cwd));
    let title = noyce_core::redact::redact_chat_content(
        format!("{} {}", profile.icon, profile.name).trim(),
    );
    // In a WSL folder this scans the distro (`wsl.exe`): off the async workers that answer /health.
    let folder = workspace.to_path_buf();
    let launch_ready = tokio::task::spawn_blocking(move || prepare(profile, &folder, resume))
        .await
        .unwrap_or_else(|_| Err("Could not prepare the CLI profile. Try again.".to_owned()));
    let failure = match launch_ready {
        Ok(launch) => match noyce_pty::launch_generic_session(&id, workspace, &launch, None).await {
            Ok(record) => {
                let workspace = workspace.to_string_lossy();
                let mut body = json!({"session_id": id});
                if let (Some(tree), Some(fields)) = (&isolated, body.as_object_mut())
                    && let Value::Object(extra) = crate::worktree_api::fields(tree)
                {
                    fields.extend(extra);
                }
                // A chat like any other: its history comes from the log its host writes, and
                // the first message names it.
                if launch.acp.is_some() {
                    let saved = db
                        .lock()
                        .await
                        .save_conversation_launch(&id, "acp", &workspace, None);
                    if saved.is_err() {
                        let _ = noyce_pty::stop_session(&id).await;
                        if !request.keep_tree
                            && let Some(tree) = &isolated
                        {
                            crate::worktree_api::abort_launch(tree).await;
                        }
                        return Ok(message(StatusCode::INTERNAL_SERVER_ERROR, NOT_SAVED).into_response());
                    }
                    return Ok(Json(body).into_response());
                }
                let project = Project::from_origin(None, &request.repo_path, None);
                let started_at = chrono::DateTime::parse_from_rfc3339(&record.started_at)
                    .map_or(stamp, |time| time.to_utc());
                let session = Session {
                    id: id.clone(),
                    agent: AgentId::GenericCli,
                    surface: Surface::Cli,
                    project_id: project.id.clone(),
                    parent_session_id: None,
                    model: None,
                    title: Some(title),
                    state: SessionState::Idle,
                    pid: Some(record.child_pid),
                    started_at,
                    last_event_at: started_at,
                };
                let checkpoint = noyce_store::SourceCheckpoint {
                    file_path: id.clone(),
                    last_read_offset: 0,
                    file_size: 0,
                    fingerprint: id.clone(),
                    last_ingested_at: stamp,
                };
                let activity = ActivityEvent {
                    session_id: id.clone(),
                    timestamp: started_at,
                    kind: ActivityKind::ToolStart,
                    tool_name: None,
                    summary_redacted: Some("CLI session started".into()),
                    duration_ms: None,
                };
                let saved = {
                    let mut db = db.lock().await;
                    db.commit_batch(
                        std::slice::from_ref(&project),
                        std::slice::from_ref(&session),
                        &[],
                        std::slice::from_ref(&activity),
                        &[],
                        &checkpoint,
                    )
                    .and_then(|()| {
                        db.save_conversation_launch(&id, "generic-cli", &workspace, None)
                    })
                    .and_then(|()| db.record_session_cwd(&id, &workspace))
                };
                if saved.is_err() {
                    let stopped = noyce_pty::stop_session(&id).await.is_ok();
                    if stopped
                        && !request.keep_tree
                        && let Some(tree) = &isolated
                    {
                        crate::worktree_api::abort_launch(tree).await;
                    }
                    return Ok(message(StatusCode::INTERNAL_SERVER_ERROR, NOT_SAVED).into_response());
                }
                tokio::spawn(async move {
                    let exit = loop {
                        if let Some(exit) = noyce_pty::read_exit_info(&id) {
                            break Some(exit);
                        }
                        if !noyce_pty::is_pid_alive(record.host_pid) {
                            break None;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    };
                    let end = exit
                        .as_ref()
                        .and_then(|info| chrono::DateTime::parse_from_rfc3339(&info.at).ok())
                        .map_or_else(chrono::Utc::now, |time| time.to_utc());
                    let summary = match exit.and_then(|info| info.exit_code) {
                        Some(code) => format!("CLI session ended with exit code {code}"),
                        None => "CLI session ended. Exit code not reported.".into(),
                    };
                    let duration = (end - started_at).num_milliseconds().max(0);
                    if db
                        .lock()
                        .await
                        .finish_generic_cli_session(&id, end, &summary, duration)
                        .is_err()
                    {
                        tracing::warn!("Could not record generic CLI exit activity");
                    }
                });
                return Ok(Json(body).into_response());
            }
            // A host that could not start the program says why (see `startup_error`).
            Err(noyce_pty::Error::Process(reason)) => format!("The CLI could not start: {reason}"),
            Err(_) => {
                "The CLI could not start because its terminal process failed to open. Run the preview in your terminal to check the command and arguments, then retry.".to_owned()
            }
        },
        Err(error) => error,
    };
    if !request.keep_tree
        && let Some(tree) = &isolated
    {
        crate::worktree_api::abort_launch(tree).await;
    }
    Ok(refuse(&failure))
}

const NOT_SAVED: &str =
    "The CLI session could not be saved because local storage failed. Restart Noyce and retry.";

/// Starts the agent of a chat that speaks ACP again, on the same conversation (`native`, its own
/// id). The log of the chat names the profile it ran.
pub(crate) async fn reopen(
    db: &tokio::sync::Mutex<Database>,
    host: &str,
    native: &str,
    workspace: &FsPath,
) -> Result<noyce_pty::SessionRecord, String> {
    let profile = noyce_pty::acp_log::saved_profile(native)
        .ok_or("Noyce no longer has the record of this chat. Start a new chat.")?;
    let profile = load(&*db.lock().await, Some(&profile))?;
    let folder = workspace.to_path_buf();
    let launch = tokio::task::spawn_blocking(move || prepare(profile, &folder, false))
        .await
        .map_err(|_| "Could not prepare the CLI profile. Try again.".to_owned())??;
    if launch.acp.is_none() {
        return Err("This agent's command no longer starts it with the Agent Client Protocol, so the chat cannot go on. Start a new chat.".to_owned());
    }
    noyce_pty::launch_generic_session(host, workspace, &launch, Some(native))
        .await
        .map_err(|error| match error {
            noyce_pty::Error::Process(reason) => reason,
            other => other.to_string(),
        })
}

/// Starts the profile's agent again in the worktree of `chat`, which stays whatever happens: with
/// the profile's resume command when it has one.
pub(crate) async fn start_again(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    chat: &str,
    profile: &str,
) -> Result<(), String> {
    let tree = crate::worktree_session::load_record(&crate::worktree_session::managed_root(), chat)
        .ok_or("The worker's folder is gone, so it cannot go on. Start a new worker.")?;
    let resumes = !load(&*db.lock().await, Some(profile))?.resume.is_empty();
    let request = super::LaunchSessionRequest {
        agent: if resumes {
            "generic-cli-resume"
        } else {
            "generic-cli"
        }
        .to_owned(),
        repo_path: tree.repo.clone(),
        model: None,
        effort: None,
        worktree: false,
        worktree_branch: None,
        profile_id: Some(profile.to_owned()),
        prepared: Some(tree),
        keep_tree: true,
    };
    let failed = "The CLI agent could not be started. Check its profile in Settings and try again.";
    let response = launch_with_db(std::sync::Arc::clone(db), request)
        .await
        .map_err(|_| failed.to_owned())?;
    if response.status().is_success() {
        return Ok(());
    }
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap_or_default();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or_default();
    Err(body["message"].as_str().unwrap_or(failed).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_profile_can_be_saved_for_a_program_only_on_an_ssh_machine() {
        const CHILD: &str = "NOYCE_REMOTE_PROFILE_SAVE_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "api::generic_cli::tests::a_profile_can_be_saved_for_a_program_only_on_an_ssh_machine", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).env("NOYCE_DISABLE_WSL", "1")
                .status().expect("isolated process");
            assert!(status.success());
            return;
        }
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        db.lock()
            .await
            .conn_execute_pref(
                "ssh_targets",
                r#"[{"id":"vm","host":"vm.example","cwd":"/srv/app"}]"#,
            )
            .expect("machine");
        let state = AppState {
            db: db.clone(),
            bearer_token: "test".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        };
        let mut headers = HeaderMap::new();
        headers.insert("authorization", "Bearer test".parse().expect("header"));
        let profile = Profile {
            name: "Remote agent".into(),
            command: "/opt/remote-only-agent/bin/agent".into(),
            ..Default::default()
        };
        let saved = save_profile(headers, State(state), Json(profile)).await;
        assert!(
            saved.is_ok(),
            "The program is looked up on the chosen machine at launch"
        );
        assert_eq!(
            db.lock()
                .await
                .generic_cli_profiles()
                .expect("profiles")
                .len(),
            1
        );
    }

    /// Noyce notices from the command that an agent speaks ACP, and knows the whole command of
    /// the ones whose documentation says it.
    #[test]
    fn an_agent_that_speaks_acp_is_noticed_by_its_command() {
        let mut profile = Profile {
            id: "cli-7".into(),
            name: " Mine ".into(),
            command: std::env::current_exe()
                .expect("test binary")
                .to_string_lossy()
                .into_owned(),
            args: vec!["acp".into()],
            ..Profile::default()
        };
        let dir = tempfile::tempdir().expect("workspace");
        let launch = prepare(profile.clone(), dir.path(), false).expect("launch");
        let acp = launch.acp.expect("acp");
        assert_eq!((acp.name.as_str(), acp.profile.as_str()), ("Mine", "cli-7"));
        // It goes on with its own conversation, so it needs no resume command.
        let again = prepare(profile.clone(), dir.path(), true).expect("launch");
        assert_eq!(again.command.arguments, ["acp"]);
        profile.args = vec!["chat".into()];
        let launch = prepare(profile, dir.path(), false).expect("launch");
        assert!(launch.acp.is_none());

        let db = Database::open_in_memory().expect("db");
        for agent in noyce_core::acp::KNOWN {
            assert!(is_preset(agent.program));
            let known = load(&db, Some(agent.program)).ok().expect("known agent");
            assert_eq!(known.name, agent.name);
            assert_eq!(known.args, agent.args);
        }
        assert!(!is_preset("aider") && load(&db, Some("aider")).is_err());
    }

    #[test]
    fn automation_reports_stay_at_the_root_for_profile_subfolders() {
        let mut profile = Profile {
            name: "Checks".into(),
            command: "fixture".into(),
            directory: r"tools\checks".into(),
            ..Default::default()
        };
        assert!(
            automation_prompt(&profile, "Run checks").contains("../../.noyce/automation/REPORT.md")
        );
        assert!(validate(&profile).is_ok());
        profile.directory = r"tools\..\..".into();
        assert!(validate(&profile).is_err());
    }

    #[test]
    fn validates_profile_and_preserves_launch_arguments() {
        let mut profile = Profile {
            name: "Test".into(),
            command: std::env::current_exe()
                .expect("test binary")
                .to_string_lossy()
                .into_owned(),
            args: vec!["two words".into(), String::new(), "literal;value".into()],
            ..Profile::default()
        };
        let dir = tempfile::tempdir().expect("workspace");
        let launch = prepare(profile.clone(), dir.path(), false).expect("valid launch");
        assert_eq!(launch.command.arguments, profile.args);
        assert_eq!(launch.mcp, noyce_pty::agent_tools::GenericMcp::Unsupported);
        let mut with_flag = profile.clone();
        with_flag.mcp_config_flag = "--mcp-config".into();
        let launch = prepare(with_flag.clone(), dir.path(), false).expect("valid launch");
        assert_eq!(
            launch.mcp,
            noyce_pty::agent_tools::GenericMcp::ConfigFlag("--mcp-config".into())
        );
        with_flag.mcp_config_flag = "--x; rm".into();
        assert!(validate(&with_flag).is_err());
        profile.directory = "../outside".into();
        assert!(validate(&profile).is_err());
        assert!(command("noyce-missing-cli-fixture", &[]).is_err());
        assert!(command(&profile.command, &["--yolo=true".into()]).is_err());
    }

    /// A CLI profile in a WSL folder runs inside the distro. The distro scan runs here in a real
    /// login `sh` with a temporary home; the command `wsl.exe` would run after `--exec` is then run
    /// here too. A program name and an absolute Linux path both start with the profile's
    /// arguments and environment; a Windows program is refused with the reason.
    #[cfg(unix)]
    #[test]
    fn a_profile_in_a_wsl_folder_runs_inside_the_distro() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().expect("home");
        let put = |file: &FsPath| {
            std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
            std::fs::write(file, "#!/bin/sh\necho \"$PWD|$PROFILE_VAR|$*\"\n").expect("write");
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).expect("mode");
        };
        put(&home.path().join(".local/bin/mytool"));
        let absolute = home.path().join("opt/tools/othertool");
        put(&absolute);
        let find = |distro: &str, program: &str| {
            let args = noyce_platform::wsl::scan_args(distro, [program]).expect("args");
            let out = std::process::Command::new(&args[3])
                .args(&args[4..])
                .env("HOME", home.path())
                .env_remove("NVM_DIR")
                .env("PATH", "/usr/bin:/bin")
                .output()
                .expect("sh");
            noyce_core::agent_cli::parse_scan(&String::from_utf8_lossy(&out.stdout))
        };
        let workspace = FsPath::new(r"\\wsl.localhost\Ubuntu\home\a\p");
        let folder = tempfile::tempdir().expect("folder");
        let folder = folder.path().canonicalize().expect("real path");
        for program in ["mytool".to_owned(), absolute.to_string_lossy().into_owned()] {
            let profile = Profile {
                name: "Tool".into(),
                command: program.clone(),
                args: vec!["two words".into(), "--flag".into()],
                directory: "sub".into(),
                env: [("PROFILE_VAR".to_owned(), "set here".to_owned())].into(),
                ..Profile::default()
            };
            let launch = prepare_with(profile, workspace, false, find).expect("launch");
            assert_eq!(launch.command.executable, "wsl.exe");
            let args = &launch.command.arguments;
            assert_eq!(
                args[..5],
                ["-d", "Ubuntu", "--cd", "/home/a/p/sub", "--exec"]
            );
            assert_eq!(launch.cwd, workspace.join("sub"));
            let exec = &args[5..];
            assert!(
                exec.iter()
                    .any(|arg| arg.starts_with("PATH=") && arg.contains("/usr/bin")),
                "{exec:?}"
            );
            let ran = std::process::Command::new(&exec[0])
                .args(&exec[1..])
                .current_dir(&folder)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()
                .expect("run");
            assert_eq!(
                String::from_utf8_lossy(&ran.stdout).trim(),
                format!("{}|set here|two words --flag", folder.display()),
                "{program}"
            );
        }
        for windows in [r"C:\Tools\tool.exe", "/mnt/c/Tools/tool.exe"] {
            let profile = Profile {
                name: "Tool".into(),
                command: windows.into(),
                ..Profile::default()
            };
            let refused = prepare_with(profile, workspace, false, find)
                .err()
                .expect("refused");
            assert!(
                refused.contains("Windows program") && refused.contains("Ubuntu"),
                "{refused}"
            );
        }
        let profile = Profile {
            name: "Tool".into(),
            command: "not-installed-tool".into(),
            ..Profile::default()
        };
        let missing = prepare_with(profile, workspace, false, find)
            .err()
            .expect("missing");
        assert!(
            missing.contains("not-installed-tool was not found in Ubuntu"),
            "{missing}"
        );
    }
}
