//! Local profiles for terminal-only coding agents.

use super::*;
use noyce_adapters::generic_cli::Profile;
use noyce_pty::{GenericLaunch, LaunchCommand};
use std::path::{Component, Path as FsPath, PathBuf};

const STORE_ERROR: &str =
    "Could not access CLI profiles because local storage did not respond. Restart Noyce and retry.";

fn message(status: StatusCode, text: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({"message": text})))
}

fn command(program: &str, args: &[String]) -> Result<LaunchCommand, &'static str> {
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
                    "--dangerously-skip-permissions" | "--yolo" | "--allow-all" | "--approve-all"
                )
        })
    {
        return Err(
            "The command or arguments are invalid or bypass permissions. Enter an executable and remove invalid arguments or bypass flags.",
        );
    }
    let path = noyce_platform::executables::resolve_terminal_executable(program)
        .ok_or("The command could not be found or is not executable. Install the CLI on PATH or enter the full executable path.")?;
    Ok(LaunchCommand {
        executable: path.to_string_lossy().into_owned(),
        arguments: args.to_vec(),
    })
}

fn validate(profile: &Profile) -> Result<(), &'static str> {
    if profile.name.trim().is_empty()
        || profile.name.chars().count() > 80
        || profile.icon.chars().count() > 4
    {
        return Err(
            "The profile name or icon is invalid. Enter a name of 1 to 80 characters and an optional mark of up to 4 characters.",
        );
    }
    if FsPath::new(&profile.directory)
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
    command(&profile.command, &profile.args)?;
    if let Some((program, args)) = profile.resume.split_first() {
        command(program, args)?;
    }
    Ok(())
}

pub(super) async fn get_profiles(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token).map_err(|s| message(s, "Could not open CLI profiles because the console is unauthorized. Reopen the desktop console."))?;
    let profiles = state
        .db
        .lock()
        .await
        .generic_cli_profiles()
        .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    Ok(Json(
        json!({"profiles": profiles, "presets": noyce_pty::discover_generic_clis().into_iter().map(|preset| {
        json!({"id": preset.id, "name": preset.name, "binary": preset.binary,
            "installed": noyce_platform::executables::resolve_terminal_executable(&preset.binary).is_some()})
    }).collect::<Vec<_>>()}),
    ))
}

pub(super) async fn save_profile(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(mut profile): Json<Profile>,
) -> Result<Json<Value>, (StatusCode, Json<Value>)> {
    validate_auth(&headers, &state.bearer_token).map_err(|s| message(s, "Could not save the profile because the console is unauthorized. Reopen the desktop console."))?;
    validate(&profile).map_err(|error| message(StatusCode::BAD_REQUEST, error))?;
    let db = state.db.lock().await;
    let mut rows = db
        .generic_cli_profiles()
        .map_err(|_| message(StatusCode::INTERNAL_SERVER_ERROR, STORE_ERROR))?;
    if profile.id.is_empty() {
        profile.id = format!(
            "cli-{}",
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        );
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

pub(super) fn load(db: &Database, id: Option<&str>) -> Result<Profile, &'static str> {
    // A plugin's agent preset: only while the plugin is on and its command is the approved one.
    if let Some(plugin_agent) = id.filter(|id| id.starts_with("plugin:")) {
        return crate::plugins::agent_profile(plugin_agent).ok_or(
            "This plugin agent is turned off or changed since you approved it. Open Settings > Plugins, turn the plugin on and review it, then try again.",
        );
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

pub(super) fn prepare(
    profile: Profile,
    workspace: &FsPath,
    resume: bool,
) -> Result<GenericLaunch, &'static str> {
    validate(&profile)?;
    let (program, args) = if resume {
        let (program, args) = profile.resume.split_first().ok_or(
            "This profile has no resume command. Add one in Settings or start a new session.",
        )?;
        (program.as_str(), args)
    } else {
        (profile.command.as_str(), profile.args.as_slice())
    };
    let cwd = working_folder(workspace, &profile.directory)
        .ok_or("The working directory is unavailable or outside the workspace. Check the profile folder and try again.")?;
    let mcp = if profile.mcp_config_flag.is_empty() {
        noyce_pty::agent_tools::GenericMcp::Unsupported
    } else {
        noyce_pty::agent_tools::GenericMcp::ConfigFlag(profile.mcp_config_flag)
    };
    Ok(GenericLaunch {
        command: command(program, args)?,
        cwd,
        env: profile.env.into_iter().collect(),
        mcp,
        screen_agent: None,
    })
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
    if !repo.is_absolute() || noyce_pty::wsl::target(repo).is_some() || !repo.is_dir() {
        return Ok(refuse(
            "The workspace folder is unavailable to the native CLI. Choose an existing folder on this computer.",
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
            format!(
                "generic-cli-{}",
                stamp.timestamp_nanos_opt().unwrap_or_default()
            ),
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
    let failure = match prepare(profile, workspace, resume) {
        Ok(launch) => match noyce_pty::launch_generic_session(&id, workspace, &launch).await {
            Ok(record) => {
                let workspace = workspace.to_string_lossy();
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
                    if stopped && let Some(tree) = &isolated {
                        crate::worktree_api::abort_launch(tree).await;
                    }
                    return Ok(message(StatusCode::INTERNAL_SERVER_ERROR, "The CLI session could not be saved because local storage failed. Restart Noyce and retry.").into_response());
                }
                let mut body = json!({"session_id": id});
                if let (Some(tree), Some(fields)) = (&isolated, body.as_object_mut())
                    && let Value::Object(extra) = crate::worktree_api::fields(tree)
                {
                    fields.extend(extra);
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
            Err(_) => {
                "The CLI could not start because its terminal process failed to open. Run the preview in your terminal to check the command and arguments, then retry."
            }
        },
        Err(error) => error,
    };
    if let Some(tree) = &isolated {
        crate::worktree_api::abort_launch(tree).await;
    }
    Ok(refuse(failure))
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
