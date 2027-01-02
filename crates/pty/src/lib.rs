//! Agent launch validation, independent session hosting, and terminal sessions.

pub mod acp_approvals;
pub mod acp_log;
pub mod agent_tools;
pub mod claude_token;
mod claude_trust;
pub mod codex_app_server;
mod command_output;
mod history;
pub mod mcp_servers;
pub mod protocol_host;
mod reflow;
mod web_access;
mod worktree_ports;
mod writing;
pub mod wsl;
pub use command_output::command_output;
pub use web_access::{
    WEB_ACCESS_ENV, set_web_enabled, web_access_env, web_allowed, web_args, web_enabled,
};
pub use worktree_ports::worktree_lane;
pub use writing::{Written, written};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use thiserror::Error;
use tokio::sync::broadcast;
#[cfg(test)]
mod environment_tests;

/// Error type for PTY operations.
#[derive(Debug, Error)]
pub enum Error {
    /// Native startup or approval must finish before accepting chat input.
    #[error(
        "The agent is starting or needs native approval. Open Agent terminal, finish setup, then retry. Your draft is preserved."
    )]
    NotReady,
    /// Workspace does not exist.
    #[error("workspace directory does not exist: {0}")]
    WorkspaceNotFound(String),
    /// Agent is not supported.
    #[error("unsupported agent: {0}")]
    UnsupportedAgent(String),
    /// Model argument is invalid or unsafe.
    #[error("invalid or unsafe model argument: {0}")]
    InvalidModel(String),
    /// Generic CLI executable or argument is unsafe.
    #[error("unsafe CLI argument: {0}")]
    UnsafeFlag(String),
    /// I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// Serialization error.
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    /// Session not found.
    #[error("session not found: {0}")]
    SessionNotFound(String),
    /// Process failure.
    #[error("process error: {0}")]
    Process(String),
    /// The agent's CLI is not installed where the chat runs; says how to install it.
    #[error("{0}")]
    NotInstalled(String),
}

/// Why `agent` cannot start for `repo`: its CLI (or terminal agent) is not installed on this
/// computer, or in the WSL distro that holds the folder (found by a scan, which may start the
/// distro). `None` when it is there, when the agent has no CLI of its own (a shell), or when a
/// distro could not be checked, so the launch itself reports what happened. Blocking.
#[must_use]
pub fn missing_cli(agent: &str, repo: &Path) -> Option<String> {
    check_cli(agent, repo).err()
}

/// [`missing_cli`], keeping on success the distro scan that found the program, so the session
/// host starts it from there without scanning again.
fn check_cli(
    agent: &str,
    repo: &Path,
) -> Result<Option<std::sync::Arc<noyce_core::agent_cli::CliScan>>, String> {
    let Some(program) = agent
        .strip_prefix("generic-cli:")
        .or_else(|| noyce_core::agent_cli::find(agent).map(|cli| cli.binary))
    else {
        return Ok(None);
    };
    if let Some((distro, _)) = wsl::target(repo) {
        return match noyce_platform::wsl::cli_scan(&distro, program) {
            Some(scan) if scan.get(program).is_none() => Err(wsl::install_hint(program, &distro)),
            scan => Ok(scan),
        };
    }
    if binary_on_path(program) {
        Ok(None)
    } else {
        Err(not_installed_here(program))
    }
}

/// "<program> is not installed on this computer", with its install command when Noyce knows it.
fn not_installed_here(program: &str) -> String {
    noyce_core::agent_cli::find(program).map_or_else(
        || format!("{program} is not installed on this computer. Install it, then try again."),
        |cli| {
            cli.missing_message(
                "on this computer",
                noyce_platform::executables::current_os(),
            )
        },
    )
}

/// A validated agent executable and its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchCommand {
    /// Executable name.
    pub executable: String,
    /// Arguments supplied to the executable.
    pub arguments: Vec<String>,
}

fn validate_model_arg(model: &str) -> Result<(), Error> {
    if model.is_empty()
        || model.starts_with('-')
        || model.len() > 128
        || !model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/[]".contains(&byte))
    {
        return Err(Error::InvalidModel(model.to_owned()));
    }
    Ok(())
}

/// Validates a launch request and constructs the official agent command.
///
/// # Errors
/// Returns [`Error`] if workspace does not exist, agent is unsupported, or model contains unsafe flags.
pub fn launch_command(
    agent: &str,
    repo: &Path,
    model: Option<&str>,
) -> Result<LaunchCommand, Error> {
    // A WSL folder is checked by `wsl.exe --cd`; probing the share here could boot the distro.
    if wsl::target(repo).is_none() && !repo.is_dir() {
        return Err(Error::WorkspaceNotFound(repo.display().to_string()));
    }
    let executable = match agent {
        "claude" | "claude-code" => "claude".to_owned(),
        "codex" => "codex".to_owned(),
        "antigravity" | "agy" => "agy".to_owned(),
        "opencode" => "opencode".to_owned(),
        other if other.starts_with("generic-cli:") => {
            let bin = other.trim_start_matches("generic-cli:");
            // In a WSL folder the program runs inside the distro, so it is looked for there.
            let argv = if wsl::target(repo).is_some() {
                check_generic_argv(bin, &[])?
            } else {
                validate_generic_argv(bin, &[])?
            };
            return Ok(LaunchCommand {
                executable: argv.into_iter().next().unwrap_or_else(|| bin.to_owned()),
                arguments: Vec::new(),
            });
        }
        "terminal" | "shell" => {
            return Ok({
                let (executable, arguments) = noyce_platform::executables::terminal_shell();
                LaunchCommand {
                    executable,
                    arguments,
                }
            });
        }
        other => return Err(Error::UnsupportedAgent(other.to_owned())),
    };
    let mut arguments = Vec::new();
    // `@default` is the catalog's "provider default" entry, not a CLI model id: omit `--model`.
    if let Some(model) = model.filter(|model| *model != "@default") {
        validate_model_arg(model)?;
        arguments.extend(["--model".to_owned(), model.to_owned()]);
    }
    Ok(LaunchCommand {
        executable,
        arguments,
    })
}

/// Launch override a model switch sets when the agent it replaces was not in plan mode, so the
/// resumed agent keeps working as before instead of reopening in plan mode.
pub const RESUME_KEEPS_MODE_ENV: &str = "NOYCE_RESUME_KEEPS_MODE";

/// Launch override naming the mode a terminal Antigravity chat was in before it stopped
/// (`auto` or `accept-edits`), so the resumed agent reopens in that mode instead of plan mode.
pub const RESUME_MODE_ENV: &str = "NOYCE_RESUME_MODE";

/// Drops the plan mode a resume adds by default (see [`resume_command_with_model`]) when the
/// launch says the previous agent was not planning.
fn keep_resume_mode(
    mut launch: LaunchCommand,
    env_overrides: &[(String, String)],
) -> LaunchCommand {
    if env_overrides
        .iter()
        .any(|(key, value)| key == RESUME_KEEPS_MODE_ENV && value == "1")
        && let Some(at) = launch
            .arguments
            .windows(2)
            .position(|pair| pair[0] == "--mode" && pair[1] == "plan")
    {
        launch.arguments.drain(at..at + 2);
    } else if let Some(mode) = env_overrides
        .iter()
        .find(|(key, _)| key == RESUME_MODE_ENV)
        .map(|(_, value)| value.as_str())
        .filter(|mode| matches!(*mode, "auto" | "accept-edits"))
        && let Some(at) = launch
            .arguments
            .windows(2)
            .position(|pair| pair[0] == "--mode" && pair[1] == "plan")
    {
        launch.arguments[at + 1] = mode.to_owned();
    }
    launch
}

/// Codex's own option, for this launch only, not to ask at its start whether to update. The
/// question holds the first message until somebody answers it in the terminal.
pub const CODEX_NO_UPDATE_QUESTION: [&str; 2] = ["-c", "check_for_update_on_startup=false"];

fn launch_with_effort(
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    resume_id: Option<&str>,
    effort: Option<&str>,
) -> Result<LaunchCommand, Error> {
    let mut launch = match resume_id {
        Some(id) => resume_command_with_model(agent, repo, id, model)?,
        None => launch_command(agent, repo, model)?,
    };
    if agent == "codex" {
        launch
            .arguments
            .extend(CODEX_NO_UPDATE_QUESTION.map(str::to_owned));
    }
    if let Some(effort) = effort {
        validate_effort(agent, effort)?;
        if matches!(agent, "claude" | "claude-code") {
            launch.arguments.extend(["--effort".into(), effort.into()]);
        } else {
            launch
                .arguments
                .extend(["-c".into(), format!("model_reasoning_effort=\"{effort}\"")]);
        }
    }
    Ok(launch)
}

/// Arguments that let `agent` read one chat's attachment folder (kept in Noyce's data folder,
/// outside the project) without a permission prompt. Claude Code and Antigravity (`agy --help`
/// lists `--add-dir`) take it; Codex already reads outside its workspace and its `--add-dir`
/// would grant writes, and other agents are not known to accept it (an unknown flag would stop
/// every launch), so they get nothing. A WSL agent sees the Windows folder through `/mnt/<drive>`.
#[must_use]
pub fn attachment_access_args(agent: &str, repo: &Path, dir: &Path) -> Vec<String> {
    if !matches!(agent, "claude" | "claude-code" | "agy" | "antigravity") {
        return Vec::new();
    }
    // shortcut: assumes the default `/mnt` automount root; a distro with a custom
    // `automount.root` in wsl.conf is granted a `/mnt/...` path that does not exist there, so
    // the grant does nothing and the agent asks once before reading an attachment.
    let path = if wsl::target(repo).is_some() {
        match noyce_platform::wsl::windows_to_wsl_path(&dir.to_string_lossy()) {
            Some(linux) => linux,
            None => return Vec::new(),
        }
    } else {
        dir.display().to_string()
    };
    vec!["--add-dir".to_owned(), path]
}

/// Environment key a launch sets to start an agent for a run nobody is watching (a scheduled
/// task). The value is `ask`, `read`, `edits` or `commands`; see [`unattended_args`]. At `ask` the
/// agent asks in its own terminal, where the question waits for the person.
pub const UNATTENDED_ENV: &str = "NOYCE_UNATTENDED_ACCESS";

/// Agent arguments for a run nobody is watching, so it rarely stops at a permission prompt.
/// The run works in its own worktree, which is also the agent's working folder.
///
/// - `edits`: Claude Code may edit files inside the folder and is refused everything else
///   without a prompt (`dontAsk`); Codex runs in its `workspace-write` sandbox (commands can
///   write only inside the folder, no network) and never asks; Antigravity accepts edits.
/// - `commands`: as `edits`, and Claude Code may also run commands, Codex's sandbox gets
///   network access, and Antigravity runs commands in its terminal sandbox without asking
///   (`AGY_SANDBOXED_COMMANDS`). Antigravity has no refuse-instead-of-ask option, so a
///   command that needs to leave its sandbox still asks.
///
/// - `read`: Claude Code has no tools but reading and searching, and Codex works in its
///   `read-only` sandbox. Antigravity is refused commands and every write for this launch;
///   OpenCode gets the same with its configuration.
///
/// Never an agent's bypass flag (`--dangerously-skip-permissions` and the like): only an
/// attended `skip_all` project passes one ([`project_trust_args`]).
/// Any other value, or another agent, adds nothing.
#[must_use]
pub fn unattended_args(agent: &str, access: &str) -> Vec<String> {
    let commands = match access {
        "read" => {
            let args: &[&str] = match agent {
                "claude" | "claude-code" => &[
                    "--permission-mode",
                    "dontAsk",
                    // What is not named here is gone, also when the person's settings allow it.
                    "--tools",
                    "Read,Grep,Glob",
                    "--allowedTools",
                    "Read,Grep,Glob",
                ],
                "codex" => &["--sandbox", "read-only", "--ask-for-approval", "never"],
                "agy" | "antigravity" => &[
                    "--settings",
                    r#"{"permissions":{"deny":["command(*)","write_file(*)"]}}"#,
                ],
                _ => &[],
            };
            return args.iter().map(|arg| (*arg).to_owned()).collect();
        }
        // In a folder it does not know Codex refuses itself what it may not do and stops, unless it
        // is told to ask.
        "ask" if agent == "codex" => {
            return vec!["--ask-for-approval".to_owned(), "on-request".to_owned()];
        }
        "edits" => false,
        "commands" => true,
        _ => return Vec::new(),
    };
    let args: &[&str] = match (agent, commands) {
        ("claude" | "claude-code", false) => &[
            "--permission-mode",
            "dontAsk",
            "--allowedTools",
            "Edit(./**)",
        ],
        ("claude" | "claude-code", true) => &[
            "--permission-mode",
            "dontAsk",
            "--allowedTools",
            "Edit(./**)",
            "Bash",
            "PowerShell",
        ],
        ("codex", false) => &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "never",
        ],
        ("codex", true) => &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "never",
            "-c",
            "sandbox_workspace_write.network_access=true",
        ],
        ("agy" | "antigravity", false) => &["--mode", "accept-edits"],
        ("agy" | "antigravity", true) => AGY_SANDBOXED_COMMANDS,
        _ => &[],
    };
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Antigravity's scoped "edits and commands" options, the counterpart of Codex's
/// `workspace-write` sandbox (checked against agy 1.6.0 and antigravity.google/docs): accept
/// file edits in the workspace (`--mode accept-edits`), run terminal commands in the OS
/// sandbox (`--sandbox`: writes only in the workspace and temp folders, no network), and let
/// sandboxed commands run without asking while a command that needs to leave the sandbox asks
/// (`toolPermission` `proceed-in-sandbox`, set for this session only with `--settings`). Where
/// the sandbox cannot run (Windows before 11 24H2, Linux without unprivileged user namespaces)
/// agy asks before every command. Not `--mode auto`, whose reviewer approves some commands
/// outside the sandbox and some writes outside the workspace.
const AGY_SANDBOXED_COMMANDS: &[&str] = &[
    "--mode",
    "accept-edits",
    "--sandbox",
    "--settings",
    r#"{"toolPermission":"proceed-in-sandbox"}"#,
];

fn with_unattended_access(
    mut launch: LaunchCommand,
    agent: &str,
    access: Option<&str>,
) -> LaunchCommand {
    if let Some(access) = access {
        launch.arguments.extend(unattended_args(agent, access));
    }
    launch
}

/// Environment key a launch sets to start an agent with its project's trust level, `edits` or
/// `full`. Someone is watching these chats, so see [`project_trust_args`] rather than
/// [`unattended_args`]. A run that sets [`UNATTENDED_ENV`] ignores it.
pub const PROJECT_TRUST_ENV: &str = "NOYCE_PROJECT_TRUST";

/// Looks up the trust level (`edits`/`full`) of the project a launch works in, given the host
/// id, the agent and the folder. The daemon installs it; `None` means Ask (no flags).
pub type ProjectTrustResolver = fn(&str, &str, &Path) -> Option<String>;

static PROJECT_TRUST: std::sync::OnceLock<ProjectTrustResolver> = std::sync::OnceLock::new();

/// Installs how launches in this process find their project's trust level. First call wins.
pub fn set_project_trust_resolver(resolver: ProjectTrustResolver) {
    let _ = PROJECT_TRUST.set(resolver);
}

/// Trust level of the agent that speaks as Jake: it talks and uses Noyce, and there is nothing in
/// it to run a command, change a file or ask for either. Work goes to other agents, in Noyce.
pub const TALK: &str = "talk";

/// [`TALK`] for each agent. OpenCode gets it with its configuration.
pub(crate) fn talk_args(agent: &str) -> Vec<String> {
    let args: &[&str] = match agent {
        "claude" | "claude-code" => &[
            "--allowedTools",
            "Read(./**)",
            "WebSearch",
            "WebFetch",
            "mcp__noyce__*",
            "--tools",
            "Read,WebSearch,WebFetch",
            "--permission-mode",
            "dontAsk",
        ],
        "codex" => &[
            "-c",
            "features.shell_tool=false",
            "-c",
            "features.unified_exec=false",
            "-c",
            "sandbox_mode=\"read-only\"",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            "mcp_servers.noyce.default_tools_approval_mode=\"approve\"",
        ],
        "agy" | "antigravity" => &[
            "--settings",
            r#"{"permissions":{"deny":["command(*)","write_file(*)"],"allow":["mcp(noyce/*)"]}}"#,
        ],
        _ => &[],
    };
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Agent arguments for a chat someone watches in a trusted project (Project trust).
/// Checked against the CLIs' own help (claude 2.1.240, codex 0.172, agy 1.6.0):
///
/// - `edits`: Claude Code accepts file edits in its folder (`acceptEdits`) and still asks
///   before commands; Codex works in its `workspace-write` sandbox and asks only to go past
///   it (`on-request`; it has no edits-only mode, so sandboxed commands run without asking);
///   Antigravity accepts edits (`--mode accept-edits`). Claude Code and Antigravity also use
///   Noyce's own tools without their own question (`mcp__noyce__*`, `mcp(noyce/*)`).
/// - `full`: as `edits`, and Claude Code may run any command (`Bash`), Codex's sandboxed
///   commands may use the network, and Antigravity runs commands in its terminal sandbox
///   without asking and asks before any that need to leave it (`AGY_SANDBOXED_COMMANDS`).
/// - `skip_all` (or `yolo`): explicit user-confirmed mode that skips all permission prompts and
///   sandboxing (`--dangerously-skip-permissions` for Claude and Antigravity, whose agy 1.6
///   no longer accepts `--yolo`; `--dangerously-bypass-approvals-and-sandbox` for Codex).
///   No lower level ever passes these.
///
/// `ask`, any other value, or an agent without a permission system Noyce can set (OpenCode,
/// whose default already allows everything, and any other CLI) adds nothing.
#[must_use]
pub fn project_trust_args(agent: &str, level: &str) -> Vec<String> {
    if level == TALK {
        return talk_args(agent);
    }
    if matches!(level, "skip_all" | "yolo") {
        let args: &[&str] = match agent {
            "claude" | "claude-code" => &["--dangerously-skip-permissions"],
            "codex" => &["--dangerously-bypass-approvals-and-sandbox"],
            "agy" | "antigravity" => &["--dangerously-skip-permissions"],
            // OpenCode already runs without per-tool approval prompts by default; generic CLIs
            // have no uniform skip-all flag.
            _ => &[],
        };
        return args.iter().map(|arg| (*arg).to_owned()).collect();
    }
    let full = match level {
        "edits" => false,
        "full" => true,
        _ => return Vec::new(),
    };
    let args: &[&str] = match (agent, full) {
        ("claude" | "claude-code", false) => &[
            "--allowedTools",
            "mcp__noyce__*",
            "--permission-mode",
            "acceptEdits",
        ],
        // `--allowedTools` takes several values: the option after it ends the list, so a
        // first message that follows the arguments is never read as a tool name.
        ("claude" | "claude-code", true) => &[
            "--allowedTools",
            "Bash",
            "PowerShell",
            "mcp__noyce__*",
            "--permission-mode",
            "acceptEdits",
        ],
        ("codex", false) => &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "on-request",
        ],
        ("codex", true) => &[
            "--sandbox",
            "workspace-write",
            "--ask-for-approval",
            "on-request",
            "-c",
            "sandbox_workspace_write.network_access=true",
        ],
        // As Claude Code gets `mcp__noyce__*`: Noyce's own tools run without Antigravity's
        // question, because what they do to others waits for the person in Noyce. Only the
        // last `--settings` counts, so the sandbox setting and this rule go in one value.
        ("agy" | "antigravity", false) => &[
            "--mode",
            "accept-edits",
            "--settings",
            r#"{"permissions":{"allow":["mcp(noyce/*)"]}}"#,
        ],
        ("agy" | "antigravity", true) => &[
            "--mode",
            "accept-edits",
            "--sandbox",
            "--settings",
            r#"{"toolPermission":"proceed-in-sandbox","permissions":{"allow":["mcp(noyce/*)"]}}"#,
        ],
        _ => &[],
    };
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// A launch with its project's trust arguments; an unattended run keeps only its own.
fn with_project_trust(
    mut launch: LaunchCommand,
    agent: &str,
    unattended: Option<&str>,
    trust: Option<&str>,
) -> LaunchCommand {
    if let (None, Some(level)) = (unattended, trust) {
        launch.arguments.extend(project_trust_args(agent, level));
    }
    launch
}

/// The trust entry a launch adds, unless the caller already chose one or the run is unattended.
fn project_trust_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    env: &[(String, String)],
) -> Option<(String, String)> {
    if env
        .iter()
        .any(|(key, _)| key == UNATTENDED_ENV || key == PROJECT_TRUST_ENV)
    {
        return None;
    }
    let level = PROJECT_TRUST.get()?(session_id, agent, repo)?;
    Some((PROJECT_TRUST_ENV.to_owned(), level))
}

fn attachment_key_path(sessions: &Path, host: &str) -> PathBuf {
    sessions.join(format!("{host}.attachments"))
}

/// Records which chat's attachment folder `host` should grant when it starts: the chat's durable
/// conversation id, so a resumed or continued chat keeps one folder whatever host runs it.
/// Call before launching the host. Without it the host grants the folder named after itself.
pub fn set_attachment_folder_key(host: &str, key: &str) {
    if valid_session_id(host) {
        set_attachment_folder_key_in(&sessions_dir(), host, key);
    }
}

fn set_attachment_folder_key_in(sessions: &Path, host: &str, key: &str) {
    let _ = fs::create_dir_all(sessions);
    let _ =
        noyce_platform::write_private_file(&attachment_key_path(sessions, host), key.as_bytes());
}

fn attachment_folder_key_in(sessions: &Path, host: &str) -> String {
    fs::read_to_string(attachment_key_path(sessions, host))
        .ok()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .unwrap_or_else(|| host.to_owned())
}

/// Appends [`attachment_access_args`] for this chat's attachment folder, creating it first so
/// the agent accepts it. If the folder cannot be made the agent still starts and asks before
/// reading an attachment instead. A run nobody is watching (`unattended`) gets no attachments,
/// and a second folder made Antigravity write "here" files into it instead of the worktree.
fn with_attachment_access(
    mut launch: LaunchCommand,
    session_id: &str,
    agent: &str,
    repo: &Path,
    unattended: bool,
) -> LaunchCommand {
    if unattended {
        return launch;
    }
    let dir = noyce_platform::session_attachments_dir_in(
        &noyce_platform::attachments_root(),
        &attachment_folder_key_in(&sessions_dir(), session_id),
    );
    let args = attachment_access_args(agent, repo, &dir);
    if !args.is_empty() && std::fs::create_dir_all(&dir).is_ok() {
        // Claude Code asks about every new `--add-dir` folder; this one is Noyce's own.
        if matches!(agent, "claude" | "claude-code") && wsl::target(repo).is_none() {
            claude_trust::trust_attachments_folder();
        }
        launch.arguments.extend(args);
    }
    launch
}

fn validate_effort(agent: &str, effort: &str) -> Result<(), Error> {
    if noyce_core::effort::supports(agent, None, effort) {
        Ok(())
    } else {
        Err(Error::Process(noyce_core::effort::unsupported_message(
            agent,
            effort,
            noyce_core::effort::EffortPlace::Chat,
        )))
    }
}

/// Information about an independently running PTY session.
///
/// # Errors
/// Returns an error for unsupported agents or unsafe session identifiers.
pub fn resume_command(agent: &str, repo: &Path, native_id: &str) -> Result<LaunchCommand, Error> {
    resume_command_with_model(agent, repo, native_id, None)
}

/// Validates a resume request and constructs the official agent command with an optional model.
///
/// # Errors
/// Returns an error for unsupported agents, unsafe session identifiers, or invalid model names.
pub fn resume_command_with_model(
    agent: &str,
    repo: &Path,
    native_id: &str,
    model: Option<&str>,
) -> Result<LaunchCommand, Error> {
    if native_id.is_empty()
        || native_id.starts_with('-')
        || native_id.len() > 128
        || !native_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
    {
        return Err(Error::SessionNotFound(native_id.to_owned()));
    }
    let mut command = launch_command(agent, repo, None)?;
    let verb = match agent {
        "codex" => "resume",
        "claude" | "claude-code" => "--resume",
        "antigravity" | "agy" => "--conversation",
        _ => return Err(Error::UnsupportedAgent(agent.to_owned())),
    };
    command.arguments = vec![verb.to_owned(), native_id.to_owned()];
    // Native agy resume defaults to Auto rather than restoring the previous permission mode.
    if matches!(agent, "antigravity" | "agy") {
        command
            .arguments
            .extend(["--mode".to_owned(), "plan".to_owned()]);
    }
    if let Some(model) = model.filter(|model| *model != "@default") {
        validate_model_arg(model)?;
        command
            .arguments
            .extend(["--model".to_owned(), model.to_owned()]);
    }
    Ok(command)
}

/// Information about an independently running PTY session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionRecord {
    /// Unique session identifier.
    pub session_id: String,
    /// Agent identifier.
    pub agent: String,
    /// Repository path.
    pub repo_path: String,
    /// Target model name.
    pub model: Option<String>,
    /// Session host process ID (owner).
    pub host_pid: u32,
    /// Child process ID (agent).
    pub child_pid: u32,
    /// Loopback port the host is listening on.
    pub port: u16,
    /// Bearer authentication token for this session.
    pub token: String,
    /// Timestamp when started (RFC3339).
    pub started_at: String,
    /// Composite native session ID (`"<agent>:<id>"`) when the host knows exactly which agent
    /// conversation it owns: a resumed session, or the ID a protocol agent returned at start-up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_id: Option<String>,
    /// When the agent first received a submitted line (RFC3339). Agents start their transcript
    /// at the first message, which can come long after launch, so linking a chat to its
    /// transcript measures from here as well as from `started_at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_input_at: Option<String>,
}

/// Composite native session ID (`"<agent>:<id>"`) as ingestion stores it.
#[must_use]
pub fn compose_native_id(agent: &str, id: &str) -> String {
    let agent = match agent {
        "claude" => "claude-code",
        "agy" => "antigravity",
        other => other,
    };
    format!("{agent}:{id}")
}

/// Records the native conversation a running host owns, once the agent has reported it.
/// The host writes its record just after binding its listener, so this waits briefly for it.
pub(crate) async fn record_native_id(session_id: &str, native_id: &str) {
    for _ in 0..40 {
        if let Ok(mut record) = load_session_record(session_id) {
            record.native_id = Some(native_id.to_owned());
            if let Err(error) = save_session_record(&record) {
                tracing::warn!(%error, "could not record the native session of a hosted agent");
            }
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Notes in the host's record when its agent first received a submitted line (kept once).
fn record_first_input(session_id: &str) {
    let Ok(mut record) = load_session_record(session_id) else {
        return;
    };
    if record.first_input_at.is_some() {
        return;
    }
    record.first_input_at = Some(chrono::Utc::now().to_rfc3339());
    if let Err(error) = save_session_record(&record) {
        tracing::warn!(%error, "could not record when a hosted agent first got input");
    }
}

/// Directory where active session records are stored.
#[must_use]
pub fn sessions_dir() -> PathBuf {
    noyce_platform::noyce_home().join("sessions")
}

/// Path to a specific session's JSON record file.
#[must_use]
pub fn session_file_path(session_id: &str) -> PathBuf {
    sessions_dir().join(format!("{session_id}.json"))
}

fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// Saves a session record to disk with owner-only access.
///
/// # Errors
/// Returns [`Error`] if creating the directory or writing fails.
pub fn save_session_record(record: &SessionRecord) -> Result<(), Error> {
    if !valid_session_id(&record.session_id) {
        return Err(Error::SessionNotFound(record.session_id.clone()));
    }
    let dir = sessions_dir();
    fs::create_dir_all(&dir)?;
    let path = session_file_path(&record.session_id);
    let bytes = serde_json::to_vec_pretty(record)?;
    noyce_platform::write_private_file(&path, &bytes).map_err(|e| Error::Process(e.to_string()))?;
    Ok(())
}

/// Loads a session record by ID.
///
/// # Errors
/// Returns [`Error::SessionNotFound`] or [`Error`] if reading fails.
pub fn load_session_record(session_id: &str) -> Result<SessionRecord, Error> {
    if !valid_session_id(session_id) {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    let path = session_file_path(session_id);
    if !path.is_file() {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    let content = fs::read_to_string(path)?;
    let record: SessionRecord = serde_json::from_str(&content)?;
    Ok(record)
}

/// When this session's host last wrote anything, from its transcript log. Real evidence of
/// activity for a session Noyce hosts but does not ingest into its database (a terminal pane,
/// a generic CLI agent): without it such a session has no readable activity at all, and
/// anything deciding whether it is idle would be guessing.
///
/// `None` when the session has no log yet or its age cannot be read.
#[must_use]
pub fn last_output_at(session_id: &str) -> Option<std::time::SystemTime> {
    if !valid_session_id(session_id) {
        return None;
    }
    let log = session_file_path(session_id).with_extension("pty.log");
    fs::metadata(&log).and_then(|meta| meta.modified()).ok()
}

/// Removes a session record from disk.
pub fn remove_session_record(session_id: &str) {
    if !valid_session_id(session_id) {
        return;
    }
    let path = session_file_path(session_id);
    remove_session_files(&path);
}

/// PATH for an agent CLI's terminal: its own folder first when PATH lacks it, so an npm CLI's
/// `#!/usr/bin/env node` finds its Node. `None` for shells, terminal agents, overrides, or when the launch sets PATH.
fn agent_path(
    is_agent: bool,
    agent: &str,
    env_overrides: &[(String, String)],
) -> Option<std::ffi::OsString> {
    if !is_agent || env_overrides.iter().any(|(key, _)| key == "PATH") {
        return None;
    }
    noyce_platform::executables::agent_child_path(agent)
}

fn remove_session_files(path: &Path) {
    let _ = fs::remove_file(path);
    let _ = fs::remove_file(path.with_extension("pty.log"));
    let _ = fs::remove_file(path.with_extension("attachments"));
    // The trust level the daemon noted the host started with.
    let _ = fs::remove_file(path.with_extension("trust"));
    if let (Some(sessions), Some(id)) = (
        path.parent(),
        path.file_stem().and_then(|stem| stem.to_str()),
    ) {
        remove_launch_config(sessions, id);
    }
}

/// The launch's Noyce tools config, hook settings and MCP record, which sit beside the sessions
/// folder, in Noyce's data folder.
fn remove_launch_config(sessions: &Path, id: &str) {
    if let Some(home) = Some(sessions)
        .filter(|dir| dir.ends_with("sessions"))
        .and_then(Path::parent)
    {
        let _ = fs::remove_file(agent_tools::config_path(home, id));
        let _ = fs::remove_dir_all(agent_tools::agy_folder(home, id));
        let _ = fs::remove_file(agent_tools::hook_settings_path(home, id));
        let _ = fs::remove_file(mcp_servers::record_path(home, id));
    }
}

/// Why a hosted agent ended, so the chat can say what happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitReason {
    /// Stop was requested through Noyce.
    Stopped,
    /// The agent exited within [`INTERRUPT_WINDOW`] of a Ctrl+C or Interrupt.
    Interrupted,
    /// The agent exited on its own (for example `/exit`, or a crash; the exit code is unknown).
    Exited,
    /// The host process itself disappeared (app or daemon restart, crash) while the agent ran.
    HostLost,
}

/// How long after a Ctrl+C an agent exit counts as caused by it.
pub const INTERRUPT_WINDOW: Duration = Duration::from_secs(15);

/// Why and when a hosted agent ended; `resumed` is set once Noyce restarted it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExitInfo {
    /// Why the agent ended.
    pub reason: ExitReason,
    /// When the end was recorded (RFC 3339, UTC).
    pub at: String,
    /// Whether Noyce restarted the agent automatically afterwards.
    #[serde(default)]
    pub resumed: bool,
    /// Why an automatic restart failed, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_error: Option<String>,
    /// Native exit code when available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<u32>,
    /// Its host went away while Noyce was not running (the computer or Noyce restarted), and the
    /// person has not yet reopened the chat or said they do not want to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_start: bool,
}

fn exit_file_path(session_id: &str) -> PathBuf {
    sessions_dir().join(format!("{session_id}.exit"))
}

/// How long a recorded exit reason is kept for the chat to explain; older ones are pruned.
pub const EXIT_INFO_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// Records why a hosted session ended (owner-only file; no content, only the reason).
pub fn write_exit_info(session_id: &str, info: &ExitInfo) {
    write_exit_info_in(&sessions_dir(), session_id, info);
}

fn write_exit_info_in(dir: &Path, session_id: &str, info: &ExitInfo) {
    if !valid_session_id(session_id) {
        return;
    }
    if let Ok(bytes) = serde_json::to_vec(info) {
        let _ = noyce_platform::write_private_file(&dir.join(format!("{session_id}.exit")), &bytes);
    }
}

/// Reads why a hosted session ended, if it has ended and the reason was recorded.
#[must_use]
pub fn read_exit_info(session_id: &str) -> Option<ExitInfo> {
    if !valid_session_id(session_id) {
        return None;
    }
    serde_json::from_slice(&fs::read(exit_file_path(session_id)).ok()?).ok()
}

/// Sessions whose exit record says they went away with Noyce or the computer
/// ([`ExitInfo::at_start`]).
#[must_use]
pub fn closed_at_start() -> Vec<(String, ExitInfo)> {
    let Ok(entries) = fs::read_dir(sessions_dir()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            let id = name.to_str()?.strip_suffix(".exit")?.to_owned();
            let info = read_exit_info(&id).filter(|info| info.at_start)?;
            Some((id, info))
        })
        .collect()
}

/// Forgets why a session ended, before the same session starts again.
pub fn forget_exit(session_id: &str) {
    if valid_session_id(session_id) {
        let _ = fs::remove_file(exit_file_path(session_id));
    }
}

/// Classifies an agent exit from what the host saw: stop request first, then a recent Ctrl+C.
#[must_use]
pub fn classify_exit(stop_requested: bool, since_ctrl_c: Option<Duration>) -> ExitReason {
    if stop_requested {
        ExitReason::Stopped
    } else if since_ctrl_c.is_some_and(|age| age <= INTERRUPT_WINDOW) {
        ExitReason::Interrupted
    } else {
        ExitReason::Exited
    }
}

fn exit_now(reason: ExitReason) -> ExitInfo {
    ExitInfo {
        reason,
        at: chrono::Utc::now().to_rfc3339(),
        resumed: false,
        resume_error: None,
        exit_code: None,
        at_start: false,
    }
}

/// Removes records left by hosts that died without cleaning up, records each as
/// [`ExitReason::HostLost`], and returns them. Records that cannot be read are left alone.
#[must_use]
pub fn take_lost_sessions() -> Vec<SessionRecord> {
    take_lost_in(&sessions_dir())
}

fn take_lost_in(dir: &Path) -> Vec<SessionRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut lost = Vec::new();
    for path in entries.flatten().map(|entry| entry.path()) {
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Some(record) = fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<SessionRecord>(&text).ok())
        else {
            continue;
        };
        if !valid_session_id(&record.session_id)
            || host_is_alive(&record)
            || child_is_alive(&record)
        {
            continue;
        }
        if let Ok(bytes) = serde_json::to_vec(&exit_now(ExitReason::HostLost)) {
            let _ = noyce_platform::write_private_file(
                &dir.join(format!("{}.exit", record.session_id)),
                &bytes,
            );
        }
        remove_session_files(&path);
        lost.push(record);
    }
    prune_old_exit_info(dir);
    lost
}

/// Removes exit reasons older than [`EXIT_INFO_MAX_AGE`] so they do not build up. A reason
/// written by this sweep is new, so automatic restart still reads it; one whose id has a host
/// record again is kept. It runs on every lost-host sweep (the daemon's regular automation tick),
/// so the folder stays bounded on long-running daemons. A chat idle longer than the max age
/// therefore no longer shows why its agent ended; that is accepted.
fn prune_old_exit_info(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let Some(id) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_suffix(".exit"))
        else {
            continue;
        };
        if valid_session_id(id)
            && !dir.join(format!("{id}.json")).exists()
            && fs::metadata(&path)
                .and_then(|meta| meta.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age > EXIT_INFO_MAX_AGE)
        {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(dir.join(format!("{id}.lastwords")));
        }
    }
}

fn prune_orphaned_history(path: &Path) {
    let Some(id) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_suffix(".pty.log"))
    else {
        return;
    };
    // Leave a newly starting host time to publish its session record.
    if valid_session_id(id)
        && !path.with_file_name(format!("{id}.json")).exists()
        && fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|time| time.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(60))
    {
        let _ = fs::remove_file(path);
    }
}

/// Returns all active session records whose host processes are currently running.
#[must_use]
pub fn list_active_sessions() -> Vec<SessionRecord> {
    list_active_in(&sessions_dir())
}

fn list_active_in(dir: &Path) -> Vec<SessionRecord> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut sessions = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        prune_orphaned_history(&path);
        if path.extension().is_some_and(|ext| ext == "json")
            && let Ok(content) = fs::read_to_string(&path)
            && let Ok(record) = serde_json::from_str::<SessionRecord>(&content)
        {
            // A dead host's record is left for `take_lost_sessions`, which records why it ended
            // and offers it for automatic resume; deleting it here would lose both.
            if host_is_alive(&record) {
                sessions.push(record);
            }
        }
    }
    sessions
}

/// Lists live hosts like [`list_active_sessions`], but reports an error instead of a shorter
/// list when the directory or any record cannot be read or parsed, and never deletes a record.
/// Callers that end sessions from the result must treat an error as "unknown, end nothing".
///
/// # Errors
/// Returns [`Error`] if the directory cannot be read or a record is unreadable or malformed.
pub fn try_list_active_sessions() -> Result<Vec<SessionRecord>, Error> {
    try_list_in(&sessions_dir())
}

fn try_list_in(dir: &Path) -> Result<Vec<SessionRecord>, Error> {
    let mut sessions = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "json") {
            // A host that ended between listing and reading removed its own record: that is
            // one fewer live host, not an unreadable folder that hides every other host.
            let text = match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            let record: SessionRecord = serde_json::from_str(&text)?;
            if host_is_alive(&record) {
                sessions.push(record);
            }
        }
    }
    Ok(sessions)
}

/// Fresh process check for one host: `Ok(true)` when its record is readable and the host
/// process is alive, `Ok(false)` when there is no record or the process is gone.
///
/// # Errors
/// Returns [`Error`] if a record exists but cannot be read or parsed, so liveness is unknown.
pub fn host_is_running(session_id: &str) -> Result<bool, Error> {
    host_running_in(&sessions_dir(), session_id)
}

fn host_running_in(dir: &Path, session_id: &str) -> Result<bool, Error> {
    if !valid_session_id(session_id) {
        return Ok(false);
    }
    let path = dir.join(format!("{session_id}.json"));
    if !path.is_file() {
        return Ok(false);
    }
    let record: SessionRecord = serde_json::from_str(&fs::read_to_string(path)?)?;
    Ok(host_is_alive(&record))
}

/// Checks whether a process ID is currently alive.
#[must_use]
pub fn is_pid_alive(pid: u32) -> bool {
    noyce_platform::process_is_alive(pid)
}

/// Whether a record's host process is still the one that wrote it. A host starts before it
/// writes its record, so a live process with that PID that started well after the record's
/// `started_at` is an unrelated process that reused the PID after the host died; trusting it
/// would keep a dead chat looking live and block its recovery.
#[must_use]
pub fn host_is_alive(record: &SessionRecord) -> bool {
    if !is_pid_alive(record.host_pid) {
        return false;
    }
    let (Some(proc_start), Ok(recorded)) = (
        noyce_platform::process_start_time(record.host_pid),
        chrono::DateTime::parse_from_rfc3339(&record.started_at),
    ) else {
        return true;
    };
    let recorded_secs = u64::try_from(recorded.timestamp()).unwrap_or(0);
    proc_start <= recorded_secs.saturating_add(120)
}

/// Records whose host died while the agent it launched kept running. Nothing in Noyce talks to
/// that agent any more, but it still owns its native session: starting another agent on the
/// same session would run two at once. Stopping the session ends it.
#[must_use]
pub fn orphaned_sessions() -> Vec<SessionRecord> {
    let Ok(entries) = fs::read_dir(sessions_dir()) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .filter_map(|path| fs::read_to_string(path).ok())
        .filter_map(|text| serde_json::from_str::<SessionRecord>(&text).ok())
        .filter(|record| !host_is_alive(record) && child_is_alive(record))
        .collect()
}

/// Whether `record.child_pid` still refers to the live agent this session launched. When
/// `started_at` is present, a process whose start time differs by more than two minutes is
/// treated as a reused PID rather than this session's child.
fn child_is_alive(record: &SessionRecord) -> bool {
    let Some(proc_start) = noyce_platform::process_start_time(record.child_pid) else {
        return false;
    };
    let Ok(recorded) = chrono::DateTime::parse_from_rfc3339(&record.started_at) else {
        return true;
    };
    let recorded_secs = u64::try_from(recorded.timestamp()).unwrap_or(0);
    proc_start.abs_diff(recorded_secs) <= 120
}

/// How long an agent with no known ready marker must be quiet before its first chat input.
const STARTUP_QUIET: Duration = Duration::from_millis(700);
/// Longest a first message waits for that quiet moment.
const STARTUP_QUIET_LIMIT: Duration = Duration::from_secs(8);

/// Bounded in-memory terminal output buffer plus rendered VT100 screen.
pub struct Scrollback {
    capacity: usize,
    bytes: VecDeque<u8>,
    parser: vt100::Parser,
    /// The lines above the screen, for a viewer that opens the terminal later.
    history: history::History,
    /// Nobody repaints this screen after a resize, so its lines are wrapped again (`reflow`).
    reflow: bool,
    limit_message: Option<String>,
    /// The next message the agent said it suggests, in memory only. Offered while its box shows it.
    suggestion: String,
    /// The message the agent is writing, in memory only.
    writing: noyce_core::writing::Writing,
    /// What the commands of a protocol host's agent print, in memory only.
    commands: noyce_core::task_output::CommandOutputs,
    /// Reads it from the screen, for the agent that hands it to nobody (Codex in its terminal).
    reply: Option<writing::ScreenReader>,
    /// Its position when a reader last asked, and since when it has been that.
    written: Option<(u64, std::time::Instant)>,
    /// When a screen last asked what Claude Code is writing, while its marker is there.
    reader: Option<std::time::Instant>,
    /// The last turn failed because the sign-in was refused, as a protocol host was told
    /// ([`refused`]).
    auth_failed: bool,
    total_bytes: u64,
    live_start: u64,
    log_file: Option<fs::File>,
    log_bytes: usize,
    /// When the agent last wrote output, to tell a start-up still drawing from a settled one.
    last_write: Option<std::time::Instant>,
    /// Whether any chat input reached the agent since this host started.
    had_input: bool,
    /// When this buffer (the host) started.
    created: std::time::Instant,
}

impl std::fmt::Debug for Scrollback {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scrollback")
            .field("capacity", &self.capacity)
            .field("len", &self.bytes.len())
            .finish()
    }
}

impl Scrollback {
    /// Creates a scrollback buffer with a given byte limit and the native PTY's 24x80 screen.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity,
            bytes: VecDeque::new(),
            parser: vt100::Parser::new(24, 80, 0),
            history: history::History::default(),
            reflow: false,
            limit_message: None,
            suggestion: String::new(),
            writing: noyce_core::writing::Writing::default(),
            commands: noyce_core::task_output::CommandOutputs::default(),
            reply: None,
            written: None,
            reader: None,
            auth_failed: false,
            total_bytes: 0,
            live_start: 0,
            log_file: None,
            log_bytes: 0,
            last_write: None,
            had_input: false,
            created: std::time::Instant::now(),
        }
    }

    /// True while an agent with no known ready marker has not settled after start-up: before
    /// its first input, output arrived within [`STARTUP_QUIET`]. A paste sent while the screen
    /// is still being drawn can be lost, so the first message waits for a quiet moment.
    /// An agent that redraws all the time (a clock, a spinner) never goes quiet, so the wait
    /// ends [`STARTUP_QUIET_LIMIT`] after start either way.
    fn startup_still_drawing(&self) -> bool {
        !self.had_input
            && self.created.elapsed() < STARTUP_QUIET_LIMIT
            && self
                .last_write
                .is_some_and(|at| at.elapsed() < STARTUP_QUIET)
    }

    /// Creates a scrollback buffer backed by a log file, pre-loading its tail if present.
    #[must_use]
    pub fn load_or_new(capacity: usize, log_path: PathBuf) -> Self {
        let mut sb = Self::new(capacity);
        let mut tail = Vec::new();
        if let Ok(mut file) = fs::File::open(&log_path)
            && let Ok(length) = file.metadata().map(|m| m.len())
            && file
                .seek(SeekFrom::Start(length.saturating_sub(capacity as u64)))
                .is_ok()
        {
            let _ = file.take(capacity as u64).read_to_end(&mut tail);
        }
        // Old output is for display only; it must not seed live startup/limit detection.
        sb.parser.process(&tail);
        sb.total_bytes = tail.len() as u64;
        sb.live_start = sb.total_bytes;
        sb.bytes.extend(tail.iter().copied());
        if noyce_platform::write_private_file(&log_path, &tail).is_ok() {
            sb.log_file = fs::OpenOptions::new().append(true).open(&log_path).ok();
            sb.log_bytes = tail.len();
        }
        sb
    }

    /// Appends output to the buffer and advances the rendered VT100 screen.
    pub fn append(&mut self, data: &[u8]) {
        if self.total_bytes == self.live_start && self.live_start > 0 {
            let (rows, cols) = self.parser.screen().size();
            self.parser = vt100::Parser::new(rows, cols, 0);
        }
        self.total_bytes = self.total_bytes.saturating_add(data.len() as u64);
        self.last_write = Some(std::time::Instant::now());
        if let Some(message) =
            noyce_core::quota::terminal_limit_message(&String::from_utf8_lossy(data))
        {
            self.limit_message = Some(message);
        }
        match &mut self.reply {
            Some(reply) => reply.draw(&mut self.parser, &mut self.history, data, &mut self.writing),
            None => self.history.feed(&mut self.parser, data),
        }
        let keep = data.len().min(self.capacity);
        let remove = self
            .bytes
            .len()
            .saturating_add(keep)
            .saturating_sub(self.capacity);
        self.bytes.drain(..remove);
        self.bytes.extend(&data[data.len() - keep..]);
        if let Some(file) = &mut self.log_file {
            let result =
                if self.log_bytes.saturating_add(data.len()) > self.capacity.saturating_mul(2) {
                    let retained = self.bytes.make_contiguous();
                    self.log_bytes = retained.len();
                    file.set_len(0).and_then(|()| file.write_all(retained))
                } else {
                    self.log_bytes += data.len();
                    file.write_all(data)
                };
            if result.is_err() {
                tracing::warn!(
                    "Terminal history persistence failed; live output remains available"
                );
                self.log_file = None;
            }
        }
    }

    /// Returns retained terminal bytes after a cursor, resetting when that cursor fell out of history.
    #[must_use]
    pub fn output_since(&self, after: Option<u64>) -> serde_json::Value {
        let oldest = self.total_bytes.saturating_sub(self.bytes.len() as u64);
        // A viewer starting fresh (no cursor, or one that fell out of the buffer) gets the
        // screen as it looks now at the current size, not raw history written for another size.
        let valid =
            after.filter(|cursor| *cursor > 0 && *cursor >= oldest && *cursor <= self.total_bytes);
        if valid.is_none() {
            // Who asks for what comes after everything looks at the screen, and does not show it.
            return if after == Some(u64::MAX) {
                self.snapshot()
            } else {
                self.redrawn()
            };
        }
        let start = valid.unwrap_or(oldest);
        let skip = (start - oldest) as usize;
        let data: Vec<u8> = self.bytes.iter().skip(skip).take(32768).copied().collect();
        serde_json::json!({"cursor":start + data.len() as u64,"reset":valid.is_none(),"data":data})
    }

    /// The current screen, drawn for the current size (contents, colors and cursor), as a reset.
    #[must_use]
    pub fn snapshot(&self) -> serde_json::Value {
        let data = self.parser.screen().state_formatted();
        serde_json::json!({"cursor": self.total_bytes, "reset": true, "data": data})
    }

    /// The snapshot for a viewer: with the lines above the screen, to scroll back to.
    fn redrawn(&self) -> serde_json::Value {
        let screen = self.parser.screen();
        // A program that has the whole screen scrolls by itself.
        let mut data = if screen.alternate_screen() {
            Vec::new()
        } else {
            self.history.drawn(screen.size().0)
        };
        data.extend(screen.state_formatted());
        serde_json::json!({"cursor": self.total_bytes, "reset": true, "data": data})
    }

    /// Resizes the tracked VT100 screen.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let screen = self.parser.screen();
        // A full-screen program (vim, tmux) repaints everything itself.
        if self.reflow && !screen.alternate_screen() && screen.size() != (rows, cols) {
            let (parser, left) = reflow::resized(screen, rows, cols);
            self.parser = parser;
            self.history.resized(left);
        } else {
            self.parser.set_size(rows, cols);
        }
    }

    /// Every retained byte written since `cursor`, or `None` when that cursor is no longer
    /// (or not yet) in the buffer.
    #[must_use]
    pub fn bytes_after(&self, cursor: u64) -> Option<Vec<u8>> {
        let oldest = self.total_bytes.saturating_sub(self.bytes.len() as u64);
        (cursor >= oldest && cursor <= self.total_bytes).then(|| {
            self.bytes
                .iter()
                .skip((cursor - oldest) as usize)
                .copied()
                .collect()
        })
    }

    /// Returns a copy of the buffered bytes in sequence.
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.iter().copied().collect()
    }

    fn live_bytes(&self) -> Vec<u8> {
        let oldest = self.total_bytes.saturating_sub(self.bytes.len() as u64);
        self.bytes
            .iter()
            .skip(self.live_start.saturating_sub(oldest) as usize)
            .copied()
            .collect()
    }

    /// Returns the rendered rows from the live VT100 screen at its current dimensions.
    #[must_use]
    pub fn screen_rows(&self) -> Vec<String> {
        let (_, cols) = self.parser.screen().size();
        self.parser.screen().rows(0, cols).collect()
    }

    /// The suggested message, while the agent's own message box offers it.
    fn offered_suggestion(&self) -> Option<&str> {
        let cursor = self.parser.screen().cursor_position();
        noyce_core::suggestion::is_offered(&self.screen_rows(), cursor, &self.suggestion)
            .then_some(self.suggestion.as_str())
    }

    /// Returns the number of buffered raw terminal bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bytes.len()
    }

    /// Returns true when no terminal bytes have been buffered yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }
}

/// Query parameters for WebSocket connection.
#[derive(Debug, Deserialize)]
struct WsQuery {
    token: Option<String>,
    initial: Option<bool>,
    /// Replay the bytes written since this cursor (from `/screen`) before going live.
    after: Option<u64>,
}

fn should_send_initial(query: &WsQuery) -> bool {
    query.initial.unwrap_or(true)
}

/// What a protocol-mode driver lets the host do while a turn is in flight: see that one is
/// running, and ask the agent to stop it. A PTY host has neither (its agent is interrupted
/// with an Esc keystroke through `/input`).
#[derive(Clone)]
pub(crate) struct TurnControl {
    /// True while the agent is working on a prompt.
    pub(crate) busy: Arc<AtomicBool>,
    /// Asks the driver to cancel the running turn.
    pub(crate) cancel: std::sync::mpsc::Sender<()>,
    /// Whether the agent offers a plan mode, and whether it is on.
    pub(crate) plan: Arc<PlanMode>,
    /// Steers the running turn; each steer is answered once the agent accepts or refuses it.
    pub(crate) steer: Option<tokio::sync::mpsc::UnboundedSender<Steer>>,
}

/// One message to add to the running turn, with the agent's answer.
pub(crate) struct Steer {
    /// The message text.
    pub(crate) text: String,
    /// `Ok` once the agent accepted it into the running turn; `Err` with its reason otherwise.
    pub(crate) reply: tokio::sync::oneshot::Sender<Result<(), String>>,
}

/// A protocol agent's plan mode, set by the driver and reported on `/health`.
#[derive(Debug, Default)]
pub(crate) struct PlanMode {
    /// The agent said it has a plan mode.
    pub(crate) supported: AtomicBool,
    /// Turns start in plan mode.
    pub(crate) on: AtomicBool,
}

/// Shared state for the session host server.
struct HostState {
    agent: String,
    token: String,
    session_id: String,
    child_pid: u32,
    scrollback: Arc<Mutex<Scrollback>>,
    output_tx: broadcast::Sender<Vec<u8>>,
    input_tx: std::sync::mpsc::Sender<PtyInput>,
    stopping: Arc<AtomicBool>,
    resize: Arc<dyn Fn(u16, u16) + Send + Sync>,
    protocol: bool,
    turn: Option<TurnControl>,
    recent_input_ids: Arc<Mutex<std::collections::VecDeque<String>>>,
    /// When the last Ctrl+C or Interrupt reached the agent, to explain a following exit.
    last_ctrl_c: Arc<Mutex<Option<std::time::Instant>>>,
}

impl HostState {
    fn note_input(&self, bytes: &[u8]) {
        if bytes.contains(&0x03) {
            self.note_ctrl_c();
        }
    }

    fn note_ctrl_c(&self) {
        if let Ok(mut at) = self.last_ctrl_c.lock() {
            *at = Some(std::time::Instant::now());
        }
    }
}

pub(crate) struct PtyInput {
    pub(crate) bytes: Vec<u8>,
    pub(crate) written: Option<tokio::sync::oneshot::Sender<bool>>,
}

/// Runs the independent PTY session host server.
///
/// This holds the PTY master, starts the child process, and serves
/// authenticated WebSocket streaming and termination endpoints on loopback.
///
/// # Errors
/// Returns [`Error`] if spawning or listening fails.
pub async fn run_pty_host(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    override_command: Option<(&str, &[&str])>,
) -> Result<(), Error> {
    run_pty_host_resuming(session_id, agent, repo, model, override_command, None, None).await
}

/// Runs a host with an optional official native resume command.
///
/// # Errors
/// Returns an error if validation, process creation or host startup fails.
pub async fn run_pty_host_resuming(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    override_command: Option<(&str, &[&str])>,
    resume_id: Option<&str>,
    effort: Option<&str>,
) -> Result<(), Error> {
    run_pty_host_with_env(
        session_id,
        agent,
        repo,
        model,
        override_command,
        resume_id,
        effort,
        &[],
    )
    .await
}

/// Runs a host with optional native resume and explicit child environment overrides.
///
/// # Errors
/// Returns an error if validation, process creation or host startup fails.
#[allow(clippy::too_many_arguments)]
pub async fn run_pty_host_with_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    override_command: Option<(&str, &[&str])>,
    resume_id: Option<&str>,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<(), Error> {
    if !valid_session_id(session_id) {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    let custom = (agent == "generic-cli").then(generic_launch).transpose()?;
    let unattended = env_overrides
        .iter()
        .find(|(key, _)| key == UNATTENDED_ENV)
        .map(|(_, value)| value.clone());
    let trust = env_overrides
        .iter()
        .find(|(key, _)| key == PROJECT_TRUST_ENV)
        .map(|(_, value)| value.clone());
    // A workspace shell: the one the user chose (or the folder's default), already set up to
    // open in the folder, a WSL folder included.
    let terminal = if matches!(agent, "terminal" | "shell") && override_command.is_none() {
        let requested = env_overrides
            .iter()
            .find(|(key, _)| key == TERMINAL_SHELL_ENV)
            .map(|(_, value)| value.as_str());
        Some(noyce_platform::shells::pick_terminal_shell(repo, requested).map_err(Error::Process)?)
    } else {
        None
    };
    let child_cwd = custom.as_ref().map_or(repo, |launch| launch.cwd.as_path());
    let mut child_env = custom
        .as_ref()
        .map_or(env_overrides, |launch| launch.env.as_slice())
        .to_vec();
    // `noyce` commands the agent runs (`noyce browser`) know which chat started it.
    child_env.extend(agent_tools::launch_env_for(session_id, repo));
    // OpenCode takes Noyce's tools as inline config in its environment.
    if custom.is_none() && override_command.is_none() && agent == "opencode" {
        agent_tools::extend_opencode_env(&mut child_env, session_id, repo);
    }
    // A CLI profile gets them through the MCP option it declares, or a note that it cannot.
    let (custom_tool_args, custom_tool_note) = custom
        .as_ref()
        .map(|launch| agent_tools::generic_tools(session_id, child_cwd, &launch.mcp))
        .unwrap_or_default();
    // Bound before the agent starts: Claude Code's hook for the reply names the port.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let mut reply_token = None;
    // Values the managed MCP servers' entries refer to (`${NOYCE_MCP_...}`).
    if custom.is_none() && override_command.is_none() {
        child_env.extend(
            mcp_servers::current_plan(agent, repo, false)
                .map(|plan| plan.env)
                .unwrap_or_default(),
        );
        // The launch hook owns this chat's prompts. The flag travels with the process, so an
        // integrated hook stands down whichever Noyce home it reads (a WSL distro's included).
        let suggest = agent_tools::suggestions_for(agent, repo, &child_env);
        let reply_port = if std::env::var_os(agent_tools::TELLS_REPLY_ENV).is_some() {
            Some(listener.local_addr()?.port())
        } else {
            None
        };
        let hooked = agent_tools::prepare_approval_hook(
            session_id,
            repo,
            agent,
            suggest == Some(true),
            reply_port,
        );
        if hooked {
            agent_tools::mark_launch_hook(&mut child_env);
        }
        if hooked && reply_port.is_some() && wsl::target(repo).is_none() {
            let token = new_token()?;
            child_env.push((agent_tools::REPLY_TOKEN_ENV.to_owned(), token.clone()));
            reply_token = Some(token);
        }
        // Turned on only with the hook that hears them; otherwise they would cost for nothing.
        if let Some(on) = suggest.filter(|on| hooked || !on) {
            let value = if on { "true" } else { "false" };
            agent_tools::set_across_wsl(&mut child_env, agent_tools::SUGGESTIONS_ENV, value);
        }
    }
    let env_overrides = child_env.as_slice();
    let token = new_token()?;

    let log_path = session_file_path(session_id).with_extension("pty.log");
    let scrollback = Arc::new(Mutex::new(if custom.is_some() {
        Scrollback::new(SCROLLBACK_BYTES)
    } else {
        Scrollback::load_or_new(SCROLLBACK_BYTES, log_path)
    }));
    if let (Some(note), Ok(mut screen)) = (custom_tool_note, scrollback.lock()) {
        screen.append(format!("{note}\r\n").as_bytes());
    }
    let (output_tx, _) = broadcast::channel(128);
    let (input_tx, input_rx) = std::sync::mpsc::channel::<PtyInput>();
    let stopping = Arc::new(AtomicBool::new(false));

    #[cfg(windows)]
    let (child_pid, mut writer, session_handle) = {
        let (cmd, args) = if let Some(launch) = &custom {
            let mut args = launch.command.arguments.clone();
            args.extend(custom_tool_args.iter().cloned());
            (launch.command.executable.clone(), args)
        } else if let Some((c, a)) = override_command {
            (c.to_owned(), a.iter().map(|s| (*s).to_owned()).collect())
        } else if let Some(shell) = &terminal {
            (shell.program.clone(), shell.args.clone())
        } else {
            let launch = agent_tools::attach(
                with_attachment_access(
                    with_unattended_access(
                        with_project_trust(
                            web_access::with_web_access(
                                keep_resume_mode(
                                    launch_with_effort(agent, repo, model, resume_id, effort)?,
                                    env_overrides,
                                ),
                                agent,
                                // At Ask it asks before it goes to the web, as before all else.
                                unattended.as_deref().is_some_and(|access| access != "ask"),
                                env_overrides,
                            ),
                            agent,
                            unattended.as_deref(),
                            trust.as_deref(),
                        ),
                        agent,
                        unattended.as_deref(),
                    ),
                    session_id,
                    agent,
                    repo,
                    unattended.is_some(),
                ),
                session_id,
                agent,
                repo,
                agent_tools::only_noyce(env_overrides),
            );
            if let Some((distro, cwd)) = wsl::target(repo) {
                let wrapped = wsl::wrap_with_env(&distro, &cwd, &launch, env_overrides)?;
                (wrapped.executable, wrapped.arguments)
            } else {
                let (executable, mut arguments) =
                    noyce_platform::executables::agent_command(&launch.executable);
                arguments.extend(launch.arguments);
                (executable, arguments)
            }
        };

        let mut command = conpty_oxide::blocking::Command::new(cmd);
        command.args(&args);
        // `wsl.exe --cd` sets the Linux folder; a UNC working directory is not valid here.
        if wsl::target(repo).is_none() {
            command.current_dir(child_cwd);
            command.env_remove(GENERIC_LAUNCH_ENV);
            command.env_remove("CARGO_TARGET_DIR");
            if let Some(path) = agent_path(
                custom.is_none() && override_command.is_none() && terminal.is_none(),
                agent,
                env_overrides,
            ) {
                command.env("PATH", path);
            }
            for (key, value) in env_overrides {
                command.env(key, value);
            }
        }
        // The launch's scan was for this host only.
        command.env_remove(wsl::HOST_SCAN_ENV);
        // wsl.exe itself carries the inherited `WSLENV` variables across: path ones need `/p`.
        // A token in this host's environment was the distro's own (see `launch_session_with_env`),
        // so it is named there too, for this launch only.
        if wsl::target(repo).is_some()
            && let Some(list) = wsl::forward_token(
                wsl::inherited_wslenv(),
                matches!(agent, "claude" | "claude-code")
                    && std::env::var_os(claude_token::ENV).is_some(),
            )
        {
            command.env("WSLENV", list);
        }
        if matches!(agent, "claude" | "claude-code") {
            for key in noyce_platform::executables::CLAUDE_PARENT_ENV_VARS {
                command.env_remove(key);
            }
            command.env_remove(agent_tools::TELLS_REPLY_ENV);
            // The daemon hands a Claude host the long-lived token in its environment only;
            // passed on explicitly so the agent gets it however the child inherits.
            if let Ok(token) = std::env::var(claude_token::ENV) {
                command.env(claude_token::ENV, token);
            }
        }
        let session = command.spawn().map_err(|e| Error::Process(e.to_string()))?;
        let parts = session.into_parts();
        let pid = parts.child.id();
        (
            pid,
            parts.input,
            (parts.child, parts.output, parts.controller),
        )
    };

    #[cfg(unix)]
    let (child_pid, mut writer, master, mut child) = {
        let (cmd, args) = if let Some(launch) = &custom {
            let mut args = launch.command.arguments.clone();
            args.extend(custom_tool_args.iter().cloned());
            (launch.command.executable.clone(), args)
        } else if let Some((c, a)) = override_command {
            (c.to_owned(), a.iter().map(|s| (*s).to_owned()).collect())
        } else if let Some(shell) = &terminal {
            (shell.program.clone(), shell.args.clone())
        } else {
            let launch = agent_tools::attach(
                with_attachment_access(
                    with_unattended_access(
                        with_project_trust(
                            web_access::with_web_access(
                                keep_resume_mode(
                                    launch_with_effort(agent, repo, model, resume_id, effort)?,
                                    env_overrides,
                                ),
                                agent,
                                // At Ask it asks before it goes to the web, as before all else.
                                unattended.as_deref().is_some_and(|access| access != "ask"),
                                env_overrides,
                            ),
                            agent,
                            unattended.as_deref(),
                            trust.as_deref(),
                        ),
                        agent,
                        unattended.as_deref(),
                    ),
                    session_id,
                    agent,
                    repo,
                    unattended.is_some(),
                ),
                session_id,
                agent,
                repo,
                agent_tools::only_noyce(env_overrides),
            );
            // By absolute path, as on Windows: a CLI found only in an install folder (a desktop
            // app started from the Dock or a launcher has a short PATH) still starts.
            let (executable, mut arguments) =
                noyce_platform::executables::agent_command(&launch.executable);
            arguments.extend(launch.arguments);
            (executable, arguments)
        };

        let pair = portable_pty::native_pty_system()
            .openpty(portable_pty::PtySize {
                rows: 24,
                cols: 80,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| Error::Process(e.to_string()))?;

        let mut command = portable_pty::CommandBuilder::new(cmd);
        command.args(&args);
        command.cwd(child_cwd);
        command.env_remove(GENERIC_LAUNCH_ENV);
        if let Some(path) = agent_path(
            custom.is_none() && override_command.is_none() && terminal.is_none(),
            agent,
            env_overrides,
        ) {
            command.env("PATH", path);
        }
        // As for the agent's background commands: a server's service lacks what its terminal has.
        if custom.is_none()
            && override_command.is_none()
            && terminal.is_none()
            && let Some((key, value)) = noyce_platform::executables::agent_sign_in_env(agent)
        {
            command.env(key, value);
        }
        for (key, value) in env_overrides {
            command.env(key, value);
        }
        if matches!(agent, "claude" | "claude-code") {
            for key in noyce_platform::executables::CLAUDE_PARENT_ENV_VARS {
                command.env_remove(key);
            }
            command.env_remove(agent_tools::TELLS_REPLY_ENV);
            // The daemon hands a Claude host the long-lived token in its environment only;
            // passed on explicitly so the agent gets it however the child inherits.
            if let Ok(token) = std::env::var(claude_token::ENV) {
                command.env(claude_token::ENV, token);
            }
        }
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|e| Error::Process(e.to_string()))?;
        drop(pair.slave);
        let pid = child.process_id().unwrap_or(0);
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| Error::Process(e.to_string()))?;
        (pid, writer, pair.master, child)
    };

    // Background thread: write received input to child PTY stdin
    let input_session = session_id.to_owned();
    std::thread::spawn(move || {
        let mut submitted = false;
        while let Ok(input) = input_rx.recv() {
            let written = writer.write_all(&input.bytes).is_ok() && writer.flush().is_ok();
            if written && !submitted && input.bytes.iter().any(|b| matches!(b, b'\r' | b'\n')) {
                submitted = true;
                record_first_input(&input_session);
            }
            if let Some(acknowledge) = input.written {
                let _ = acknowledge.send(written);
            }
            if !written {
                break;
            }
        }
    });

    // Background thread: read child PTY stdout and broadcast to clients
    let sb_clone = Arc::clone(&scrollback);
    let tx_clone = output_tx.clone();
    let stopping_clone = Arc::clone(&stopping);

    let exit_code = Arc::new(Mutex::new(None));
    #[cfg(windows)]
    let (mut child, mut output, controller) = session_handle;
    #[cfg(windows)]
    let resize: Arc<dyn Fn(u16, u16) + Send + Sync> = {
        let controller = controller.clone();
        Arc::new(move |cols, rows| {
            if let Ok(size) = conpty_oxide::Size::try_new(cols, rows) {
                let _ = controller.resize(size);
            }
        })
    };
    #[cfg(windows)]
    let child = if custom.is_some() {
        let status = Arc::clone(&exit_code);
        std::thread::spawn(move || {
            if let (Ok(exit), Ok(mut code)) = (child.wait(), status.lock()) {
                *code = Some(exit.code());
            }
        });
        None
    } else {
        Some(child)
    };
    #[cfg(windows)]
    std::thread::spawn(move || {
        let (_child, _controller) = (child, controller);
        let mut buffer = [0u8; 4096];
        while !stopping_clone.load(Ordering::Relaxed) {
            match output.read(&mut buffer) {
                Ok(0) => break,
                Ok(count) => {
                    let chunk = buffer[..count].to_vec();
                    // Sent under the scrollback lock so a viewer that subscribes and reads the
                    // bytes since its cursor in one step sees each byte exactly once.
                    if let Ok(mut sb) = sb_clone.lock() {
                        sb.append(&chunk);
                        let _ = tx_clone.send(chunk);
                    }
                }
                Err(_) => break,
            }
        }
    });

    #[cfg(unix)]
    let reader = master.try_clone_reader();
    #[cfg(unix)]
    let resize: Arc<dyn Fn(u16, u16) + Send + Sync> = {
        let master = Mutex::new(master);
        Arc::new(move |cols, rows| {
            if let Ok(master) = master.lock() {
                let _ = master.resize(portable_pty::PtySize {
                    cols,
                    rows,
                    pixel_width: 0,
                    pixel_height: 0,
                });
            }
        })
    };
    #[cfg(unix)]
    let child = if custom.is_some() {
        let status = Arc::clone(&exit_code);
        std::thread::spawn(move || {
            if let (Ok(exit), Ok(mut code)) = (child.wait(), status.lock()) {
                *code = Some(exit.exit_code());
            }
        });
        None
    } else {
        Some(child)
    };
    #[cfg(unix)]
    std::thread::spawn(move || {
        if let Ok(mut reader) = reader {
            let mut buffer = [0u8; 4096];
            while !stopping_clone.load(Ordering::Relaxed) {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => {
                        let chunk = buffer[..count].to_vec();
                        if let Ok(mut sb) = sb_clone.lock() {
                            sb.append(&chunk);
                            let _ = tx_clone.send(chunk);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        if let Some(mut child) = child {
            let _ = child.kill();
        }
    });

    serve_host(HostParts {
        listener,
        reply_token,
        session_id,
        agent,
        repo,
        model,
        token,
        child_pid,
        scrollback,
        output_tx,
        input_tx,
        stopping,
        resize,
        protocol: false,
        exit_code: Some(exit_code),
        native_id: resume_id.map(|id| compose_native_id(agent, id)),
        turn: None,
        screen_agent: custom
            .as_ref()
            .and_then(|launch| launch.screen_agent.clone()),
    })
    .await
}

/// A new random token for a loopback host.
fn new_token() -> Result<String, Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Process(e.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Everything the loopback host needs once its child (PTY or protocol driver) is running.
pub(crate) struct HostParts<'a> {
    /// Bound to a free port of `127.0.0.1`.
    pub(crate) listener: tokio::net::TcpListener,
    /// What Claude Code's hook for the reply shows, when the launch carries one.
    pub(crate) reply_token: Option<String>,
    pub(crate) exit_code: Option<Arc<Mutex<Option<u32>>>>,
    pub(crate) session_id: &'a str,
    pub(crate) agent: &'a str,
    pub(crate) repo: &'a Path,
    pub(crate) model: Option<&'a str>,
    pub(crate) token: String,
    pub(crate) child_pid: u32,
    pub(crate) scrollback: Arc<Mutex<Scrollback>>,
    pub(crate) output_tx: broadcast::Sender<Vec<u8>>,
    pub(crate) input_tx: std::sync::mpsc::Sender<PtyInput>,
    pub(crate) stopping: Arc<AtomicBool>,
    pub(crate) resize: Arc<dyn Fn(u16, u16) + Send + Sync>,
    /// Protocol hosts have no terminal screen, so the PTY readiness checks do not apply.
    pub(crate) protocol: bool,
    /// Composite native session ID already known at start-up (a resumed session).
    pub(crate) native_id: Option<String>,
    /// Live turn state and cancellation, for a protocol-mode host.
    pub(crate) turn: Option<TurnControl>,
    /// See [`GenericLaunch::screen_agent`].
    pub(crate) screen_agent: Option<String>,
}

/// Records the session and serves its authenticated loopback listener until the child exits.
pub(crate) async fn serve_host(parts: HostParts<'_>) -> Result<(), Error> {
    let HostParts {
        listener,
        reply_token,
        exit_code,
        session_id,
        agent,
        repo,
        model,
        token,
        child_pid,
        scrollback,
        output_tx,
        input_tx,
        stopping,
        resize,
        protocol,
        native_id,
        turn,
        screen_agent,
    } = parts;
    let port = listener.local_addr()?.port();
    let host_pid = std::process::id();

    let record = SessionRecord {
        session_id: session_id.to_owned(),
        agent: agent.to_owned(),
        repo_path: repo.display().to_string(),
        model: model.map(ToOwned::to_owned),
        host_pid,
        child_pid,
        port,
        token: token.clone(),
        started_at: chrono::Utc::now().to_rfc3339(),
        native_id,
        first_input_at: None,
    };
    save_session_record(&record)?;
    // Started: the daemon now deletes the startup log this host's stderr writes to.
    if std::env::args().nth(1).as_deref() == Some("pty-host") {
        noyce_platform::silence_stderr();
    }

    let last_ctrl_c = Arc::new(Mutex::new(None));
    let final_screen = Arc::clone(&scrollback);
    if let Ok(mut output) = scrollback.lock() {
        output.reflow = reflow::needed(session_id, agent, protocol);
    }
    let heard = Arc::clone(&scrollback);
    // The chat of an agent on another machine shows none of its messages, so none is read there.
    if agent == "codex"
        && !protocol
        && screen_agent.is_none()
        && let Ok(mut output) = scrollback.lock()
    {
        output.reply = Some(writing::ScreenReader::default());
    }
    let state = Arc::new(HostState {
        // Screen rules follow the agent the terminal shows, not the program that shows it.
        agent: screen_agent.unwrap_or_else(|| agent.to_owned()),
        token,
        session_id: session_id.to_owned(),
        child_pid,
        scrollback,
        output_tx,
        input_tx,
        stopping: Arc::clone(&stopping),
        resize,
        protocol,
        turn,
        recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
        last_ctrl_c: Arc::clone(&last_ctrl_c),
    });

    let app = Router::new()
        .route("/health", get(host_health_handler))
        .route("/screen", get(host_screen_handler))
        .route("/stream", get(host_stream_handler))
        .route("/suggestion", post(host_suggestion_handler))
        .route(
            "/writing",
            get(writing::get_handler).post(writing::post_handler),
        )
        .route("/command-output", get(command_output::get_handler))
        .route("/input", post(host_input_handler))
        .route("/retry-enter", post(host_retry_enter_handler))
        .route(
            "/confirm-model-switch",
            post(host_confirm_model_switch_handler),
        )
        .route("/confirm-trust", post(host_confirm_trust_handler))
        .route("/skip-hooks", post(host_skip_hooks_handler))
        .route("/interrupt", post(host_interrupt_handler))
        .route("/background", post(host_background_handler))
        .route("/steer", post(host_steer_handler))
        .layer(axum::extract::DefaultBodyLimit::max(64 * 1024))
        .route("/stop", post(host_stop_handler))
        .with_state(state);
    let app = match reply_token {
        Some(token) => app.merge(writing::reply_hook(token, heard)),
        None => app,
    };

    let session_id_clean = session_id.to_owned();
    let shutdown = Arc::clone(&stopping);
    let _ = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            while !shutdown.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                if !is_pid_alive(child_pid) {
                    break;
                }
            }
        })
        .await;

    let stop_requested = stopping.swap(true, Ordering::Relaxed);
    let since_ctrl_c = last_ctrl_c
        .lock()
        .ok()
        .and_then(|at| at.map(|at| at.elapsed()));
    let mut exit = exit_now(classify_exit(stop_requested, since_ctrl_c));
    if agent == "generic-cli"
        && let Some(code) = exit_code
    {
        // The process handle may report completion just before the waiter stores its code.
        for _ in 0..10 {
            exit.exit_code = code.lock().ok().and_then(|code| *code);
            if exit.exit_code.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    write_exit_info(&session_id_clean, &exit);
    remove_session_record(&session_id_clean);
    let words = (exit.reason == ExitReason::Exited)
        .then(|| {
            final_screen
                .lock()
                .ok()
                .and_then(|output| last_error_line(&output.screen_rows()))
        })
        .flatten();
    write_last_words(&sessions_dir(), &session_id_clean, words.as_deref());
    Ok(())
}

/// The agent's own error line from its final screen, such as Codex's
/// "Error: account/read failed: ...", so a run that ends can say why.
fn last_error_line(rows: &[String]) -> Option<String> {
    rows.iter()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .rev()
        .take(12)
        .find_map(|row| {
            let at = row.to_lowercase().find("error")?;
            Some(row[at..].chars().take(300).collect())
        })
}

fn write_last_words(dir: &Path, session_id: &str, words: Option<&str>) {
    if !valid_session_id(session_id) {
        return;
    }
    let path = dir.join(format!("{session_id}.lastwords"));
    match words {
        Some(words) => {
            let _ = noyce_platform::write_private_file(&path, words.as_bytes());
        }
        None => {
            let _ = fs::remove_file(path);
        }
    }
}

/// The error line an agent showed as it quit by itself, if it showed one.
#[must_use]
pub fn read_last_words(session_id: &str) -> Option<String> {
    if !valid_session_id(session_id) {
        return None;
    }
    fs::read_to_string(sessions_dir().join(format!("{session_id}.lastwords")))
        .ok()
        .filter(|words| !words.trim().is_empty())
}

fn valid_loopback_headers(headers: &HeaderMap) -> bool {
    let host = headers
        .get("host")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<axum::http::uri::Authority>().ok());
    if !host.is_some_and(|h| matches!(h.host(), "localhost" | "127.0.0.1")) {
        return false;
    }
    match headers.get("origin") {
        None => true,
        Some(value) => value
            .to_str()
            .ok()
            .and_then(|v| v.parse::<axum::http::Uri>().ok())
            .is_some_and(|u| {
                matches!(u.scheme_str(), Some("http" | "https"))
                    && matches!(u.host(), Some("localhost" | "127.0.0.1"))
            }),
    }
}

#[derive(Default, Deserialize)]
struct TerminalQuery {
    after: Option<u64>,
    cols: Option<u16>,
    rows: Option<u16>,
}

async fn host_screen_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Query(query): Query<TerminalQuery>,
) -> impl IntoResponse {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status.into_response();
    }
    let mut changed = false;
    if let (Some(cols), Some(rows)) = (query.cols, query.rows) {
        if !(20..=500).contains(&cols) || !(4..=200).contains(&rows) {
            return StatusCode::BAD_REQUEST.into_response();
        }
        changed = state
            .scrollback
            .lock()
            .is_ok_and(|output| output.parser.screen().size() != (rows, cols));
        if changed {
            if let Ok(mut output) = state.scrollback.lock() {
                output.resize(rows, cols);
            }
            (state.resize)(cols, rows);
        }
    }
    let screen = match state.scrollback.lock() {
        Ok(output) => {
            // After a resize the viewer redraws from a snapshot at the new size.
            let mut value = if changed {
                output.redrawn()
            } else {
                output.output_since(query.after)
            };
            value["screen"] = serde_json::json!(output.screen_rows().join("\n"));
            // The size the agent draws for, so a viewer that is not driving it can match it.
            let (rows, cols) = output.parser.screen().size();
            value["cols"] = serde_json::json!(cols);
            value["rows"] = serde_json::json!(rows);
            value
        }
        Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response(),
    };
    Json(screen).into_response()
}

#[derive(Deserialize)]
struct SuggestionRequest {
    text: String,
}

/// Takes the next message the agent suggests, from its own launch hook (`noyce hook --launch`).
async fn host_suggestion_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Json(request): Json<SuggestionRequest>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    match state.scrollback.lock() {
        Ok(mut output) => {
            output.suggestion = request.text;
            StatusCode::OK
        }
        Err(_) => StatusCode::SERVICE_UNAVAILABLE,
    }
}

/// Native turn controls advertised by a hosted agent.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct NativeTurnState {
    /// Screen evidence that the terminal agent is working; absent when unknown.
    pub busy: Option<bool>,
    /// Whether the current tool offers native backgrounding.
    pub can_background: bool,
    /// Whether the terminal shows its own read-only message queue.
    pub native_queue: bool,
    /// Background work indicators reported by the terminal.
    pub background_tasks: Vec<String>,
    /// Native action used by Send now.
    pub send_now_mode: String,
}

/// The mode a terminal Antigravity chat shows in its idle footer (`? for shortcuts ... auto ·
/// Gemini 4 Hydrogen · medium`): `auto`, `plan`, `accept-edits`, or `normal` when the footer has
/// no mode word (checked live on agy 1.5). `None` when the idle footer is not on screen.
fn agy_terminal_mode(rows: &[String]) -> Option<&'static str> {
    let footer =
        footer_rows(rows).find(|row| row.contains("? for shortcuts") && row.contains('\u{b7}'))?;
    let before = footer.split('\u{b7}').next()?;
    match before.split_whitespace().last()? {
        "auto" => Some("auto"),
        "plan" => Some("plan"),
        "accept-edits" => Some("accept-edits"),
        _ => Some("normal"),
    }
}

/// The last rows with something on them, where an agent's terminal app keeps its footer.
fn footer_rows(rows: &[String]) -> impl Iterator<Item = &String> {
    rows.iter()
        .rev()
        .filter(|row| !row.trim().is_empty())
        .take(3)
}

fn native_turn_state(agent: &str, protocol: bool, rows: &[String]) -> NativeTurnState {
    let text = rows.join("\n").to_lowercase();
    let claude = matches!(agent, "claude" | "claude-code");
    let can_background = !protocol
        && matches!(agent, "claude" | "claude-code" | "agy" | "antigravity")
        && text.contains("ctrl+b to run in background");
    // Codex in a terminal shows `Working (12s • esc to interrupt)` while a turn runs. Its
    // transcript reads as idle while a long command runs, so without this Stop found nothing
    // to stop and the command ran to the end. Codex has no reliable idle marker: unknown stays
    // unknown and the transcript decides.
    let codex = agent == "codex";
    // Antigravity's footer says `esc to cancel` while a turn runs and `? for shortcuts` when it
    // takes a message (checked live on agy 1.6.5). Its transcript still reads as working after
    // Esc, which kept messages queued and let Stop be pressed again. Only the footer counts: a
    // question on screen can offer `esc to cancel` too.
    let antigravity = matches!(agent, "agy" | "antigravity");
    // With messages in its own queue, which it takes when the turn ends, the footer offers to
    // edit them instead.
    let cancels = |row: &String| {
        let row = row.trim_start();
        (row.starts_with("esc to cancel") || row.starts_with("Press up to edit queued messages"))
            && row.contains('\u{b7}')
    };
    let working = if antigravity {
        footer_rows(rows).any(cancels)
    } else {
        text.contains("esc to interrupt")
    };
    let busy = if protocol || !(claude || codex || antigravity) {
        None
    } else if working {
        Some(true)
    } else if codex {
        None
    } else if footer_rows(rows).any(|row| row.contains("? for shortcuts")) {
        Some(false)
    } else {
        None
    };
    NativeTurnState {
        busy,
        can_background,
        native_queue: claude
            && (text.contains("ctrl+x ctrl+s to send now")
                || text.contains("press up to edit queued messages")),
        background_tasks: rows
            .iter()
            .filter(|row| row.to_lowercase().contains("background task"))
            .map(|_| "Background task".to_owned())
            .collect(),
        // Never "interrupt": stopping work is the person's explicit choice, not a fallback.
        // Claude Code queues text typed while it works and adds it at its next step (checked
        // live on 2.1.240); agents without a non-destructive path keep the message queued.
        send_now_mode: if can_background {
            "background"
        } else if protocol && agent == "codex" {
            "steer"
        } else if claude && !protocol {
            "native_queue"
        } else {
            "queue"
        }
        .to_owned(),
    }
}

async fn host_health_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> impl IntoResponse {
    if !valid_loopback_headers(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));
    if auth != Some(&state.token) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let setup = if state.protocol {
        None
    } else {
        state.scrollback.lock().ok().and_then(|output| {
            setup_blocker_from_rows(&state.agent, &output.screen_rows(), output.len())
        })
    };
    let native = state
        .scrollback
        .lock()
        .ok()
        .map(|output| native_turn_state(&state.agent, state.protocol, &output.screen_rows()))
        .unwrap_or_default();
    let (limit_message, auth_failed) =
        state
            .scrollback
            .lock()
            .ok()
            .map_or((None, false), |output| {
                let flagged = output.limit_message.is_some();
                (
                    // A protocol host was told by the agent itself, not by its screen.
                    if state.protocol {
                        output.limit_message.clone()
                    } else {
                        live_limit_message(&state.agent, &output.screen_rows(), flagged)
                    },
                    refused(&output, &state.agent, state.protocol),
                )
            });
    // Offered only once the agent has finished and waits for nothing else.
    let finished = noyce_core::capabilities::capabilities(&state.agent, state.protocol).suggestions
        && setup.is_none()
        && limit_message.is_none()
        && native.busy != Some(true)
        && !native.native_queue;
    let suggestion = state
        .scrollback
        .lock()
        .ok()
        .and_then(|output| output.offered_suggestion().map(str::to_owned))
        .filter(|_| finished);
    Json(serde_json::json!({
        "ok": true,
        "session_id": state.session_id,
        "child_pid": state.child_pid,
        "suggestion": suggestion,
        "protocol": state.protocol,
        "setup": setup,
        "limit_message": limit_message,
        "auth_failed": auth_failed,
        // Fall back to the transcript when the terminal has neither a working nor an idle marker.
        "busy": if limit_message.is_some() || auth_failed {
            Some(false)
        } else {
            state
                .turn
                .as_ref()
                .map(|turn| turn.busy.load(Ordering::Relaxed))
                .or(if setup.is_none() { native.busy } else { None })
        },
        "can_background": native.can_background,
        "native_queue": native.native_queue,
        "background_tasks": native.background_tasks,
        "send_now_mode": native.send_now_mode,
        // A terminal Antigravity chat's mode, read from its footer, so a resume can keep it.
        "terminal_mode": if !state.protocol && matches!(state.agent.as_str(), "agy" | "antigravity") {
            state
                .scrollback
                .lock()
                .ok()
                .and_then(|output| agy_terminal_mode(&output.screen_rows()))
        } else {
            None
        },
        // Reported only when the agent offers it: the composer shows its toggle then.
        "plan_mode": state
            .turn
            .as_ref()
            .filter(|turn| turn.plan.supported.load(Ordering::Relaxed))
            .map(|turn| serde_json::json!({"on": turn.plan.on.load(Ordering::Relaxed)})),
    }))
    .into_response()
}

const SCROLLBACK_BYTES: usize = 256 * 1024;
/// Recent characters of rendered text that readiness matching may look at.
const SCREEN_TAIL_CHARS: usize = 8192;

/// Renders terminal bytes through a VT100 screen model and returns each row.
fn render_screen_rows(bytes: &[u8]) -> Vec<String> {
    let mut parser = vt100::Parser::new(24, 160, 0);
    parser.process(bytes);
    parser.screen().rows(0, 160).collect()
}

/// Lower-cased, whitespace-collapsed text of what the rendered VT100 screen shows now.
fn screen_text_from_rows(rows: &[String]) -> String {
    let text = rows
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let tail = text
        .char_indices()
        .rev()
        .nth(SCREEN_TAIL_CHARS)
        .map_or(0, |(at, _)| at);
    text[tail..].to_owned()
}

fn last_of(text: &str, marks: &[&str]) -> Option<usize> {
    marks.iter().filter_map(|mark| text.rfind(mark)).max()
}

/// Position of the last Claude Code composer box: a long rule followed by the `>` prompt.
fn last_composer(text: &str) -> Option<usize> {
    let (mut rule, mut found) = (0, None);
    for (at, character) in text.char_indices() {
        match character {
            '─' => rule += 1,
            ' ' => {}
            '>' | '❯' if rule >= 10 => {
                found = Some(at);
                rule = 0;
            }
            _ => rule = 0,
        }
    }
    found
}

/// A screen that keeps a hosted agent from accepting chat input until a person answers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupBlocker {
    /// The agent asks whether to trust the folder.
    TrustFolder,
    /// Any other login, choice or confirmation screen; only the terminal can answer it.
    Setup,
    /// The agent asks permission for a tool call (a command, an edit) in its own terminal.
    Permission,
}

/// Wording unique to each agent's tool-permission prompt (lower-cased screen text). Every such
/// prompt carries one of these, and no other screen does.
///
/// Codex words a command approval and an MCP tool approval differently, so both are listed. A
/// bare option label such as "allow for this session" is deliberately not one of them: the same
/// label appears on menus nobody has to answer, and matching it would hold chat input open on a
/// screen that is not a permission prompt.
fn permission_marks(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" | "claude-code" => &["tell claude what to do differently"],
        "codex" => &[
            "tell codex what to do differently",
            "mcp server to run tool",
            "run the tool and remember this choice",
        ],
        _ => &[],
    }
}

/// A terminal host (`generic-cli`, `generic-cli:<program>`, a shell, OpenCode) that was not told
/// which agent it shows. An SSH agent chat names its agent (`GenericLaunch::screen_agent`) and is
/// read by that agent's own rules; this covers every other terminal. The folder questions of Claude Code, Codex and Antigravity there
/// are reported as a screen to answer in the terminal, never answered by Noyce: any program can
/// print those words with "Yes" highlighted, so a typed Enter could confirm something else.
const TERMINAL_TRUST_MARKS: &[&str] = &[
    "yes, i trust this folder",
    "yes, i trust this repository",
    "do you trust the contents of this directory",
    "trust this folder? codex",
    "do you trust the contents of this project?",
];

/// The question each agent asks before first working in a folder (lower-cased screen text).
fn trust_marks(agent: &str) -> &'static [&'static str] {
    match agent {
        // Claude Code 2.1.357 names the repository a worktree belongs to.
        "claude" | "claude-code" => &["yes, i trust this folder", "yes, i trust this repository"],
        // Codex 0.172 and later: "Folder access ... Trust this folder? ... 1. Trust and continue".
        "codex" => &[
            "do you trust the contents of this directory",
            "trust this folder?",
        ],
        "agy" | "antigravity" => &["do you trust the contents of this project?"],
        // Answered only for an agent Noyce knows by name, never from screen text alone.
        _ => &[],
    }
}

/// Start-up screen markers per agent: blockers, ready prompts, and whether a ready prompt
/// must have been seen before input is accepted.
fn setup_marks(agent: &str) -> (&'static [&'static str], &'static [&'static str], bool) {
    match agent {
        "codex" => (
            &[
                "hooks are new or changed",
                "do you trust the contents of this directory",
                "trust this folder?",
                "skip until next version",
                "enter to submit answer",
                // First-run sign-in screen (seen live 2026-12-05, Codex with no usable sign-in).
                "sign in with chatgpt",
                "sign in with device code",
            ],
            &["? for shortcuts"],
            false,
        ),
        "claude" | "claude-code" => (
            &[
                "quick safety check",
                "yes, i trust this folder",
                "yes, i trust this repository",
                "yes, i accept",
                "select login method",
                "paste code here if prompted",
                "choose the text style",
                "press enter to continue",
                "detected a custom api key",
                "enter to confirm",
                "esc to cancel",
                // Plugin recommendation menu (seen live, Claude Code 2.1.x): "1. Yes, install".
                "lsp plugin recommendation",
                "would you like to install this",
                "never for this plugin",
                // Mid-session cache-rebuild confirmation dialog (seen live, Claude Code v2.1.325).
                "switch model?",
                "yes, switch to",
                // Access to an --add-dir folder, such as a chat's attachments after a switch
                // (seen live 2026-12-04). "No, exit" is the default, so a stray Enter ends Claude.
                "is this a directory you created or one you trust",
                "yes, add it",
            ],
            &["? for shortcuts"],
            true,
        ),
        "agy" | "antigravity" => (
            &[
                "do you trust the contents of this project?",
                AGY_LOGIN,
                // First-run screens (seen live 2026-12-23): the look, then the data-use consent.
                "choose your color scheme",
                "terms of service & data use",
                "yes, i agree to help improve antigravity",
            ],
            &["? for shortcuts"],
            false,
        ),
        _ => (TERMINAL_TRUST_MARKS, &["? for shortcuts"], false),
    }
}

/// The menu Antigravity waits at when it has no sign-in (seen live 2026-12-26, 1.6.4).
const AGY_LOGIN: &str = "select login method";

/// Position of the agent's last normal input prompt on the rendered screen text.
fn last_ready(agent: &str, text: &str) -> Option<usize> {
    let composer = if matches!(agent, "claude" | "claude-code") {
        last_composer(text)
    } else {
        None
    };
    last_of(text, setup_marks(agent).1).max(composer)
}

/// True while the agent shows a startup, trust, login or choice screen, or has not yet
/// shown its normal input prompt. Chat input must wait: Noyce never answers such a screen
/// by itself. The person answers in the terminal, or confirms folder trust with one explicit
/// click ([`confirm_trust`]).
///
/// Matching is per agent on the recent rendered screen, and the latest marker wins. The
/// strings for agy, Codex and Claude Code were seen live (Claude Code v2.1.322, see
/// `fixtures/claude-code/`).
fn startup_needs_setup_from_rows(agent: &str, rows: &[String], bytes_len: usize) -> bool {
    let (blockers, _, require_ready) = setup_marks(agent);
    let recent = screen_text_from_rows(rows);
    if let Some(blocked) = last_of(&recent, blockers).max(last_of(&recent, permission_marks(agent)))
    {
        return last_ready(agent, &recent).is_none_or(|ready| ready < blocked);
    }
    // Once the ring wraps, the startup frames are gone and only blockers can be judged.
    require_ready && bytes_len < SCROLLBACK_BYTES && last_ready(agent, &recent).is_none()
}

/// True when a selection marker sits directly before a "yes" option at or after `from`.
fn affirmative_selected(text: &str, from: usize) -> bool {
    text.char_indices()
        .filter(|(at, mark)| *at >= from && matches!(mark, '❯' | '›' | '>'))
        .any(|(at, mark)| {
            let rest = text[at + mark.len_utf8()..].trim_start();
            let rest = rest.strip_prefix("1.").map_or(rest, str::trim_start);
            rest.starts_with("yes") || rest.starts_with("trust and continue")
        })
}

/// The screen a person has to answer before the agent takes chat input, if one is showing.
/// A normal start-up that simply has not reached its prompt yet reports nothing.
fn setup_blocker_from_rows(agent: &str, rows: &[String], bytes_len: usize) -> Option<SetupBlocker> {
    if !startup_needs_setup_from_rows(agent, rows, bytes_len) {
        return None;
    }
    let recent = screen_text_from_rows(rows);
    let setup = last_of(&recent, setup_marks(agent).0);
    let permission = last_of(&recent, permission_marks(agent));
    // The newest screen wins: a permission prompt after a setup screen is what is showing now.
    if permission.is_some() && permission > setup {
        return Some(SetupBlocker::Permission);
    }
    let blocked = setup?;
    // The trust question must be the screen showing now, not one already answered.
    let trust = last_of(&recent, trust_marks(agent)).filter(|trust| {
        last_ready(agent, &recent).is_none_or(|ready| ready < *trust)
            && !recent[blocked..].contains("switch model?")
            && (agent != "codex" || *trust == blocked)
    });
    Some(if trust.is_some() {
        SetupBlocker::TrustFolder
    } else {
        SetupBlocker::Setup
    })
}

/// Whether the trust question is showing, and whether its "yes" answer is the highlighted one.
fn trust_prompt_state(agent: &str, rows: &[String], bytes_len: usize) -> Option<bool> {
    (setup_blocker_from_rows(agent, rows, bytes_len) == Some(SetupBlocker::TrustFolder)).then(
        || {
            let recent = screen_text_from_rows(rows);
            let from = last_of(&recent, trust_marks(agent)).map_or(0, |at| at.saturating_sub(240));
            affirmative_selected(&recent, from)
        },
    )
}

/// Whether Codex asks about hooks it does not know, and whether its answer to go on without them
/// is the highlighted one.
fn hooks_prompt_state(agent: &str, rows: &[String], bytes_len: usize) -> Option<bool> {
    const ASKS: &str = "hooks are new or changed";
    if agent != "codex"
        || setup_blocker_from_rows(agent, rows, bytes_len) != Some(SetupBlocker::Setup)
    {
        return None;
    }
    let recent = screen_text_from_rows(rows);
    let from = recent.rfind(ASKS)?;
    if last_of(&recent, setup_marks(agent).0) != Some(from) {
        return None;
    }
    let asked = &recent[from..];
    // Only a screen that offers this answer is one Noyce knows.
    asked.find("continue without trusting")?;
    Some(asked.split(['\u{203a}', '>']).skip(1).any(|option| {
        let option = option
            .trim_start()
            .trim_start_matches(|c: char| c.is_ascii_digit());
        option
            .trim_start_matches(['.', ' '])
            .starts_with("continue without trusting")
    }))
}

#[cfg(test)]
fn startup_needs_setup(agent: &str, bytes: &[u8]) -> bool {
    startup_needs_setup_from_rows(agent, &render_screen_rows(bytes), bytes.len())
}

/// The limit message to report: only while the agent is not shown working and its screen ends
/// with a limit line (see `noyce_core::quota::live_terminal_limit`). The raw output scan
/// (`flagged`) also fires on the same words printed in a command, a diff or a reply.
fn live_limit_message(agent: &str, rows: &[String], flagged: bool) -> Option<String> {
    if !flagged || native_turn_state(agent, false, rows).busy == Some(true) {
        return None;
    }
    noyce_core::quota::live_terminal_limit(rows)
}

/// Whether the agent's sign-in is refused now. A protocol host was told by the agent; a terminal
/// is judged by the screen it shows, so a line that passes leaves no mark.
fn refused(output: &Scrollback, agent: &str, protocol: bool) -> bool {
    if protocol {
        return output.auth_failed;
    }
    let rows = output.screen_rows();
    if native_turn_state(agent, false, &rows).busy == Some(true) {
        return false;
    }
    let text = screen_text_from_rows(&rows);
    let menu = matches!(agent, "agy" | "antigravity")
        && last_of(&text, &[AGY_LOGIN]) > last_ready(agent, &text);
    menu || claude_token::refused_on_screen(agent, &rows)
}

/// Whether pasted input should wait: a limit is shown and no ready prompt was drawn after it.
fn limit_blocks_prompt(agent: &str, rows: &[String]) -> bool {
    if native_turn_state(agent, false, rows).busy == Some(true) {
        return false;
    }
    let recent = noyce_core::quota::limit_words(&screen_text_from_rows(rows));
    let limit_pos = noyce_core::quota::LIMIT_MARKERS
        .iter()
        .filter_map(|marker| recent.rfind(marker))
        .max();
    match (limit_pos, last_ready(agent, &recent)) {
        (Some(at), Some(ready)) => ready < at,
        (Some(_), None) => true,
        (None, Some(_)) => false,
        (None, None) => true,
    }
}

async fn host_input_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    body: axum::body::Bytes,
) -> StatusCode {
    if !valid_loopback_headers(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let authenticated = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.strip_prefix("Bearer ") == Some(state.token.as_str()));
    if !authenticated {
        return StatusCode::UNAUTHORIZED;
    }
    if body.is_empty() {
        return StatusCode::BAD_REQUEST;
    }
    if body.as_ref() == b"/compact"
        && state
            .turn
            .as_ref()
            .is_some_and(|turn| turn.busy.load(Ordering::Relaxed))
    {
        return StatusCode::CONFLICT;
    }
    // A Gnomcode 1.x daemon still talking to this host sends the old header name.
    if let Some(request_id) = headers
        .get("x-noyce-request-id")
        .or_else(|| headers.get("x-gnomcode-request-id"))
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|id| !id.is_empty() && id.len() <= 128)
        && let Ok(mut seen) = state.recent_input_ids.lock()
    {
        if seen.iter().any(|existing| existing == request_id) {
            return StatusCode::OK;
        }
        if seen.len() >= 128 {
            seen.pop_front();
        }
        seen.push_back(request_id.to_owned());
    }

    if !state.protocol
        && matches!(
            state.agent.as_str(),
            "antigravity" | "agy" | "codex" | "claude" | "claude-code"
        )
        && (body.starts_with(b"\x1b[200~")
            || body.starts_with(b"/model ")
            || body.as_ref() == b"/compact")
        && state.scrollback.lock().map_or(true, |output| {
            let rows = output.screen_rows();
            output.total_bytes == output.live_start
                || startup_needs_setup_from_rows(&state.agent, &rows, output.len())
                || (output.limit_message.is_some() && limit_blocks_prompt(&state.agent, &rows))
                || (state.agent == "codex" && !codex_prompt_ready_with(&output.live_bytes(), &rows))
        })
    {
        return StatusCode::CONFLICT;
    }
    // Agents with no ready marker Noyce can read (OpenCode, other terminal agents) get the
    // first message once their start-up output has gone quiet, not while it is still drawing.
    if !state.protocol
        && !setup_marks(&state.agent).2
        && state.agent != "codex"
        && !matches!(state.agent.as_str(), "terminal" | "shell")
        && body.starts_with(b"\x1b[200~")
        && state
            .scrollback
            .lock()
            .map_or(true, |output| output.startup_still_drawing())
    {
        return StatusCode::CONFLICT;
    }
    if let Ok(mut output) = state.scrollback.lock() {
        output.limit_message = None;
        output.had_input = true;
    }
    state.note_input(&body);
    let (written, acknowledged) = tokio::sync::oneshot::channel();
    if state
        .input_tx
        .send(PtyInput {
            bytes: body.to_vec(),
            written: Some(written),
        })
        .is_err()
    {
        return StatusCode::GONE;
    }
    match tokio::time::timeout(Duration::from_secs(2), acknowledged).await {
        Ok(Ok(true)) => StatusCode::OK,
        Ok(_) => StatusCode::GONE,
        Err(_) => StatusCode::GATEWAY_TIMEOUT,
    }
}

fn codex_prompt_ready_with(bytes: &[u8], rows: &[String]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let idle = text
        .rfind("state=idle:app=codex")
        .into_iter()
        .chain(text.rfind("state=done:app=codex"))
        .max();
    let working = text.rfind("state=working:app=codex");
    if let Some(idle) = idle {
        return working.is_none_or(|working| idle > working);
    }
    // While Codex starts, its header shows `loading` in place of the model even though the
    // composer and `? for shortcuts` are already drawn. Input typed then is lost, and Codex can
    // exit (seen with a queued message sent to a freshly woken chat).
    if rows
        .iter()
        .any(|row| row.trim().eq_ignore_ascii_case("loading"))
    {
        return false;
    }
    let tail = rows
        .iter()
        .filter(|row| !row.trim().is_empty())
        .rev()
        .take(8)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    tail.contains("? for shortcuts") && !tail.ends_with("loading")
}

#[cfg(test)]
fn codex_prompt_ready(bytes: &[u8]) -> bool {
    codex_prompt_ready_with(bytes, &render_screen_rows(bytes))
}

/// True only when the rendered VT100 screen proves the composer still holds `prompt`
/// and no startup/confirmation dialog is blocking input.
#[must_use]
pub fn composer_has_unsubmitted_prompt(agent: &str, bytes: &[u8], prompt: &str) -> bool {
    composer_has_unsubmitted_prompt_from_rows(
        agent,
        &render_screen_rows(bytes),
        bytes.len(),
        prompt,
    )
}

fn composer_has_unsubmitted_prompt_from_rows(
    agent: &str,
    rows: &[String],
    bytes_len: usize,
    prompt: &str,
) -> bool {
    if startup_needs_setup_from_rows(agent, rows, bytes_len) {
        return false;
    }
    let normalized_prompt = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    if normalized_prompt.chars().count() < 3 {
        return false;
    }
    let needle: String = normalized_prompt.chars().take(48).collect();
    let bottom = rows
        .iter()
        .filter(|row| !row.trim().is_empty())
        .rev()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    const MARKS: [char; 3] = ['>', '❯', '›'];
    // A prompt with a marker character of its own (a tagged note's `<tag>`) has markers inside
    // it, so the last marker on screen can sit after the start of the prompt's own text: then
    // any marker before the text counts.
    let marker_pos = if normalized_prompt.contains(MARKS) {
        let at = bottom.rfind(&needle);
        at.and_then(|at| MARKS.iter().filter_map(|m| bottom[..at].rfind(*m)).min())
    } else {
        MARKS.iter().filter_map(|mark| bottom.rfind(*mark)).max()
    };
    // Claude Code folds a long paste into "[Pasted text #1 +10 lines]" in the composer, so the
    // prompt's own text (and any marker inside it) is not on screen: the composer's marker is
    // the last one.
    let folded = matches!(agent, "claude" | "claude-code")
        && prompt.trim().lines().count() > 1
        && MARKS
            .iter()
            .filter_map(|mark| bottom.rfind(*mark))
            .max()
            .is_some_and(|last| bottom[last..].contains("[pasted text #"));
    let Some(pos) = marker_pos else {
        return folded;
    };
    bottom[pos..].contains(&needle) || folded
}

#[derive(Debug, Deserialize)]
struct RetryEnterRequest {
    prompt: String,
    /// Paste the prompt again when the screen proves it never arrived.
    #[serde(default)]
    resend: bool,
}

fn authorize_loopback(headers: &HeaderMap, expected_token: &str) -> Result<(), StatusCode> {
    if !valid_loopback_headers(headers) {
        return Err(StatusCode::FORBIDDEN);
    }
    let authenticated = headers
        .get("authorization")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.strip_prefix("Bearer ") == Some(expected_token));
    if !authenticated {
        return Err(StatusCode::UNAUTHORIZED);
    }
    Ok(())
}

async fn send_enter_with_ack(state: &HostState) -> StatusCode {
    send_keys_with_ack(state, b"\r").await
}

async fn send_keys_with_ack(state: &HostState, keys: &[u8]) -> StatusCode {
    state.note_input(keys);
    let (written, acknowledged) = tokio::sync::oneshot::channel();
    if state
        .input_tx
        .send(PtyInput {
            bytes: keys.to_vec(),
            written: Some(written),
        })
        .is_err()
    {
        return StatusCode::GONE;
    }
    match tokio::time::timeout(Duration::from_secs(2), acknowledged).await {
        Ok(Ok(true)) => StatusCode::OK,
        Ok(_) => StatusCode::GONE,
        Err(_) => StatusCode::GATEWAY_TIMEOUT,
    }
}

/// True while Claude Code displays the mid-session `Switch model?` cache-rebuild confirmation
/// modal (`> 1. Yes, switch to ...` / `2. No, go back`) after the last composer/confirmation.
fn claude_model_switch_needs_confirm(rows: &[String]) -> bool {
    let recent = screen_text_from_rows(rows);
    let Some(dialog) = last_of(&recent, &["switch model?"]) else {
        return false;
    };
    recent[dialog..].contains("yes, switch to")
        && recent[dialog..].contains("no, go back")
        && last_composer(&recent).is_none_or(|comp| comp < dialog)
        && last_of(&recent, &["set model to"]).is_none_or(|done| done < dialog)
}

async fn host_retry_enter_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    Json(payload): Json<RetryEnterRequest>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    let confirmed = !state.protocol
        && state.scrollback.lock().is_ok_and(|output| {
            let rows = output.screen_rows();
            composer_has_unsubmitted_prompt_from_rows(
                &state.agent,
                &rows,
                output.len(),
                &payload.prompt,
            )
        });
    if confirmed {
        return send_enter_with_ack(&state).await;
    }
    let lost = payload.resend
        && !state.protocol
        && state.scrollback.lock().is_ok_and(|output| {
            prompt_never_arrived(
                &state.agent,
                &output.screen_rows(),
                output.len(),
                &payload.prompt,
            )
        });
    if !lost {
        return StatusCode::CONFLICT;
    }
    let pasted = send_keys_with_ack(
        &state,
        format!("\x1b[200~{}\x1b[201~", payload.prompt).as_bytes(),
    )
    .await;
    if pasted != StatusCode::OK {
        return pasted;
    }
    tokio::time::sleep(Duration::from_millis(150)).await;
    if state.agent == "codex" {
        let _ = send_keys_with_ack(&state, b"\x1b[F").await;
    }
    match send_enter_with_ack(&state).await {
        StatusCode::OK => StatusCode::ACCEPTED,
        other => other,
    }
}

/// True when the agent sits at its ready prompt and its screen shows no trace of `prompt`:
/// a paste sent while the agent was still drawing its start-up (Antigravity redraws for a
/// news banner) can vanish without a sign. Whitespace is ignored so wrapped rows still match.
fn prompt_never_arrived(agent: &str, rows: &[String], bytes_len: usize, prompt: &str) -> bool {
    if startup_needs_setup_from_rows(agent, rows, bytes_len) {
        return false;
    }
    let squash = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_whitespace())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let needle: String = squash(prompt).chars().take(16).collect();
    if needle.chars().count() < 3 {
        return false;
    }
    let recent = screen_text_from_rows(rows);
    last_ready(agent, &recent).is_some() && !squash(&rows.join("")).contains(&needle)
}

async fn host_confirm_model_switch_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    let needs_confirm = !state.protocol
        && matches!(state.agent.as_str(), "claude" | "claude-code")
        && state
            .scrollback
            .lock()
            .is_ok_and(|output| claude_model_switch_needs_confirm(&output.screen_rows()));
    if !needs_confirm {
        return StatusCode::NO_CONTENT;
    }
    send_enter_with_ack(&state).await
}

/// Answers the folder-trust question for one explicit click by the person; never on
/// Noyce's initiative. Claude Code highlights "No, exit" first, so this moves the
/// highlight and presses Enter only once the screen shows "yes" as the selected answer.
async fn host_confirm_trust_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    choose(&state, trust_prompt_state).await
}

/// Goes on without the hooks Codex asks about: they do not run, and nothing is trusted.
async fn host_skip_hooks_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    choose(&state, hooks_prompt_state).await
}

/// Moves to the answer `shown` looks for and confirms it, reading the screen before each key.
/// `409` when that question is not showing.
async fn choose(
    state: &HostState,
    shown: fn(&str, &[String], usize) -> Option<bool>,
) -> StatusCode {
    if state.protocol {
        return StatusCode::CONFLICT;
    }
    for _ in 0..4 {
        let prompt = state
            .scrollback
            .lock()
            .ok()
            .and_then(|output| shown(&state.agent, &output.screen_rows(), output.len()));
        match prompt {
            None => return StatusCode::CONFLICT,
            Some(true) => return send_enter_with_ack(state).await,
            Some(false) => {
                // Down arrow, then let the agent redraw before reading the screen again.
                let moved = send_keys_with_ack(state, b"\x1b[B").await;
                if moved != StatusCode::OK {
                    return moved;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
    StatusCode::CONFLICT
}

/// Cancels the turn a protocol-mode agent is working on. `409` when no turn is running,
/// and `404` on a PTY host, whose agent is interrupted with an Esc keystroke instead.
async fn host_background_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    let allowed = state.scrollback.lock().ok().is_some_and(|output| {
        native_turn_state(&state.agent, state.protocol, &output.screen_rows()).can_background
    });
    if !allowed {
        return StatusCode::CONFLICT;
    }
    host_input_handler(
        headers,
        State(state),
        axum::body::Bytes::from_static(b"\x02"),
    )
    .await
}

async fn host_steer_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
    body: axum::body::Bytes,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    let Some(steer) = state.turn.as_ref().and_then(|turn| turn.steer.clone()) else {
        return StatusCode::NOT_FOUND;
    };
    let Ok(text) = std::str::from_utf8(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    let (reply, answer) = tokio::sync::oneshot::channel();
    if steer
        .send(Steer {
            text: text.to_owned(),
            reply,
        })
        .is_err()
    {
        return StatusCode::CONFLICT;
    }
    // 200 only after the agent took it; 409 when it refused before using it (nothing running,
    // or the turn ended first), so the caller can keep it queued; 504 when the answer is unknown.
    match tokio::time::timeout(Duration::from_secs(10), answer).await {
        Ok(Ok(Ok(()))) => StatusCode::OK,
        Ok(Ok(Err(_)) | Err(_)) => StatusCode::CONFLICT,
        Err(_) => StatusCode::GATEWAY_TIMEOUT,
    }
}

/// Whether a Codex terminal shows a command running in one of its background terminals
/// (`· 1 background terminal running`).
fn codex_has_background_terminal(agent: &str, rows: &[String]) -> bool {
    agent == "codex"
        && rows.iter().any(|row| {
            let row = row.to_lowercase();
            row.contains("background terminal") && row.contains("running")
        })
}

/// Waits for the interrupted Codex turn to end, then types `/stop`, which closes every
/// background terminal of the session. Gives up after a few seconds if the turn never settles,
/// so nothing is typed into a working agent.
async fn stop_codex_background_terminals(headers: HeaderMap, state: Arc<HostState>) {
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let rows = state
            .scrollback
            .lock()
            .ok()
            .map(|output| output.screen_rows())
            .unwrap_or_default();
        if native_turn_state(&state.agent, false, &rows).busy == Some(true) {
            continue;
        }
        let typed = host_input_handler(
            headers.clone(),
            State(Arc::clone(&state)),
            axum::body::Bytes::from_static(b"/stop"),
        )
        .await;
        if typed == StatusCode::OK {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _ =
                host_input_handler(headers, State(state), axum::body::Bytes::from_static(b"\r"))
                    .await;
        }
        return;
    }
}

async fn host_interrupt_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> StatusCode {
    if let Err(status) = authorize_loopback(&headers, &state.token) {
        return status;
    }
    let Some(turn) = state.turn.as_ref() else {
        let rows = state
            .scrollback
            .lock()
            .ok()
            .map(|output| output.screen_rows())
            .unwrap_or_default();
        if native_turn_state(&state.agent, false, &rows).busy == Some(true) {
            let status = host_input_handler(
                headers.clone(),
                State(Arc::clone(&state)),
                axum::body::Bytes::from_static(b"\x1b"),
            )
            .await;
            // Esc ends a Codex turn but leaves a command it moved to a background terminal
            // running (checked live on codex 0.177). Stop means stop: close those too, with
            // Codex's own `/stop`, once the turn has settled.
            if status == StatusCode::OK && codex_has_background_terminal(&state.agent, &rows) {
                tokio::spawn(stop_codex_background_terminals(headers, state));
            }
            return status;
        }
        return StatusCode::NOT_FOUND;
    };
    if !turn.busy.load(Ordering::Relaxed) {
        return StatusCode::CONFLICT;
    }
    match turn.cancel.send(()) {
        Ok(()) => {
            state.note_ctrl_c();
            StatusCode::OK
        }
        Err(_) => StatusCode::GONE,
    }
}

async fn host_stop_handler(
    headers: HeaderMap,
    State(state): State<Arc<HostState>>,
) -> impl IntoResponse {
    if !valid_loopback_headers(&headers) {
        return StatusCode::FORBIDDEN;
    }
    let auth = headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "));

    if auth != Some(&state.token) {
        return StatusCode::UNAUTHORIZED;
    }

    let child_pid = state.child_pid;
    if !matches!(
        tokio::task::spawn_blocking(move || noyce_platform::stop_owned_process(child_pid)).await,
        Ok(Ok(()))
    ) {
        return StatusCode::INTERNAL_SERVER_ERROR;
    }
    state.stopping.store(true, Ordering::Relaxed);

    StatusCode::OK
}

async fn host_stream_handler(
    headers: HeaderMap,
    Query(query): Query<WsQuery>,
    State(state): State<Arc<HostState>>,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if !valid_loopback_headers(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let send_initial = should_send_initial(&query);
    let token = query.token.or_else(|| {
        headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(ToOwned::to_owned)
    });

    if token.as_deref() != Some(&state.token) {
        return (StatusCode::UNAUTHORIZED, "Unauthorized").into_response();
    }

    let input_tx = state.input_tx.clone();
    let resize = state.resize.clone();
    // Subscribe and read the history under one lock: output is broadcast under the same lock,
    // so nothing is missed or repeated between the replay and the live bytes.
    let (mut rx, initial_bytes) = match state.scrollback.lock() {
        Ok(sb) => {
            let rx = state.output_tx.subscribe();
            let bytes = if send_initial {
                sb.bytes()
            } else if let Some(cursor) = query.after {
                // A cursor that fell out of the buffer gets the screen redrawn instead.
                sb.bytes_after(cursor).unwrap_or_else(|| {
                    serde_json::from_value(sb.redrawn()["data"].clone()).unwrap_or_default()
                })
            } else {
                Vec::new()
            };
            (rx, bytes)
        }
        Err(_) => (state.output_tx.subscribe(), Vec::new()),
    };

    ws.on_upgrade(move |mut socket: WebSocket| async move {
        if !initial_bytes.is_empty() {
            let _ = socket.send(Message::Binary(initial_bytes.into())).await;
        }

        loop {
            tokio::select! {
                Ok(bytes) = rx.recv() => {
                    if socket.send(Message::Binary(bytes.into())).await.is_err() {
                        break;
                    }
                }
                msg = socket.recv() => {
                    match msg {
                        Some(Ok(Message::Binary(b))) => {
                            state.note_input(&b);
                            let _ = input_tx.send(PtyInput {bytes: b.to_vec(), written: None});
                        }
                        Some(Ok(Message::Text(t))) => {
                            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&t)
                                && let Some(size) = value.get("resize") {
                                    if let Some((cols, rows)) = terminal_dimensions(size) {
                                        if let Ok(mut scrollback) = state.scrollback.lock() {
                                            scrollback.resize(rows, cols);
                                        }
                                        resize(cols, rows);
                                    }
                                    continue;
                                }
                            state.note_input(t.as_bytes());
                            let _ = input_tx.send(PtyInput {bytes: t.as_bytes().to_vec(), written: None});
                        }
                        Some(Ok(Message::Close(_))) | None => break,
                        _ => {}
                    }
                }
            }
        }
    })
    .into_response()
}

fn terminal_dimensions(value: &serde_json::Value) -> Option<(u16, u16)> {
    let cols = u16::try_from(value.get("cols")?.as_u64()?).ok()?;
    let rows = u16::try_from(value.get("rows")?.as_u64()?).ok()?;
    ((1..=500).contains(&cols) && (1..=200).contains(&rows)).then_some((cols, rows))
}

/// Launches a new session worker in an independent detached process.
///
/// # Errors
/// Returns [`Error`] if validation fails or spawning times out.
pub async fn launch_session(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
) -> Result<SessionRecord, Error> {
    launch_session_with_resume_and_env(session_id, agent, repo, model, None, None, &[]).await
}

/// Launches a session with the selected native thinking effort.
pub async fn launch_session_with_effort(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<SessionRecord, Error> {
    launch_session_with_resume_and_env(session_id, agent, repo, model, None, effort, &[]).await
}

/// Launches a session with native thinking effort and explicit environment overrides.
///
/// # Errors
/// Returns [`Error`] if validation fails or spawning times out.
pub async fn launch_session_with_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<SessionRecord, Error> {
    launch_session_with_resume_and_env(session_id, agent, repo, model, None, effort, env_overrides)
        .await
}

/// Reopens an exact saved native session in an independent hosted terminal.
///
/// # Errors
/// Returns an error if the agent cannot resume or the host cannot start.
pub async fn resume_session(
    session_id: &str,
    agent: &str,
    repo: &Path,
    native_id: &str,
) -> Result<SessionRecord, Error> {
    resume_session_with_effort(session_id, agent, repo, native_id, None).await
}

/// Reopens an exact native session with an explicitly selected effort.
///
/// # Errors
/// Returns an error if the effort is unsupported or the host cannot start.
pub async fn resume_session_with_effort(
    session_id: &str,
    agent: &str,
    repo: &Path,
    native_id: &str,
    effort: Option<&str>,
) -> Result<SessionRecord, Error> {
    launch_session_with_resume_and_env(session_id, agent, repo, None, Some(native_id), effort, &[])
        .await
}

/// Reopens an exact native session with effort and explicit environment overrides.
///
/// # Errors
/// Returns an error if the effort is unsupported or the host cannot start.
pub async fn resume_session_with_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    native_id: &str,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<SessionRecord, Error> {
    resume_session_with_model_and_env(
        session_id,
        agent,
        repo,
        native_id,
        None,
        effort,
        env_overrides,
    )
    .await
}

/// Reopens an exact native session with an explicit model, effort, and environment overrides.
///
/// # Errors
/// Returns an error if the model or effort is unsupported or the host cannot start.
pub async fn resume_session_with_model_and_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    native_id: &str,
    model: Option<&str>,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<SessionRecord, Error> {
    launch_session_with_resume_and_env(
        session_id,
        agent,
        repo,
        model,
        Some(native_id),
        effort,
        env_overrides,
    )
    .await
}

/// Explicit local terminal program and child environment.
#[derive(Serialize, Deserialize)]
pub struct GenericLaunch {
    /// Fully resolved command.
    pub command: LaunchCommand,
    /// Child working directory.
    pub cwd: PathBuf,
    /// Child environment overrides.
    pub env: Vec<(String, String)>,
    /// How the program takes MCP servers, so Noyce's tools can be attached.
    #[serde(default)]
    pub mcp: agent_tools::GenericMcp,
    /// The agent whose screen this program shows (an agent started over `ssh -t` on another
    /// machine), so the host reads its questions, readiness and working state as it does for
    /// that agent on this computer. `None` for any other program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen_agent: Option<String>,
    /// Set when the program is an ACP server: it is spoken to in that protocol, not shown in a
    /// terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub acp: Option<AcpAgent>,
}

/// An agent of the person's own that speaks ACP.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcpAgent {
    /// Its name in the person's list.
    pub name: String,
    /// The CLI profile it came from, to start it again.
    pub profile: String,
}

const GENERIC_LAUNCH_ENV: &str = "NOYCE_INTERNAL_GENERIC_LAUNCH";

/// The launch this host process was started with.
fn generic_launch() -> Result<GenericLaunch, Error> {
    let raw = std::env::var(GENERIC_LAUNCH_ENV)
        .map_err(|_| Error::Process("CLI launch metadata is missing".into()))?;
    serde_json::from_str(&raw).map_err(|_| Error::Process("CLI launch metadata is invalid".into()))
}

/// Environment key that names the shell a workspace terminal starts (a
/// [`noyce_platform::shells::TerminalShell`] id). Without it the folder's default shell starts.
pub const TERMINAL_SHELL_ENV: &str = "NOYCE_TERMINAL_SHELL";

/// Starts an agent of the person's own using validated local launch metadata: in a terminal, or
/// over ACP when it speaks that. `resume` is the agent's own id of an ACP chat to go on with.
///
/// # Errors
/// Returns a process error if the host cannot be started.
pub async fn launch_generic_session(
    id: &str,
    workspace: &Path,
    launch: &GenericLaunch,
    resume: Option<&str>,
) -> Result<SessionRecord, Error> {
    let json = serde_json::to_string(launch).map_err(|e| Error::Process(e.to_string()))?;
    launch_session_with_resume_and_env(
        id,
        if launch.acp.is_some() {
            "acp"
        } else {
            "generic-cli"
        },
        workspace,
        None,
        resume,
        None,
        &[(GENERIC_LAUNCH_ENV.into(), json)],
    )
    .await
}

#[allow(clippy::too_many_arguments)]
async fn launch_session_with_resume_and_env(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    resume_id: Option<&str>,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<SessionRecord, Error> {
    let launched = start_host(
        session_id,
        agent,
        repo,
        model,
        resume_id,
        effort,
        env_overrides,
    )
    .await;
    // A launch that failed leaves no trust note behind, whoever wrote it (the trust lookup
    // below, or the daemon for a run nobody watches). A host that is running keeps its note.
    if launched.is_err() && valid_session_id(session_id) && !session_file_path(session_id).exists()
    {
        let _ = fs::remove_file(sessions_dir().join(format!("{session_id}.trust")));
    }
    launched
}

#[allow(clippy::too_many_arguments)]
async fn start_host(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    resume_id: Option<&str>,
    effort: Option<&str>,
    env_overrides: &[(String, String)],
) -> Result<SessionRecord, Error> {
    if !valid_session_id(session_id) {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    if !matches!(agent, "generic-cli" | "acp") {
        let _ = launch_with_effort(agent, repo, model, resume_id, effort)?;
    }
    // Every launch checks the agent's CLI is installed where the chat runs, and says how to
    // install it, instead of starting a host that cannot start the agent.
    let found = {
        let (agent, folder) = (agent.to_owned(), repo.to_owned());
        match tokio::task::spawn_blocking(move || check_cli(&agent, &folder)).await {
            Ok(Err(message)) => return Err(Error::NotInstalled(message)),
            Ok(Ok(scan)) => scan,
            Err(_) => None,
        }
    };
    if matches!(agent, "terminal" | "shell") {
        let requested = env_overrides
            .iter()
            .find(|(key, _)| key == TERMINAL_SHELL_ENV)
            .map(|(_, value)| value.clone());
        let folder = repo.to_owned();
        tokio::task::spawn_blocking(move || {
            noyce_platform::shells::pick_terminal_shell(&folder, requested.as_deref())
        })
        .await
        .map_err(|_| Error::Process("Could not look for installed shells. Try again.".into()))?
        .map_err(Error::Process)?;
    }
    // Asked while the rest is prepared.
    let tells_reply = matches!(agent, "claude" | "claude-code")
        .then(|| tokio::spawn(agent_tools::tells_reply(repo.to_owned(), found.clone())));
    let calls_directly = (agent == "codex")
        .then(|| tokio::spawn(agent_tools::calls_directly(repo.to_owned(), found.clone())));
    let workspace = repo.to_owned();
    let ports = tokio::task::spawn_blocking(move || worktree_ports::environment(&workspace))
        .await
        .map_err(|_| Error::Process("Could not assign development ports because the allocation task stopped. Retry the launch.".into()))??;
    // The project's trust level (it may read the folder's git files, so off the async thread).
    let trust = {
        let (id, agent, repo, env) = (
            session_id.to_owned(),
            agent.to_owned(),
            repo.to_owned(),
            env_overrides.to_vec(),
        );
        tokio::task::spawn_blocking(move || project_trust_env(&id, &agent, &repo, &env))
            .await
            .unwrap_or_default()
    };
    let env_overrides = env_overrides
        .iter()
        .chain(&ports)
        .chain(&trust)
        .collect::<Vec<_>>();
    let exe = noyce_platform::executables::own_program()
        .map_err(|error| Error::Process(error.to_string()))?;

    let mut args = vec![
        "pty-host".to_owned(),
        session_id.to_owned(),
        agent.to_owned(),
        repo.display().to_string(),
    ];
    if let Some(m) = model {
        args.push(m.to_owned());
    }
    if let Some(id) = resume_id {
        args.extend(["--resume-session".to_owned(), id.to_owned()]);
    }

    if let Some(effort) = effort {
        args.extend(["--effort".into(), effort.into()]);
    }
    for (key, value) in &env_overrides {
        if key != GENERIC_LAUNCH_ENV {
            args.extend(["--env".into(), format!("{key}={value}")]);
        }
    }

    let mut cmd = host_command(&exe, &args, &env_overrides);
    // The long-lived Claude token rides in the host's environment, never in its arguments, so
    // it does not show in process lists or session records. A WSL folder runs the Claude
    // installed in that distro, which keeps its own sign-in: it gets only that distro's own
    // token, and never this computer's (an inherited one is removed from the host).
    let own: Vec<(String, String)> = env_overrides
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let distro = wsl::target(repo).map(|(distro, _)| distro);
    if distro.is_some() {
        cmd.env_remove(claude_token::ENV);
    }
    if let Some(token) = claude_token::for_launch(session_id, agent, &own, distro.as_deref()) {
        cmd.env(claude_token::ENV, token);
    }
    // What the check above found in the distro: the host starts the agent from it, no rescan.
    if let Some(scan) = found {
        cmd.env(wsl::HOST_SCAN_ENV, scan.to_string());
    }
    if let Some(asked) = tells_reply
        && asked.await.unwrap_or(false)
    {
        cmd.env(agent_tools::TELLS_REPLY_ENV, "1");
    }
    if let Some(asked) = calls_directly
        && asked.await.unwrap_or(false)
    {
        cmd.env(agent_tools::CALLS_DIRECTLY_ENV, "1");
    }
    // The host's startup error goes to a file beside the session, so a host that exits says why
    // (for example the agent could not be started) instead of the launch waiting out its deadline.
    let sessions = sessions_dir();
    let _ = fs::create_dir_all(&sessions);
    let startup_log = sessions.join(format!("{session_id}.start.log"));
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::null());
    cmd.stderr(
        fs::File::create(&startup_log)
            .map_or_else(|_| std::process::Stdio::null(), std::process::Stdio::from),
    );
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000 | 0x0000_0200);
    let child = match cmd.spawn() {
        Ok(child) => child,
        Err(error) => {
            discard_failed_launch(&sessions, session_id);
            return Err(Error::Io(error));
        }
    };
    wait_for_host(child, session_id, &sessions).await
}

/// The host's process. What its agent may do comes from this launch alone: a Noyce that was started
/// in a chat has that chat's access in its environment, and never passes it on.
fn host_command(exe: &Path, args: &[String], env: &[&(String, String)]) -> std::process::Command {
    let mut cmd = std::process::Command::new(exe);
    cmd.args(args)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove(UNATTENDED_ENV)
        .env_remove(PROJECT_TRUST_ENV)
        .env_remove(agent_tools::TELLS_REPLY_ENV)
        .env_remove(agent_tools::CALLS_DIRECTLY_ENV)
        .envs(env.iter().map(|pair| (&pair.0, &pair.1)));
    cmd
}

/// Waits for the host to write its session record. A host that exits first reports the error it
/// wrote to `<sessions>/<id>.start.log`; one that does not answer in time is stopped.
async fn wait_for_host(
    mut child: std::process::Child,
    session_id: &str,
    sessions: &Path,
) -> Result<SessionRecord, Error> {
    let startup_log = sessions.join(format!("{session_id}.start.log"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if let Ok(record) = load_session_record(session_id) {
            // The host points its stderr at the null device once its record is written.
            let _ = fs::remove_file(&startup_log);
            // Waited for once it ends, so a finished host leaves no zombie in the daemon.
            noyce_platform::reap_in_background(child);
            return Ok(record);
        }
        // A host that can no longer be waited for is treated as gone, so its files go too.
        let exited = child.try_wait().map_or_else(
            |_| {
                let _ = child.kill();
                true
            },
            |status| status.is_some(),
        );
        if exited {
            let reason = startup_error(&fs::read_to_string(&startup_log).unwrap_or_default());
            discard_failed_launch(sessions, session_id);
            return Err(Error::Process(reason.unwrap_or_else(|| {
                "The agent's session host stopped while starting.".to_owned()
            })));
        }
    }

    let _ = child.kill();
    let _ = child.wait();
    discard_failed_launch(sessions, session_id);
    Err(Error::Process(
        "Session host failed to start within timeout".to_owned(),
    ))
}

/// The last thing a host that failed to start printed, without the CLI's `Error:` wrapping. Rust's
/// `note:` lines after a panic (about backtraces) are skipped, so the panic message shows.
fn startup_error(log: &str) -> Option<String> {
    let line = log
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty() && !line.starts_with("note:"))?;
    let mut text = line.strip_prefix("Error: ").unwrap_or(line);
    for prefix in [
        "Session host failed: ",
        "Protocol session host failed: ",
        "process error: ",
    ] {
        text = text.strip_prefix(prefix).unwrap_or(text);
    }
    Some(text.chars().take(600).collect())
}

/// Removes what a launch that never started left: its startup log, the trust it noted and an
/// empty terminal log. A log with earlier output (a resumed chat) is kept.
fn discard_failed_launch(sessions: &Path, session_id: &str) {
    let _ = fs::remove_file(sessions.join(format!("{session_id}.start.log")));
    let _ = fs::remove_file(sessions.join(format!("{session_id}.trust")));
    remove_launch_config(sessions, session_id);
    let log = sessions.join(format!("{session_id}.pty.log"));
    if fs::metadata(&log).is_ok_and(|meta| meta.len() == 0) {
        let _ = fs::remove_file(log);
    }
}

/// Stops an ongoing session by ID.
///
/// # Errors
/// Returns [`Error`] if the session cannot be contacted or stopped.
pub async fn stop_session(session_id: &str) -> Result<(), Error> {
    stop_session_in(&sessions_dir(), session_id).await
}

async fn stop_session_in(dir: &Path, session_id: &str) -> Result<(), Error> {
    if !valid_session_id(session_id) {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    let path = dir.join(format!("{session_id}.json"));
    if !path.is_file() {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    let record: SessionRecord = serde_json::from_str(&fs::read_to_string(&path)?)?;
    if let Err(error) = send_stop(&record).await {
        // A host still running that will not take the request keeps its record: nothing
        // stopped, and saying otherwise would hide a working agent.
        if host_is_alive(&record) {
            return Err(error);
        }
        // The host is gone but its agent is not, so the request reached nothing. Stop the agent
        // itself: leaving it running while its record is removed is how a chat left Noyce and
        // kept working, and reporting a failed Stop while it carries on is no better. `child_is_alive`
        // verifies the PID start time against `started_at` so a reused PID is never touched.
        if child_is_alive(&record) {
            let stopped = noyce_platform::stop_owned_process(record.child_pid).is_ok()
                || !child_is_alive(&record);
            if !stopped {
                return Err(error);
            }
        }
        // A host that already exited (the agent was quitting as Stop was pressed) is stopped;
        // recording that keeps the sweep from treating it as lost and restarting it.
        if !dir.join(format!("{session_id}.exit")).exists() {
            write_exit_info_in(dir, session_id, &exit_now(ExitReason::Stopped));
        }
    }
    remove_session_files(&path);
    for _ in 0..40 {
        if !is_pid_alive(record.child_pid) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    Ok(())
}

async fn send_stop(record: &SessionRecord) -> Result<(), Error> {
    let client = reqwest::Client::builder()
        // Windows process-tree teardown can exceed three seconds on a busy machine.
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| Error::Process(e.to_string()))?;

    let url = format!("http://127.0.0.1:{}/stop", record.port);
    client
        .post(&url)
        .header("Authorization", format!("Bearer {}", record.token))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| Error::Process(e.to_string()))?;
    Ok(())
}

/// Pastes an agent instruction then submits it after the TUI has processed the paste.
/// Shell sessions receive a normal command line.
///
/// # Errors
/// Returns [`Error`] if the host cannot acknowledge either input frame.
pub async fn send_prompt(record: &SessionRecord, text: &str) -> Result<(), Error> {
    if matches!(record.agent.as_str(), "terminal" | "shell") {
        return send_input(record, format!("{text}\r").as_bytes()).await;
    }
    send_input(record, format!("\x1b[200~{text}\x1b[201~").as_bytes()).await?;
    // A separate Enter avoids the CLI's burst-paste detector swallowing submission.
    tokio::time::sleep(Duration::from_millis(150)).await;
    if record.agent == "codex" {
        // Codex flushes Windows paste bursts on non-text input; End preserves the pasted text.
        send_input(record, b"\x1b[F").await?;
    }
    send_input(record, b"\r").await
}

/// Whether the native CLI has a compact-context command. Unknown terminal agents opt out.
///
/// Each agent here is listed because its own CLI reports the command, not because a context
/// size was guessed for it: Claude Code lists `compact` in its `initialize` reply
/// (`fixtures/claude-code/2.1.240/initialize-commands.json`), Antigravity lists `compact` in
/// its ACP `availableCommands` (`fixtures/antigravity/1.5.25/available-commands.json`), and
/// Codex compacts through its own RPC, which its transcript records as `context_compacted`
/// (`fixtures/codex/v0.162/compaction_context.jsonl`).
///
/// OpenCode is deliberately absent: nothing it reports shows a compact command, and it runs as
/// a terminal agent, so `/compact` would be typed into its composer as plain text. Offering the
/// button for it put a control in front of people that quietly did nothing. Add an agent in `noyce_core::capabilities`
/// once a fixture shows its CLI offering the command, never on the assumption that it does.
#[must_use]
pub fn supports_compact(agent: &str) -> bool {
    noyce_core::capabilities::supports_compact(agent)
}

/// Submits the agent's native compact command without pasting it as a user message.
/// Protocol hosts translate Codex's command into its native RPC; ACP accepts slash commands.
/// The acknowledgement means delivery, not successful compaction; the agent reports the result.
///
/// # Errors
/// Returns an error for unsupported agents, a blocked composer or failed input delivery.
pub async fn compact(record: &SessionRecord) -> Result<(), Error> {
    if !supports_compact(&record.agent) {
        return Err(Error::UnsupportedAgent(record.agent.clone()));
    }
    send_input(record, b"/compact").await?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    send_input(record, b"\r").await
}

/// Sends a bare Enter key only if the PTY's rendered screen proves `prompt` is still
/// sitting unsubmitted in the composer and no dialog is open (`Ok(false)` otherwise).
///
/// # Errors
/// Returns [`Error`] if the host cannot be reached or rejects authentication.
pub async fn retry_enter(record: &SessionRecord, prompt: &str) -> Result<bool, Error> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| Error::Process(e.to_string()))?;
    let url = format!("http://127.0.0.1:{}/retry-enter", record.port);
    let response = client
        .post(&url)
        .header("Authorization", format!("Bearer {}", record.token))
        .json(&serde_json::json!({ "prompt": prompt }))
        .send()
        .await
        .map_err(|e| Error::Process(e.to_string()))?;
    match response.status() {
        StatusCode::OK => Ok(true),
        StatusCode::CONFLICT => Ok(false),
        other => Err(Error::Process(format!("retry-enter status {other}"))),
    }
}

/// Pastes `prompt` again only if the host's screen shows the agent ready with no trace of it
/// (`Ok(false)` otherwise, including when the prompt still waits for Enter, which is pressed).
///
/// # Errors
/// Returns [`Error`] if the host cannot be reached or rejects authentication.
pub async fn resend_lost_prompt(record: &SessionRecord, prompt: &str) -> Result<bool, Error> {
    let response = host_client()?
        .post(format!("http://127.0.0.1:{}/retry-enter", record.port))
        .bearer_auth(&record.token)
        .json(&serde_json::json!({ "prompt": prompt, "resend": true }))
        .send()
        .await
        .map_err(|e| Error::Process(e.to_string()))?;
    match response.status() {
        StatusCode::ACCEPTED => Ok(true),
        StatusCode::OK | StatusCode::CONFLICT => Ok(false),
        other => Err(Error::Process(format!("retry-enter status {other}"))),
    }
}

/// Changes the model through the official CLI without starting a new session.
/// Delivery is acknowledged by the host; model activation still requires observation.
///
/// # Errors
/// Returns an error for unsupported agents, unsafe model names, or failed delivery.
pub async fn switch_model(record: &SessionRecord, model: &str) -> Result<(), Error> {
    validate_model_arg(model)?;
    let command = match record.agent.as_str() {
        "codex" | "claude" | "claude-code" => format!("/model {model}"),
        "antigravity" | "agy" if is_protocol(record).await == Some(true) => {
            format!("/model {model}")
        }
        _ => return Err(Error::UnsupportedAgent(record.agent.clone())),
    };
    let claude = matches!(record.agent.as_str(), "claude" | "claude-code");
    // Claude Code saves a `/model` choice as the person's default for new sessions (checked
    // live on 2.1.240). A switch made for one chat must not change that, so the setting it
    // rewrites is put back afterwards.
    let saved = if claude {
        claude_user_settings(record)
            .into_iter()
            .filter_map(|path| {
                let text = std::fs::read_to_string(&path).ok()?;
                Some((path, text))
            })
            .collect()
    } else {
        Vec::new()
    };
    send_input(record, command.as_bytes()).await?;
    tokio::time::sleep(Duration::from_millis(150)).await;
    send_input(record, b"\r").await?;
    if claude {
        confirm_claude_model_switch(record).await;
        restore_claude_default_model(saved).await;
    }
    Ok(())
}

/// The user-scope Claude settings files a chat's Claude Code may write `/model` into: the WSL
/// distro's homes for a WSL chat, else `CLAUDE_CONFIG_DIR` or `~/.claude`. A profile with its
/// own config folder is not covered (the host record does not keep the launch environment).
fn claude_user_settings(record: &SessionRecord) -> Vec<PathBuf> {
    if let Some((distro, _)) = wsl::target(Path::new(&record.repo_path)) {
        return noyce_platform::wsl::distro_homes(&noyce_platform::wsl::distro_share(&distro))
            .into_iter()
            .map(|home| home.join(".claude").join("settings.json"))
            .filter(|path| path.is_file())
            .collect();
    }
    noyce_core::env::user_dir("CLAUDE_CONFIG_DIR")
        .or_else(|| Some(noyce_platform::user_home_dir().join(".claude")))
        .map(|dir| dir.join("settings.json"))
        .filter(|path| path.is_file())
        .into_iter()
        .collect()
}

/// The settings text to write back after Claude saved a new default `model`, or `None` while
/// the model is unchanged or the text is not a JSON object. When `model` is the only change, the
/// original bytes come back untouched, so key order, spacing and formatting stay
/// exactly as the person had them. When Claude changed other keys too, only `model` is put back.
fn restore_model_key(text: &str, original: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    let mut before: serde_json::Value = serde_json::from_str(original).ok()?;
    let object = value.as_object_mut()?;
    let previous = before
        .get("model")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    if object.get("model").and_then(serde_json::Value::as_str) == previous.as_deref() {
        return None;
    }
    object.remove("model");
    if let Some(before) = before.as_object_mut() {
        before.remove("model");
    }
    if *object == before.as_object().cloned().unwrap_or_default() {
        return Some(original.to_owned());
    }
    if let Some(model) = previous {
        object.insert("model".into(), serde_json::Value::String(model));
    }
    serde_json::to_string_pretty(&value)
        .ok()
        .map(|text| text + "\n")
}

/// Waits briefly for Claude to save the new default, then puts each file's previous value back.
/// Writes Claude's settings file back after a model switch. Windows permissions cannot be set on
/// a file inside WSL (`\\wsl.localhost\...`), so the owner-only write failed there and the
/// person's default model stayed changed. The settings file holds no credentials: when the
/// owner-only write is refused, replace it atomically with the folder's own permissions.
fn write_settings_back(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if noyce_platform::write_private_file(path, bytes).is_ok() {
        return Ok(());
    }
    let parent = path
        .parent()
        .ok_or_else(|| std::io::Error::other("settings file has no folder"))?;
    let pending = parent.join(format!(".noyce-settings-{}.tmp", std::process::id()));
    let result = std::fs::write(&pending, bytes).and_then(|()| std::fs::rename(&pending, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&pending);
    }
    result
}

async fn restore_claude_default_model(saved: Vec<(PathBuf, String)>) {
    for _ in 0..10 {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let mut pending = false;
        for (path, previous) in &saved {
            let Ok(text) = std::fs::read_to_string(path) else {
                continue;
            };
            if let Some(restored) = restore_model_key(&text, previous) {
                if let Err(error) = write_settings_back(path, restored.as_bytes()) {
                    tracing::warn!(%error, path = %path.display(), "could not restore Claude's default model");
                }
            } else {
                pending = true;
            }
        }
        // Claude writes the file once it applied the switch; keep watching until then.
        if !pending {
            return;
        }
    }
}

async fn confirm_claude_model_switch(record: &SessionRecord) {
    let Ok(client) = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
    else {
        return;
    };
    let url = format!("http://127.0.0.1:{}/confirm-model-switch", record.port);
    for _ in 0..8 {
        tokio::time::sleep(Duration::from_millis(200)).await;
        match client.post(&url).bearer_auth(&record.token).send().await {
            Ok(resp) if resp.status() == StatusCode::OK => {
                // Allow Claude to dismiss the confirmation modal and redraw its ready composer.
                tokio::time::sleep(Duration::from_millis(500)).await;
                break;
            }
            Ok(resp) if resp.status() == StatusCode::NO_CONTENT => continue,
            _ => break,
        }
    }
}

fn host_client() -> Result<reqwest::Client, Error> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|error| Error::Process(error.to_string()))
}

/// The setup screen a hosted agent is waiting on, if any (`None` also when the host cannot
/// be reached: an unknown state is never shown as a trust question).
pub async fn setup_blocker(record: &SessionRecord) -> Option<SetupBlocker> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    serde_json::from_value(health.get("setup")?.clone()).ok()
}

/// Confirms the agent's folder-trust question for the person who just clicked "Trust folder".
/// `Ok(false)` when that question is not (or no longer) the screen showing.
///
/// # Errors
/// Returns [`Error`] if the host cannot be reached or rejects authentication.
pub async fn confirm_trust(record: &SessionRecord) -> Result<bool, Error> {
    answer_screen(record, "confirm-trust").await
}

/// Has Codex go on without the hooks it asks about, for a start nobody watches: they do not run,
/// and nothing is trusted. `Ok(false)` when it does not ask that.
///
/// # Errors
/// Returns [`Error`] if the host rejects the request or cannot be contacted.
pub async fn skip_hooks(record: &SessionRecord) -> Result<bool, Error> {
    answer_screen(record, "skip-hooks").await
}

async fn answer_screen(record: &SessionRecord, answer: &str) -> Result<bool, Error> {
    let response = host_client()?
        .post(format!("http://127.0.0.1:{}/{answer}", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?;
    match response.status() {
        StatusCode::OK => Ok(true),
        StatusCode::CONFLICT => Ok(false),
        other => Err(Error::Process(format!("{answer} status {other}"))),
    }
}

/// Asks a protocol-mode host to cancel the turn its agent is working on. `Ok(false)` when no
/// turn is running, and `Err` when the host has no protocol driver or cannot be reached.
///
/// # Errors
/// Returns [`Error`] if the host rejects the request or cannot be contacted.
pub async fn interrupt_turn(record: &SessionRecord) -> Result<bool, Error> {
    let response = host_client()?
        .post(format!("http://127.0.0.1:{}/interrupt", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?;
    match response.status() {
        StatusCode::OK => Ok(true),
        StatusCode::CONFLICT => Ok(false),
        other => Err(Error::Process(format!("interrupt status {other}"))),
    }
}

/// Asks a terminal host to stop the turn its screen shows working: it sends Esc and then closes
/// what the turn left running (Codex background terminals). `Ok(Some(true))` when Esc went in,
/// `Ok(None)` when the host saw no working turn (nothing was typed, so the caller may send Esc
/// itself), `Ok(Some(false))` when the terminal refused input. `Err` when the outcome is
/// unknown: Esc may have gone in, so it must not be sent again.
///
/// # Errors
/// Returns [`Error`] if the host cannot be reached or does not answer in time.
pub async fn interrupt_terminal(record: &SessionRecord) -> Result<Option<bool>, Error> {
    let response = host_client()?
        .post(format!("http://127.0.0.1:{}/interrupt", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?;
    match response.status() {
        StatusCode::OK => Ok(Some(true)),
        StatusCode::NOT_FOUND => Ok(None),
        StatusCode::CONFLICT => Ok(Some(false)),
        other => Err(Error::Process(format!("interrupt status {other}"))),
    }
}

/// Whether the hosted agent is working on a turn right now. `None` when the host cannot say
/// (a PTY host) or cannot be reached.
pub async fn turn_busy(record: &SessionRecord) -> Option<bool> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.get("busy")?.as_bool()
}

/// Reads the native queue and turn controls without persisting terminal content.
pub async fn native_turn_controls(record: &SessionRecord) -> Option<NativeTurnState> {
    host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()
}

/// Invokes an advertised native turn action through the authenticated host.
///
/// # Errors
/// [`Error::NotReady`] when the agent refused before anything reached it (safe to keep the
/// message queued); [`Error::Process`] when the outcome is unknown or the host failed.
pub async fn native_turn_action(
    record: &SessionRecord,
    action: &str,
    text: &str,
) -> Result<(), Error> {
    if action == "native_queue" {
        return native_queue(record, text).await;
    }
    if !matches!(action, "background" | "steer") {
        return Err(Error::Process("Unsupported turn action".into()));
    }
    let response = host_client()?
        .post(format!("http://127.0.0.1:{}/{action}", record.port))
        .bearer_auth(&record.token)
        .body(text.to_owned())
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?;
    match response.status() {
        status if status.is_success() => Ok(()),
        StatusCode::CONFLICT | StatusCode::NOT_FOUND => Err(Error::NotReady),
        status => Err(Error::Process(format!(
            "Native turn action status {status}"
        ))),
    }
}

/// Types `text` into a working terminal agent's own message queue (Claude Code adds it to the
/// running turn at its next step), then waits briefly for the agent to show it took the text.
async fn native_queue(record: &SessionRecord, text: &str) -> Result<(), Error> {
    let ready = |state: &Option<NativeTurnState>| {
        state
            .as_ref()
            .is_some_and(|s| s.busy == Some(true) && s.send_now_mode == "native_queue")
    };
    if !ready(&native_turn_controls(record).await) {
        return Err(Error::NotReady);
    }
    send_prompt(record, text).await?;
    for _ in 0..2 {
        for _ in 0..15 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            let Some(state) = native_turn_controls(record).await else {
                continue;
            };
            // Queued while working, or the turn ended and the agent took it as the next prompt.
            if state.native_queue || state.busy == Some(false) {
                return Ok(());
            }
        }
        // Claude Code can take a queued message into the running turn before its queue is
        // drawn. Nothing left in the composer means it took it; a paste whose Enter was
        // swallowed still sits there and gets Enter again.
        if !retry_enter(record, text).await? {
            return Ok(());
        }
    }
    Err(Error::Process(
        "The agent did not show the message in its queue".into(),
    ))
}

/// `Some(on)` when the hosted protocol agent offers a plan mode; `None` otherwise.
pub async fn plan_mode(record: &SessionRecord) -> Option<bool> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.pointer("/plan_mode/on")?.as_bool()
}

/// The mode a terminal Antigravity chat shows on screen (`auto`, `plan`, `accept-edits` or
/// `normal`), when its host can read it.
pub async fn terminal_mode(record: &SessionRecord) -> Option<String> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.get("terminal_mode")?.as_str().map(str::to_owned)
}

/// The next message the hosted agent suggests and still offers in its own message box.
pub async fn suggestion(record: &SessionRecord) -> Option<String> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.get("suggestion")?.as_str().map(str::to_owned)
}

/// Returns the latest explicit quota rejection for the current host turn, if one was observed.
pub async fn limit_message(record: &SessionRecord) -> Option<String> {
    let health: serde_json::Value = host_client()
        .ok()?
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?
        .json()
        .await
        .ok()?;
    health.get("limit_message")?.as_str().map(str::to_owned)
}

/// Whether the host's agent printed that its credential was refused (a 401 or "run /login").
pub async fn auth_failed(record: &SessionRecord) -> bool {
    let Some(response) = host_client().ok().map(|client| {
        client
            .get(format!("http://127.0.0.1:{}/health", record.port))
            .bearer_auth(&record.token)
    }) else {
        return false;
    };
    let Ok(response) = response.send().await else {
        return false;
    };
    response
        .json::<serde_json::Value>()
        .await
        .ok()
        .and_then(|health| {
            health
                .get("auth_failed")
                .and_then(serde_json::Value::as_bool)
        })
        .unwrap_or(false)
}

/// Whether the host runs its agent through a structured protocol (`codex app-server`, `agy acp`).
pub async fn is_protocol(record: &SessionRecord) -> Option<bool> {
    let client = host_client().ok()?;
    let response = client
        .get(format!("http://127.0.0.1:{}/health", record.port))
        .bearer_auth(&record.token)
        .send()
        .await
        .ok()?;
    let health = response.json::<serde_json::Value>().await.ok()?;
    health.get("protocol").and_then(serde_json::Value::as_bool)
}

/// Reads the current native agent terminal screen without retaining its contents.
///
/// # Errors
/// Returns [`Error`] when the host is unavailable, unauthenticated or has no native screen.
pub async fn terminal_output(
    record: &SessionRecord,
    after: Option<u64>,
    cols: Option<u16>,
    rows: Option<u16>,
) -> Result<serde_json::Value, Error> {
    let mut url = format!("http://127.0.0.1:{}/screen?", record.port);
    if let Some(after) = after {
        url.push_str(&format!("after={after}&"));
    }
    if let (Some(cols), Some(rows)) = (cols, rows) {
        url.push_str(&format!("cols={cols}&rows={rows}"));
    }
    host_client()?
        .get(url)
        .bearer_auth(&record.token)
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?
        .error_for_status()
        .map_err(|error| Error::Process(error.to_string()))?
        .json()
        .await
        .map_err(|error| Error::Process(error.to_string()))
}

/// Queues terminal input through an authenticated endpoint independently of terminal output.
///
/// # Errors
/// Returns [`Error`] if the host cannot acknowledge the input.
pub async fn send_input(record: &SessionRecord, input: &[u8]) -> Result<(), Error> {
    send_input_with_id(record, input, None).await
}

/// Queues terminal input with an optional idempotency `request_id` to prevent double input.
///
/// # Errors
/// Returns [`Error`] if the host cannot acknowledge the input.
pub async fn send_input_with_id(
    record: &SessionRecord,
    input: &[u8],
    request_id: Option<&str>,
) -> Result<(), Error> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|error| Error::Process(error.to_string()))?;
    let mut req = client
        .post(format!("http://127.0.0.1:{}/input", record.port))
        .bearer_auth(&record.token)
        .body(input.to_vec());
    if let Some(id) = request_id.filter(|id| !id.is_empty()) {
        // Terminal hosts started by Gnomcode 1.x outlive the upgrade and read only the old name.
        req = req
            .header("x-noyce-request-id", id)
            .header("x-gnomcode-request-id", id);
    }
    let response = req
        .send()
        .await
        .map_err(|error| Error::Process(error.to_string()))?;
    if response.status() == reqwest::StatusCode::CONFLICT {
        return Err(Error::NotReady);
    }
    response
        .error_for_status()
        .map_err(|error| Error::Process(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_antigravity_footer_says_which_mode_the_chat_is_in() {
        let screen = |footer: &str| {
            vec![
                "> ".to_owned(),
                String::new(),
                format!("? for shortcuts{footer}"),
                String::new(),
            ]
        };
        for (footer, mode) in [
            (
                "                 auto \u{b7} Gemini 4 Hydrogen \u{b7} medium",
                "auto",
            ),
            (
                "                 plan \u{b7} Gemini 4 Hydrogen \u{b7} medium",
                "plan",
            ),
            (
                "         accept-edits \u{b7} Gemini 4 Hydrogen \u{b7} medium",
                "accept-edits",
            ),
            (
                "                      Gemini 4 Hydrogen \u{b7} medium",
                "normal",
            ),
        ] {
            assert_eq!(
                super::agy_terminal_mode(&screen(footer)),
                Some(mode),
                "{footer}"
            );
        }
        // A working screen has no idle footer: unknown, so a resume keeps plan mode.
        assert_eq!(
            super::agy_terminal_mode(&["Thinking (esc to interrupt)".to_owned()]),
            None
        );
    }

    #[test]
    fn stop_closes_codex_background_terminals_only_when_one_runs() {
        let working = [
            "\u{25e6} Working (11s \u{2022} esc to interrupt) \u{b7} 1 background terminal running"
                .to_owned(),
        ];
        assert!(super::codex_has_background_terminal("codex", &working));
        assert!(!super::codex_has_background_terminal("claude", &working));
        let plain = ["\u{25e6} Working (3s \u{2022} esc to interrupt)".to_owned()];
        assert!(!super::codex_has_background_terminal("codex", &plain));
    }

    #[test]
    fn a_resume_reopens_in_the_mode_the_chat_was_in() {
        let repo = tempfile::tempdir().expect("repo");
        let resumed =
            super::resume_command_with_model("agy", repo.path(), "saved-1", None).expect("resume");
        let with = |mode: &str| {
            super::keep_resume_mode(
                resumed.clone(),
                &[(super::RESUME_MODE_ENV.to_owned(), mode.to_owned())],
            )
            .arguments
        };
        assert_eq!(
            with("auto"),
            ["--conversation", "saved-1", "--mode", "auto"]
        );
        assert_eq!(
            with("accept-edits"),
            ["--conversation", "saved-1", "--mode", "accept-edits"]
        );
        // Normal has no flag and anything else is not trusted: plan mode is the safe default.
        assert_eq!(
            with("normal"),
            ["--conversation", "saved-1", "--mode", "plan"]
        );
        assert_eq!(
            with("--yolo"),
            ["--conversation", "saved-1", "--mode", "plan"]
        );
    }

    #[test]
    fn a_chat_model_switch_puts_back_only_claudes_saved_default() {
        // The person's file, in their own key order.
        let original =
            "{\n  \"theme\": \"auto\",\n  \"model\": \"opus\",\n  \"hooks\": {\"x\": 1}\n}\n";
        // Claude rewrote it with the new model (and its own formatting).
        let switched = "{\"hooks\":{\"x\":1},\"model\":\"sonnet\",\"theme\":\"auto\"}";
        assert_eq!(
            super::restore_model_key(switched, original).as_deref(),
            Some(original),
            "the original bytes come back when only the model changed"
        );
        assert_eq!(
            super::restore_model_key(original, original),
            None,
            "nothing to do"
        );
        // Claude changed another key too: keep that change, put only the model back.
        let also = "{\"hooks\":{\"x\":2},\"model\":\"sonnet\",\"theme\":\"auto\"}";
        let merged: serde_json::Value =
            serde_json::from_str(&super::restore_model_key(also, original).expect("changed"))
                .expect("json");
        assert_eq!(merged["model"], "opus");
        assert_eq!(merged["hooks"]["x"], 2);
        // No default before the switch: the model key goes away again.
        let none = "{\n  \"theme\": \"auto\"\n}\n";
        let added = "{\"model\":\"sonnet\",\"theme\":\"auto\"}";
        assert_eq!(super::restore_model_key(added, none).as_deref(), Some(none));
        assert_eq!(super::restore_model_key("not json", original), None);
    }
    /// The footers of agy 1.6.5 while a command runs, after Esc, and when a question is asked.
    #[test]
    fn the_antigravity_footer_says_whether_a_turn_runs() {
        let line = "\u{2500}".repeat(50);
        let busy = |above: &str, footer: &str| {
            let rows = [above, &line, ">", &line, footer].map(str::to_owned);
            super::native_turn_state("antigravity", false, &rows).busy
        };
        let mode = "      auto \u{b7} Gemini Neon \u{b7} high";
        let working = busy("Running command... 6s", &format!("esc to cancel{mode}"));
        assert_eq!(working, Some(true));
        let stopped = busy(
            "Interrupted \u{b7} What should Antigravity CLI do instead?",
            &format!("? for shortcuts{mode}"),
        );
        assert_eq!(stopped, Some(false));
        // Words in the conversation are not the footer.
        let quoted = busy("esc to cancel \u{b7} esc to interrupt", "? for shortcuts");
        assert_eq!(quoted, Some(false));
        assert_eq!(busy("", "enter Confirm \u{b7} esc to cancel"), None);
        // Messages wait in its own queue, which it takes when the turn ends.
        let queued = busy(
            "\u{25b8} Also the docs (alt+m to send immediately)",
            &format!("  Press up to edit queued messages{mode}"),
        );
        assert_eq!(queued, Some(true));
    }

    #[test]
    fn terminal_turn_controls_require_native_screen_evidence() {
        let rows = vec![
            "esc to interrupt (ctrl+b to run in background)".into(),
            "Queued · ctrl+x ctrl+s to send now".into(),
        ];
        let state = super::native_turn_state("claude-code", false, &rows);
        assert_eq!(state.busy, Some(true));
        assert!(state.can_background);
        assert!(state.native_queue);
        assert_eq!(state.send_now_mode, "background");
        let idle = super::native_turn_state("claude-code", false, &["> ready".into()]);
        assert_eq!(idle.busy, None);
        assert!(!idle.can_background);
        let composer = super::native_turn_state(
            "claude-code",
            false,
            &[
                "─".repeat(20),
                "> ".into(),
                "─".repeat(20),
                "? for shortcuts".into(),
            ],
        );
        assert_eq!(composer.busy, Some(false));
        // Codex in a terminal: its working line marks a running turn (live run: Stop found the
        // chat idle while a 40 s command ran). Anything else stays unknown for the transcript.
        let codex = super::native_turn_state(
            "codex",
            false,
            &[
                "• Ran sleep 40".into(),
                "• Working (12s • esc to interrupt)".into(),
                "›".into(),
            ],
        );
        assert_eq!(codex.busy, Some(true));
        assert_eq!(
            super::native_turn_state("codex", false, &["› ".into()]).busy,
            None
        );
        assert_eq!(
            super::native_turn_state("codex", true, &["Working (1s • esc to interrupt)".into()])
                .busy,
            None
        );
        // No agent gets "interrupt" as its Send now mode: stopping is an explicit choice.
        for (agent, protocol, mode) in [
            ("antigravity", true, "queue"),
            ("opencode", false, "queue"),
            ("generic-cli:aider", false, "queue"),
            ("claude-code", false, "native_queue"),
            ("codex", false, "queue"),
        ] {
            assert_eq!(
                super::native_turn_state(agent, protocol, &["working".into()]).send_now_mode,
                mode,
                "{agent}"
            );
        }
        assert_eq!(
            super::native_turn_state("codex", true, &[]).send_now_mode,
            "steer"
        );
    }
    use super::*;

    #[test]
    fn the_default_model_entry_omits_the_model_flag_for_every_agent() {
        for agent in [
            "claude",
            "claude-code",
            "codex",
            "antigravity",
            "agy",
            "opencode",
        ] {
            let command = launch_command(agent, Path::new("."), Some("@default")).unwrap();
            assert!(
                !command
                    .arguments
                    .iter()
                    .any(|arg| arg == "--model" || arg == "@default"),
                "{agent}"
            );
            let chosen = launch_command(agent, Path::new("."), Some("chosen-model")).unwrap();
            assert!(
                chosen.arguments.iter().any(|arg| arg == "chosen-model"),
                "{agent}"
            );
        }
    }

    /// Codex asks at its start whether to update, and holds the first message until somebody
    /// answers (seen live, 0.179.0): a task nobody watches never began.
    #[test]
    fn codex_does_not_ask_about_an_update_before_it_works() {
        for resume in [None, Some("native-session")] {
            let launch = |agent| {
                launch_with_effort(agent, Path::new("."), None, resume, None)
                    .unwrap()
                    .arguments
            };
            assert!(
                launch("codex")
                    .windows(2)
                    .any(|pair| pair == ["-c", "check_for_update_on_startup=false"])
            );
            for other in ["claude-code", "antigravity"] {
                assert!(!launch(other).iter().any(|arg| arg == "-c"), "{other}");
            }
        }
    }

    #[test]
    fn claude_effort_is_a_per_launch_flag_including_resumes() {
        for agent in ["claude", "claude-code"] {
            for resume in [None, Some("native-session")] {
                let command =
                    launch_with_effort(agent, Path::new("."), Some("opus"), resume, Some("max"))
                        .unwrap();
                assert!(
                    command
                        .arguments
                        .windows(2)
                        .any(|pair| pair == ["--effort", "max"])
                );
                assert!(
                    !command
                        .arguments
                        .iter()
                        .any(|arg| arg.contains("model_reasoning_effort"))
                );
            }
            assert!(validate_effort(agent, "minimal").is_err());
            assert!(validate_effort(agent, "high --yolo").is_err());
        }
        assert!(validate_effort("antigravity", "high").is_err());
    }

    /// The page draws a snapshot after a resize; for a shell it must hold every letter.
    #[test]
    fn a_shell_that_gets_narrow_loses_nothing_and_an_agent_keeps_its_rows() {
        for (reflow, second) in [(true, "@openai/codex"), (false, "")] {
            let mut output = Scrollback::new(1024);
            output.reflow = reflow;
            output.append(b"fake npm got: install -g @openai/codex");
            output.resize(24, 25);
            let mut page = vt100::Parser::new(24, 25, 0);
            let shown: Vec<u8> = serde_json::from_value(output.snapshot()["data"].take()).unwrap();
            page.process(&shown);
            let rows: Vec<String> = page
                .screen()
                .rows(0, 25)
                .take(2)
                .map(|row| row.trim_end().to_owned())
                .collect();
            assert_eq!(rows, ["fake npm got: install -g", second]);
        }
    }

    /// What a page draws from `value`: the lines it can scroll back to, and its screen.
    fn drawn(value: &serde_json::Value, rows: u16, cols: u16) -> (Vec<String>, Vec<String>) {
        let data: Vec<u8> = serde_json::from_value(value["data"].clone()).unwrap();
        // As high as all of it, so that nothing leaves this one at the top.
        let feeds = data.iter().filter(|byte| **byte == b'\n').count() as u16;
        let screen = data.windows(3).rposition(|part| part == b"\x1b[J").unwrap();
        let mut above = vt100::Parser::new(feeds + rows, cols, 0);
        above.process(&data[..screen]);
        let mut below = vt100::Parser::new(rows, cols, 0);
        below.process(&data);
        let text = |parser: &vt100::Parser| {
            let mut lines: Vec<String> = parser
                .screen()
                .rows(0, cols)
                .map(|row| row.trim_end().to_owned())
                .collect();
            while lines.last().is_some_and(String::is_empty) {
                lines.pop();
            }
            lines
        };
        (text(&above), text(&below))
    }

    #[test]
    fn a_terminal_opened_late_scrolls_back_over_what_was_printed_before() {
        let mut output = Scrollback::new(1 << 16);
        output.resize(5, 20);
        for line in 1..=30 {
            output.append(format!("line {line}\r\n").as_bytes());
        }
        output.append(b"> ");
        let (above, screen) = drawn(&output.output_since(None), 5, 20);
        assert_eq!(above.len(), 26);
        assert_eq!(
            (above[0].as_str(), above[25].as_str()),
            ("line 1", "line 26")
        );
        assert_eq!(screen, ["line 27", "line 28", "line 29", "line 30", ">"]);
        // Who only looks at the screen, several times a second, gets no more than that.
        let (above, screen) = drawn(&output.output_since(Some(u64::MAX)), 5, 20);
        assert!(above.is_empty());
        assert_eq!(screen.len(), 5);
    }

    #[test]
    fn bytes_after_replays_exactly_what_a_cursor_missed() {
        let mut output = Scrollback::new(10);
        output.append(b"abc");
        let cursor = output.snapshot()["cursor"].as_u64().expect("cursor");
        assert_eq!(output.bytes_after(cursor), Some(Vec::new()));
        output.append(b"de");
        assert_eq!(output.bytes_after(cursor), Some(b"de".to_vec()));
        assert_eq!(output.bytes_after(0), Some(b"abcde".to_vec()));
        // A cursor ahead of the buffer, or one that fell out of it, cannot be replayed.
        assert_eq!(output.bytes_after(99), None);
        output.append(b"fghijklmnop");
        assert_eq!(output.bytes_after(cursor), None);
    }

    #[tokio::test]
    async fn compact_sends_a_native_command_without_bracketed_paste() {
        let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let capture = Arc::clone(&received);
        let app = Router::new().route(
            "/input",
            post(move |body: axum::body::Bytes| {
                capture.lock().unwrap().push(body.to_vec());
                async { StatusCode::OK }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let record = SessionRecord {
            session_id: "compact-test".into(),
            agent: "claude-code".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: listener.local_addr().unwrap().port(),
            token: "test-only".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
        compact(&record).await.unwrap();
        assert_eq!(
            *received.lock().unwrap(),
            [b"/compact".to_vec(), b"\r".to_vec()]
        );
        for agent in ["claude", "claude-code", "codex", "antigravity", "agy"] {
            assert!(supports_compact(agent));
        }
        assert!(!supports_compact("terminal"));
        assert!(!supports_compact("generic-cli:unknown"));
        // Only an agent whose own CLI reports the command is offered it. OpenCode reports no
        // compact command and runs as a terminal agent, so the control would have typed
        // "/compact" into its composer and appeared to do nothing.
        assert!(!supports_compact("opencode"));
        let unsupported = SessionRecord {
            agent: "terminal".into(),
            ..record
        };
        assert!(compact(&unsupported).await.is_err());
        assert_eq!(received.lock().unwrap().len(), 2);
        server.abort();
    }

    /// Issue: Claude Code took a Send now message into its running turn within a tenth of a
    /// second, so its queue never showed between checks and the chat said "Not confirmed" for a
    /// delivered message. An empty composer is the proof; a held one gets Enter again.
    #[tokio::test]
    async fn native_queue_confirms_a_message_the_agent_took_before_its_queue_showed() {
        async fn run(composer_holds_it: bool) -> (Result<(), Error>, usize) {
            let enters = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = Arc::clone(&enters);
            let app = Router::new()
                .route(
                    "/health",
                    axum::routing::get(|| async {
                        axum::Json(serde_json::json!({"busy":true,"can_background":false,
                            "native_queue":false,"background_tasks":[],"send_now_mode":"native_queue"}))
                    }),
                )
                .route("/input", post(|| async { StatusCode::OK }))
                .route(
                    "/retry-enter",
                    post(move || {
                        let count = Arc::clone(&count);
                        async move {
                            if composer_holds_it {
                                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                                StatusCode::OK
                            } else {
                                StatusCode::CONFLICT
                            }
                        }
                    }),
                );
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let record = SessionRecord {
                session_id: "native-queue-test".into(),
                agent: "claude-code".into(),
                repo_path: ".".into(),
                model: None,
                host_pid: 0,
                child_pid: 0,
                port: listener.local_addr().unwrap().port(),
                token: "test-only".into(),
                started_at: String::new(),
                native_id: None,
                first_input_at: None,
            };
            let server = tokio::spawn(async { axum::serve(listener, app).await.unwrap() });
            let result = native_turn_action(&record, "native_queue", "look at the logo").await;
            server.abort();
            (result, enters.load(std::sync::atomic::Ordering::SeqCst))
        }
        assert!(matches!(run(false).await, (Ok(()), 0)));
        // Still in the composer after Enter again: the outcome stays unconfirmed.
        let (held, enters) = run(true).await;
        assert!(held.is_err());
        assert!(enters >= 1);
    }

    #[test]
    fn persisted_scrollback_is_bounded_and_restores_only_its_tail() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("terminal.pty.log");
        let mut output = Scrollback::load_or_new(16, path.clone());
        for _ in 0..20 {
            output.append(b"0123456789abcdef");
        }
        assert!(fs::metadata(&path).expect("log").len() <= 32);
        drop(output);
        let restored = Scrollback::load_or_new(16, path);
        assert_eq!(restored.bytes(), b"0123456789abcdef");
        assert!(restored.live_bytes().is_empty());
    }

    #[test]
    fn session_cleanup_removes_raw_history_without_removing_other_files() {
        let dir = tempfile::tempdir().expect("temp");
        let record = dir.path().join("session.json");
        let log = record.with_extension("pty.log");
        let other = dir.path().join("other.json");
        for path in [&record, &log, &other] {
            fs::write(path, b"fixture").expect("fixture");
        }
        remove_session_files(&record);
        assert!(!record.exists());
        assert!(!log.exists());
        assert!(other.exists());
    }

    #[test]
    fn exit_reason_prefers_stop_then_recent_ctrl_c() {
        assert_eq!(
            classify_exit(true, Some(Duration::ZERO)),
            ExitReason::Stopped
        );
        assert_eq!(
            classify_exit(false, Some(Duration::from_secs(2))),
            ExitReason::Interrupted
        );
        assert_eq!(
            classify_exit(false, Some(Duration::from_secs(60))),
            ExitReason::Exited
        );
        assert_eq!(classify_exit(false, None), ExitReason::Exited);
    }

    fn write_record(dir: &Path, id: &str, host_pid: u32) {
        let record = SessionRecord {
            session_id: id.into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid,
            child_pid: 4_000_000_001,
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_vec(&record).expect("json"),
        )
        .expect("write");
    }

    #[tokio::test]
    async fn a_missing_terminal_shell_is_named_before_any_host_starts() {
        let repo = tempfile::tempdir().unwrap();
        let err = launch_session_with_env(
            "shell-choice-missing",
            "terminal",
            repo.path(),
            None,
            None,
            &[(TERMINAL_SHELL_ENV.to_owned(), "no-such-shell".to_owned())],
        )
        .await
        .unwrap_err();
        assert!(
            err.to_string().contains("no-such-shell is not available"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn stopping_a_host_that_already_exited_is_a_stop_not_a_loss() {
        let dir = tempfile::tempdir().expect("temp");
        // The host died before it could answer the stop request (the agent was exiting) and
        // left its record behind. Port 1 refuses the request.
        write_record(dir.path(), "exiting", 4_000_000_000);
        stop_session_in(dir.path(), "exiting")
            .await
            .expect("a host that is already gone counts as stopped");
        assert!(!dir.path().join("exiting.json").exists());
        let info: ExitInfo =
            serde_json::from_slice(&fs::read(dir.path().join("exiting.exit")).expect("exit"))
                .expect("parse");
        assert_eq!(info.reason, ExitReason::Stopped);
        assert!(
            take_lost_in(dir.path()).is_empty(),
            "a stopped chat is never offered for automatic restart"
        );
        assert!(matches!(
            stop_session_in(dir.path(), "exiting").await,
            Err(Error::SessionNotFound(_))
        ));
    }

    #[tokio::test]
    async fn stopping_a_live_host_that_does_not_answer_keeps_its_record() {
        let dir = tempfile::tempdir().expect("temp");
        write_record(dir.path(), "busy", std::process::id());
        assert!(stop_session_in(dir.path(), "busy").await.is_err());
        assert!(dir.path().join("busy.json").exists());
        assert!(!dir.path().join("busy.exit").exists());
    }

    fn spawn_idle_child() -> std::process::Child {
        #[cfg(windows)]
        let mut cmd = {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "ping -n 30 127.0.0.1 >NUL"]);
            c
        };
        #[cfg(not(windows))]
        let mut cmd = {
            let mut c = std::process::Command::new("sleep");
            c.arg("30");
            c
        };
        cmd.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn idle child")
    }

    #[tokio::test]
    async fn stop_session_stops_live_child_when_host_is_dead() {
        let dir = tempfile::tempdir().expect("temp");
        let mut child = spawn_idle_child();
        let child_pid = child.id();
        let record = SessionRecord {
            session_id: "orphan-stop".into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid: 4_000_000_000,
            child_pid,
            port: 1,
            token: "t".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        fs::write(
            dir.path().join("orphan-stop.json"),
            serde_json::to_vec(&record).expect("json"),
        )
        .expect("write");

        stop_session_in(dir.path(), "orphan-stop")
            .await
            .expect("dead host with live child stops the child");
        let _ = child.wait();
        assert!(!is_pid_alive(child_pid), "child process must be stopped");
        assert!(!dir.path().join("orphan-stop.json").exists());
        let info: ExitInfo =
            serde_json::from_slice(&fs::read(dir.path().join("orphan-stop.exit")).expect("exit"))
                .expect("parse");
        assert_eq!(info.reason, ExitReason::Stopped);
    }

    #[tokio::test]
    async fn stop_session_ignores_reused_child_pid_from_old_record() {
        let dir = tempfile::tempdir().expect("temp");
        let mut unrelated = spawn_idle_child();
        let pid = unrelated.id();
        let record = SessionRecord {
            session_id: "reused-pid".into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid: 4_000_000_000,
            child_pid: pid,
            port: 1,
            token: "t".into(),
            started_at: "2020-01-01T00:00:00Z".into(),
            native_id: None,
            first_input_at: None,
        };
        fs::write(
            dir.path().join("reused-pid.json"),
            serde_json::to_vec(&record).expect("json"),
        )
        .expect("write");

        stop_session_in(dir.path(), "reused-pid")
            .await
            .expect("stale record cleans up without touching reused pid");
        let still_alive = unrelated.try_wait().expect("try_wait").is_none();
        let _ = unrelated.kill();
        let _ = unrelated.wait();
        assert!(
            still_alive,
            "unrelated process with reused pid must survive"
        );
        assert!(!dir.path().join("reused-pid.json").exists());
    }

    #[test]
    fn lost_host_sweep_keeps_live_child_and_clears_reused_pid() {
        let dir = tempfile::tempdir().expect("temp");
        let live_child = SessionRecord {
            session_id: "live-child".into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid: 4_000_000_000,
            child_pid: std::process::id(),
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let reused_pid = SessionRecord {
            session_id: "reused-child".into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid: 4_000_000_000,
            child_pid: std::process::id(),
            port: 1,
            token: "t".into(),
            started_at: "2020-01-01T00:00:00Z".into(),
            native_id: None,
            first_input_at: None,
        };
        for r in [&live_child, &reused_pid] {
            fs::write(
                dir.path().join(format!("{}.json", r.session_id)),
                serde_json::to_vec(r).expect("json"),
            )
            .expect("write");
        }
        fs::write(dir.path().join("live-child.pty.log"), b"x").expect("log");

        let lost = take_lost_in(dir.path());
        assert_eq!(
            lost.iter()
                .map(|r| r.session_id.as_str())
                .collect::<Vec<_>>(),
            ["reused-child"]
        );
        assert!(
            dir.path().join("live-child.json").exists(),
            "record must stay while its child is alive"
        );
        assert!(dir.path().join("live-child.pty.log").exists());
        assert!(!dir.path().join("live-child.exit").exists());
        assert!(!dir.path().join("reused-child.json").exists());
    }

    #[test]
    fn old_exit_reasons_are_pruned_but_fresh_or_live_ones_kept() {
        let dir = tempfile::tempdir().expect("temp");
        let old = std::time::SystemTime::now() - EXIT_INFO_MAX_AGE - Duration::from_secs(60);
        let age = |name: &str| {
            fs::File::options()
                .write(true)
                .open(dir.path().join(name))
                .expect("open")
                .set_modified(old)
                .expect("age");
        };
        for id in ["stale", "fresh", "running"] {
            write_exit_info_in(dir.path(), id, &exit_now(ExitReason::Exited));
        }
        age("stale.exit");
        age("running.exit");
        // A host is running under this id again, so its reason may still be read.
        write_record(dir.path(), "running", std::process::id());
        fs::write(dir.path().join("notes.exit.txt"), b"x").expect("other");
        assert!(take_lost_in(dir.path()).is_empty());
        assert!(!dir.path().join("stale.exit").exists(), "old reason pruned");
        assert!(dir.path().join("fresh.exit").exists());
        assert!(dir.path().join("running.exit").exists());
        assert!(dir.path().join("notes.exit.txt").exists());
    }

    #[test]
    fn lost_hosts_are_reported_once_and_live_ones_kept() {
        let dir = tempfile::tempdir().expect("temp");
        let record = |id: &str, host_pid: u32| SessionRecord {
            session_id: id.into(),
            agent: "claude-code".into(),
            repo_path: String::new(),
            model: None,
            host_pid,
            child_pid: 0,
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        for r in [
            record("gone", 4_000_000_000),
            record("alive", std::process::id()),
        ] {
            fs::write(
                dir.path().join(format!("{}.json", r.session_id)),
                serde_json::to_vec(&r).expect("json"),
            )
            .expect("write");
        }
        fs::write(dir.path().join("gone.pty.log"), b"x").expect("log");
        // Listing live hosts (UI polls) must not consume the dead record before the sweep sees it.
        assert_eq!(list_active_in(dir.path()).len(), 1);
        let lost = take_lost_in(dir.path());
        assert_eq!(
            lost.iter()
                .map(|r| r.session_id.as_str())
                .collect::<Vec<_>>(),
            ["gone"]
        );
        assert!(!dir.path().join("gone.json").exists());
        assert!(!dir.path().join("gone.pty.log").exists());
        assert!(dir.path().join("alive.json").exists());
        let info: ExitInfo =
            serde_json::from_slice(&fs::read(dir.path().join("gone.exit")).expect("exit"))
                .expect("parse");
        assert_eq!(info.reason, ExitReason::HostLost);
        assert!(take_lost_in(dir.path()).is_empty(), "reported once");
    }

    #[test]
    fn orphan_cleanup_keeps_live_and_starting_hosts() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("session.pty.log");
        fs::write(&path, b"old output").expect("log");
        prune_orphaned_history(&path);
        assert!(path.exists(), "new hosts need time to publish their record");
        let file = fs::OpenOptions::new().write(true).open(&path).expect("log");
        file.set_times(
            fs::FileTimes::new()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(120)),
        )
        .expect("age");
        drop(file);
        let record = path.with_file_name("session.json");
        fs::write(&record, b"{}").expect("record");
        prune_orphaned_history(&path);
        assert!(path.exists());
        fs::remove_file(record).expect("remove record");
        prune_orphaned_history(&path);
        assert!(!path.exists());
    }

    #[test]
    fn terminal_cursor_keeps_history_and_returns_only_new_bytes() {
        let mut output = Scrollback::new(10);
        output.append(b"history");
        // A fresh viewer gets the screen redrawn at the current size, marked as a reset.
        let fresh = output.output_since(None);
        assert_eq!(fresh["reset"], true);
        assert_eq!(fresh["cursor"], 7);
        let drawn: Vec<u8> = serde_json::from_value(fresh["data"].clone()).expect("bytes");
        assert!(String::from_utf8_lossy(&drawn).contains("history"));
        output.append(b" next");
        let next = output.output_since(Some(7));
        assert_eq!(next["data"], serde_json::json!(b" next".to_vec()));
        assert_eq!(next["reset"], false);
        assert_eq!(output.output_since(Some(0))["reset"], true);
        assert_eq!(output.output_since(Some(12))["data"], serde_json::json!([]));
    }

    #[tokio::test]
    async fn terminal_screen_is_authenticated_and_protocol_output_is_visible() {
        let native_size = Arc::new(Mutex::new(None));
        let resized_native = Arc::clone(&native_size);
        let (input_tx, _input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let mut output = Scrollback::new(1024);
        output.append(b"Individual quota reached. Resets in 2 hours.\r\n");
        assert!(
            output
                .limit_message
                .as_deref()
                .is_some_and(|message| message.contains("2 hours"))
        );
        let state = Arc::new(HostState {
            protocol: true,
            agent: "antigravity".into(),
            token: "terminal-test".into(),
            session_id: "terminal-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(output)),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(move |cols, rows| {
                *resized_native.lock().expect("native size") = Some((cols, rows));
            }),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        let rejected = host_screen_handler(
            headers.clone(),
            State(Arc::clone(&state)),
            Query(TerminalQuery::default()),
        )
        .await
        .into_response();
        assert_eq!(rejected.status(), StatusCode::UNAUTHORIZED);
        headers.insert(
            "authorization",
            "Bearer terminal-test".parse().expect("token"),
        );
        let accepted = host_screen_handler(
            headers.clone(),
            State(Arc::clone(&state)),
            Query(TerminalQuery::default()),
        )
        .await
        .into_response();
        assert_eq!(accepted.status(), StatusCode::OK);
        let body = axum::body::to_bytes(accepted.into_body(), 65536)
            .await
            .expect("body");
        assert!(String::from_utf8_lossy(&body).contains("Individual quota reached"));
        // Every reply says the terminal's own size, so a viewer that is not driving it can match
        // it instead of drawing output meant for another width.
        let sized: serde_json::Value = serde_json::from_slice(&body).expect("json");
        let (rows, cols) = state
            .scrollback
            .lock()
            .expect("screen")
            .parser
            .screen()
            .size();
        assert_eq!(
            (sized["cols"].as_u64(), sized["rows"].as_u64()),
            (Some(u64::from(cols)), Some(u64::from(rows)))
        );
        let resized = host_screen_handler(
            headers,
            State(state),
            Query(TerminalQuery {
                cols: Some(60),
                rows: Some(20),
                ..TerminalQuery::default()
            }),
        )
        .await
        .into_response();
        let body = axum::body::to_bytes(resized.into_body(), 65536)
            .await
            .expect("body");
        let sized: serde_json::Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(
            (sized["cols"].as_u64(), sized["rows"].as_u64()),
            (Some(60), Some(20))
        );
        assert_eq!(
            *native_size.lock().expect("native size"),
            Some((60, 20)),
            "native PTY and viewer must use the same columns and rows"
        );
    }

    /// Stop on a protocol session once did nothing: only a running turn is cancelled, and
    /// the driver hears about it; a PTY host leaves interruption to the Esc keystroke.
    #[tokio::test]
    async fn interrupt_cancels_only_a_running_protocol_turn() {
        let (input_tx, _input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let (cancel_tx, cancel_rx) = std::sync::mpsc::channel();
        let busy = Arc::new(AtomicBool::new(false));
        let state = |turn: Option<TurnControl>| {
            Arc::new(HostState {
                protocol: true,
                agent: "antigravity".into(),
                token: "turn-test".into(),
                session_id: "turn-test".into(),
                child_pid: 0,
                scrollback: Arc::new(Mutex::new(Scrollback::new(1024))),
                output_tx: output_tx.clone(),
                input_tx: input_tx.clone(),
                stopping: Arc::new(AtomicBool::new(false)),
                resize: Arc::new(|_, _| {}),
                turn,
                recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
                last_ctrl_c: Arc::new(Mutex::new(None)),
            })
        };
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        headers.insert("authorization", "Bearer turn-test".parse().expect("token"));
        let protocol = state(Some(TurnControl {
            busy: Arc::clone(&busy),
            cancel: cancel_tx,
            plan: Arc::new(PlanMode::default()),
            steer: None,
        }));

        let idle = host_interrupt_handler(headers.clone(), State(Arc::clone(&protocol))).await;
        assert_eq!(idle, StatusCode::CONFLICT, "nothing to stop");
        assert!(cancel_rx.try_recv().is_err());

        busy.store(true, Ordering::Relaxed);
        let compact = host_input_handler(
            headers.clone(),
            State(Arc::clone(&protocol)),
            axum::body::Bytes::from_static(b"/compact"),
        )
        .await;
        assert_eq!(
            compact,
            StatusCode::CONFLICT,
            "compaction must not queue behind a running turn"
        );
        assert!(_input_rx.try_recv().is_err());
        let running = host_interrupt_handler(headers.clone(), State(protocol)).await;
        assert_eq!(running, StatusCode::OK);
        assert!(cancel_rx.try_recv().is_ok(), "the driver is told to cancel");

        let pty = host_interrupt_handler(headers, State(state(None))).await;
        assert_eq!(pty, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn cold_codex_does_not_accept_or_queue_a_chat_prompt() {
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let state = Arc::new(HostState {
            protocol: false,
            agent: "codex".into(),
            token: "startup-test".into(),
            session_id: "startup-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(Scrollback::new(1024))),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        headers.insert(
            "authorization",
            "Bearer startup-test".parse().expect("token"),
        );
        for bytes in [
            b"\x1b[200~complete prompt\x1b[201~".as_slice(),
            b"/model gpt-6-luna".as_slice(),
        ] {
            let status = tokio::time::timeout(
                Duration::from_millis(50),
                host_input_handler(
                    headers.clone(),
                    State(state.clone()),
                    axum::body::Bytes::copy_from_slice(bytes),
                ),
            )
            .await
            .expect("cold input must be rejected without waiting for a PTY write");
            assert_eq!(status, StatusCode::CONFLICT);
        }
        assert!(input_rx.try_recv().is_err());
    }

    /// A first message pasted while an agent with no ready marker was still drawing its
    /// start-up could vanish; it now waits for a quiet moment, and only before the first input.
    #[test]
    fn a_first_message_waits_for_start_up_output_to_settle() {
        let mut output = Scrollback::new(4096);
        assert!(
            !output.startup_still_drawing(),
            "nothing drawn yet: the empty check covers it"
        );
        output.append(b"opencode v1\r\n");
        assert!(output.startup_still_drawing());
        output.last_write = Some(std::time::Instant::now() - STARTUP_QUIET);
        assert!(!output.startup_still_drawing());
        output.append(b"more");
        output.had_input = true;
        assert!(
            !output.startup_still_drawing(),
            "later messages are never held"
        );
        let mut busy = Scrollback::new(4096);
        busy.append(b"spinner");
        busy.created = std::time::Instant::now() - STARTUP_QUIET_LIMIT;
        assert!(
            !busy.startup_still_drawing(),
            "a screen that never settles is not waited on forever"
        );
    }

    /// Seen live 2026-12-23: a prompt typed into these went on to the second and ticked it.
    #[test]
    fn nothing_is_typed_into_antigravitys_first_run_screens() {
        let look = b"Welcome to Antigravity CLI!\r\n\nChoose your color scheme:\r\n  > terminal\r\n    light\r\n\n    [Next]\r\n".as_slice();
        let terms = b"\x1b[H\x1b[2JTerms of Service & Data Use\r\n\n  > [ ] Yes, I agree to help improve Antigravity CLI by allowing\r\n      Google to collect and use my Interactions data,\r\n\n    [Previous]      [Done]\r\n".as_slice();
        for agent in ["antigravity", "agy"] {
            for screen in [look, terms, &[look, terms].concat()] {
                let rows = render_screen_rows(screen);
                assert_eq!(
                    setup_blocker_from_rows(agent, &rows, screen.len()),
                    Some(SetupBlocker::Setup)
                );
            }
        }
        let after = [terms, b"\x1b[H\x1b[2J> \r\n? for shortcuts"].concat();
        assert!(!startup_needs_setup("antigravity", &after));
    }

    #[test]
    fn antigravity_startup_requires_explicit_terminal_trust_before_chat_input() {
        let waiting=b"\x1b[1mDo you trust the contents of this project?\x1b[0m\r\n> Yes, I trust this folder\r\n  No, exit";
        assert!(startup_needs_setup("antigravity", waiting));
        assert!(startup_needs_setup(
            "antigravity",
            b"Do you trust the contents of\r\nthis project?"
        ));
        let mut ready = waiting.to_vec();
        ready.extend_from_slice(b"\x1b[2J\x1b[H>\r\n? for shortcuts");
        assert!(
            !startup_needs_setup("antigravity", &ready),
            "an old trust prompt in scrollback must not block a ready CLI"
        );
        ready.extend_from_slice(waiting);
        assert!(
            startup_needs_setup("antigravity", &ready),
            "a new workspace trust prompt requires desktop confirmation"
        );
    }

    #[tokio::test]
    async fn chat_input_cannot_confirm_antigravity_workspace_trust() {
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let mut scrollback = Scrollback::new(4096);
        scrollback
            .append(b"Do you trust the contents of this project?\r\n> Yes, I trust this folder");
        let state = Arc::new(HostState {
            protocol: false,
            agent: "antigravity".into(),
            token: "setup-test".into(),
            session_id: "setup-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(scrollback)),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        headers.insert("authorization", "Bearer setup-test".parse().expect("token"));
        assert_eq!(
            host_input_handler(
                headers,
                State(state),
                axum::body::Bytes::from_static(b"\x1b[200~heyo\x1b[201~")
            )
            .await,
            StatusCode::CONFLICT
        );
        assert!(
            input_rx.try_recv().is_err(),
            "a chat message must not type into a trust dialog"
        );
    }

    #[test]
    fn codex_hook_review_stops_blocking_after_prompt_returns() {
        let blocked = b"? for shortcuts\r\n2 hooks are new or changed.\r\nReview hooks";
        assert!(startup_needs_setup("codex", blocked));
        let mut ready = blocked.to_vec();
        ready.extend_from_slice(b"\x1b[2J\r\n? for shortcuts");
        assert!(!startup_needs_setup("codex", &ready));
    }

    #[test]
    fn codex_update_menu_blocks_chat_until_the_composer_returns() {
        let mut screen = b"Do you trust the contents of this directory?\r\nUpdate available! 0.156.0 -> 0.159.0\r\n> 1. Update now\r\n  2. Skip\r\n  3. Skip until next version\r\nPress enter to continue".to_vec();
        assert!(startup_needs_setup("codex", &screen));
        assert_eq!(blocker("codex", &screen), Some(SetupBlocker::Setup));

        screen.extend_from_slice(b"\x1b[2J\x1b[H? for shortcuts");
        assert!(!startup_needs_setup("codex", &screen));
        assert_eq!(blocker("codex", &screen), None);
    }

    #[test]
    fn codex_sign_in_screen_blocks_chat_instead_of_showing_working() {
        let screen = b"  Welcome to Codex, OpenAI's command-line coding agent\r\n  Choose how you want to use Codex.\r\n> 1. Sign in with ChatGPT\r\n  2. Sign in with Device Code\r\n  3. Sign in another way".to_vec();
        assert!(startup_needs_setup("codex", &screen));
        assert_eq!(blocker("codex", &screen), Some(SetupBlocker::Setup));
    }

    #[test]
    fn claude_added_directory_question_blocks_chat_until_answered() {
        // As drawn at 80 columns: the default answer would end Claude if a message's Enter
        // reached it, so chat input waits and the chat shows that Claude is waiting.
        let mut screen = b"\x1b[2J\x1b[H Adding a new directory:\r\n C:\\Users\\me\\.noyce\\attachments\\codex-1\r\n This session hasn't worked here before. Is this a directory you created or one\r\n you trust?\r\n > No, exit\r\n   Yes, add it\r\n Esc to exit \xc2\xb7 To add it, press \xe2\x86\x93 to Yes, then Enter".to_vec();
        assert!(startup_needs_setup("claude-code", &screen));
        assert_eq!(blocker("claude-code", &screen), Some(SetupBlocker::Setup));

        screen.extend_from_slice(b"\x1b[2J\x1b[H\xe2\x9d\xaf \r\n? for shortcuts");
        assert!(!startup_needs_setup("claude-code", &screen));
        assert_eq!(blocker("claude-code", &screen), None);
    }

    #[test]
    fn codex_question_blocks_chat_until_the_answer_is_submitted() {
        let mut screen = b"? for shortcuts\r\nWhich environment should I use?\r\n> 1. Local\r\n  2. Staging\r\ntab to add notes | enter to submit answer | esc to interrupt".to_vec();
        assert!(startup_needs_setup("codex", &screen));
        assert_eq!(blocker("codex", &screen), Some(SetupBlocker::Setup));

        screen.extend_from_slice(b"\r\n? for shortcuts");
        assert!(!startup_needs_setup("codex", &screen));
    }

    const CLAUDE_TRUST: &[u8] =
        include_bytes!("../../../fixtures/claude-code/v2.1.322/trust-dialog.pty");
    const CLAUDE_READY: &[u8] =
        include_bytes!("../../../fixtures/claude-code/v2.1.322/ready-composer.pty");

    fn blocker(agent: &str, bytes: &[u8]) -> Option<SetupBlocker> {
        setup_blocker_from_rows(agent, &render_screen_rows(bytes), bytes.len())
    }

    /// Issue 353: the trust question is reported so the console can offer one explicit click,
    /// and only while "yes" is the highlighted answer that a bare Enter would pick.
    #[test]
    fn folder_trust_is_reported_only_while_yes_is_the_highlighted_answer() {
        assert_eq!(
            blocker("claude-code", CLAUDE_TRUST),
            Some(SetupBlocker::TrustFolder)
        );
        assert_eq!(blocker("claude-code", CLAUDE_READY), None);
        assert_eq!(blocker("claude", b""), None, "plain start-up is no blocker");
        let agy = b"Do you trust the contents of this project?\r\n> Yes, I trust this folder\r\n  No, exit";
        assert_eq!(blocker("antigravity", agy), Some(SetupBlocker::TrustFolder));
        let trust = |agent: &str, bytes: &[u8]| {
            trust_prompt_state(agent, &render_screen_rows(bytes), bytes.len())
        };
        assert_eq!(trust("antigravity", agy), Some(true));
        // Claude Code 2.1.322 highlights "No, exit" first: Enter there would quit the agent.
        assert_eq!(trust("claude-code", CLAUDE_TRUST), Some(false));
        let moved = b"Quick safety check\r\n   No, exit\r\n > Yes, I trust this folder\r\n Enter to confirm";
        assert_eq!(trust("claude-code", moved), Some(true));
        assert_eq!(trust("claude-code", CLAUDE_READY), None);
        // Claude Code 2.1.357 asks about the repository a worktree belongs to.
        let repository = "Trust this repository?\r\n\r\n \u{2502} /work/shop\r\n \u{2502} Opened from /tmp/checkouts/shop\r\n\r\n Files here can run code without asking.\r\n Learn more: https://code.claude.com/docs/en/permissions\r\n\r\n \u{276f} No, exit\r\n   Yes, I trust this repository\r\n\r\n enter to confirm \u{b7} esc to cancel";
        assert_eq!(
            blocker("claude-code", repository.as_bytes()),
            Some(SetupBlocker::TrustFolder)
        );
        assert_eq!(trust("claude-code", repository.as_bytes()), Some(false));
        let chosen = repository
            .replace("\u{276f} No", "  No")
            .replace("  Yes", "\u{276f} Yes");
        assert_eq!(trust("claude-code", chosen.as_bytes()), Some(true));
        // Codex 0.172 asks in other words, with "Trust and continue" first.
        let folder_access = "  Folder access\r\n  C:\\work\\app\r\n  Trust this folder? Codex can read, edit, and run files here, subject to your permission settings.\r\n\u{203a} 1. Trust and continue\r\n  2. Back to Agent Command Center\r\n  enter continue \u{b7} esc back";
        assert_eq!(
            blocker("codex", folder_access.as_bytes()),
            Some(SetupBlocker::TrustFolder)
        );
        assert_eq!(trust("codex", folder_access.as_bytes()), Some(true));
        let codex = "Do you trust the contents of this directory?\r\n\u{203a} 1. Yes, continue\r\n  2. No, quit";
        assert_eq!(
            blocker("codex", codex.as_bytes()),
            Some(SetupBlocker::TrustFolder)
        );
        // A terminal with no named agent may be any program printing these words: the question
        // is shown as a screen to answer in the terminal, and Noyce never types Enter for it.
        for screen in [
            CLAUDE_TRUST,
            moved,
            repository.as_bytes(),
            folder_access.as_bytes(),
            codex.as_bytes(),
            agy,
        ] {
            // Nor in a shell, a named terminal program or OpenCode: only agy answers agy's words.
            for agent in [
                "generic-cli",
                "terminal",
                "shell",
                "generic-cli:aider",
                "opencode",
            ] {
                assert_eq!(trust(agent, screen), None, "{agent}");
                assert_eq!(blocker(agent, screen), Some(SetupBlocker::Setup), "{agent}");
            }
        }
        assert_eq!(blocker("generic-cli", CLAUDE_READY), None);
        let gemini = b"Do you trust this folder?\r\n> 1. Trust folder\r\n  2. Trust parent folder\r\n  3. Don't trust";
        assert_eq!(
            trust("generic-cli", gemini),
            None,
            "another agent's menu is not answered"
        );
        assert_eq!(
            blocker("claude", b"Select login method:\r\n> 1. Claude account"),
            Some(SetupBlocker::Setup),
            "a login screen is never answered by the trust button"
        );
        assert_eq!(
            blocker("codex", b"? for shortcuts\r\n2 hooks are new or changed."),
            Some(SetupBlocker::Setup)
        );
    }

    #[test]
    fn codex_mcp_permission_is_reported_until_the_prompt_is_answered() {
        let prompt = b"? for shortcuts\r\nAllow the noyce MCP server to run tool \"noyce_quota_status\"?\r\n> 1. Allow\r\n2. Allow for this session\r\n3. Always allow\r\n4. Cancel\r\nenter to submit | esc to cancel";
        assert_eq!(blocker("codex", prompt), Some(SetupBlocker::Permission));
        assert!(startup_needs_setup("codex", prompt));
        let mut answered = prompt.to_vec();
        answered.extend_from_slice(b"\x1b[2J? for shortcuts");
        assert_eq!(blocker("codex", &answered), None);
        // A menu that merely offers the same option is not a prompt anyone has to answer, so it
        // must not hold chat input: only the approval's own wording counts.
        let settings = b"? for shortcuts\r\nApprovals\r\n  1. Ask every time\r\n  2. Allow for this session\r\n  3. Always allow\r\nesc back";
        assert_eq!(blocker("codex", settings), None);
        // The other wording Codex uses, for a tool it remembers the answer to.
        let remember = b"? for shortcuts\r\nRun the tool and remember this choice?\r\n> 1. Yes\r\n  2. No\r\nenter to submit";
        assert_eq!(blocker("codex", remember), Some(SetupBlocker::Permission));
    }

    #[test]
    fn a_permission_prompt_mid_chat_is_reported_and_holds_chat_input_until_answered() {
        let mut asking = CLAUDE_READY.to_vec();
        asking.extend_from_slice(
            "\x1b[2J Bash command\r\n   git commit -m \"fix\"\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. Yes, and don't ask again for git commit commands\r\n   3. No, and tell Claude what to do differently (esc)".as_bytes(),
        );
        assert_eq!(
            blocker("claude-code", &asking),
            Some(SetupBlocker::Permission)
        );
        assert!(
            startup_needs_setup("claude-code", &asking),
            "a queued message must not be typed into the prompt"
        );
        let mut answered = asking.clone();
        answered.extend_from_slice(b"\x1b[2J");
        answered.extend_from_slice(CLAUDE_READY);
        assert_eq!(blocker("claude-code", &answered), None);
        let codex = "? for shortcuts\r\nWould you like to run the following command?\r\n\u{203a} 1. Yes, proceed\r\n  2. No, and tell Codex what to do differently";
        assert_eq!(
            blocker("codex", codex.as_bytes()),
            Some(SetupBlocker::Permission)
        );
    }

    #[test]
    fn claude_trust_dialog_holds_chat_until_the_composer_returns() {
        assert!(startup_needs_setup("claude-code", CLAUDE_TRUST));
        assert!(startup_needs_setup("claude", b""), "no composer yet");
        assert!(!startup_needs_setup("claude-code", CLAUDE_READY));
        let mut accepted = CLAUDE_TRUST.to_vec();
        accepted.extend_from_slice(b"\x1b[?1049h\x1b[2J");
        accepted.extend_from_slice(CLAUDE_READY);
        assert!(!startup_needs_setup("claude-code", &accepted));
        let mut again = CLAUDE_READY.to_vec();
        again.extend_from_slice(CLAUDE_TRUST);
        assert!(startup_needs_setup("claude-code", &again));
    }

    #[test]
    fn claude_stale_dialog_text_above_a_ready_prompt_does_not_block() {
        let mut ring = CLAUDE_TRUST.to_vec();
        for line in 0..200 {
            ring.extend_from_slice(format!("\r\nwork line {line}").as_bytes());
        }
        ring.extend_from_slice(b"\r\n? for shortcuts");
        assert!(!startup_needs_setup("claude", &ring));
        ring.extend_from_slice(b"\r\nOK\x1b[1Cto\x1b[1Cproceed? Enter to confirm");
        assert!(
            startup_needs_setup("claude", &ring),
            "newer choice footer wins"
        );
    }

    #[test]
    fn claude_login_and_bypass_screens_hold_chat() {
        for screen in [
            &b"Select login method:\r\n> 1. Claude account"[..],
            b"Bypass Permissions mode\r\n1. No, exit\r\n2. Yes, I accept",
            b"Choose the text style that looks best",
        ] {
            assert!(startup_needs_setup("claude", screen));
        }
    }

    #[test]
    fn claude_plugin_recommendation_after_a_ready_composer_holds_chat() {
        // A pasted prompt plus Enter would pick "Yes, install"; the menu must be left to the person.
        let mut ring = b"\r\n\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\r\n> \r\n? for shortcuts".to_vec();
        assert!(!startup_needs_setup("claude", &ring));
        ring.extend_from_slice(
            b"\r\nLSP plugin recommendation\r\nWould you like to install this LSP plugin?\r\n> 1. Yes, install\r\n  2. No, not now\r\n  3. Never for this plugin",
        );
        assert!(startup_needs_setup("claude", &ring));
        ring.extend_from_slice(b"\r\n\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\xe2\x94\x80\r\n> \r\n? for shortcuts");
        assert!(
            !startup_needs_setup("claude", &ring),
            "a composer after the menu means it was answered"
        );
    }

    #[test]
    fn a_wrapped_ring_without_markers_is_not_treated_as_startup() {
        let ring = vec![b'x'; SCROLLBACK_BYTES];
        assert!(!startup_needs_setup("claude", &ring));
    }

    #[test]
    fn codex_stale_shortcuts_text_does_not_count_as_ready() {
        let mut ring = b"? for shortcuts".to_vec();
        ring.extend_from_slice(b"\x1b[2J\x1b[Hloading");
        assert!(!codex_prompt_ready(&ring));
        ring.extend_from_slice(b"\x1b[2J\x1b[H> \r\n? for shortcuts");
        assert!(codex_prompt_ready(&ring));
    }

    #[tokio::test]
    async fn chat_input_cannot_accept_claude_trust() {
        for (agent, screen) in [("claude-code", CLAUDE_TRUST)] {
            let (input_tx, input_rx) = std::sync::mpsc::channel();
            let (output_tx, _) = broadcast::channel(8);
            let mut scrollback = Scrollback::new(SCROLLBACK_BYTES);
            scrollback.append(screen);
            let state = Arc::new(HostState {
                protocol: false,
                agent: agent.into(),
                token: "setup-test".into(),
                session_id: "setup-test".into(),
                child_pid: 0,
                scrollback: Arc::new(Mutex::new(scrollback)),
                output_tx,
                input_tx,
                stopping: Arc::new(AtomicBool::new(false)),
                resize: Arc::new(|_, _| {}),
                turn: None,
                recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
                last_ctrl_c: Arc::new(Mutex::new(None)),
            });
            let mut headers = HeaderMap::new();
            headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
            headers.insert("authorization", "Bearer setup-test".parse().expect("token"));
            assert_eq!(
                host_input_handler(
                    headers,
                    State(state),
                    axum::body::Bytes::from_static(b"\x1b[200~hello\x1b[201~")
                )
                .await,
                StatusCode::CONFLICT,
                "{agent}"
            );
            assert!(input_rx.try_recv().is_err(), "{agent} must receive nothing");
        }
    }

    #[test]
    fn hooks_nobody_vetted_are_skipped_never_trusted() {
        let screen = |marked: usize| {
            let options = [
                "Review hooks",
                "Trust all and continue",
                "Continue without trusting (hooks won't run)",
            ];
            let mut text = "? for shortcuts\r\nHooks need review\r\n2 hooks are new or changed.\r\nHooks can run outside the sandbox after you trust them.\r\n".to_owned();
            for (at, option) in options.iter().enumerate() {
                let mark = if at == marked { "\u{203a}" } else { " " };
                text.push_str(&format!("{mark} {}. {option}\r\n", at + 1));
            }
            text + "enter confirm \u{b7} esc skip"
        };
        let state = |agent: &str, text: &str| {
            hooks_prompt_state(agent, &render_screen_rows(text.as_bytes()), text.len())
        };
        assert_eq!(state("codex", &screen(0)), Some(false));
        assert_eq!(state("codex", &screen(1)), Some(false), "never trusts all");
        assert_eq!(state("codex", &screen(2)), Some(true));
        assert_eq!(state("claude-code", &screen(2)), None);
        let answered = screen(2) + "\r\n? for shortcuts";
        assert_eq!(state("codex", &answered), None);
        let folder = "Trust this folder?\r\n\u{203a} 1. Trust and continue";
        assert_eq!(state("codex", folder), None);
    }

    #[tokio::test]
    async fn chat_input_cannot_operate_codex_hook_review() {
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let mut scrollback = Scrollback::new(4096);
        scrollback.append(b"? for shortcuts\r\nHooks need review\r\n2 hooks are new or changed.\r\n1. Review hooks\r\n2. Trust all and continue\r\n3. Continue without trusting");
        let state = Arc::new(HostState {
            protocol: false,
            agent: "codex".into(),
            token: "setup-test".into(),
            session_id: "setup-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(scrollback)),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        headers.insert("authorization", "Bearer setup-test".parse().expect("token"));
        assert_eq!(
            host_input_handler(
                headers,
                State(state),
                axum::body::Bytes::from_static(b"\x1b[200~hello\x1b[201~")
            )
            .await,
            StatusCode::CONFLICT
        );
        assert!(
            input_rx.try_recv().is_err(),
            "chat must not interact with hook approval"
        );
    }

    #[test]
    fn resume_uses_the_exact_native_session_without_permission_bypass() {
        let repo = tempfile::tempdir().expect("workspace");
        assert_eq!(
            resume_command("codex", repo.path(), "saved-123")
                .expect("codex")
                .arguments,
            ["resume", "saved-123"]
        );
        assert_eq!(
            resume_command("claude-code", repo.path(), "saved-123")
                .expect("claude")
                .arguments,
            ["--resume", "saved-123"]
        );
        for agent in ["antigravity", "agy"] {
            assert_eq!(
                resume_command(agent, repo.path(), "saved-123").expect("agy native resume"),
                LaunchCommand {
                    executable: "agy".into(),
                    arguments: vec![
                        "--conversation".into(),
                        "saved-123".into(),
                        "--mode".into(),
                        "plan".into()
                    ]
                }
            );
            for id in [
                "",
                "--last",
                "--yolo",
                "saved\r/exit",
                "saved another",
                "../saved",
            ] {
                assert!(resume_command(agent, repo.path(), id).is_err());
            }
        }
        for id in ["", "--last", "--yolo", "saved\r/exit", "saved another"] {
            assert!(resume_command("codex", repo.path(), id).is_err());
        }
        assert!(resume_command("terminal", repo.path(), "saved").is_err());
    }

    #[test]
    fn resume_command_with_model_validates_and_attaches_model_flag() {
        let repo = tempfile::tempdir().expect("workspace");
        for agent in ["antigravity", "agy"] {
            assert_eq!(
                resume_command_with_model(
                    agent,
                    repo.path(),
                    "saved-123",
                    Some("gemini-4-neon-high"),
                )
                .expect("agy native resume with model"),
                LaunchCommand {
                    executable: "agy".into(),
                    arguments: vec![
                        "--conversation".into(),
                        "saved-123".into(),
                        "--mode".into(),
                        "plan".into(),
                        "--model".into(),
                        "gemini-4-neon-high".into(),
                    ],
                }
            );
            assert_eq!(
                resume_command_with_model(agent, repo.path(), "saved-123", Some("@default"))
                    .expect("default omits --model")
                    .arguments,
                ["--conversation", "saved-123", "--mode", "plan"]
            );
            // A model switch from an agent that was not planning keeps it out of plan mode.
            let resumed =
                resume_command_with_model(agent, repo.path(), "saved-123", None).expect("resume");
            assert_eq!(
                keep_resume_mode(
                    resumed.clone(),
                    &[(RESUME_KEEPS_MODE_ENV.to_owned(), "1".to_owned())]
                )
                .arguments,
                ["--conversation", "saved-123"]
            );
            assert_eq!(keep_resume_mode(resumed.clone(), &[]), resumed);
            for invalid in ["", "--yolo", "-x", "bad model"] {
                assert!(
                    resume_command_with_model(agent, repo.path(), "saved-123", Some(invalid))
                        .is_err()
                );
            }
        }
    }

    #[tokio::test]
    async fn antigravity_switch_model_requires_protocol_mode() {
        for (protocol, expect_ok) in [(true, true), (false, false)] {
            let (input_tx, input_rx) = std::sync::mpsc::channel();
            let (output_tx, _) = broadcast::channel(8);
            let state = Arc::new(HostState {
                protocol,
                agent: "antigravity".into(),
                token: "agy-switch-test".into(),
                session_id: "agy-switch-test".into(),
                child_pid: 0,
                scrollback: Arc::new(Mutex::new(Scrollback::new(16))),
                output_tx,
                input_tx,
                stopping: Arc::new(AtomicBool::new(false)),
                resize: Arc::new(|_, _| {}),
                turn: None,
                recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
                last_ctrl_c: Arc::new(Mutex::new(None)),
            });
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                .await
                .expect("listener");
            let port = listener.local_addr().expect("address").port();
            let app = Router::new()
                .route("/health", get(host_health_handler))
                .route("/input", post(host_input_handler))
                .with_state(state);
            let server =
                tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
            let (observed_tx, observed_rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                while let Ok(input) = input_rx.recv() {
                    observed_tx.send(input.bytes).expect("observed input");
                    if let Some(written) = input.written {
                        let _ = written.send(true);
                    }
                }
            });
            let record = SessionRecord {
                session_id: "agy-switch-test".into(),
                agent: "antigravity".into(),
                repo_path: ".".into(),
                model: None,
                host_pid: 0,
                child_pid: 0,
                port,
                token: "agy-switch-test".into(),
                started_at: String::new(),
                native_id: None,
                first_input_at: None,
            };
            let result = switch_model(&record, "gemini-4-neon-high").await;
            if expect_ok {
                result.expect("protocol antigravity switches model");
                assert_eq!(
                    observed_rx.try_recv().expect("model command"),
                    b"/model gemini-4-neon-high"
                );
                assert_eq!(observed_rx.try_recv().expect("model submit"), b"\r");
            } else {
                assert!(matches!(result, Err(Error::UnsupportedAgent(_))));
                assert!(observed_rx.try_recv().is_err());
            }
            server.abort();
        }
    }

    #[tokio::test]
    async fn prompt_input_is_acknowledged_without_opening_an_output_stream() {
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let state = Arc::new(HostState {
            protocol: false,
            agent: "codex".into(),
            token: "input-test".into(),
            session_id: "input-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(Scrollback::new(16))),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        state
            .scrollback
            .lock()
            .expect("scrollback")
            .append(b"? for shortcuts");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let app = Router::new()
            .route("/input", post(host_input_handler))
            .with_state(state);
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
        let record = SessionRecord {
            session_id: "input-test".into(),
            agent: "codex".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port,
            token: "input-test".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let pending_record = record.clone();
        let pending = tokio::spawn(async move { send_input(&pending_record, b"hello\r").await });
        // Wait for the request to reach the PTY queue rather than a fixed delay, so a busy
        // machine cannot make the test race the HTTP round trip.
        let (input, input_rx) = tokio::task::spawn_blocking(move || {
            let input = input_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("queued input");
            (input, input_rx)
        })
        .await
        .expect("queue wait");
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            !pending.is_finished(),
            "input acknowledgment must wait for the PTY write, not just queueing"
        );
        assert_eq!(input.bytes, b"hello\r");
        input
            .written
            .expect("acknowledgment")
            .send(true)
            .expect("written");
        pending
            .await
            .expect("request task")
            .expect("acknowledged input");
        let queued_rx = input_rx;
        let (observed_tx, input_rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(input) = queued_rx.recv() {
                observed_tx.send(input.bytes).expect("observed input");
                if let Some(written) = input.written {
                    let _ = written.send(true);
                }
            }
        });
        send_prompt(&record, "one line")
            .await
            .expect("agent prompt");
        assert_eq!(
            input_rx.try_recv().expect("paste frame"),
            b"\x1b[200~one line\x1b[201~"
        );
        assert_eq!(input_rx.try_recv().expect("end paste burst"), b"\x1b[F");
        assert_eq!(input_rx.try_recv().expect("submit frame"), b"\r");
        switch_model(&record, "gpt-5.6-luna")
            .await
            .expect("native switch");
        assert_eq!(
            input_rx.try_recv().expect("model command"),
            b"/model gpt-5.6-luna"
        );
        assert_eq!(input_rx.try_recv().expect("model submit"), b"\r");
        let mut claude = record.clone();
        claude.agent = "claude-code".into();
        switch_model(&claude, "opus[1m]")
            .await
            .expect("native extended-context alias");
        assert_eq!(
            input_rx.try_recv().expect("alias command"),
            b"/model opus[1m]"
        );
        assert_eq!(input_rx.try_recv().expect("alias submit"), b"\r");
        for invalid_model in ["gpt-test\r/exit", "gpt-test --yolo", "", "--yolo"] {
            assert!(switch_model(&record, invalid_model).await.is_err());
            assert!(input_rx.try_recv().is_err());
        }
        let mut shell = record.clone();
        shell.agent = "terminal".into();
        send_prompt(&shell, "echo test")
            .await
            .expect("shell command");
        assert_eq!(input_rx.try_recv().expect("shell input"), b"echo test\r");
        let mut invalid = record.clone();
        invalid.token = "wrong".into();
        assert!(send_input(&invalid, b"forbidden").await.is_err());
        assert!(input_rx.try_recv().is_err());
        let denied = reqwest::Client::new()
            .post(format!("http://127.0.0.1:{port}/input"))
            .bearer_auth("input-test")
            .header("Origin", "https://untrusted.example")
            .body("forbidden")
            .send()
            .await
            .expect("response");
        assert_eq!(denied.status(), StatusCode::FORBIDDEN);
        assert!(input_rx.try_recv().is_err());
        server.abort();
    }

    #[test]
    fn terminal_resize_rejects_invalid_dimensions() {
        assert_eq!(
            super::terminal_dimensions(&serde_json::json!({"cols":80,"rows":24})),
            Some((80, 24))
        );
        for value in [
            serde_json::json!({"cols":0,"rows":24}),
            serde_json::json!({"cols":1000,"rows":24}),
            serde_json::json!({"cols":80,"rows":-1}),
        ] {
            assert_eq!(super::terminal_dimensions(&value), None);
        }
    }
    #[test]
    fn owner_rejects_non_loopback_origin_and_host() {
        let mut headers = HeaderMap::new();
        headers.insert("host", "evil.example".parse().expect("host"));
        assert!(!valid_loopback_headers(&headers));
        headers.insert("host", "127.0.0.1:1234".parse().expect("host"));
        headers.insert("origin", "https://evil.example".parse().expect("origin"));
        assert!(!valid_loopback_headers(&headers));
        headers.insert("origin", "http://localhost:1234".parse().expect("origin"));
        assert!(valid_loopback_headers(&headers));
    }

    #[test]
    fn session_record_rejects_path_separators() {
        let record = SessionRecord {
            session_id: "../escape".to_owned(),
            agent: "codex".to_owned(),
            repo_path: ".".to_owned(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port: 0,
            token: String::new(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        assert!(save_session_record(&record).is_err());
        for id in [
            "",
            "..",
            "../escape",
            "..\\escape",
            "C:\\escape",
            "/absolute",
        ] {
            assert!(!valid_session_id(id), "accepted {id:?}");
            assert!(load_session_record(id).is_err());
        }
        for id in ["codex-123", "claude-code-123", "test_session"] {
            assert!(valid_session_id(id), "rejected {id:?}");
        }
    }

    #[tokio::test]
    async fn stop_rejects_unreachable_host() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        drop(listener);
        let record = SessionRecord {
            session_id: "test".to_owned(),
            agent: "codex".to_owned(),
            repo_path: ".".to_owned(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port,
            token: "test".to_owned(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        assert!(send_stop(&record).await.is_err());
    }

    #[tokio::test]
    async fn stop_rejects_owner_error_response() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let app = Router::new().route("/stop", post(|| async { StatusCode::UNAUTHORIZED }));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("serve") });
        let record = SessionRecord {
            session_id: "test".to_owned(),
            agent: "codex".to_owned(),
            repo_path: ".".to_owned(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port,
            token: "wrong".to_owned(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        assert!(send_stop(&record).await.is_err());
        server.abort();
    }

    fn record(id: &str, host_pid: u32) -> SessionRecord {
        SessionRecord {
            session_id: id.into(),
            agent: "codex".into(),
            repo_path: String::new(),
            model: None,
            host_pid,
            child_pid: 0,
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        }
    }

    #[test]
    fn checked_listing_reports_unreadable_records_instead_of_a_short_list() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, body: String| std::fs::write(dir.path().join(name), body).unwrap();
        write(
            "alive.json",
            serde_json::to_string(&record("alive", std::process::id())).unwrap(),
        );
        write(
            "gone.json",
            serde_json::to_string(&record("gone", u32::MAX)).unwrap(),
        );
        let listed = try_list_in(dir.path()).unwrap();
        assert_eq!(listed.len(), 1, "dead hosts are skipped, not an error");
        assert_eq!(listed[0].session_id, "alive");
        assert!(
            dir.path().join("gone.json").is_file(),
            "the checked listing never deletes"
        );
        write("partial.json", "{\"session_id\":".into());
        assert!(
            try_list_in(dir.path()).is_err(),
            "a torn record means liveness is unknown"
        );
        assert!(try_list_in(&dir.path().join("missing")).is_err());
    }

    #[test]
    fn fresh_host_check_distinguishes_gone_from_unknown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("alive.json"),
            serde_json::to_string(&record("alive", std::process::id())).unwrap(),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("gone.json"),
            serde_json::to_string(&record("gone", u32::MAX)).unwrap(),
        )
        .unwrap();
        std::fs::write(dir.path().join("torn.json"), "{").unwrap();
        assert!(host_running_in(dir.path(), "alive").unwrap());
        assert!(!host_running_in(dir.path(), "gone").unwrap());
        assert!(!host_running_in(dir.path(), "absent").unwrap());
        assert!(host_running_in(dir.path(), "torn").is_err());
    }

    #[test]
    fn constructs_official_commands_without_permission_bypass() {
        let repo = tempfile::tempdir().unwrap();
        for (agent, executable) in [
            ("claude", "claude"),
            ("claude-code", "claude"),
            ("codex", "codex"),
            ("antigravity", "agy"),
        ] {
            let command = launch_command(agent, repo.path(), Some("example-model")).unwrap();
            assert_eq!(command.executable, executable);
            assert_eq!(command.arguments, ["--model", "example-model"]);
        }
    }

    #[test]
    fn unattended_runs_get_non_blocking_permission_arguments_per_agent() {
        // Checked against the CLIs' own help: claude 2.1.x `--permission-mode` choices include
        // dontAsk; codex 0.172 `--sandbox`/`--ask-for-approval`; agy 1.5 `--mode accept-edits`.
        let edits = |agent| unattended_args(agent, "edits");
        let commands = |agent| unattended_args(agent, "commands");
        // In a folder it does not know, Codex left to itself refuses instead of asking.
        assert_eq!(
            unattended_args("codex", "ask"),
            ["--ask-for-approval", "on-request"]
        );
        assert_eq!(
            edits("claude-code"),
            [
                "--permission-mode",
                "dontAsk",
                "--allowedTools",
                "Edit(./**)"
            ]
        );
        // Claude Code has a PowerShell tool of its own on Windows, next to Bash.
        assert_eq!(
            commands("claude")[3..],
            ["Edit(./**)", "Bash", "PowerShell"]
        );
        assert_eq!(
            edits("codex"),
            [
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "never"
            ]
        );
        assert!(commands("codex").contains(&"sandbox_workspace_write.network_access=true".into()));
        assert!(!commands("codex").iter().any(|arg| arg.contains("danger")));
        assert_eq!(edits("antigravity"), ["--mode", "accept-edits"]);
        assert_eq!(commands("agy"), AGY_SANDBOXED_COMMANDS);
        let read = |agent| unattended_args(agent, "read");
        assert_eq!(read("claude").last().unwrap(), "Read,Grep,Glob");
        assert_eq!(read("codex")[..2], ["--sandbox", "read-only"]);
        assert!(read("claude").contains(&"--tools".into()));
        assert!(read("antigravity")[1].contains(r#""deny":["command(*)","write_file(*)"]"#));
        assert!(unattended_args("claude", "anything").is_empty());
        assert!(unattended_args("opencode", "edits").is_empty());
        // Only a run that asks for it gets them; an ordinary chat launch is unchanged.
        let repo = tempfile::tempdir().unwrap();
        let base = launch_command("codex", repo.path(), None).unwrap();
        assert_eq!(with_unattended_access(base.clone(), "codex", None), base);
        assert_eq!(
            with_unattended_access(base, "codex", Some("edits")).arguments,
            edits("codex")
        );
    }

    #[test]
    fn project_trust_levels_map_to_each_agents_own_permission_arguments() {
        // Someone watches these chats, so nothing is refused silently (no `dontAsk`) and
        // Codex may still ask to go past its sandbox (`on-request`, never `never`).
        let edits = |agent| project_trust_args(agent, "edits");
        let full = |agent| project_trust_args(agent, "full");
        assert_eq!(
            edits("claude-code"),
            [
                "--allowedTools",
                "mcp__noyce__*",
                "--permission-mode",
                "acceptEdits"
            ]
        );
        assert_eq!(
            full("claude"),
            [
                "--allowedTools",
                "Bash",
                "PowerShell",
                "mcp__noyce__*",
                "--permission-mode",
                "acceptEdits"
            ]
        );
        assert_eq!(
            edits("codex"),
            [
                "--sandbox",
                "workspace-write",
                "--ask-for-approval",
                "on-request"
            ]
        );
        assert!(full("codex").contains(&"sandbox_workspace_write.network_access=true".into()));
        for agent in ["codex", "claude", "agy"] {
            for args in [edits(agent), full(agent)] {
                assert!(
                    !args
                        .iter()
                        .any(|arg| arg.contains("bypass") || arg == "dontAsk")
                );
                assert!(!args.iter().any(|arg| arg == "danger-full-access"));
            }
        }
        // Noyce's own tools are allowed, as for Claude Code, and nothing else is.
        assert_eq!(
            edits("antigravity"),
            [
                "--mode",
                "accept-edits",
                "--settings",
                r#"{"permissions":{"allow":["mcp(noyce/*)"]}}"#
            ]
        );
        assert_eq!(
            full("agy"),
            [
                "--mode",
                "accept-edits",
                "--sandbox",
                "--settings",
                r#"{"toolPermission":"proceed-in-sandbox","permissions":{"allow":["mcp(noyce/*)"]}}"#
            ]
        );
        // A run nobody watches keeps Antigravity's own question before a Noyce tool.
        assert_eq!(unattended_args("agy", "edits"), ["--mode", "accept-edits"]);
        assert_eq!(full("antigravity"), full("agy"));
        for agent in ["opencode", "generic-cli:aider", "terminal"] {
            assert!(edits(agent).is_empty() && full(agent).is_empty(), "{agent}");
        }
        assert!(project_trust_args("claude", "ask").is_empty());
        assert!(project_trust_args("claude", "commands").is_empty());

        // Trust adds to an attended launch; an unattended run keeps only its own arguments.
        let repo = tempfile::tempdir().unwrap();
        let base = launch_command("claude", repo.path(), Some("opus")).unwrap();
        assert_eq!(with_project_trust(base.clone(), "claude", None, None), base);
        let trusted = with_project_trust(base.clone(), "claude", None, Some("full"));
        assert_eq!(trusted.arguments[..2], ["--model", "opus"]);
        assert_eq!(trusted.arguments[2..], full("claude")[..]);
        assert_eq!(
            with_project_trust(base, "claude", Some("edits"), Some("full")).arguments,
            ["--model", "opus"]
        );
    }

    #[test]
    fn skip_all_trust_maps_to_explicit_yolo_flags_and_unattended_never_escalates() {
        for level in ["skip_all", "yolo"] {
            assert_eq!(
                project_trust_args("claude", level),
                ["--dangerously-skip-permissions"]
            );
            assert_eq!(
                project_trust_args("claude-code", level),
                ["--dangerously-skip-permissions"]
            );
            assert_eq!(
                project_trust_args("codex", level),
                ["--dangerously-bypass-approvals-and-sandbox"]
            );
            // agy 1.6 rejects `--yolo` ("flags provided but not defined").
            assert_eq!(
                project_trust_args("agy", level),
                ["--dangerously-skip-permissions"]
            );
            assert_eq!(
                project_trust_args("antigravity", level),
                ["--dangerously-skip-permissions"]
            );
            assert!(project_trust_args("opencode", level).is_empty());
            assert!(project_trust_args("generic-cli:aider", level).is_empty());
        }
        // Unattended/auto-resume runs must NEVER escalate to skip_all/yolo flags.
        for agent in ["claude", "codex", "agy", "antigravity"] {
            assert!(unattended_args(agent, "skip_all").is_empty());
            assert!(unattended_args(agent, "yolo").is_empty());
            for level in ["read", "edits", "commands", "full"] {
                for args in [
                    unattended_args(agent, level),
                    project_trust_args(agent, level),
                ] {
                    assert!(
                        args.iter()
                            .all(|arg| !arg.contains("dangerously") && arg != "--yolo"),
                        "{agent} {level}: {args:?}"
                    );
                }
            }
        }
        let repo = tempfile::tempdir().unwrap();
        let base = launch_command("claude", repo.path(), None).unwrap();
        let unattended = with_project_trust(base, "claude", Some("commands"), Some("skip_all"));
        assert!(
            !unattended
                .arguments
                .iter()
                .any(|a| a == "--dangerously-skip-permissions")
        );
    }

    /// Whether `arg` is, or carries, a flag or setting that skips an agent's permission
    /// prompts or sandbox.
    fn escalates(arg: &str) -> bool {
        let arg = arg.to_ascii_lowercase();
        [
            "dangerously",
            "yolo",
            "bypass",
            "danger-full-access",
            "always-proceed",
            "approve-all",
            "allow-all",
        ]
        .iter()
        .any(|flag| arg.contains(flag))
    }

    #[test]
    fn no_level_below_skip_all_escalates_for_any_agent_or_launch_path() {
        let agents = [
            "claude",
            "claude-code",
            "codex",
            "agy",
            "antigravity",
            "opencode",
            "generic-cli:aider",
            "terminal",
        ];
        let levels = ["ask", "edits", "full", "commands", "", "other"];
        let accesses = ["edits", "commands", "full", "skip_all", "yolo", ""];
        for agent in agents {
            let base = LaunchCommand {
                executable: agent.to_owned(),
                arguments: Vec::new(),
            };
            let mut launches = Vec::new();
            // Attended chats at every level below Skip all.
            for level in levels {
                launches.push(with_project_trust(base.clone(), agent, None, Some(level)));
            }
            // Unattended runs, whatever the project's level, Skip all included.
            for access in accesses {
                for level in levels.iter().chain(&["skip_all", "yolo"]) {
                    launches.push(with_unattended_access(
                        with_project_trust(base.clone(), agent, Some(access), Some(level)),
                        agent,
                        Some(access),
                    ));
                }
                assert!(unattended_args(agent, access).iter().all(|a| !escalates(a)));
            }
            // The same launches inside WSL.
            let wsl: Vec<_> = launches
                .iter()
                .map(|launch| wsl::wrap_resolved("Ubuntu", "/home/a/proj", launch, &[], None))
                .collect::<Result<_, _>>()
                .unwrap();
            for launch in launches.iter().chain(&wsl) {
                assert!(
                    !launch.arguments.iter().any(|arg| escalates(arg)),
                    "{agent}: {:?}",
                    launch.arguments
                );
            }
        }
        // The check itself catches every agent's bypass flag.
        for agent in ["claude", "codex", "agy"] {
            assert!(
                project_trust_args(agent, "skip_all")
                    .iter()
                    .any(|a| escalates(a))
            );
        }
    }

    #[test]
    fn project_trust_env_skips_when_already_set_or_unattended() {
        let repo = tempfile::tempdir().unwrap();
        // A caller's own choice, or an unattended run, is never second-guessed by the lookup.
        let env = |key: &str| vec![(key.to_owned(), "edits".to_owned())];
        for key in [UNATTENDED_ENV, PROJECT_TRUST_ENV] {
            assert_eq!(
                project_trust_env("h", "claude", repo.path(), &env(key)),
                None
            );
        }
    }

    #[test]
    fn the_access_of_the_chat_noyce_was_started_in_is_not_passed_on() {
        let trust = |env: &[&(String, String)]| {
            let cmd = host_command(Path::new("noyce"), &[], env);
            let given: std::collections::HashMap<_, _> = cmd.get_envs().collect();
            [UNATTENDED_ENV, PROJECT_TRUST_ENV]
                .map(|key| given[std::ffi::OsStr::new(key)].map(std::ffi::OsStr::to_owned))
        };
        assert_eq!(trust(&[]), [None, None], "taken out, not left as it is");
        let own = (PROJECT_TRUST_ENV.to_owned(), "edits".to_owned());
        assert_eq!(trust(&[&own]), [None, Some("edits".into())]);
    }

    #[test]
    fn rejects_unknown_agent_and_nonexistent_workspace() {
        let repo = tempfile::tempdir().unwrap();
        assert!(launch_command("unknown", repo.path(), None).is_err());
        assert!(launch_command("gemini", repo.path(), None).is_err());
        assert!(launch_command("gemini-cli", repo.path(), None).is_err());
        assert!(launch_command("claude", &repo.path().join("missing"), None).is_err());
    }

    #[test]
    fn rejects_model_values_that_could_become_options() {
        let repo = tempfile::tempdir().unwrap();
        for model in ["", "--dangerously-skip-permissions", "-yolo", "--verbose"] {
            assert!(launch_command("claude", repo.path(), Some(model)).is_err());
        }
    }

    #[test]
    fn scrollback_retains_most_recent_bytes_within_limit() {
        let mut buffer = Scrollback::new(5);
        buffer.append(b"abc");
        buffer.append(b"defg");
        assert_eq!(buffer.bytes(), b"cdefg");
        buffer.append(b"123456");
        assert_eq!(buffer.bytes(), b"23456");
    }

    #[tokio::test]
    async fn independent_session_host_serves_health_and_stops_cleanly() {
        // Starts a real host: run it in a child process with its own Noyce home, so the host
        // never shows up in, or leaves records in, the person's real Noyce.
        if std::env::var_os("NOYCE_ISOLATED_HOME_TEST").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "tests::independent_session_host_serves_health_and_stops_cleanly",
                    "--nocapture",
                ])
                .env("NOYCE_ISOLATED_HOME_TEST", "1")
                .env("NOYCE_HOME", home.path())
                .output()
                .expect("isolated test process");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let session_id = format!("test-session-{}", std::process::id());

        #[cfg(windows)]
        let override_cmd = Some(("cmd.exe", &["/c", "ping -n 30 127.0.0.1 >nul"][..]));
        #[cfg(not(windows))]
        let override_cmd = Some(("sh", &["-c", "sleep 30"][..]));

        let s_id = session_id.clone();
        let repo = dir.path().to_path_buf();
        let host_handle = tokio::spawn(async move {
            let _ = run_pty_host(&s_id, "claude", &repo, None, override_cmd).await;
        });

        // Wait for session record to be written
        let mut record = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Ok(r) = load_session_record(&session_id) {
                record = Some(r);
                break;
            }
        }
        let record = record.expect("session record should be created");
        assert_eq!(record.session_id, session_id);
        assert!(record.child_pid > 0);

        let health_url = format!("http://127.0.0.1:{}/health", record.port);
        let client = reqwest::Client::new();
        assert_eq!(
            client
                .get(&health_url)
                .send()
                .await
                .expect("health")
                .status(),
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            client
                .get(&health_url)
                .bearer_auth(&record.token)
                .send()
                .await
                .expect("health")
                .status(),
            StatusCode::OK
        );

        // Verify child process is alive (fail-open invariant)
        assert!(is_pid_alive(record.child_pid));

        // Call stop endpoint
        stop_session(&session_id).await.expect("stop session");

        // Wait for host task to finish
        let _ = host_handle.await;

        // Verify session record is cleaned up
        assert!(load_session_record(&session_id).is_err());
    }

    /// The viewer asks for 100 columns by 30 rows; the agent itself must then see 100 by 30.
    /// The host once resized the real PTY to 30 columns by 100 rows, so agents drew for a
    /// narrow, tall screen that the viewer showed as overlapping, unreadable text (2026-12-04).
    #[tokio::test]
    async fn the_agent_draws_for_the_size_the_viewer_asked_for() {
        if std::env::var_os("NOYCE_ISOLATED_HOME_TEST").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "tests::the_agent_draws_for_the_size_the_viewer_asked_for",
                    "--nocapture",
                ])
                .env("NOYCE_ISOLATED_HOME_TEST", "1")
                .env("NOYCE_HOME", home.path())
                .output()
                .expect("isolated test process");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                output.status.success() && stdout.contains("1 passed"),
                "{stdout}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let dir = tempfile::tempdir().expect("repo");
        let session_id = format!("size-session-{}", std::process::id());
        // Reports the terminal size the program itself sees, after the viewer had time to size it.
        #[cfg(windows)]
        let override_cmd = Some((
            "cmd.exe",
            &[
                "/c",
                "ping -n 4 127.0.0.1 >nul & mode con & ping -n 30 127.0.0.1 >nul",
            ][..],
        ));
        #[cfg(not(windows))]
        let override_cmd = Some((
            "sh",
            &["-c", "sleep 3; echo size $(stty size); sleep 30"][..],
        ));
        let (s_id, repo) = (session_id.clone(), dir.path().to_path_buf());
        let host = tokio::spawn(async move {
            let _ = run_pty_host(&s_id, "claude", &repo, None, override_cmd).await;
        });
        let mut record = None;
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if let Ok(found) = load_session_record(&session_id) {
                record = Some(found);
                break;
            }
        }
        let record = record.expect("session record");
        let sized = terminal_output(&record, None, Some(100), Some(30))
            .await
            .expect("resize");
        assert_eq!(
            (sized["cols"].as_u64(), sized["rows"].as_u64()),
            (Some(100), Some(30))
        );
        let mut screen = String::new();
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let output = terminal_output(&record, None, None, None)
                .await
                .expect("screen");
            screen = output["screen"].as_str().unwrap_or_default().to_lowercase();
            if screen.contains("columns") || screen.contains("size ") {
                break;
            }
        }
        stop_session(&session_id).await.expect("stop");
        let _ = host.await;
        let words: Vec<&str> = screen.split_whitespace().collect();
        #[cfg(windows)]
        {
            let after = |label: &str| {
                words
                    .iter()
                    .position(|w| *w == label)
                    .and_then(|at| words.get(at + 1).copied())
            };
            assert_eq!(
                (after("columns:"), after("lines:")),
                (Some("100"), Some("30")),
                "{screen}"
            );
        }
        #[cfg(not(windows))]
        {
            let at = words.iter().position(|w| *w == "size").expect("size line");
            assert_eq!(&words[at + 1..at + 3], ["30", "100"], "{screen}");
        }
    }

    #[test]
    fn codex_is_not_ready_while_its_header_still_says_loading() {
        let starting = b"\x1b[2J\x1b[1;1H  >_ OpenAI Codex (v0.172.0)\r\n     loading\r\n\x1b[20;1H Ask Codex to do anything\r\n\r\n  ? for shortcuts      D:\\repo";
        assert!(!codex_prompt_ready(starting));
        let ready = b"\x1b[2J\x1b[1;1H  >_ OpenAI Codex (v0.172.0)\r\n     model: gpt low\r\n\x1b[20;1H Ask Codex to do anything\r\n\r\n  ? for shortcuts      D:\\repo";
        assert!(codex_prompt_ready(ready));
    }

    #[test]
    fn vt100_screen_overwrites_stale_footer_in_place_without_clear() {
        let mut frame = b"\x1b[1;1H> \r\n\x1b[2;1H? for shortcuts".to_vec();
        assert!(codex_prompt_ready(&frame));
        // Overwrite row 2 in place without \x1b[2J
        frame.extend_from_slice(b"\x1b[2;1H\x1b[2Kloading");
        assert!(!codex_prompt_ready(&frame));
    }

    #[test]
    fn unseen_terminal_wraps_at_the_native_pty_width() {
        let mut screen = Scrollback::new(SCROLLBACK_BYTES);
        screen.append(b"\x1b[1;79HABCD");
        let rows = screen.screen_rows();
        assert_eq!(rows[0].trim(), "AB");
        assert_eq!(
            rows[1].trim(),
            "CD",
            "the initial native PTY is 80 columns, before any viewer resizes it"
        );
    }

    #[test]
    fn resized_scrollback_preserves_claude_composer_below_row_24() {
        let mut sb = Scrollback::new(SCROLLBACK_BYTES);
        sb.resize(36, 120);
        let frame = concat!(
            "\x1b[32;1H────────────────────",
            "\x1b[33;1H> ",
            "\x1b[34;1H────────────────────",
            "\x1b[36;1Hauto mode on (shift+tab to cycle)"
        );
        sb.append(frame.as_bytes());
        assert!(startup_needs_setup("claude", &sb.bytes()));
        assert!(!startup_needs_setup_from_rows(
            "claude",
            &sb.screen_rows(),
            sb.len()
        ));
    }

    #[test]
    fn enter_follow_up_matches_a_prompt_that_starts_with_the_multi_line_tools_note() {
        let note =
            crate::agent_tools::first_prompt_note("antigravity", Some("noyce")).expect("note");
        let prompt = format!("{note}\n\nfix the build");
        assert!(prompt.lines().count() > 3);
        // The composer shows the pasted note from its first line, wrapped across rows.
        let mut rows = vec!["Antigravity".to_owned(), String::new()];
        let first: Vec<&str> = note.lines().take(2).collect();
        rows.push(format!("> {}", first[0]));
        rows.push(format!("  {}", first[1]));
        assert!(composer_has_unsubmitted_prompt_from_rows(
            "antigravity",
            &rows,
            0,
            &prompt
        ));
        // The note alone does not match an empty composer.
        let empty = vec!["Antigravity".to_owned(), "> ".to_owned()];
        assert!(!composer_has_unsubmitted_prompt_from_rows(
            "antigravity",
            &empty,
            0,
            &prompt
        ));
    }

    #[test]
    fn composer_has_unsubmitted_prompt_requires_prompt_in_composer_without_dialog() {
        let mut ready_with_prompt = CLAUDE_READY.to_vec();
        ready_with_prompt.extend_from_slice(b" fix the build");
        assert!(composer_has_unsubmitted_prompt(
            "claude-code",
            &ready_with_prompt,
            "fix the build"
        ));
        assert!(!composer_has_unsubmitted_prompt(
            "claude-code",
            CLAUDE_READY,
            "fix the build"
        ));
        let mut folded = CLAUDE_READY.to_vec();
        folded.extend_from_slice(b" [Pasted text #1 +10 lines]");
        assert!(composer_has_unsubmitted_prompt(
            "claude-code",
            &folded,
            "fix the build\nand run the tests"
        ));
        assert!(!composer_has_unsubmitted_prompt(
            "claude-code",
            &folded,
            "fix the build"
        ));
        // A browser note quotes a CSS selector (`header > a`): its own `>` must not hide the fold.
        assert!(composer_has_unsubmitted_prompt(
            "claude-code",
            &folded,
            "A note from the browser preview\nElement: `header.pm-header > a.pm-brand`"
        ));
        let mut dialog_with_prompt = CLAUDE_TRUST.to_vec();
        dialog_with_prompt.extend_from_slice(b"\r\n> fix the build");
        assert!(!composer_has_unsubmitted_prompt(
            "claude-code",
            &dialog_with_prompt,
            "fix the build"
        ));
    }

    #[test]
    fn the_last_error_an_agent_printed_is_kept() {
        let rows = [
            "Unsent draft:".to_owned(),
            "Create a file named quit-codex-03Error: account/read failed: workspace routing discovery failed (code -32603)".to_owned(),
            String::new(),
        ];
        assert_eq!(
            last_error_line(&rows).as_deref(),
            Some("Error: account/read failed: workspace routing discovery failed (code -32603)")
        );
        assert_eq!(last_error_line(&["? for shortcuts".to_owned()]), None);
        let dir = tempfile::tempdir().expect("dir");
        write_last_words(dir.path(), "run-a", Some("Error: x"));
        assert!(dir.path().join("run-a.lastwords").exists());
        write_last_words(dir.path(), "run-a", None);
        assert!(!dir.path().join("run-a.lastwords").exists());
    }

    #[test]
    fn a_prompt_lost_during_start_up_is_seen_only_when_absent() {
        let ready = |extra: &str| {
            vec![
                "  Antigravity CLI 1.5.24".to_owned(),
                format!("> {extra}"),
                "? for shortcuts      accept-edits".to_owned(),
            ]
        };
        let prompt = "Write a 300 word summary of this project";
        assert!(prompt_never_arrived(
            "antigravity",
            &ready(""),
            4000,
            prompt
        ));
        assert!(!prompt_never_arrived(
            "antigravity",
            &ready("Write a 300 word sum"),
            4000,
            prompt
        ));
        let mut wrapped = ready("");
        wrapped.insert(1, "> Write a 300 wo".to_owned());
        wrapped.insert(2, "rd summary of this project".to_owned());
        assert!(!prompt_never_arrived("antigravity", &wrapped, 4000, prompt));
        assert!(!prompt_never_arrived(
            "antigravity",
            &["Antigravity CLI 1.5.24".to_owned()],
            4000,
            prompt
        ));
    }

    /// Claude Code 2.1.358 after a turn, with its suggestion in the box (recorded from this host).
    const CLAUDE_SUGGESTS: &[u8] =
        include_bytes!("../../../fixtures/claude-code/v2.1.358/suggested-message.pty");
    const SUGGESTED: &str = "Now the third one, add cherries at the end.";

    #[tokio::test]
    async fn a_suggested_message_is_offered_only_while_the_agents_box_shows_it() {
        let (input_tx, _input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let state = Arc::new(HostState {
            protocol: false,
            agent: "claude".into(),
            token: "suggest-test".into(),
            session_id: "suggest-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(Scrollback::new(SCROLLBACK_BYTES))),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        let hear = |headers: &HeaderMap, text: &str| {
            host_suggestion_handler(
                headers.clone(),
                State(Arc::clone(&state)),
                Json(SuggestionRequest {
                    text: text.to_owned(),
                }),
            )
        };
        assert_eq!(hear(&headers, "x").await, StatusCode::UNAUTHORIZED);
        headers.insert(
            "authorization",
            "Bearer suggest-test".parse().expect("token"),
        );
        let offered = |bytes: &'static [u8]| {
            let (state, headers) = (Arc::clone(&state), headers.clone());
            async move {
                state.scrollback.lock().expect("lock").append(bytes);
                let reply = host_health_handler(headers, State(state)).await;
                let body = axum::body::to_bytes(reply.into_response().into_body(), 65536)
                    .await
                    .expect("body");
                let health: serde_json::Value = serde_json::from_slice(&body).expect("json");
                health["suggestion"].as_str().map(str::to_owned)
            }
        };
        // The screen alone is never taken for a suggestion: the agent has to say so.
        assert_eq!(offered(CLAUDE_SUGGESTS).await, None);
        assert_eq!(hear(&headers, SUGGESTED).await, StatusCode::OK);
        assert_eq!(offered(b"").await.as_deref(), Some(SUGGESTED));
        // Taken over in the terminal, the cursor is behind the words: they are the person's now.
        assert_eq!(offered(b"\x1b[21;46H").await, None);
        assert_eq!(offered(b"\x1b[21;3H").await.as_deref(), Some(SUGGESTED));
        // Another helper's answer (`/btw`) is not in the box.
        assert_eq!(hear(&headers, "four").await, StatusCode::OK);
        assert_eq!(offered(b"").await, None);
        assert_eq!(hear(&headers, SUGGESTED).await, StatusCode::OK);
        // A turn runs again, or a prompt waits in the agent's own queue.
        assert_eq!(offered(b"\x1b[24;1Hesc to interrupt\x1b[21;3H").await, None);
        assert_eq!(
            offered(b"\x1b[24;1H\x1b[KPress up to edit queued messages\x1b[21;3H").await,
            None
        );
        assert_eq!(
            offered(b"\x1b[24;1H\x1b[K\x1b[21;3H").await.as_deref(),
            Some(SUGGESTED)
        );
        // Typing in the terminal replaces it.
        assert_eq!(offered(b"\x1b[Khello\x1b[21;8H").await, None);
    }

    #[tokio::test]
    async fn retry_enter_handler_rejects_unless_composer_holds_prompt() {
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let (output_tx, _) = broadcast::channel(8);
        let mut scrollback = Scrollback::new(SCROLLBACK_BYTES);
        // The fixture was drawn for a wide terminal; a host's screen always has its PTY's size.
        scrollback.resize(24, 160);
        scrollback.append(CLAUDE_READY);
        let state = Arc::new(HostState {
            protocol: false,
            agent: "claude-code".into(),
            token: "retry-test".into(),
            session_id: "retry-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(scrollback)),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let mut headers = HeaderMap::new();
        headers.insert("host", "127.0.0.1:41738".parse().expect("host"));
        headers.insert("authorization", "Bearer retry-test".parse().expect("token"));

        assert_eq!(
            host_retry_enter_handler(
                headers.clone(),
                State(Arc::clone(&state)),
                Json(RetryEnterRequest {
                    prompt: "fix the build".into(),
                    resend: false,
                })
            )
            .await,
            StatusCode::CONFLICT
        );
        assert!(input_rx.try_recv().is_err());

        state
            .scrollback
            .lock()
            .expect("lock")
            .append(b" fix the build");
        let call = tokio::spawn({
            let state = Arc::clone(&state);
            let headers = headers.clone();
            async move {
                host_retry_enter_handler(
                    headers,
                    State(state),
                    Json(RetryEnterRequest {
                        prompt: "fix the build".into(),
                        resend: false,
                    }),
                )
                .await
            }
        });
        // A composer that does not show the prompt must fail the test, not hang it.
        let sent =
            tokio::task::spawn_blocking(move || input_rx.recv_timeout(Duration::from_secs(10)))
                .await
                .expect("join")
                .expect("Enter was not sent: the composer did not show the prompt");
        assert_eq!(sent.bytes, b"\r");
        if let Some(ack) = sent.written {
            let _ = ack.send(true);
        }
        assert_eq!(call.await.expect("handler"), StatusCode::OK);
    }

    #[test]
    fn claude_switch_model_confirmation_dialog_is_detected_and_blocks_until_confirmed() {
        let mut sb = Scrollback::new(SCROLLBACK_BYTES);
        sb.resize(30, 120);
        // Live ConPTY screen captured from Claude Code v2.1.325 after `/model haiku` on a cached session.
        let modal_frame = concat!(
            "\x1b[12;1H> /model haiku",
            "\x1b[14;1H────────────────────────────────────────────────────────────────────────────────",
            "\x1b[15;3HSwitch model?",
            "\x1b[16;3HYour next response will be slower and use more tokens",
            "\x1b[17;3HThis conversation is cached for the current model. Switching to Haiku 5.5 means the full history gets re-read.",
            "\x1b[20;3H> 1. Yes, switch to Haiku 5.5",
            "\x1b[21;5H2. No, go back"
        );
        sb.append(modal_frame.as_bytes());
        let rows = sb.screen_rows();
        assert!(claude_model_switch_needs_confirm(&rows));
        assert!(startup_needs_setup_from_rows("claude", &rows, sb.len()));

        // Once confirmed, Claude clears the modal and redraws the composer + footer.
        sb.append(
            concat!(
                "\x1b[2J\x1b[1;1HSet model to Haiku 5.5",
                "\x1b[27;1H────────────────────",
                "\x1b[28;1H> ",
                "\x1b[29;1H────────────────────",
                "\x1b[30;1H? for shortcuts"
            )
            .as_bytes(),
        );
        let ready_rows = sb.screen_rows();
        assert!(!claude_model_switch_needs_confirm(&ready_rows));
        assert!(!startup_needs_setup_from_rows(
            "claude",
            &ready_rows,
            sb.len()
        ));
    }

    #[test]
    fn printed_limit_words_are_not_a_limit_but_a_limit_screen_is() {
        for agent in ["claude", "codex"] {
            // The words in a command or reply while the agent works: not a limit.
            let mut sb = Scrollback::new(SCROLLBACK_BYTES);
            sb.append(
                "\x1b[2J\x1b[1;1H\x1b[38;5;216mRunning grep -rn \"resource_exhausted\" crates\x1b[m\x1b[3;1H* Working (12s \u{2022} esc to interrupt)"
                    .as_bytes(),
            );
            assert!(
                sb.limit_message.is_some(),
                "{agent}: the raw scan still notices"
            );
            assert_eq!(
                live_limit_message(agent, &sb.screen_rows(), true),
                None,
                "{agent}"
            );
        }
        // Idle again with a reply drawn after the words: not a limit either.
        let mut sb = Scrollback::new(SCROLLBACK_BYTES);
        sb.append(
            b"\x1b[2J\x1b[1;1Hfound rate limit exceeded in docs\x1b[2;1HNothing else uses it.\x1b[3;1H> \x1b[4;1H? for shortcuts",
        );
        assert_eq!(live_limit_message("claude", &sb.screen_rows(), true), None);
        // A real limit screen: reported, as plain screen text.
        let mut sb = Scrollback::new(SCROLLBACK_BYTES);
        sb.append(
            "\x1b[2J\x1b[1;1H? for shortcuts\x1b[10;1H\x1b[1mYou've hit your limit \u{b7} resets 11pm\x1b[m"
                .as_bytes(),
        );
        let message = live_limit_message("claude", &sb.screen_rows(), true).expect("limit");
        assert_eq!(
            message,
            "Limit reached. You've hit your limit \u{b7} resets 11pm"
        );
        assert_eq!(live_limit_message("claude", &sb.screen_rows(), false), None);
    }

    /// Issue: Antigravity says "You are currently not signed in" for a moment while it signs in.
    /// The chat counted as signed out from then on, and its job was stopped.
    #[test]
    fn a_passing_sign_in_line_is_not_a_refusal_but_the_login_menu_is() {
        let refused = |sb: &Scrollback| refused(sb, "agy", false);
        let screen = |bytes: &[u8]| {
            let mut sb = Scrollback::new(SCROLLBACK_BYTES);
            sb.resize(40, 120);
            sb.append(bytes);
            sb
        };
        let start = include_bytes!("../../../fixtures/antigravity/cli-1.6.4/start-signed-in.pty")
            .as_slice();
        let greeting = b"not signed in.";
        let at = start
            .windows(greeting.len())
            .position(|it| it == greeting)
            .expect("greeting")
            + greeting.len();
        let signing = b"Signing in...";
        let shown = start
            .windows(signing.len())
            .position(|it| it == signing)
            .expect("signing in")
            + signing.len();
        let mut sb = screen(&start[..at]);
        assert!(!refused(&sb), "only the greeting is drawn yet");
        sb.append(&start[at..shown]);
        assert!(!refused(&sb), "it is signing in");
        sb.append(&start[shown..]);
        assert!(!refused(&sb), "signed in");

        let menu = include_bytes!("../../../fixtures/antigravity/cli-1.6.4/start-signed-out.pty")
            .as_slice();
        let sb = screen(menu);
        assert!(refused(&sb), "it waits for a sign-in");
        assert_eq!(
            blocker("agy", menu),
            Some(SetupBlocker::Setup),
            "a message must not choose a sign-in method"
        );
    }

    #[test]
    fn printed_sign_in_words_are_not_a_refusal_but_an_error_at_the_end_is() {
        let shown = |agent: &str, text: &str| {
            let mut sb = Scrollback::new(SCROLLBACK_BYTES);
            sb.resize(40, 100);
            sb.append(text.replace('\n', "\r\n").as_bytes());
            refused(&sb, agent, false)
        };
        let line = "\u{2500}".repeat(60);
        let claude = |above: &str| {
            format!("\u{276f} hi\n\n{above}\n\n{line}\n\u{276f} \n{line}\n  ? for shortcuts")
        };
        // As Claude Code 2.1.358 and Codex 0.179 draw a refused key.
        for error in [
            "\u{2237} Please run /login \u{b7} API Error: 401 Invalid bearer token",
            "\u{25cf} API Error: 401 {\"type\":\"error\",\"error\":{\"type\":\n  \"authentication_error\"}}",
            "\u{25cf} Bash(ls)\n  \u{23bf}  Not logged in \u{b7} Please run /login",
            "\u{25cf} Please run /login \u{b7} API Error: 401\n\n\u{273b} Worked for 2m 10s",
        ] {
            assert!(shown("claude", &claude(error)), "{error}");
        }
        let codex = |above: &str| {
            format!(
                "\u{203a} hi\n\n{above}\n\n{line}\n\u{203a} Ask anything\n{line}\n  ? for shortcuts"
            )
        };
        assert!(shown(
            "codex",
            &codex(
                "\u{25a0} unexpected status 401 Unauthorized: Incorrect API key provided. You can find your API\nkey at https://platform.openai.com/account/api-keys., auth error: 401"
            )
        ));
        // Codex tries again by itself.
        assert!(!shown(
            "codex",
            &codex(
                "\u{25e6} Reconnecting... 2/5 (3s \u{2022} esc to interrupt)\n  \u{2514} Unexpected status 401 Unauthorized: Incorrect API key provided"
            )
        ));
        // The same words in a command, its output or an answer.
        for text in [
            "\u{25cf} The page says \"not logged in\" when the cookie is gone.",
            "\u{25cf} The server answered 401 Unauthorized, so I fixed the header.",
            "\u{25cf} Bash(curl localhost)\n  \u{23bf}  401 Unauthorized\n\n\u{25cf} It needs a key.",
        ] {
            assert!(!shown("claude", &claude(text)), "{text}");
            assert!(!shown("codex", &codex(text)), "{text}");
        }
    }

    #[test]
    fn limit_screen_blocks_pasted_prompts_until_ready_returns() {
        let mut sb = Scrollback::new(SCROLLBACK_BYTES);
        sb.append(
            concat!(
                "\x1b[2J\x1b[1;1H? for shortcuts",
                "\x1b[10;1HYou've hit your limit \u{b7} resets 11pm",
                "\x1b[12;1H1. Stop and wait for limit to reset",
                "\x1b[13;1H2. Switch to extra usage"
            )
            .as_bytes(),
        );
        let rows = sb.screen_rows();
        assert!(sb.limit_message.is_some());
        assert!(sb.limit_message.is_some() && limit_blocks_prompt("claude", &rows));
        assert!(live_limit_message("claude", &rows, true).is_some());

        sb.append(b"\x1b[2J\x1b[1;1H> \x1b[2;1H? for shortcuts");
        let ready_rows = sb.screen_rows();
        assert!(!limit_blocks_prompt("claude", &ready_rows));
        assert_eq!(live_limit_message("claude", &ready_rows, true), None);
    }
}

#[cfg(test)]
mod attachment_access_tests {
    use super::*;

    #[test]
    fn claude_gets_only_the_chat_attachment_folder() {
        let repo = tempfile::tempdir().unwrap();
        let dir = repo.path().join("attachments").join("host-1");
        let expected = vec!["--add-dir".to_owned(), dir.display().to_string()];
        // `agy --help` (checked 2026-12-03) lists `--add-dir  Add a directory to the workspace`.
        for agent in ["claude", "claude-code", "agy", "antigravity"] {
            assert_eq!(attachment_access_args(agent, repo.path(), &dir), expected);
        }
        // Codex reads outside the workspace without a prompt; its --add-dir grants writes.
        for agent in ["codex", "opencode", "terminal"] {
            assert!(attachment_access_args(agent, repo.path(), &dir).is_empty());
        }
    }

    #[test]
    fn a_host_grants_the_folder_of_the_chat_it_was_launched_for() {
        let sessions = tempfile::tempdir().unwrap();
        assert_eq!(
            attachment_folder_key_in(sessions.path(), "host-b"),
            "host-b"
        );
        set_attachment_folder_key_in(sessions.path(), "host-b", "claude-code:root-1");
        assert_eq!(
            attachment_folder_key_in(sessions.path(), "host-b"),
            "claude-code:root-1"
        );
        remove_session_files(&sessions.path().join("host-b.json"));
        assert_eq!(
            attachment_folder_key_in(sessions.path(), "host-b"),
            "host-b"
        );
    }

    #[test]
    fn removing_a_session_removes_its_agent_tools_config() {
        let home = tempfile::tempdir().unwrap();
        let record = home.path().join("sessions").join("host-c.json");
        let config = agent_tools::config_path(home.path(), "host-c");
        let other = agent_tools::config_path(home.path(), "host-d");
        fs::create_dir_all(record.parent().unwrap()).unwrap();
        fs::create_dir_all(config.parent().unwrap()).unwrap();
        for file in [&record, &config, &other] {
            fs::write(file, "{}").unwrap();
        }
        // The folder an Antigravity launch got its tools from.
        let folder = agent_tools::agy_folder(home.path(), "host-c");
        fs::create_dir_all(folder.join(".agents")).unwrap();
        fs::write(folder.join(".agents").join("mcp_config.json"), "{}").unwrap();
        remove_session_files(&record);
        assert!(!record.exists() && !config.exists() && !folder.exists());
        assert!(other.exists());
    }

    #[test]
    fn wsl_agents_see_the_windows_folder_through_mnt() {
        let repo = Path::new(r"\\wsl.localhost\Ubuntu\home\me\proj");
        let dir = Path::new(r"C:\Users\me\.noyce\attachments\host-1");
        assert_eq!(
            attachment_access_args("claude", repo, dir),
            ["--add-dir", "/mnt/c/Users/me/.noyce/attachments/host-1"]
        );
        assert!(attachment_access_args("claude", repo, Path::new("/srv/x")).is_empty());
    }
}

#[cfg(test)]
mod launch_effort_tests {
    use super::*;

    #[test]
    fn codex_effort_uses_a_bounded_native_argument() {
        let repo = tempfile::tempdir().unwrap();
        let launch =
            launch_with_effort("codex", repo.path(), Some("gpt-6.2-sol"), None, Some("low"))
                .unwrap();
        assert_eq!(
            launch.arguments,
            [
                "--model",
                "gpt-6.2-sol",
                "-c",
                "check_for_update_on_startup=false",
                "-c",
                "model_reasoning_effort=\"low\""
            ]
        );
        for bad in ["other", "low\"\nsandbox_mode=\"danger-full-access"] {
            assert!(launch_with_effort("codex", repo.path(), None, None, Some(bad)).is_err());
        }
        assert!(launch_with_effort("antigravity", repo.path(), None, None, Some("low")).is_err());
    }

    #[tokio::test]
    async fn duplicate_terminal_input_request_id_is_deduplicated() {
        let (output_tx, _) = broadcast::channel(8);
        let (input_tx, input_rx) = std::sync::mpsc::channel();
        let state = Arc::new(HostState {
            agent: "terminal".into(),
            token: "tok".into(),
            session_id: "dedup-test".into(),
            child_pid: 0,
            scrollback: Arc::new(Mutex::new(Scrollback::new(64))),
            output_tx,
            input_tx,
            stopping: Arc::new(AtomicBool::new(false)),
            resize: Arc::new(|_, _| {}),
            protocol: false,
            turn: None,
            recent_input_ids: Arc::new(Mutex::new(std::collections::VecDeque::new())),
            last_ctrl_c: Arc::new(Mutex::new(None)),
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("addr").port();
        let app = Router::new()
            .route("/input", post(host_input_handler))
            .with_state(state);
        let server = tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
        let record = SessionRecord {
            session_id: "dedup-test".into(),
            agent: "terminal".into(),
            repo_path: ".".into(),
            model: None,
            host_pid: 0,
            child_pid: 0,
            port,
            token: "tok".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let r1 = record.clone();
        let first =
            tokio::spawn(async move { send_input_with_id(&r1, b"ls\n", Some("req-1")).await });
        let (msg, rx) = tokio::task::spawn_blocking(move || {
            let m = input_rx
                .recv_timeout(Duration::from_secs(5))
                .expect("first");
            (m, input_rx)
        })
        .await
        .expect("recv");
        assert_eq!(msg.bytes, b"ls\n");
        let _ = msg.written.expect("ack").send(true);
        first.await.expect("join").expect("ok");

        // Second send with same request_id succeeds without queuing duplicate bytes.
        send_input_with_id(&record, b"ls\n", Some("req-1"))
            .await
            .expect("dedup ok");
        assert!(rx.try_recv().is_err());
        server.abort();
    }

    #[test]
    fn ws_query_initial_flag_defaults_true_and_parses_false() {
        let default_q: WsQuery = serde_json::from_str("{}").expect("empty");
        assert!(should_send_initial(&default_q));
        let false_q: WsQuery = serde_json::from_str(r#"{"initial":false}"#).expect("false");
        assert!(!should_send_initial(&false_q));
    }
}

/// Capability summary for an installed generic argv-based CLI tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenericCliSpec {
    /// Stable tool identifier.
    pub id: String,
    /// Human-readable display name.
    pub name: String,
    /// Executable name resolved on `PATH`.
    pub binary: String,
    /// Whether the binary is currently installed on `PATH`.
    pub installed: bool,
    /// Generic CLIs always support raw PTY terminal streaming.
    pub raw_terminal: bool,
    /// Generic CLIs do not invent structured token/quota usage.
    pub structured_usage: bool,
    /// Generic CLIs do not advertise native structured resume unless backed by an adapter.
    pub resume: bool,
}

/// On PATH, or (for an agent CLI such as OpenCode) in a folder its installer uses.
fn binary_on_path(binary: &str) -> bool {
    noyce_platform::executables::executable_available(binary)
}

/// Validates a generic CLI binary and argv list, rejecting shell metacharacters, path traversal,
/// permission-escalation flags, and missing binaries.
///
/// # Errors
/// Returns [`Error`] if the binary or arguments are unsafe or the binary is not on `PATH`.
pub fn validate_generic_argv(program: &str, args: &[&str]) -> Result<Vec<String>, Error> {
    let validated = check_generic_argv(program, args)?;
    if !binary_on_path(&validated[0]) {
        return Err(Error::NotInstalled(not_installed_here(&validated[0])));
    }
    Ok(validated)
}

/// [`validate_generic_argv`] without looking for the program on this computer.
fn check_generic_argv(program: &str, args: &[&str]) -> Result<Vec<String>, Error> {
    let bin = program.trim();
    if !noyce_core::agent_cli::valid_terminal_program(bin) {
        return Err(Error::UnsafeFlag(format!(
            "Unsafe CLI executable name: {program}"
        )));
    }
    let mut validated = Vec::with_capacity(args.len() + 1);
    validated.push(bin.to_owned());
    for arg in args {
        if arg.contains(['|', '&', ';', '$', '`', '\n', '\r', '\0']) {
            return Err(Error::UnsafeFlag(format!(
                "Shell metacharacters are not allowed in generic CLI arguments: {arg}"
            )));
        }
        let lower = arg.to_ascii_lowercase();
        if matches!(
            lower.split('=').next().unwrap_or_default(),
            "--dangerously-skip-permissions"
                | "--dangerously-bypass-approvals-and-sandbox"
                | "--yolo"
                | "--allow-all"
                | "--approve-all"
        ) {
            return Err(Error::UnsafeFlag(format!(
                "Permission escalation flag is not allowed: {arg}"
            )));
        }
        validated.push((*arg).to_owned());
    }
    Ok(validated)
}

/// Discovers installed generic CLI tools and their honest PTY-only capabilities.
#[must_use]
pub fn discover_generic_clis() -> Vec<GenericCliSpec> {
    generic_clis_with(binary_on_path)
}

/// The same presets, installed as a WSL distro's scan found them.
#[must_use]
pub fn discover_generic_clis_in(scan: &noyce_core::agent_cli::CliScan) -> Vec<GenericCliSpec> {
    generic_clis_with(|binary| scan.get(binary).is_some())
}

fn generic_clis_with(installed: impl Fn(&str) -> bool) -> Vec<GenericCliSpec> {
    let acp = noyce_core::acp::KNOWN;
    std::iter::once(("opencode", "OpenCode"))
        .chain(noyce_core::agent_cli::TERMINAL_AGENTS)
        .chain(acp.iter().map(|agent| (agent.program, agent.name)))
        .map(|(binary, name)| GenericCliSpec {
            id: binary.to_owned(),
            name: name.to_owned(),
            binary: binary.to_owned(),
            installed: installed(binary),
            raw_terminal: noyce_core::acp::known(binary).is_none(),
            structured_usage: false,
            resume: false,
        })
        .collect()
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    /// A launch that never started leaves none of its files behind: not the Noyce tools config,
    /// hook settings or MCP record written beside the sessions folder for it.
    #[test]
    fn a_failed_launch_removes_its_tool_files() {
        let home = tempfile::tempdir().expect("home");
        let sessions = home.path().join("sessions");
        let id = "startup-test-tool-files";
        let files = [
            agent_tools::config_path(home.path(), id),
            agent_tools::hook_settings_path(home.path(), id),
            mcp_servers::record_path(home.path(), id),
            sessions.join(format!("{id}.trust")),
        ];
        for file in &files {
            fs::create_dir_all(file.parent().expect("parent")).expect("dir");
            fs::write(file, "{}").expect("file");
        }
        discard_failed_launch(&sessions, id);
        for file in &files {
            assert!(!file.exists(), "{}", file.display());
        }
    }

    /// A launch that fails before its host starts (here the agent is not installed) removes the
    /// trust note written for it, by the daemon or by the trust lookup (#750).
    #[tokio::test]
    async fn a_launch_that_fails_early_removes_its_trust_note() {
        let repo = tempfile::tempdir().expect("repo");
        let id = "startup-test-trust-note";
        let note = sessions_dir().join(format!("{id}.trust"));
        fs::create_dir_all(sessions_dir()).expect("sessions");
        fs::write(&note, "edits").expect("note");
        let launched = launch_session_with_env(id, "claude", repo.path(), None, None, &[]).await;
        assert!(launched.is_err());
        assert!(!note.exists());
    }

    /// A session host that exits while starting reports the error it printed at once, not after
    /// the 10 second deadline, and leaves nothing behind. The stand-in host writes what the real
    /// one prints when it cannot start the agent.
    #[tokio::test]
    async fn a_host_that_exits_early_reports_its_own_error() {
        let sessions = tempfile::tempdir().expect("sessions");
        let id = "startup-test-early-exit";
        let file = |ext: &str| sessions.path().join(format!("{id}.{ext}"));
        fs::write(file("trust"), "workspace-write").expect("trust");
        fs::write(file("pty.log"), "").expect("pty log");
        let line = "Error: Session host failed: process error: codex could not be started: No such file or directory";
        #[cfg(unix)]
        let mut host = {
            let mut host = std::process::Command::new("sh");
            host.args([
                "-c",
                &format!("echo starting >&2; echo '{line}' >&2; exit 1"),
            ]);
            host
        };
        #[cfg(windows)]
        let mut host = {
            let mut host = std::process::Command::new("cmd");
            host.args([
                "/C",
                &format!("echo starting 1>&2 & echo {line} 1>&2 & exit /b 1"),
            ]);
            host
        };
        let child = host
            .stdin(std::process::Stdio::null())
            .stderr(fs::File::create(file("start.log")).expect("log"))
            .spawn()
            .expect("host");
        let started = Instant::now();
        let result = wait_for_host(child, id, sessions.path()).await;
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
        assert!(
            matches!(&result, Err(Error::Process(message))
                if message == "codex could not be started: No such file or directory"),
            "{result:?}"
        );
        for ext in ["start.log", "trust", "pty.log"] {
            assert!(!file(ext).exists(), "{ext} left behind");
        }
    }

    /// A host that panicked while starting reports the panic, not Rust's closing note about
    /// backtraces.
    #[test]
    fn a_host_that_panicked_reports_the_panic() {
        let log = "starting\nthread 'main' panicked at crates/pty/src/lib.rs:1:1:\nthe agent could not be started\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n";
        assert_eq!(
            startup_error(log).as_deref(),
            Some("the agent could not be started")
        );
    }

    /// When the host can no longer be waited for (here: already reaped, because this process
    /// ignores SIGCHLD), the failed launch still leaves nothing behind.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_that_cannot_be_waited_for_leaves_nothing_behind() {
        const CHILD: &str = "NOYCE_TEST_UNWAITABLE_HOST";
        if std::env::var_os(CHILD).is_some() {
            let sessions = tempfile::tempdir().expect("sessions");
            let id = "startup-test-unwaitable";
            let file = |ext: &str| sessions.path().join(format!("{id}.{ext}"));
            fs::write(file("trust"), "workspace-write").expect("trust");
            let mut probe = std::process::Command::new("sh")
                .args(["-c", "exit 0"])
                .spawn()
                .expect("probe");
            std::thread::sleep(Duration::from_millis(300));
            assert!(probe.try_wait().is_err(), "waiting still works here");
            let child = std::process::Command::new("sh")
                .args(["-c", "exit 1"])
                .stdin(std::process::Stdio::null())
                .stderr(fs::File::create(file("start.log")).expect("log"))
                .spawn()
                .expect("host");
            let result = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(wait_for_host(child, id, sessions.path()));
            assert!(result.is_err(), "{result:?}");
            for ext in ["start.log", "trust"] {
                assert!(!file(ext).exists(), "{ext} left behind");
            }
            return;
        }
        // bash's `trap '' CHLD` makes the test binary ignore SIGCHLD (kept across `exec`), so
        // its children are reaped by the system and waiting for them fails.
        let status = std::process::Command::new("bash")
            .args([
                "-c",
                r#"trap '' CHLD; exec "$0" --exact startup_tests::a_host_that_cannot_be_waited_for_leaves_nothing_behind --nocapture"#,
            ])
            .arg(std::env::current_exe().expect("test binary"))
            .env(CHILD, "1")
            .status()
            .expect("child");
        assert!(status.success());
    }
}

#[cfg(test)]
mod generic_cli_tests {
    use super::*;

    #[test]
    fn rejects_missing_binaries_and_malicious_argv() {
        assert!(matches!(
            validate_generic_argv("../evil", &[]),
            Err(Error::UnsafeFlag(_))
        ));
        assert!(matches!(
            validate_generic_argv("opencode", &["--yolo"]),
            Err(Error::UnsafeFlag(_))
        ));
        for flag in [
            "--yolo=true",
            "--dangerously-bypass-approvals-and-sandbox",
            "--dangerously-skip-permissions=true",
        ] {
            assert!(matches!(
                check_generic_argv("opencode", &[flag]),
                Err(Error::UnsafeFlag(_))
            ));
        }
        assert!(matches!(
            validate_generic_argv("opencode", &["foo;rm -rf /"]),
            Err(Error::UnsafeFlag(_))
        ));
        assert!(matches!(
            validate_generic_argv("definitely-missing-cli-xyz-123", &["--help"]),
            Err(Error::NotInstalled(message)) if message.contains("definitely-missing-cli-xyz-123")
        ));
    }

    /// A terminal agent missing on this computer is refused like every other agent: with the
    /// "not installed" message (a 422 with how to install it), before any host starts.
    #[test]
    fn a_missing_local_terminal_agent_is_not_installed() {
        let dir = tempfile::tempdir().expect("dir");
        let message = missing_cli("generic-cli:noyce-missing-tool-xyz", dir.path())
            .expect("refused before launch");
        assert!(
            message.contains("noyce-missing-tool-xyz") && message.contains("on this computer"),
            "{message}"
        );
        let opencode = missing_cli("generic-cli:opencode", dir.path()).expect("refused");
        assert!(opencode.contains("Install it with"), "{opencode}");
    }

    #[test]
    fn generic_exit_code_survives_storage_and_old_exit_records() {
        let dir = tempfile::tempdir().expect("sessions");
        let mut exit = exit_now(ExitReason::Exited);
        exit.exit_code = Some(7);
        write_exit_info_in(dir.path(), "generic-cli-test", &exit);
        let data = fs::read(dir.path().join("generic-cli-test.exit")).expect("exit record");
        assert_eq!(
            serde_json::from_slice::<ExitInfo>(&data).expect("exit data"),
            exit
        );
        let old: ExitInfo = serde_json::from_str(
            r#"{"reason":"exited","at":"2026-12-02T00:00:00Z","resumed":false}"#,
        )
        .expect("old exit data");
        assert_eq!(old.exit_code, None);
    }

    #[test]
    fn discover_generic_clis_reports_honest_capabilities() {
        let list = discover_generic_clis();
        assert!(list.iter().any(|c| c.id == "opencode"));
        for item in list {
            // The agents known to speak ACP run through it, the others in their terminal.
            assert_eq!(
                item.raw_terminal,
                noyce_core::acp::known(&item.binary).is_none()
            );
            assert!(!item.structured_usage);
            assert!(!item.resume);
        }
    }
}
