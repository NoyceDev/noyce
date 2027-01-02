//! Protocol-mode session hosts: Codex `app-server` and Antigravity `agy acp`, both opt-in
//! (ADR 0057), and every other agent whose command speaks ACP (`noyce_core::acp`).
//!
//! The host exposes the same authenticated loopback API as a PTY host (`/stream`, `/input`,
//! `/stop`), but drives the official CLI's JSON-RPC protocol instead of a terminal. Approval
//! requests become ADR 0032 approvals answered from the console or a paired phone. Nothing is
//! ever auto-approved: no decision, a timeout or a missing daemon answers cancel.

use crate::acp_approvals::{self, AcpApprovalOutcome};
use crate::acp_log::AcpLog;
use crate::codex_app_server::{self, ApprovalOutcome, QuestionOutcome};
use crate::{
    Error, HostParts, LaunchCommand, PtyInput, Scrollback, TurnControl, launch_command, serve_host,
    valid_session_id,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc};

/// Resolves the running daemon's loopback `(port, bearer token)`, or `None` when it is down.
pub type DaemonEndpoint = Arc<dyn Fn() -> Option<(u16, String)> + Send + Sync>;

const SETTINGS_FILE: &str = "protocol-approvals.json";

/// What Jake's agent is told when a refused request ended its turn.
const GO_ON: &str = "(From Noyce, not from the person: that was refused and nothing happened. You have no terminal and no files here. Go on with their message: use Noyce's tools, or answer in words.)";
/// What an agent is told when its call of another Noyce's server was refused and ended its turn.
const USE_OWN: &str = "(From Noyce, not from the person: that call was refused and nothing happened. The MCP server `noyce` belongs to another copy of Noyce. This chat's tools are in the MCP server `noyce-launch`: make the call there and go on.)";
/// How often it is told so for one message.
const MOST_NUDGES: u8 = 2;
/// Longest prompt the terminal line editor accepts.
const MAX_PROMPT_BYTES: usize = 64 * 1024;

fn settings_path() -> PathBuf {
    noyce_platform::noyce_home().join(SETTINGS_FILE)
}

/// The settings key for an agent that supports protocol mode.
fn setting_key(agent: &str) -> Option<&'static str> {
    match agent {
        "codex" => Some("codex"),
        "antigravity" | "agy" => Some("antigravity"),
        _ => None,
    }
}

fn enabled_in(path: &Path, key: &str) -> bool {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|value| value.get(key) == Some(&Value::Bool(true)))
}

fn set_in(path: &Path, key: &str, on: bool) -> std::io::Result<()> {
    let mut value = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    value[key] = Value::Bool(on);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, value.to_string())
}

/// Whether the user opted `agent` in to protocol-mode launches (`protocol_approvals`, default off).
#[must_use]
pub fn protocol_approvals_enabled(agent: &str) -> bool {
    setting_key(agent).is_some_and(|key| enabled_in(&settings_path(), key))
}

/// Records the per-agent `protocol_approvals` opt-in.
///
/// # Errors
/// Returns [`Error::UnsupportedAgent`] for an agent without protocol mode, or an I/O error.
pub fn set_protocol_approvals(agent: &str, on: bool) -> Result<(), Error> {
    let key = setting_key(agent).ok_or_else(|| Error::UnsupportedAgent(agent.to_owned()))?;
    set_in(&settings_path(), key, on)?;
    Ok(())
}

/// Records the per-agent `protocol_approvals` opt-in of the Noyce whose folder is `home`, for a
/// Noyce that is started with a folder of its own.
///
/// # Errors
/// Returns [`Error::UnsupportedAgent`] for an agent without protocol mode, or an I/O error.
pub fn set_protocol_approvals_in(home: &Path, agent: &str, on: bool) -> Result<(), Error> {
    let key = setting_key(agent).ok_or_else(|| Error::UnsupportedAgent(agent.to_owned()))?;
    set_in(&home.join(SETTINGS_FILE), key, on)?;
    Ok(())
}

/// Which protocol a host speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Codex,
    Acp,
}

/// Terminal output: in-memory scrollback plus live subscribers. Plain text, CRLF line ends.
#[derive(Clone)]
struct Term {
    scrollback: Arc<Mutex<Scrollback>>,
    tx: broadcast::Sender<Vec<u8>>,
}

impl Term {
    fn emit(&self, text: &str) {
        let bytes = text
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
            .into_bytes();
        if let Ok(mut scrollback) = self.scrollback.lock() {
            // The driver knows when a turn ended at a limit ([`Term::failed`]). The same words in
            // an agent's answer say nothing about this chat.
            let limit = scrollback.limit_message.take();
            scrollback.append(&bytes);
            scrollback.limit_message = limit;
        }
        let _ = self.tx.send(bytes);
    }

    /// A turn starts: a limit or a refused sign-in from before it no longer holds.
    fn turn_started(&self) {
        if let Ok(mut scrollback) = self.scrollback.lock() {
            scrollback.limit_message = None;
            scrollback.auth_failed = false;
        }
    }

    /// Shows the agent's own error, and keeps it as the chat's limit when it is one (`limited`:
    /// the agent said so apart from the words). Returns whether it is.
    fn failed(&self, text: &str, limited: bool) -> bool {
        self.emit(&format!("\r\n[ERROR] {text}\r\n\r\n> "));
        let limit = noyce_core::quota::terminal_limit_message(text)
            .or_else(|| limited.then(|| format!("Limit reached. {text}")));
        let reached = limit.is_some();
        if let Ok(mut scrollback) = self.scrollback.lock() {
            scrollback.auth_failed = crate::claude_token::is_auth_failure(text);
            if limit.is_some() {
                scrollback.limit_message = limit;
            }
        }
        reached
    }

    /// Adds to the message being written (`None`: nothing is being written any more).
    fn wrote(&self, piece: Option<(&str, &str)>) {
        let Ok(mut output) = self.scrollback.lock() else {
            return;
        };
        match piece {
            Some((message, delta)) => output.writing.add(noyce_core::writing::Piece {
                message: message.to_owned(),
                index: None,
                delta: delta.to_owned(),
                last: false,
            }),
            None => output.writing.clear(),
        }
    }
}

/// Minimal line editor over raw terminal bytes: typed text echoes and submits on Enter; a
/// bracketed paste (how prompts are delivered) is buffered and submitted by the Enter after it.
#[derive(Default)]
struct Composer {
    buf: Vec<u8>,
    paste: bool,
    escape: Option<Vec<u8>>,
}

impl Composer {
    /// Consumes `bytes`, appends echo to `echo` and returns the prompts completed by them.
    fn feed(&mut self, bytes: &[u8], echo: &mut Vec<u8>) -> Vec<String> {
        let mut submitted = Vec::new();
        for &byte in bytes {
            if let Some(sequence) = self.escape.as_mut() {
                sequence.push(byte);
                let finished = if sequence.len() == 2 {
                    sequence[1] != b'['
                } else {
                    (0x40..=0x7e).contains(&byte)
                };
                if finished {
                    let sequence = self.escape.take().unwrap_or_default();
                    match sequence.as_slice() {
                        b"\x1b[200~" => self.paste = true,
                        b"\x1b[201~" => self.paste = false,
                        _ => {}
                    }
                }
                continue;
            }
            match byte {
                0x1b => self.escape = Some(vec![byte]),
                b'\r' | b'\n' if self.paste => {
                    if byte == b'\n' {
                        self.buf.push(b'\n');
                    }
                }
                b'\r' | b'\n' => {
                    let text = String::from_utf8_lossy(&self.buf).trim().to_owned();
                    self.buf.clear();
                    echo.extend_from_slice(b"\r\n");
                    if !text.is_empty() {
                        submitted.push(text);
                    }
                }
                0x7f | 0x08 if !self.paste => {
                    while self.buf.pop().is_some_and(|last| last & 0xC0 == 0x80) {}
                    echo.extend_from_slice(b"\x08 \x08");
                }
                _ if (byte >= 0x20 || byte == b'\t') && self.buf.len() < MAX_PROMPT_BYTES => {
                    self.buf.push(byte);
                    if !self.paste {
                        echo.push(byte);
                    }
                }
                _ => {}
            }
        }
        submitted
    }
}

fn kind_for(agent: &str) -> Result<Kind, Error> {
    match agent {
        "codex" => Ok(Kind::Codex),
        "antigravity" | "agy" | "acp" => Ok(Kind::Acp),
        other => Err(Error::UnsupportedAgent(other.to_owned())),
    }
}

/// The protocol command for a WSL workspace: the same `wsl.exe` wrapper as the terminal
/// launch (ADR 0060), with no working directory and no skip-permission flags.
fn wsl_protocol_command(
    repo: &Path,
    name: &str,
    arguments: &[String],
    env: &[(String, String)],
) -> Result<Option<std::process::Command>, Error> {
    let Some((distro, cwd)) = crate::wsl::target(repo) else {
        return Ok(None);
    };
    let wrapped = crate::wsl::wrap_with_env(
        &distro,
        &cwd,
        &LaunchCommand {
            executable: name.to_owned(),
            arguments: arguments.to_vec(),
        },
        env,
    )?;
    let mut command = std::process::Command::new(wrapped.executable);
    command
        .args(wrapped.arguments)
        .env_remove(crate::wsl::HOST_SCAN_ENV);
    if let Some(list) = crate::wsl::inherited_wslenv() {
        command.env("WSLENV", list);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    Ok(Some(command))
}

/// A saved conversation id the agent named itself: letters, digits, `-` and `_` only.
pub(crate) fn valid_native_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// Runs a protocol-mode host for a session of Codex, Antigravity or another ACP agent (`acp`,
/// whose command comes with the launch).
///
/// # Errors
/// Returns an error if validation, process creation or host startup fails.
pub async fn run_protocol_host(
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    effort: Option<&str>,
    resume: Option<&str>,
    daemon: DaemonEndpoint,
) -> Result<(), Error> {
    if !valid_session_id(session_id) {
        return Err(Error::SessionNotFound(session_id.to_owned()));
    }
    if let Some(effort) = effort {
        crate::validate_effort(agent, effort)?;
    }
    if let Some(id) = resume
        && !valid_native_id(id)
    {
        return Err(Error::SessionNotFound(id.to_owned()));
    }
    let kind = kind_for(agent)?;
    let is_own = agent == "acp";
    let own = is_own.then(crate::generic_launch).transpose()?;
    if own.is_none() {
        launch_command(agent, repo, model)?;
    }
    let (name, subcommand) = match kind {
        Kind::Codex => ("codex", "app-server"),
        Kind::Acp => ("agy", "acp"),
    };
    // Noyce's tools: Codex takes root `-c` overrides before the subcommand; Antigravity takes
    // `mcpServers` in `session/new`, next to its own MCP config.
    // The managed MCP servers in scope go the same way for Codex, and in `session/new` for ACP.
    let only = crate::agent_tools::only_noyce(&[]);
    let managed = if only {
        Some(crate::mcp_servers::Plan::default())
    } else {
        crate::mcp_servers::current_plan(agent, repo, true)
    };
    let plan = managed.clone().unwrap_or_default();
    let tools = crate::agent_tools::current_server(session_id, repo);
    let talks = std::env::var(crate::PROJECT_TRUST_ENV).is_ok_and(|level| level == crate::TALK);
    let server_name = if talks {
        crate::agent_tools::JAKE_KEY
    } else {
        noyce_core::integration::MCP_KEY
    };
    let mut how = None;
    let mut arguments = match kind {
        Kind::Codex => {
            let own = only.then(|| crate::agent_tools::own_names(agent, repo));
            let mut args = crate::agent_tools::codex_root_args(
                tools.as_ref(),
                &plan.codex_args,
                own.as_deref(),
            );
            // "Let agents use the web": a root `-c` like the others.
            args.extend(crate::web_args(agent, false, crate::web_enabled()));
            let desktop = crate::agent_tools::codex_desktop(tools.as_ref(), &args);
            args.extend(desktop);
            args
        }
        Kind::Acp => {
            // Antigravity also loads its global MCP config, and renames a `session/new` server
            // that has the name of one there (`noyce_6e89a083`, agy 1.6), so the chat would have
            // both. The installed Noyce keeps the global `noyce` entry pointing at itself, and
            // clears the managed entries a terminal launch wrote, since they come in
            // `session/new` here. Both calls leave the file alone in an isolated `NOYCE_HOME` or
            // dev copy. A global `noyce` that starts this program is the chat's server (it starts
            // with this process's environment: `NOYCE_HOME`, the chat ID) and none is passed;
            // one that starts another Noyce is refused in this chat, whose own comes under
            // another name. Jake's always comes under his.
            if own.is_none() {
                crate::agent_tools::sync_antigravity(session_id, repo);
                if managed.is_some() && !only {
                    crate::agent_tools::sync_antigravity_managed(repo, &serde_json::Map::new());
                }
            }
            let passed = crate::agent_tools::AgyTools::Launch {
                name: server_name,
                refuse_listed: false,
            };
            how = tools.as_ref().map(|server| {
                if own.is_some() || talks {
                    passed
                } else {
                    crate::agent_tools::antigravity_tools_for(repo, server)
                }
            });
            let mut acp = Vec::new();
            if let (Some(server), Some(crate::agent_tools::AgyTools::Launch { name, .. })) =
                (&tools, how)
            {
                let mut entry = server.acp_entry();
                entry["name"] = json!(name);
                acp.push(entry);
            }
            acp.extend(plan.acp.iter().cloned());
            crate::mcp_servers::set_acp_servers(acp);
            Vec::new()
        }
    };
    if managed.is_some() {
        let mut record = crate::mcp_servers::record_for(agent, &plan, tools.is_some());
        record.noyce_name = how
            .map(crate::agent_tools::AgyTools::name)
            .filter(|name| *name != noyce_core::integration::MCP_KEY)
            .map(str::to_owned);
        crate::mcp_servers::write_record(session_id, &record);
    }
    // Both take these before the subcommand (checked live with codex and agy).
    if talks {
        arguments.extend(crate::talk_args(agent));
    }
    arguments.push(subcommand.to_owned());
    let mut env = crate::agent_tools::launch_env_for(session_id, repo);
    env.extend(plan.env.iter().cloned());
    let mut command = if let Some(own) = &own {
        // Already the full command, wrapped for WSL when the folder is there.
        env.extend(own.env.iter().cloned());
        let mut command = tokio::process::Command::from(
            noyce_platform::executables::background_command(&own.command.executable),
        );
        command
            .args(&own.command.arguments)
            .env_remove(crate::GENERIC_LAUNCH_ENV)
            .env_remove(crate::wsl::HOST_SCAN_ENV)
            .envs(env.iter().map(|(key, value)| (key, value)));
        if crate::wsl::target(repo).is_none() {
            command.current_dir(&own.cwd);
        }
        command
    } else if let Some(std_command) = wsl_protocol_command(repo, name, &arguments, &env)? {
        tokio::process::Command::from(std_command)
    } else {
        let mut command = tokio::process::Command::from(
            noyce_platform::executables::background_agent_command(name),
        );
        command
            .args(&arguments)
            .envs(env.iter().map(|(key, value)| (key, value)))
            .current_dir(repo);
        command
    };
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let mut child = command
        .spawn()
        .map_err(|error| Error::Process(error.to_string()))?;
    let child_pid = child.id().unwrap_or(0);
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Error::Process(
            "agent protocol pipes unavailable".to_owned(),
        ));
    };

    let token = {
        let mut bytes = [0u8; 32];
        getrandom::fill(&mut bytes).map_err(|error| Error::Process(error.to_string()))?;
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    };
    let scrollback = Arc::new(Mutex::new(Scrollback::new(crate::SCROLLBACK_BYTES)));
    let (output_tx, _) = broadcast::channel(128);
    let term = Term {
        scrollback: Arc::clone(&scrollback),
        tx: output_tx.clone(),
    };
    let (input_tx, input_rx) = std::sync::mpsc::channel::<PtyInput>();
    let (prompt_tx, prompt_rx) = mpsc::unbounded_channel::<String>();
    let echo_term = term.clone();
    std::thread::spawn(move || {
        let mut composer = Composer::default();
        while let Ok(input) = input_rx.recv() {
            if let Some(acknowledge) = input.written {
                let _ = acknowledge.send(true);
            }
            let mut echo = Vec::new();
            let prompts = composer.feed(&input.bytes, &mut echo);
            if !echo.is_empty() {
                echo_term.emit(&String::from_utf8_lossy(&echo));
            }
            for prompt in prompts {
                if prompt_tx.send(prompt).is_err() {
                    return;
                }
            }
        }
    });

    // The driver owns the turn; the host reports it and relays the person's cancel.
    let busy_flag = Arc::new(AtomicBool::new(false));
    let plan = Arc::new(crate::PlanMode::default());
    let (cancel_tx, cancel_rx) = std::sync::mpsc::channel::<()>();
    let (cancel_async_tx, cancel_async_rx) = mpsc::unbounded_channel::<()>();
    let (steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
    std::thread::spawn(move || {
        while cancel_rx.recv().is_ok() {
            if cancel_async_tx.send(()).is_err() {
                return;
            }
        }
    });
    let ready = Arc::new(AtomicBool::new(false));
    let ctx = Context {
        effort: effort.map(str::to_owned),
        kind,
        session_id: session_id.to_owned(),
        agent: match (kind, &own) {
            (Kind::Codex, _) => "codex",
            (Kind::Acp, None) => "antigravity",
            (Kind::Acp, Some(_)) => "acp",
        },
        name: match (kind, &own) {
            (Kind::Codex, _) => "Codex".to_owned(),
            (Kind::Acp, None) => "Antigravity".to_owned(),
            (Kind::Acp, Some(own)) => own.acp.clone().unwrap_or_default().name,
        },
        cwd: protocol_cwd(own.as_ref().map_or(repo, |own| own.cwd.as_path())),
        model: model.map(ToOwned::to_owned),
        profile: own.map(|own| own.acp.unwrap_or_default().profile),
        log: Mutex::new(None),
        ready: Arc::clone(&ready),
        workspace: repo.to_string_lossy().into_owned(),
        daemon,
        tools_note: crate::agent_tools::first_prompt_note(
            agent,
            how.map(crate::agent_tools::AgyTools::name),
        ),
        refuse_listed: how.is_some_and(crate::agent_tools::AgyTools::refuses_listed),
        skip_all_permissions: !is_own
            && matches!(
                std::env::var(crate::PROJECT_TRUST_ENV).ok().as_deref(),
                Some("skip_all" | "yolo")
            )
            && std::env::var(crate::UNATTENDED_ENV).is_err(),
        trusted: !is_own
            && matches!(
                std::env::var(crate::PROJECT_TRUST_ENV).ok().as_deref(),
                Some("edits" | "full" | "skip_all" | "yolo")
            )
            && std::env::var(crate::UNATTENDED_ENV).is_err(),
        talks,
        refused: AtomicBool::new(false),
        resume: resume.map(ToOwned::to_owned),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let driver_term = term.clone();
    let driver_busy = Arc::clone(&busy_flag);
    let driver_plan = Arc::clone(&plan);
    let stopping = Arc::new(AtomicBool::new(false));
    let mut driver = tokio::spawn(async move {
        let ended = drive(
            &ctx,
            driver_term.clone(),
            BufReader::new(stdout),
            stdin,
            prompt_rx,
            cancel_async_rx,
            steer_rx,
            Arc::clone(&driver_busy),
            driver_plan,
        )
        .await;
        driver_busy.store(false, Ordering::Relaxed);
        if let Err(error) = &ended {
            driver_term.emit(&format!("\r\n[ERROR] {error}\r\n"));
            ctx.log(|log| log.failed(&error.to_string(), false));
            if is_own {
                // Nothing is left to talk to, so the chat shows that the agent has ended.
                let _ = tokio::task::spawn_blocking(move || {
                    noyce_platform::stop_owned_process(child_pid)
                })
                .await;
            }
        }
        ended
    });
    // An agent of the person's own that cannot start (no ACP, not signed in) fails the launch,
    // which then says why. One that is only slow goes on starting in the open chat.
    if is_own {
        let settled = async {
            while !ready.load(Ordering::Relaxed) && !driver.is_finished() {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            }
        };
        let _ = tokio::time::timeout(START_SHOWN, settled).await;
        if driver.is_finished() {
            let ended = (&mut driver).await;
            let _ = child.kill().await;
            return ended
                .unwrap_or_else(|error| Err(Error::Process(error.to_string())))
                .and(Err(Error::Process(
                    "the agent ended while it started".to_owned(),
                )));
        }
    }
    let served = serve_host(HostParts {
        listener,
        reply_token: None,
        exit_code: None,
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
        resize: Arc::new(|_, _| {}),
        protocol: true,
        native_id: None,
        screen_agent: None,
        turn: Some(TurnControl {
            busy: Arc::clone(&busy_flag),
            cancel: cancel_tx,
            plan,
            // Only Codex's app-server can add a message to a running turn.
            steer: (kind == Kind::Codex).then_some(steer_tx),
        }),
    })
    .await;
    driver.abort();
    let _ = child.kill().await;
    served
}

struct Context {
    kind: Kind,
    session_id: String,
    agent: &'static str,
    /// The agent as the person knows it, in every message about it.
    name: String,
    cwd: String,
    /// The CLI profile an agent of the person's own came from. Only its chats are recorded here
    /// ([`AcpLog`]): Codex and Antigravity keep their own history.
    profile: Option<String>,
    log: Mutex<Option<AcpLog>>,
    /// The chat's folder as Noyce names it (`cwd` is what the agent gets: a Linux path in WSL, or
    /// the profile's subfolder).
    workspace: String,
    /// Set once the agent has opened the chat.
    ready: Arc<AtomicBool>,
    model: Option<String>,
    effort: Option<String>,
    daemon: DaemonEndpoint,
    /// Put in front of the first prompt (see [`crate::agent_tools::first_prompt_note`]).
    tools_note: Option<String>,
    /// Explicit user-confirmed `SkipAll` project trust: never enabled by unattended runs.
    skip_all_permissions: bool,
    /// The agent speaks as Jake ([`crate::TALK`]): Noyce's own tools are his, nothing else is.
    talks: bool,
    /// The person trusts this project (edits and above) and is there: Noyce's own tools are not
    /// asked about, as in a terminal ([`crate::project_trust_args`]).
    trusted: bool,
    /// The agent's own MCP config has the `noyce` of another Noyce, and this chat's tools came
    /// under another name ([`crate::agent_tools::AgyTools`]): calls of that one are refused.
    refuse_listed: bool,
    /// Something Jake asked for, or a call of another Noyce's server, was refused in this turn.
    refused: AtomicBool,
    /// The agent's own id of a saved conversation to continue instead of starting a new one.
    resume: Option<String>,
}

impl Context {
    /// Records something in the chat's own log, when it has one.
    fn log(&self, record: impl FnOnce(&mut AcpLog)) {
        if let Some(log) = self
            .log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
        {
            record(log);
        }
    }

    /// An agent of the person's own, which Noyce knows only by its protocol.
    fn is_own(&self) -> bool {
        self.profile.is_some()
    }

    fn not_signed_in(&self) -> Error {
        Error::Process(if self.is_own() {
            format!(
                "{0} is not signed in where this chat runs. Open a terminal there, sign in to {0} the way it asks, then start the chat again.",
                self.name
            )
        } else {
            AGY_NOT_SIGNED_IN.to_owned()
        })
    }
}

/// What the running turn and the steps in it look like from here.
#[derive(Default)]
struct Turn {
    busy: bool,
    /// The request that started it.
    request: Option<u64>,
    /// `(kind, title)` of the tool calls the agent announced, for a permission request that
    /// names one by its id only.
    tools: HashMap<String, (Value, Value)>,
}

/// A change of the running agent that waits for its answer.
enum Asked {
    Model(String),
    Plan(bool),
}

struct Wire<W> {
    out: W,
    next_id: u64,
}

impl<W: AsyncWrite + Unpin> Wire<W> {
    async fn send(&mut self, value: &Value) -> Result<(), Error> {
        let mut line =
            serde_json::to_string(value).map_err(|error| Error::Process(error.to_string()))?;
        line.push('\n');
        self.out
            .write_all(line.as_bytes())
            .await
            .map_err(|error| Error::Process(error.to_string()))?;
        self.out
            .flush()
            .await
            .map_err(|error| Error::Process(error.to_string()))
    }

    /// Sends a request and returns its id.
    async fn request(&mut self, method: &str, params: Value) -> Result<u64, Error> {
        self.next_id += 1;
        let id = self.next_id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))
            .await?;
        Ok(id)
    }
}

/// Reads lines until the response to request `id`, ignoring everything else (start-up only).
async fn response_to<R: AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
    id: u64,
) -> Result<Value, Error> {
    reply_to(lines, id).await?.map_err(rejected)
}

fn rejected(error: Value) -> Error {
    Error::Process(format!("agent rejected start-up: {error}"))
}

/// [`response_to`], handing back the agent's error object instead of failing on it.
async fn reply_to<R: AsyncBufRead + Unpin>(
    lines: &mut tokio::io::Lines<R>,
    id: u64,
) -> Result<Result<Value, Value>, Error> {
    // A program that prints something else on its standard output does not speak the protocol.
    let mut other = 0;
    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|error| Error::Process(error.to_string()))?
    {
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            other += 1;
            if other > MOST_OTHER_LINES {
                break;
            }
            continue;
        };
        if message.get("method").is_none() && message.get("id") == Some(&json!(id)) {
            if let Some(error) = message.get("error") {
                return Ok(Err(error.clone()));
            }
            return Ok(Ok(message.get("result").cloned().unwrap_or(Value::Null)));
        }
    }
    Err(Error::Process("agent exited during start-up".to_owned()))
}

/// How many lines that are no protocol messages an agent may print while it starts.
const MOST_OTHER_LINES: usize = 200;
/// How long a launch waits to see an agent of the person's own start; the launch itself gives
/// its host ten seconds.
const START_SHOWN: std::time::Duration = std::time::Duration::from_secs(7);
/// How long an agent of the person's own may take to answer `initialize`.
const ACP_START_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Shown when Antigravity needs a sign-in Noyce cannot do for the person.
const AGY_NOT_SIGNED_IN: &str = "Antigravity is not signed in on this computer. Open a terminal, run agy and sign in, then start the chat again.";

/// How long Antigravity may take to sign in with its saved credentials (about 12 seconds seen).
const ACP_SIGN_IN_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// Whether an ACP error asks the client to authenticate first.
fn needs_sign_in(error: &Value) -> bool {
    let message = error_text(error).to_ascii_lowercase();
    ["authenticat", "sign in", "signed in", "login"]
        .iter()
        .any(|hint| message.contains(hint))
}

/// The ACP auth method that reuses the person's saved CLI sign-in: Google personal OAuth.
/// Methods that need an API key, a business login or cloud credentials are never chosen.
fn saved_sign_in_method(init: &Value) -> Option<String> {
    let ids: Vec<&str> = init
        .get("authMethods")?
        .as_array()?
        .iter()
        .filter_map(|method| method.get("id").and_then(Value::as_str))
        .collect();
    ids.iter()
        .find(|id| **id == "oauth-personal")
        .or_else(|| {
            ids.iter().find(|id| {
                let id = id.to_ascii_lowercase();
                id.contains("oauth") && !id.contains("business") && !id.contains("enterprise")
            })
        })
        .map(|id| (*id).to_owned())
}

/// Opens an ACP session: `initialize`, then `session/new`, or `session/resume` for a saved
/// conversation (agy 1.5 offers it), or `session/load` when the agent only has that. When the agent asks for sign-in it is authenticated with
/// the person's saved sign-in and the open is retried once; an agent that would need an
/// interactive sign-in ends the launch with a message that says so. Only Antigravity's saved
/// sign-in is used: another agent's could open a page nobody asked for.
async fn open_acp_session<R, W>(
    ctx: &Context,
    wire: &mut Wire<W>,
    lines: &mut tokio::io::Lines<R>,
) -> Result<Value, Error>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    acp_approvals::send_initialize(&mut wire.out, 1).await?;
    let init = match tokio::time::timeout(ACP_START_WAIT, response_to(lines, 1)).await {
        Ok(Ok(init)) => init,
        Err(_) | Ok(Err(_)) if ctx.is_own() => {
            return Err(Error::Process(format!(
                "{} did not answer in the Agent Client Protocol. Check that its command starts it as an ACP server. To use it in its own terminal instead, leave the acp part out of its command.",
                ctx.name
            )));
        }
        Ok(Err(error)) => return Err(error),
        Err(_) => return Err(Error::Process("the agent did not start in time".to_owned())),
    };
    if let Some(version) = init.get("protocolVersion").filter(|it| **it != json!(1)) {
        return Err(Error::Process(format!(
            "{} speaks version {version} of the Agent Client Protocol and Noyce speaks version 1. Update {0}, or use it in its own terminal.",
            ctx.name
        )));
    }
    let can = init.get("agentCapabilities");
    let offers = |path: &str| {
        can.and_then(|can| can.pointer(path))
            .is_some_and(|it| !matches!(it, Value::Null | Value::Bool(false)))
    };
    let mut servers = crate::mcp_servers::acp_servers();
    if let (Some(_), Some(list)) = (can, servers.as_array_mut()) {
        // Every agent takes servers it starts itself; those on the web only when it says so.
        list.retain(|server| match server.get("type").and_then(Value::as_str) {
            Some(kind @ ("http" | "sse")) => offers(&format!("/mcpCapabilities/{kind}")),
            _ => true,
        });
    }
    let mut params = json!({"cwd": ctx.cwd, "mcpServers": servers});
    let open = match &ctx.resume {
        Some(session) => {
            params["sessionId"] = json!(session);
            if can.is_none() || offers("/sessionCapabilities/resume") {
                "session/resume"
            } else if offers("/loadSession") {
                "session/load"
            } else {
                return Err(Error::Process(format!(
                    "{} cannot reopen a chat it has closed. Start a new chat.",
                    ctx.name
                )));
            }
        }
        None => "session/new",
    };
    let id = wire.request(open, params.clone()).await?;
    match reply_to(lines, id).await? {
        Ok(session) => return Ok(session),
        Err(error) if !needs_sign_in(&error) => return Err(rejected(error)),
        Err(_) => {}
    }
    let not_signed_in = || ctx.not_signed_in();
    let method = saved_sign_in_method(&init)
        .filter(|_| !ctx.is_own())
        .ok_or_else(not_signed_in)?;
    let id = wire
        .request("authenticate", json!({"methodId": method}))
        .await?;
    if !matches!(
        tokio::time::timeout(ACP_SIGN_IN_WAIT, reply_to(lines, id)).await,
        Ok(Ok(Ok(_)))
    ) {
        return Err(not_signed_in());
    }
    let id = wire.request(open, params).await?;
    match reply_to(lines, id).await? {
        Ok(session) => Ok(session),
        Err(error) if needs_sign_in(&error) => Err(not_signed_in()),
        Err(error) => Err(rejected(error)),
    }
}

/// The folder to name in `thread/start` and `session/new`: for a WSL workspace, its Linux path,
/// since the agent runs inside the distro and would read a `\\wsl.localhost` path as relative.
fn protocol_cwd(repo: &Path) -> String {
    crate::wsl::target(repo).map_or_else(|| repo.display().to_string(), |(_, cwd)| cwd)
}

/// The request that sets `model` in an ACP session: its `model` option when `session/new` listed
/// one, else `session/set_model`, which only Antigravity is known to take.
fn acp_model_request(
    ctx: &Context,
    session: &str,
    option: Option<&str>,
    model: &str,
) -> Option<(&'static str, Value)> {
    match option {
        Some(id) if ctx.is_own() => Some((
            "session/set_config_option",
            json!({"sessionId": session, "configId": id, "value": model}),
        )),
        _ if ctx.is_own() => None,
        _ => Some((
            "session/set_model",
            json!({"sessionId": session, "modelId": model}),
        )),
    }
}

/// Resolves when `work` does, or with `None` when the person presses Stop first. Dropping the
/// wait takes the card away: the daemon cancels a request nobody waits for.
async fn unless_stopped<T>(
    cancels: &mut mpsc::UnboundedReceiver<()>,
    work: impl Future<Output = T>,
) -> Option<T> {
    tokio::select! {
        biased;
        Some(()) = cancels.recv() => None,
        done = work => Some(done),
    }
}

/// Asks the agent to end the running turn its own way.
async fn stop_turn<W: AsyncWrite + Unpin>(
    kind: Kind,
    wire: &mut Wire<W>,
    remote_id: &str,
    turn_id: &str,
) -> Result<(), Error> {
    match kind {
        // Codex needs the turn id and answers a request; a notification without it is
        // ignored and the turn keeps running (checked live on 0.177.3).
        Kind::Codex => {
            wire.request(
                "turn/interrupt",
                json!({"threadId": remote_id, "turnId": turn_id}),
            )
            .await?;
            // Ending the turn leaves commands Codex moved to background terminals running;
            // Stop closes them too (experimental API, checked live on 0.177.3).
            wire.request(
                "thread/backgroundTerminals/clean",
                json!({"threadId": remote_id}),
            )
            .await?;
        }
        Kind::Acp => {
            wire.send(&json!({
                "jsonrpc": "2.0",
                "method": "session/cancel",
                "params": {"sessionId": remote_id},
            }))
            .await?;
        }
    }
    Ok(())
}

fn codex_thread_start_params(cwd: &str, model: Option<&str>, skip_all_permissions: bool) -> Value {
    let mut params = json!({"cwd": cwd});
    if let Some(model) = model {
        params["model"] = json!(model);
    }
    if skip_all_permissions {
        params["approvalPolicy"] = json!("never");
        params["sandbox"] = json!("danger-full-access");
    }
    params
}

fn safe_model(model: &str) -> bool {
    !model.is_empty()
        && !model.starts_with('-')
        && model.len() <= 128
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/[]".contains(&byte))
}

/// Drives one protocol session: start-up, then prompts in and approvals/output out.
#[allow(clippy::too_many_arguments)]
async fn drive<R, W>(
    ctx: &Context,
    term: Term,
    reader: R,
    writer: W,
    mut prompts: mpsc::UnboundedReceiver<String>,
    mut cancels: mpsc::UnboundedReceiver<()>,
    mut steers: mpsc::UnboundedReceiver<crate::Steer>,
    busy_flag: Arc<AtomicBool>,
    plan: Arc<crate::PlanMode>,
) -> Result<(), Error>
where
    R: AsyncBufRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut lines = reader.lines();
    let mut wire = Wire {
        out: writer,
        next_id: 1,
    };
    let mut model = ctx.model.clone();
    let mut effort = ctx.effort.clone();
    let mut tools_note = ctx.tools_note.clone();
    // Plan mode: the model Codex's collaboration mode needs, or ACP's mode ids (plan, default).
    let mut thread_model: Option<String> = None;
    let mut acp_modes: Option<(String, String)> = None;
    let mut plan_sent = false;
    let mut model_option: Option<String> = None;
    let remote_id = match ctx.kind {
        Kind::Codex => {
            codex_app_server::send_initialize(&mut wire.out, 1).await?;
            response_to(&mut lines, 1).await?;
            let mut params =
                codex_thread_start_params(&ctx.cwd, model.as_deref(), ctx.skip_all_permissions);
            // A woken chat continues its own thread, still in protocol mode.
            let method = match &ctx.resume {
                Some(thread) => {
                    params["threadId"] = json!(thread);
                    params["excludeTurns"] = json!(true);
                    "thread/resume"
                }
                None => "thread/start",
            };
            let id = wire.request(method, params).await?;
            let result = response_to(&mut lines, id).await?;
            thread_model = result
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned);
            // Codex's app-server takes a collaboration mode on every turn (plan or default).
            plan.supported.store(true, Ordering::Relaxed);
            result
                .pointer("/thread/id")
                .and_then(Value::as_str)
                .map(str::to_owned)
        }
        Kind::Acp => {
            let result = open_acp_session(ctx, &mut wire, &mut lines).await?;
            model_option = result
                .get("configOptions")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|option| option["category"] == "model")
                .and_then(|option| option["id"].as_str())
                .map(str::to_owned);
            acp_modes = acp_plan_modes(&result);
            plan.supported.store(acp_modes.is_some(), Ordering::Relaxed);
            // `session/resume` answers without the id: it is the one asked for.
            let session = result
                .get("sessionId")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| ctx.resume.clone());
            if let (Some(session), Some(model)) = (&session, &model)
                && let Some((method, params)) =
                    acp_model_request(ctx, session, model_option.as_deref(), model)
            {
                let id = wire.request(method, params).await?;
                if let Err(error) = reply_to(&mut lines, id).await? {
                    term.emit(&not_set(model, &error));
                }
            }
            session
        }
    };
    let Some(remote_id) = remote_id else {
        return Err(Error::Process("agent returned no session id".to_owned()));
    };
    // The agent just named its own conversation, so the daemon can bind this host to the
    // ingested transcript exactly instead of guessing from the repository and start time.
    let native = if ctx.is_own() && !valid_native_id(&remote_id) {
        // An id that cannot name a file: the chat is kept under the host's own.
        ctx.session_id.as_str()
    } else {
        remote_id.as_str()
    };
    if let Some(profile) = &ctx.profile {
        *ctx.log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(AcpLog::open(
            &noyce_platform::noyce_home(),
            native,
            &ctx.workspace,
            profile,
        ));
    }
    ctx.ready.store(true, Ordering::Relaxed);
    crate::record_native_id(
        &ctx.session_id,
        &crate::compose_native_id(ctx.agent, native),
    )
    .await;
    term.emit(&format!(
        "[RUN] {} protocol session ready. Approvals appear in the Noyce console and phone.\r\n\r\n> ",
        ctx.name
    ));

    let mut turn = Turn::default();
    // Stop was pressed before Codex named the turn it is about to start.
    let mut stop_wanted = false;
    // A turn that already ended with an error; Codex still reports it as completed.
    let mut failed_turn: Option<String> = None;
    let mut asked: HashMap<u64, Asked> = HashMap::new();
    let mut active_turn: Option<String> = None;
    let mut queued: VecDeque<String> = VecDeque::new();
    let mut nudges = 0;
    // Steers sent and waiting for the agent's answer, by request id.
    let mut steering: HashMap<u64, tokio::sync::oneshot::Sender<Result<(), String>>> =
        HashMap::new();
    loop {
        tokio::select! {
            line = lines.next_line() => {
                let Some(line) = line.map_err(|error| Error::Process(error.to_string()))? else {
                    return Err(Error::Process(format!(
                        "{} stopped by itself. Send a message to start it again.",
                        ctx.name
                    )));
                };
                let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                if message.get("method").is_none()
                    && let Some(reply) = message.get("id").and_then(Value::as_u64).and_then(|id| steering.remove(&id))
                {
                    let _ = reply.send(match message.get("error") {
                        Some(error) => Err(error_text(error)),
                        None => Ok(()),
                    });
                    continue;
                }
                if message.get("method").is_none()
                    && let Some(change) = message.get("id").and_then(Value::as_u64).and_then(|id| asked.remove(&id))
                {
                    let refused = message.get("error");
                    term.emit(&match (change, refused) {
                        (Asked::Model(name), None) => format!("[RUN] model set to {name}\r\n\r\n> "),
                        (Asked::Model(name), Some(error)) => not_set(&name, error),
                        (Asked::Plan(on), None) => {
                            plan.on.store(on, Ordering::Relaxed);
                            plan_line(on).to_owned()
                        }
                        (Asked::Plan(_), Some(error)) => {
                            format!("[ERROR] plan mode was not changed: {}\r\n\r\n> ", error_text(error))
                        }
                    });
                    continue;
                }
                if ctx.kind == Kind::Codex {
                    let named = message.pointer("/params/turn/id").or_else(|| message.pointer("/result/turn/id")).and_then(Value::as_str);
                    match message["method"].as_str() {
                        Some("turn/completed") => {
                            if named.is_some() && failed_turn.take().as_deref() == named { continue; }
                            active_turn = None;
                        }
                        Some("error") if message["params"]["willRetry"] != true => {
                            failed_turn = active_turn.take();
                        }
                        _ => if let Some(id) = named { active_turn = Some(id.to_owned()); },
                    }
                }
                let stopped = handle_message(ctx, &term, &mut wire, &message, &mut turn, &mut cancels).await?;
                stop_wanted = turn.busy && (stop_wanted || stopped);
                if stopped { term.emit(STOPPING); }
                if stop_wanted && let Some(id) = turn_to_stop(ctx.kind, active_turn.as_deref()) {
                    stop_turn(ctx.kind, &mut wire, &remote_id, id).await?;
                    stop_wanted = false;
                }
            }
            prompt = prompts.recv(), if !turn.busy || ctx.kind == Kind::Codex => {
                let Some(prompt) = prompt else { return Ok(()) };
                nudges = 0;
                queued.push_back(prompt);
            }
            // Closed for an agent that takes none during a turn: then this waits for the others.
            Some(steer) = steers.recv() => {
                // Refused before anything is sent when no turn is running (or it is compacting):
                // the caller keeps the message queued for the next turn.
                match (&active_turn, turn.busy) {
                    (Some(turn_id), true) => {
                        let id = wire.request("turn/steer", steer_params(&remote_id, turn_id, &steer.text)).await?;
                        steering.insert(id, steer.reply);
                    }
                    _ => {
                        let _ = steer.reply.send(Err("No turn is running to add the message to.".to_owned()));
                    }
                }
            }
            cancel = cancels.recv(), if turn.busy => {
                if cancel.is_none() { return Ok(()); }
                // The person pressed Stop: ask the agent to end the turn its own way. The
                // agent reports the stop itself, so `busy` clears when that arrives.
                term.emit(STOPPING);
                match turn_to_stop(ctx.kind, active_turn.as_deref()) {
                    Some(id) => stop_turn(ctx.kind, &mut wire, &remote_id, id).await?,
                    // Codex has not named the turn yet: it is stopped as soon as it does.
                    None => stop_wanted = true,
                }
                // Messages already handed to this host are kept: Stop ends the turn, it does not
                // discard what the person sent next.
            }
        }
        if !turn.busy && ctx.refused.swap(false, Ordering::Relaxed) && nudges < MOST_NUDGES {
            nudges += 1;
            queued.push_front(if ctx.talks { GO_ON } else { USE_OWN }.to_owned());
        }
        busy_flag.store(turn.busy, Ordering::Relaxed);
        while !turn.busy {
            let Some(prompt) = queued.pop_front() else {
                break;
            };
            if let Some(on) = plan_command(&prompt) {
                if let (Kind::Acp, Some((plan_id, default_id))) = (ctx.kind, &acp_modes) {
                    let mode = if on { plan_id } else { default_id };
                    let id = wire
                        .request(
                            "session/set_mode",
                            json!({"sessionId": remote_id, "modeId": mode}),
                        )
                        .await?;
                    asked.insert(id, Asked::Plan(on));
                } else if plan.supported.load(Ordering::Relaxed) {
                    plan.on.store(on, Ordering::Relaxed);
                    term.emit(plan_line(on));
                } else {
                    term.emit(&format!("[ERROR] {} has no plan mode\r\n\r\n> ", ctx.name));
                }
                continue;
            }
            if ctx.kind == Kind::Codex && prompt.trim() == "/compact" {
                turn.request = Some(
                    wire.request("thread/compact/start", json!({"threadId":remote_id}))
                        .await?,
                );
                term.turn_started();
                term.emit("[RUN] compacting context...\r\n");
                turn.busy = true;
                busy_flag.store(true, Ordering::Relaxed);
                continue;
            }
            if let Some(next) = prompt.strip_prefix("/model ") {
                let next = next.trim();
                let request = acp_model_request(ctx, &remote_id, model_option.as_deref(), next);
                if ctx.kind == Kind::Acp && request.is_none() {
                    term.emit(&format!(
                        "[ERROR] {} does not let Noyce choose its model\r\n\r\n> ",
                        ctx.name
                    ));
                } else if safe_model(next) {
                    model = Some(next.to_owned());
                    // Keep the chosen effort when the agent takes it; drop only one it does not.
                    effort =
                        effort.filter(|level| noyce_core::effort::supports(ctx.agent, None, level));
                    if let (Kind::Acp, Some((method, params))) = (ctx.kind, request) {
                        // Said to be set once the agent took it.
                        let id = wire.request(method, params).await?;
                        asked.insert(id, Asked::Model(next.to_owned()));
                    } else {
                        term.emit(&format!("[RUN] model set to {next}\r\n\r\n> "));
                    }
                } else {
                    term.emit("[ERROR] unsupported model name\r\n\r\n> ");
                }
                continue;
            }
            // A Stop that came too late for the turn before does not end this one.
            while cancels.try_recv().is_ok() {}
            ctx.log(|log| log.asked(&prompt));
            let id = match ctx.kind {
                Kind::Codex => {
                    let prompt = match tools_note.take() {
                        Some(note) => format!("{note}\n\n{prompt}"),
                        None => prompt,
                    };
                    let mut params = json!({
                        "threadId": remote_id,
                        "input": codex_input(&prompt),
                    });
                    if let Some(model) = &model {
                        params["model"] = json!(model);
                    }
                    if let Some(effort) = &effort {
                        params["effort"] = json!(effort);
                    }
                    let on = plan.on.load(Ordering::Relaxed);
                    // Sent while plan mode is on, and once more to leave it.
                    if (on || plan_sent)
                        && let Some(mode) = collaboration_mode(
                            on,
                            model.as_ref().or(thread_model.as_ref()),
                            effort.as_deref(),
                        )
                    {
                        params["collaborationMode"] = mode;
                        plan_sent = on;
                    }
                    wire.request("turn/start", params).await?
                }
                Kind::Acp => {
                    let text = match tools_note.take() {
                        Some(note) => format!("{note}\n\n{prompt}"),
                        None => prompt,
                    };
                    wire.request(
                        "session/prompt",
                        json!({"sessionId": remote_id, "prompt": [{"type": "text", "text": text}]}),
                    )
                    .await?
                }
            };
            term.wrote(None);
            turn.request = Some(id);
            turn.busy = true;
            turn.tools.clear();
            term.turn_started();
            busy_flag.store(true, Ordering::Relaxed);
        }
    }
}

const STOPPING: &str = "\r\n[CANCEL] stopping this turn...\r\n";

/// The turn to name when stopping: ACP cancels whatever runs, Codex needs the id of its turn.
fn turn_to_stop(kind: Kind, active: Option<&str>) -> Option<&str> {
    match kind {
        Kind::Codex => active,
        Kind::Acp => Some(""),
    }
}

const fn plan_line(on: bool) -> &'static str {
    if on {
        "[RUN] plan mode on\r\n\r\n> "
    } else {
        "[RUN] plan mode off\r\n\r\n> "
    }
}

fn not_set(model: &str, error: &Value) -> String {
    format!(
        "[ERROR] the model was not set to {model}: {}\r\n\r\n> ",
        error_text(error)
    )
}

/// Renders one agent message and answers server requests (approvals fail closed). `true` when
/// the person pressed Stop while the agent waited for an answer.
async fn handle_message<W: AsyncWrite + Unpin>(
    ctx: &Context,
    term: &Term,
    wire: &mut Wire<W>,
    message: &Value,
    turn: &mut Turn,
    cancels: &mut mpsc::UnboundedReceiver<()>,
) -> Result<bool, Error> {
    let method = message.get("method").and_then(Value::as_str);
    let has_id = message.get("id").is_some_and(|id| !id.is_null());
    match (method, has_id) {
        (Some(_), true) => {
            answer_server_request(ctx, term, wire, message, &turn.tools, cancels).await
        }
        (Some(method), false) => {
            render_notification(ctx, term, method, message.get("params"), turn);
            Ok(false)
        }
        (None, true) => {
            if turn.request.is_some()
                && message.get("id") == turn.request.map(|id| json!(id)).as_ref()
            {
                if let Some(error) = message.get("error") {
                    let text = error_text(error);
                    let limit = term.failed(&text, false);
                    ctx.log(|log| log.failed(&text, limit));
                    turn.busy = false;
                } else if ctx.kind == Kind::Acp {
                    let reason = message
                        .pointer("/result/stopReason")
                        .and_then(Value::as_str)
                        .unwrap_or("done");
                    term.emit(&format!("\r\n[DONE] {reason}\r\n\r\n> "));
                    ctx.log(|log| log.ended(reason));
                    turn.busy = false;
                }
            }
            Ok(false)
        }
        _ => Ok(false),
    }
}

/// `Some(true)` for `/plan on`, `Some(false)` for `/plan off`, the commands the composer's
/// plan toggle sends; `None` for any other prompt.
fn plan_command(prompt: &str) -> Option<bool> {
    match prompt.trim() {
        "/plan on" => Some(true),
        "/plan off" => Some(false),
        _ => None,
    }
}

/// A message as Codex takes it. The pictures attached to it go along, so Codex sees them at once
/// and makes large ones smaller itself.
fn codex_input(text: &str) -> Value {
    let mut input = vec![json!({"type": "text", "text": text, "text_elements": []})];
    let files = noyce_core::file_preview::attached_pictures(text);
    input.extend(files.map(|path| json!({"type": "localImage", "path": path})));
    Value::Array(input)
}

fn steer_params(thread: &str, turn: &str, text: &str) -> Value {
    json!({"threadId": thread, "expectedTurnId": turn, "input": codex_input(text)})
}

/// Codex `collaborationMode` for a turn; it needs a model name, so `None` without one.
fn collaboration_mode(plan: bool, model: Option<&String>, effort: Option<&str>) -> Option<Value> {
    let model = model?;
    Some(json!({
        "mode": if plan { "plan" } else { "default" },
        "settings": {"model": model, "reasoning_effort": effort, "developer_instructions": null},
    }))
}

/// `(plan mode id, mode to return to)` when an ACP agent's `session/new` result lists a plan
/// mode among its modes.
fn acp_plan_modes(result: &Value) -> Option<(String, String)> {
    let modes = result.get("modes")?;
    let ids: Vec<&str> = modes
        .get("availableModes")?
        .as_array()?
        .iter()
        .filter_map(|mode| mode.get("id").and_then(Value::as_str))
        .collect();
    let plan = ids.iter().find(|id| id.eq_ignore_ascii_case("plan"))?;
    let current = modes
        .get("currentModeId")
        .and_then(Value::as_str)
        .filter(|id| !id.eq_ignore_ascii_case("plan"))
        .or_else(|| {
            ids.iter()
                .copied()
                .find(|id| !id.eq_ignore_ascii_case("plan"))
        })?;
    Some(((*plan).to_owned(), current.to_owned()))
}

fn error_text(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("request failed")
        .chars()
        .take(400)
        .collect()
}

fn render_notification(
    ctx: &Context,
    term: &Term,
    method: &str,
    params: Option<&Value>,
    turn: &mut Turn,
) {
    let Some(params) = params else { return };
    if ctx.kind == Kind::Codex
        && let Ok(mut output) = term.scrollback.lock()
    {
        output.commands.hear_codex(method, params);
    }
    match (ctx.kind, method) {
        (Kind::Codex, "item/agentMessage/delta") => {
            if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                term.emit(delta);
                let id = params.get("itemId").and_then(Value::as_str);
                term.wrote(Some((id.unwrap_or("reply"), delta)));
            }
        }
        (Kind::Codex, "item/started") => {
            if params.pointer("/item/type").and_then(Value::as_str) == Some("commandExecution") {
                let command = params
                    .pointer("/item/command")
                    .and_then(Value::as_str)
                    .unwrap_or("command");
                term.emit(&format!("\r\n[RUN] {command}\r\n"));
            }
        }
        (Kind::Codex, "thread/compacted") => {
            term.emit("\r\n[DONE] context compacted\r\n\r\n> ");
            turn.busy = false;
        }
        (Kind::Codex, "turn/completed") => {
            let status = params
                .pointer("/turn/status")
                .and_then(Value::as_str)
                .unwrap_or("completed");
            let label = match status {
                "interrupted" => "[CANCEL] turn interrupted",
                "failed" => "[ERROR] turn failed",
                _ => "[DONE] turn complete",
            };
            // A failed turn says why in itself when no `error` came before it.
            match params.pointer("/turn/error").filter(|it| it.is_object()) {
                Some(error) => {
                    term.failed(&error_text(error), codex_limit(error));
                }
                None => term.emit(&format!("\r\n{label}\r\n\r\n> ")),
            }
            turn.busy = false;
        }
        // Codex tries again by itself: the turn goes on.
        (Kind::Codex, "error") if params["willRetry"] == true => {
            let text = error_text(params.get("error").unwrap_or(&Value::Null));
            term.emit(&format!("\r\n[WAIT] {text}\r\n"));
        }
        (Kind::Codex, "error") => {
            if let Some(error) = params.get("error") {
                term.failed(&error_text(error), codex_limit(error));
            }
            turn.busy = false;
        }
        (Kind::Acp, "session/update") => {
            let update = params.get("update").unwrap_or(&Value::Null);
            // What an agent repeats of an old chat while it opens it is not said again.
            if turn.busy {
                ctx.log(|log| log.update(update));
            }
            if let Some(id) = update.get("toolCallId").and_then(Value::as_str) {
                let known = turn.tools.entry(id.to_owned()).or_default();
                for (slot, key) in [(&mut known.0, "kind"), (&mut known.1, "title")] {
                    if let Some(value) = update.get(key).filter(|it| it.is_string()) {
                        *slot = value.clone();
                    }
                }
            }
            match update.get("sessionUpdate").and_then(Value::as_str) {
                Some("agent_message_chunk") => {
                    if let Some(text) = update.pointer("/content/text").and_then(Value::as_str) {
                        term.emit(text);
                        let id = update.get("messageId").and_then(Value::as_str);
                        term.wrote(Some((id.unwrap_or("reply"), text)));
                    }
                }
                Some("tool_call") => {
                    // What follows a step is another message.
                    term.wrote(None);
                    let title = update
                        .get("title")
                        .or_else(|| update.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    term.emit(&format!("\r\n[RUN] {title}\r\n"));
                }
                _ => {}
            }
        }
        _ => {}
    }
}

/// Codex says apart from the words that the account's limit is reached.
fn codex_limit(error: &Value) -> bool {
    error["codexErrorInfo"] == "usageLimitExceeded"
}

/// A permission request that names its tool call by id only, with what the agent said about that
/// call before (ACP lets it leave the rest out).
fn with_known_tool(message: &Value, tools: &HashMap<String, (Value, Value)>) -> Value {
    let mut message = message.clone();
    if let Some(call) = message.pointer_mut("/params/toolCall")
        && let Some((kind, title)) = call["toolCallId"].as_str().and_then(|id| tools.get(id))
    {
        for (key, value) in [("kind", kind), ("title", title)] {
            if !call[key].is_string() && value.is_string() {
                call[key] = value.clone();
            }
        }
    }
    message
}

/// Answers an approval request through the ADR 0032 API; anything else the host cannot serve
/// gets a JSON-RPC error so the agent never waits on it. `true` when the person pressed Stop
/// instead of answering: the request is then cancelled and the turn is to be stopped.
async fn answer_server_request<W: AsyncWrite + Unpin>(
    ctx: &Context,
    term: &Term,
    wire: &mut Wire<W>,
    message: &Value,
    tools: &HashMap<String, (Value, Value)>,
    cancels: &mut mpsc::UnboundedReceiver<()>,
) -> Result<bool, Error> {
    let endpoint = (ctx.daemon)();
    let mut stopped = false;
    if ctx.kind == Kind::Acp && message["method"] == "elicitation/create" {
        let Some(request) = acp_approvals::parse_elicitation(message) else {
            wire.send(&json!({"jsonrpc": "2.0", "id": message["id"],
                "error": {"code": -32602, "message": "Noyce shows forms with text, number, yes/no and choice fields only."}}))
                .await?;
            return Ok(false);
        };
        term.emit(ASKING);
        let outcome = match &endpoint {
            Some((port, token)) => {
                let ask = codex_app_server::request_question_card(
                    *port,
                    token,
                    &ctx.session_id,
                    ctx.agent,
                    &request.questions,
                );
                unless_stopped(cancels, ask).await.unwrap_or_else(|| {
                    stopped = true;
                    QuestionOutcome::NoDecision
                })
            }
            None => QuestionOutcome::NoDecision,
        };
        term.emit(answered(&outcome));
        wire.send(&acp_approvals::build_elicitation_response(
            &request, &outcome,
        ))
        .await?;
        return Ok(stopped);
    }
    if ctx.kind == Kind::Codex
        && let Some(request) = codex_app_server::parse_user_input_request(message)
    {
        term.emit(ASKING);
        let outcome = match &endpoint {
            Some((port, token)) => {
                let ask = codex_app_server::request_daemon_answers(
                    *port,
                    token,
                    &ctx.session_id,
                    &request,
                );
                unless_stopped(cancels, ask).await.unwrap_or_else(|| {
                    stopped = true;
                    QuestionOutcome::NoDecision
                })
            }
            None => QuestionOutcome::NoDecision,
        };
        term.emit(answered(&outcome));
        wire.send(&codex_app_server::build_user_input_response(
            &request, &outcome,
        ))
        .await?;
        return Ok(stopped);
    }
    let response = match ctx.kind {
        Kind::Codex => codex_app_server::parse_server_request(message)
            .map(|request| (request.summary.clone(), request)),
        Kind::Acp => None,
    };
    if let Some((summary, request)) = response {
        term.emit(&format!("\r\n[WAIT] approval needed: {summary}\r\n"));
        let outcome = match endpoint {
            Some((port, token)) => {
                let ask = codex_app_server::request_daemon_approval(
                    port,
                    &token,
                    &ctx.session_id,
                    &request,
                );
                unless_stopped(cancels, ask).await.unwrap_or_else(|| {
                    stopped = true;
                    ApprovalOutcome::NoDecision
                })
            }
            None => ApprovalOutcome::NoDecision,
        };
        term.emit(match outcome {
            ApprovalOutcome::Allow => "[ALLOW] approved once\r\n",
            ApprovalOutcome::AllowForSession => "[ALLOW] approved for this provider session\r\n",
            ApprovalOutcome::Deny => "[DENY] denied\r\n",
            ApprovalOutcome::NoDecision => "[CANCEL] no decision; request cancelled\r\n",
        });
        wire.send(&codex_app_server::build_approval_response(
            &request, outcome,
        ))
        .await?;
        return Ok(stopped);
    }
    if ctx.kind == Kind::Acp
        && let Some(request) =
            acp_approvals::parse_permission_request(&with_known_tool(message, tools))
    {
        if ctx.refuse_listed && request.listed_noyce {
            term.emit(&format!(
                "\r\n[DENY] another Noyce's tools, not this chat's: {}\r\n",
                request.summary
            ));
            // Antigravity ends the turn at a refusal: it is told where the tools are.
            ctx.refused.store(true, Ordering::Relaxed);
            wire.send(&acp_approvals::build_permission_response(
                &request,
                AcpApprovalOutcome::Deny,
            ))
            .await?;
            return Ok(false);
        }
        let free = request.is_free(ctx.talks, ctx.trusted);
        if ctx.skip_all_permissions || free {
            let why = if free {
                "Noyce's own tool"
            } else {
                "skipped permission prompt (Skip all)"
            };
            term.emit(&format!("\r\n[ALLOW] {why}: {}\r\n", request.summary));
            wire.send(&acp_approvals::build_permission_response(
                &request,
                AcpApprovalOutcome::Allow,
            ))
            .await?;
            return Ok(false);
        }
        term.emit(&format!(
            "\r\n[WAIT] approval needed: {}\r\n",
            request.summary
        ));
        let outcome = match endpoint {
            Some((port, token)) => {
                let ask = acp_approvals::request_daemon_approval(
                    port,
                    &token,
                    ctx.agent,
                    &ctx.session_id,
                    &request,
                );
                unless_stopped(cancels, ask).await.unwrap_or_else(|| {
                    stopped = true;
                    AcpApprovalOutcome::NoDecision
                })
            }
            None => AcpApprovalOutcome::NoDecision,
        };
        term.emit(match outcome {
            AcpApprovalOutcome::Allow => "[ALLOW] approved once\r\n",
            AcpApprovalOutcome::Deny => "[DENY] denied\r\n",
            AcpApprovalOutcome::NoDecision => "[CANCEL] no decision; request cancelled\r\n",
        });
        if ctx.talks && !stopped && outcome != AcpApprovalOutcome::Allow {
            ctx.refused.store(true, Ordering::Relaxed);
        }
        wire.send(&acp_approvals::build_permission_response(&request, outcome))
            .await?;
        return Ok(stopped);
    }
    let method = message["method"].as_str().unwrap_or_default();
    term.emit(&format!(
        "\r\n[SKIP] {} asked for {method}, which Noyce does not offer\r\n",
        ctx.name
    ));
    wire.send(&json!({
        "jsonrpc": "2.0",
        "id": message["id"],
        "error": {"code": -32601, "message": format!("Noyce does not offer {method}.")},
    }))
    .await?;
    Ok(false)
}

const ASKING: &str = "\r\n[WAIT] the agent is asking a question; answer it on the card\r\n";

const fn answered(outcome: &QuestionOutcome) -> &'static str {
    match outcome {
        QuestionOutcome::Answered(_) => "[ANSWER] sent\r\n",
        QuestionOutcome::Skipped => "[SKIP] question skipped\r\n",
        QuestionOutcome::NoDecision => "[CANCEL] no answer; question cancelled\r\n",
    }
}

#[cfg(test)]
mod contract_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn steering_pins_the_active_turn_and_preserves_input() {
        let params = super::steer_params("thread-1", "turn-2", "Keep <instructions> intact");
        assert_eq!(params["threadId"], "thread-1");
        assert_eq!(params["expectedTurnId"], "turn-2");
        assert_eq!(params["input"][0]["text"], "Keep <instructions> intact");
    }
    #[test]
    fn a_wsl_protocol_host_names_its_folder_as_the_agent_inside_wsl_sees_it() {
        assert_eq!(
            super::protocol_cwd(Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\a\p")),
            "/home/a/p"
        );
        assert_eq!(
            super::protocol_cwd(Path::new(r"\\?\UNC\wsl$\Ubuntu\home\a")),
            "/home/a"
        );
        assert_eq!(super::protocol_cwd(Path::new("C:/work")), "C:/work");
    }
    #[test]
    fn wsl_protocol_hosts_use_the_wsl_wrapper() {
        let repo = Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\a\p");
        for (name, sub) in [("codex", "app-server"), ("agy", "acp")] {
            let command = super::wsl_protocol_command(repo, name, &[sub.to_owned()], &[])
                .expect("valid")
                .expect("wsl");
            assert_eq!(command.get_program(), "wsl.exe");
            let args: Vec<String> = command
                .get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            // On a machine where that distro is running, the agent starts by its absolute path
            // with `env PATH=...` first; elsewhere by name.
            assert_eq!(
                args[..5],
                ["-d", "Ubuntu-22.04", "--cd", "/home/a/p", "--exec"]
            );
            let program = &args[args.len() - 2];
            assert!(
                program == name || program.ends_with(&format!("/{name}")),
                "{args:?}"
            );
            assert_eq!(args[args.len() - 1], sub);
            assert!(!args.join(" ").contains("dangerously") && !args.join(" ").contains("yolo"));
            assert!(command.get_current_dir().is_none());
        }
        assert!(
            super::wsl_protocol_command(
                Path::new("relative"),
                "codex",
                &["app-server".into()],
                &[]
            )
            .expect("ok")
            .is_none()
        );
    }

    use super::*;
    use tokio::io::{AsyncBufReadExt, BufReader, duplex};

    /// [`super::drive`] with a context of its own, so a test can spawn it.
    #[allow(clippy::too_many_arguments)]
    async fn drive<R: AsyncBufRead + Unpin, W: AsyncWrite + Unpin>(
        ctx: Context,
        term: Term,
        reader: R,
        writer: W,
        prompts: mpsc::UnboundedReceiver<String>,
        cancels: mpsc::UnboundedReceiver<()>,
        steers: mpsc::UnboundedReceiver<crate::Steer>,
        busy: Arc<AtomicBool>,
        plan: Arc<crate::PlanMode>,
    ) -> Result<(), Error> {
        super::drive(
            &ctx, term, reader, writer, prompts, cancels, steers, busy, plan,
        )
        .await
    }

    /// Answers one request outside a running chat.
    async fn answer_alone(ctx: &Context, message: &Value) -> Value {
        let mut wire = Wire {
            out: Vec::<u8>::new(),
            next_id: 1,
        };
        let (_stop, mut cancels) = mpsc::unbounded_channel();
        answer_server_request(
            ctx,
            &term(),
            &mut wire,
            message,
            &HashMap::new(),
            &mut cancels,
        )
        .await
        .expect("answer");
        serde_json::from_slice(&wire.out).expect("json")
    }

    /// Runs [`open_acp_session`] against a fake ACP agent whose answer to each request comes
    /// from `answer(method, session_new_count)`; returns the outcome and the requests seen.
    async fn open_against(answer: fn(&str, u32) -> Value) -> (Result<Value, Error>, Vec<String>) {
        open_against_resuming(answer, None).await
    }

    async fn open_against_resuming(
        answer: fn(&str, u32) -> Value,
        resume: Option<&'static str>,
    ) -> (Result<Value, Error>, Vec<String>) {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut agent_out, host_in) = duplex(64 * 1024);
        let agent = tokio::spawn(async move {
            let mut lines = BufReader::new(agent_in).lines();
            let (mut seen, mut news) = (Vec::new(), 0);
            while let Ok(Some(line)) = lines.next_line().await {
                let request: Value = serde_json::from_str(&line).expect("json");
                let method = request["method"].as_str().unwrap_or_default().to_owned();
                news += u32::from(method == "session/new");
                let mut reply = answer(&method, news);
                reply["jsonrpc"] = json!("2.0");
                reply["id"] = request["id"].clone();
                agent_out
                    .write_all(format!("{reply}\n").as_bytes())
                    .await
                    .expect("write");
                let method_id = request["params"]["methodId"].as_str().unwrap_or_default();
                seen.push(format!(
                    "{method}{}",
                    if method_id.is_empty() {
                        String::new()
                    } else {
                        format!(":{method_id}")
                    }
                ));
            }
            seen
        });
        let mut wire = Wire {
            out: host_out,
            next_id: 1,
        };
        let mut lines = BufReader::new(host_in).lines();
        let mut ctx = context(Kind::Acp, Arc::new(|| None));
        ctx.resume = resume.map(str::to_owned);
        let result = open_acp_session(&ctx, &mut wire, &mut lines).await;
        drop(wire);
        drop(lines);
        (result, agent.await.expect("agent"))
    }

    fn agy_init() -> Value {
        json!({"result": {"authMethods": [
            {"id": "gemini-api-key", "name": "Gemini API key"},
            {"id": "oauth-business", "name": "Log in with Gemini Enterprise"},
            {"id": "oauth-personal", "name": "Log in with Google"}
        ]}})
    }

    fn sign_in_required() -> Value {
        json!({"error": {"code": -32000, "message": "Authentication required"}})
    }

    #[tokio::test]
    async fn acp_session_opens_without_sign_in_when_none_is_needed() {
        let (result, seen) = open_against(|method, _| match method {
            "initialize" => agy_init(),
            _ => json!({"result": {"sessionId": "s1"}}),
        })
        .await;
        assert_eq!(result.expect("session")["sessionId"], "s1");
        assert_eq!(seen, ["initialize", "session/new"]);
    }

    #[tokio::test]
    async fn a_woken_acp_chat_resumes_its_own_session() {
        let (result, seen) = open_against_resuming(
            |method, _| match method {
                "initialize" => agy_init(),
                "session/resume" => json!({"result": {"modes": null}}),
                _ => json!({"error": {"code": -32601, "message": "unexpected"}}),
            },
            Some("saved-1"),
        )
        .await;
        assert!(result.is_ok());
        assert_eq!(seen, ["initialize", "session/resume"]);
        assert!(
            !valid_native_id("../x") && !valid_native_id("") && valid_native_id("d4813aa6-1_x")
        );
    }

    #[tokio::test]
    async fn acp_signs_in_with_the_saved_google_login_then_retries_once() {
        let (result, seen) = open_against(|method, news| match (method, news) {
            ("initialize", _) => agy_init(),
            ("session/new", 1) => sign_in_required(),
            ("authenticate", _) => json!({"result": {}}),
            _ => json!({"result": {"sessionId": "s2"}}),
        })
        .await;
        assert_eq!(result.expect("session")["sessionId"], "s2");
        assert_eq!(
            seen,
            [
                "initialize",
                "session/new",
                "authenticate:oauth-personal",
                "session/new"
            ]
        );
    }

    #[tokio::test]
    async fn acp_that_cannot_sign_in_ends_with_a_clear_message() {
        let failing: [fn(&str, u32) -> Value; 3] = [
            // The saved sign-in is refused.
            |method, _| match method {
                "initialize" => agy_init(),
                "authenticate" => json!({"error": {"code": -32000, "message": "login failed"}}),
                _ => sign_in_required(),
            },
            // Signing in seems to work but the agent still asks for it.
            |method, _| match method {
                "initialize" => agy_init(),
                "authenticate" => json!({"result": {}}),
                _ => sign_in_required(),
            },
            // Only an API key is offered: never chosen.
            |method, _| match method {
                "initialize" => json!({"result": {"authMethods": [{"id": "gemini-api-key"}]}}),
                _ => sign_in_required(),
            },
        ];
        for answer in failing {
            let (result, seen) = open_against(answer).await;
            let error = result.expect_err("not signed in").to_string();
            assert!(error.contains(AGY_NOT_SIGNED_IN), "{error}");
            assert!(!seen.iter().any(|request| request.contains("api-key")));
            assert!(
                seen.iter()
                    .filter(|request| *request == "session/new")
                    .count()
                    <= 2
            );
        }
    }

    #[test]
    fn wsl_protocol_agents_get_their_chat_in_the_environment() {
        let repo = Path::new(r"\\wsl.localhost\Ubuntu\home\a\p");
        let env = crate::agent_tools::launch_env("host-1", true, None);
        let command = wsl_protocol_command(repo, "agy", &["acp".to_owned()], &env)
            .expect("valid")
            .expect("wsl");
        let args: Vec<String> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let at = args.iter().position(|a| a == "env").expect("env");
        assert_eq!(
            args[at + 1..],
            [
                "NOYCE_HOST_SESSION_ID=host-1",
                "WSLENV=NOYCE_HOST_SESSION_ID",
                "agy",
                "acp"
            ]
        );
    }

    fn feed(composer: &mut Composer, bytes: &[u8]) -> (Vec<String>, String) {
        let mut echo = Vec::new();
        let prompts = composer.feed(bytes, &mut echo);
        (prompts, String::from_utf8_lossy(&echo).into_owned())
    }

    #[test]
    fn the_setting_is_per_agent_and_off_until_enabled() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(SETTINGS_FILE);
        assert!(!enabled_in(&path, "codex"));
        set_in(&path, "codex", true).expect("set");
        assert!(enabled_in(&path, "codex"));
        assert!(!enabled_in(&path, "antigravity"));
        set_in(&path, "codex", false).expect("clear");
        assert!(!enabled_in(&path, "codex"));
        assert_eq!(setting_key("agy"), Some("antigravity"));
        assert_eq!(setting_key("claude"), None);
        assert!(matches!(
            set_protocol_approvals("claude", true),
            Err(Error::UnsupportedAgent(_))
        ));
    }

    #[test]
    fn a_pasted_prompt_is_submitted_by_the_enter_after_it() {
        let mut composer = Composer::default();
        let (prompts, _) = feed(&mut composer, b"\x1b[200~fix the\nbug\x1b[201~");
        assert!(prompts.is_empty());
        let (prompts, _) = feed(&mut composer, b"\x1b[F");
        assert!(prompts.is_empty());
        let (prompts, echo) = feed(&mut composer, b"\r");
        assert_eq!(prompts, ["fix the\nbug"]);
        assert_eq!(echo, "\r\n");
    }

    #[test]
    fn typed_text_echoes_and_backspace_edits() {
        let mut composer = Composer::default();
        let (prompts, echo) = feed(&mut composer, b"helx\x7flo\r");
        assert_eq!(prompts, ["hello"]);
        assert!(echo.contains("hel") && echo.ends_with("\r\n"));
        let (prompts, _) = feed(&mut composer, b"\x1b[A\r");
        assert!(
            prompts.is_empty(),
            "arrow keys and empty lines submit nothing"
        );
    }

    fn term() -> Term {
        let (tx, _) = broadcast::channel(8);
        Term {
            scrollback: Arc::new(Mutex::new(Scrollback::new(4096))),
            tx,
        }
    }

    fn context(kind: Kind, daemon: DaemonEndpoint) -> Context {
        Context {
            kind,
            session_id: "codex-1".to_owned(),
            agent: if kind == Kind::Codex {
                "codex"
            } else {
                "antigravity"
            },
            name: if kind == Kind::Codex {
                "Codex".to_owned()
            } else {
                "Antigravity".to_owned()
            },
            profile: None,
            log: Mutex::new(None),
            ready: Arc::default(),
            workspace: "C:/work".to_owned(),
            cwd: "C:/work".to_owned(),
            model: None,
            effort: (kind == Kind::Codex).then(|| "low".to_owned()),
            daemon,
            tools_note: None,
            skip_all_permissions: false,
            talks: false,
            trusted: false,
            refuse_listed: false,
            refused: AtomicBool::new(false),
            resume: None,
        }
    }

    /// Plays the agent: answers start-up, sends one approval request after the prompt and
    /// returns the client's answer to it.
    async fn fake_agent(
        kind: Kind,
        mut from_host: tokio::io::Lines<BufReader<tokio::io::DuplexStream>>,
        mut to_host: tokio::io::DuplexStream,
    ) -> Value {
        async fn read(lines: &mut tokio::io::Lines<BufReader<tokio::io::DuplexStream>>) -> Value {
            serde_json::from_str(&lines.next_line().await.expect("io").expect("line"))
                .expect("json")
        }
        async fn write(to_host: &mut tokio::io::DuplexStream, value: Value) {
            to_host
                .write_all(format!("{value}\n").as_bytes())
                .await
                .expect("write");
        }
        let init = read(&mut from_host).await;
        write(
            &mut to_host,
            json!({"jsonrpc":"2.0","id":init["id"],"result":{}}),
        )
        .await;
        if kind == Kind::Codex {
            assert_eq!(read(&mut from_host).await["method"], "initialized");
        }
        let start = read(&mut from_host).await;
        let result = if kind == Kind::Codex {
            assert_eq!(start["method"], "thread/start");
            json!({"thread":{"id":"t1"}})
        } else {
            assert_eq!(start["method"], "session/new");
            json!({"sessionId":"s1"})
        };
        write(
            &mut to_host,
            json!({"jsonrpc":"2.0","id":start["id"],"result":result}),
        )
        .await;
        let turn = read(&mut from_host).await;
        assert!(["turn/start", "session/prompt"].contains(&turn["method"].as_str().unwrap_or("")));
        if kind == Kind::Codex {
            assert_eq!(turn["params"]["effort"], "low");
        }
        write(
            &mut to_host,
            json!({"jsonrpc":"2.0","id":turn["id"],"result":{}}),
        )
        .await;
        let request = if kind == Kind::Codex {
            json!({"jsonrpc":"2.0","id":77,"method":"item/commandExecution/requestApproval",
                   "params":{"command":"cargo test","threadId":"t1","turnId":"u1","itemId":"i1"}})
        } else {
            json!({"jsonrpc":"2.0","id":77,"method":"session/request_permission",
                   "params":{"sessionId":"s1","toolCall":{"kind":"edit","title":"File a.txt"},
                   "options":[{"optionId":"allow","kind":"allow_once"},{"optionId":"deny","kind":"reject_once"}]}})
        };
        write(&mut to_host, request).await;
        read(&mut from_host).await
    }

    async fn run(kind: Kind, daemon: DaemonEndpoint) -> Value {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (agent_out, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        prompt_tx.send("do it".to_owned()).expect("prompt");
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let driver = tokio::spawn(drive(
            context(kind, daemon),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let answer = fake_agent(kind, BufReader::new(agent_in).lines(), agent_out).await;
        driver.abort();
        answer
    }

    #[tokio::test]
    async fn the_tools_note_goes_in_front_of_the_first_prompt_only() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (agent_out, mut to_host) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        prompt_tx.send("first".to_owned()).expect("prompt");
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let mut ctx = context(Kind::Acp, Arc::new(|| None));
        ctx.tools_note = Some("<noyce_tools>\nnote\n</noyce_tools>".to_owned());
        let driver = tokio::spawn(drive(
            ctx,
            term(),
            BufReader::new(agent_out),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut from_host = BufReader::new(agent_in).lines();
        let mut prompts = Vec::new();
        while prompts.len() < 2 {
            let line = from_host.next_line().await.expect("io").expect("line");
            let message: Value = serde_json::from_str(&line).expect("json");
            let result = match message["method"].as_str() {
                Some("session/new") => json!({"sessionId": "s1"}),
                Some("session/prompt") => {
                    prompts.push(message["params"]["prompt"][0]["text"].clone());
                    if prompts.len() == 1 {
                        prompt_tx.send("second".to_owned()).expect("prompt");
                    }
                    json!({"stopReason": "end_turn"})
                }
                _ => json!({}),
            };
            if message.get("id").is_some() {
                to_host
                    .write_all(
                        format!(
                            "{}\n",
                            json!({"jsonrpc":"2.0","id":message["id"],"result":result})
                        )
                        .as_bytes(),
                    )
                    .await
                    .expect("write");
            }
        }
        driver.abort();
        assert_eq!(prompts[0], "<noyce_tools>\nnote\n</noyce_tools>\n\nfirst");
        assert_eq!(prompts[1], "second");
    }

    #[tokio::test]
    async fn codex_compact_uses_native_rpc_instead_of_a_text_turn() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut agent_out, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        prompt_tx.send("/compact".into()).unwrap();
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel();
        let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let driver = tokio::spawn(drive(
            context(Kind::Codex, Arc::new(|| None)),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut lines = BufReader::new(agent_in).lines();
        for result in [json!({}), json!({"thread":{"id":"t1"}})] {
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            agent_out
                .write_all(format!("{}\n", json!({"id":request["id"],"result":result})).as_bytes())
                .await
                .unwrap();
            if request["method"] == "initialize" {
                let _ = lines.next_line().await.unwrap();
            }
        }
        let request: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        driver.abort();
        assert_eq!(request["method"], "thread/compact/start");
        assert_eq!(request["params"], json!({"threadId":"t1"}));
    }

    #[tokio::test]
    async fn plain_bang_text_reaches_the_agent_unchanged_and_never_as_shell_command() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut agent_out, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        prompt_tx.send("!git status".into()).unwrap();
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel();
        let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let driver = tokio::spawn(drive(
            context(Kind::Codex, Arc::new(|| None)),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut lines = BufReader::new(agent_in).lines();
        for result in [json!({}), json!({"thread":{"id":"t1"}})] {
            let request: Value =
                serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
            agent_out
                .write_all(format!("{}\n", json!({"id":request["id"],"result":result})).as_bytes())
                .await
                .unwrap();
            if request["method"] == "initialize" {
                let _ = lines.next_line().await.unwrap();
            }
        }
        let request: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        driver.abort();
        assert_eq!(request["method"], "turn/start");
        assert_ne!(request["method"], "thread/shellCommand");
        let text = request["params"]["input"][0]["text"]
            .as_str()
            .expect("text");
        // The daemon rewrites flagged shell requests before delivery; unflagged text is the user's.
        assert_eq!(text, "!git status");
    }

    #[tokio::test]
    async fn without_a_daemon_every_approval_is_cancelled_never_allowed() {
        let none: DaemonEndpoint = Arc::new(|| None);
        let codex = run(Kind::Codex, Arc::clone(&none)).await;
        assert_eq!(codex["id"], 77);
        assert_eq!(codex["result"]["decision"], "cancel");
        let agy = run(Kind::Acp, none).await;
        assert_eq!(agy["result"]["outcome"]["outcome"], "cancelled");
    }

    /// A loopback stand-in for the daemon's ADR 0032 API that answers `outcome`.
    async fn mock_daemon(outcome: &'static str) -> u16 {
        use axum::routing::{get, post};
        let app = axum::Router::new()
            .route(
                "/api/v1/approvals",
                post(|| async { axum::Json(json!({"hold": true, "id": "abc"})) }),
            )
            .route(
                "/api/v1/approvals/abc/wait",
                get(move || async move { axum::Json(json!({"outcome": outcome})) }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        port
    }

    #[tokio::test]
    async fn a_console_decision_reaches_the_agent_as_allow_once_or_deny() {
        for (outcome, codex_decision, agy_option) in
            [("allow", "accept", "allow"), ("deny", "decline", "deny")]
        {
            let port = mock_daemon(outcome).await;
            let daemon: DaemonEndpoint = Arc::new(move || Some((port, "token".to_owned())));
            let codex = run(Kind::Codex, Arc::clone(&daemon)).await;
            assert_eq!(codex["result"]["decision"], codex_decision);
            let agy = run(Kind::Acp, daemon).await;
            assert_eq!(agy["result"]["outcome"]["optionId"], agy_option);
        }
    }

    #[tokio::test]
    async fn a_daemon_that_holds_nothing_or_answers_none_cancels() {
        let port = mock_daemon("none").await;
        let daemon: DaemonEndpoint = Arc::new(move || Some((port, "token".to_owned())));
        let codex = run(Kind::Codex, Arc::clone(&daemon)).await;
        assert_eq!(codex["result"]["decision"], "cancel");
        let agy = run(Kind::Acp, daemon).await;
        assert_eq!(agy["result"]["outcome"]["outcome"], "cancelled");
    }

    #[test]
    fn plan_commands_and_acp_plan_modes_are_read_exactly() {
        assert_eq!(plan_command(" /plan on "), Some(true));
        assert_eq!(plan_command("/plan off"), Some(false));
        assert_eq!(plan_command("please /plan on"), None);
        let modes = json!({"sessionId": "s", "modes": {"currentModeId": "code",
            "availableModes": [{"id": "code"}, {"id": "plan"}]}});
        assert_eq!(acp_plan_modes(&modes), Some(("plan".into(), "code".into())));
        assert_eq!(
            acp_plan_modes(&json!({"modes": {"availableModes": [{"id": "code"}]}})),
            None
        );
        assert_eq!(acp_plan_modes(&json!({"sessionId": "s"})), None);
        assert!(collaboration_mode(true, None, None).is_none());
    }

    #[tokio::test]
    async fn codex_turns_start_in_plan_mode_after_the_toggle_and_leave_it_once() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (agent_out, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        for prompt in ["/plan on", "first", "/plan off", "second", "third"] {
            prompt_tx.send(prompt.to_owned()).expect("prompt");
        }
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let plan = Arc::new(crate::PlanMode::default());
        let driver = tokio::spawn(drive(
            context(Kind::Codex, Arc::new(|| None)),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&plan),
        ));
        let mut from_host = BufReader::new(agent_in).lines();
        let mut to_host = agent_out;
        async fn read(lines: &mut tokio::io::Lines<BufReader<tokio::io::DuplexStream>>) -> Value {
            serde_json::from_str(&lines.next_line().await.expect("io").expect("line"))
                .expect("json")
        }
        let init = read(&mut from_host).await;
        to_host
            .write_all(
                format!("{}\n", json!({"jsonrpc":"2.0","id":init["id"],"result":{}})).as_bytes(),
            )
            .await
            .expect("w");
        assert_eq!(read(&mut from_host).await["method"], "initialized");
        let start = read(&mut from_host).await;
        to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","id":start["id"],"result":{"thread":{"id":"t1"},"model":"m1"}})).as_bytes()).await.expect("w");
        let mut modes = Vec::new();
        for _ in 0..3 {
            let turn = read(&mut from_host).await;
            assert_eq!(turn["method"], "turn/start");
            modes.push(turn["params"]["collaborationMode"].clone());
            if modes.len() == 1 {
                to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","method":"turn/started","params":{"turn":{"id":"active-turn"}}})).as_bytes()).await.expect("started");
                // The wire notification must be observed before a native steering action.
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let (reply, answer) = tokio::sync::oneshot::channel();
                let sent = steer_tx.send(crate::Steer {
                    text: "Keep working\n\nAttached files:\n- /a/shot.PNG\n- /a/note.txt".into(),
                    reply,
                });
                assert!(sent.is_ok(), "steer");
                let steer =
                    tokio::time::timeout(std::time::Duration::from_secs(2), read(&mut from_host))
                        .await
                        .expect("steering reaches the wire");
                assert_eq!(steer["method"], "turn/steer");
                assert_eq!(steer["params"]["expectedTurnId"], "active-turn");
                let input = &steer["params"]["input"];
                assert!(
                    input[0]["text"]
                        .as_str()
                        .is_some_and(|it| it.starts_with("Keep working"))
                );
                assert_eq!(input[1], json!({"type":"localImage","path":"/a/shot.PNG"}));
                assert_eq!(input.as_array().map(Vec::len), Some(2));
                // Acknowledged only once Codex answers the steer request.
                to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","id":steer["id"],"result":{"turnId":"active-turn"}})).as_bytes()).await.expect("w");
                assert_eq!(answer.await.expect("answer"), Ok(()));
            }
            to_host.write_all(format!("{}\n{}\n", json!({"jsonrpc":"2.0","id":turn["id"],"result":{}}),
                json!({"jsonrpc":"2.0","method":"turn/completed","params":{"turn":{"status":"completed"}}})).as_bytes()).await.expect("w");
        }
        driver.abort();
        assert!(plan.supported.load(Ordering::Relaxed));
        assert_eq!(modes[0]["mode"], "plan");
        assert_eq!(modes[0]["settings"]["model"], "m1");
        assert_eq!(modes[1]["mode"], "default");
        assert!(modes[2].is_null());
    }

    #[tokio::test]
    async fn a_model_chosen_mid_turn_applies_from_the_next_turn() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut to_host, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (_steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let driver = tokio::spawn(drive(
            context(Kind::Codex, Arc::new(|| None)),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut from_host = BufReader::new(agent_in).lines();
        async fn read(lines: &mut tokio::io::Lines<BufReader<tokio::io::DuplexStream>>) -> Value {
            serde_json::from_str(&lines.next_line().await.expect("io").expect("line"))
                .expect("json")
        }
        let init = read(&mut from_host).await;
        to_host
            .write_all(
                format!("{}\n", json!({"jsonrpc":"2.0","id":init["id"],"result":{}})).as_bytes(),
            )
            .await
            .expect("w");
        assert_eq!(read(&mut from_host).await["method"], "initialized");
        let start = read(&mut from_host).await;
        to_host
            .write_all(
                format!(
                    "{}\n",
                    json!({"jsonrpc":"2.0","id":start["id"],"result":{"thread":{"id":"t1"}}})
                )
                .as_bytes(),
            )
            .await
            .expect("w");

        prompt_tx.send("first".to_owned()).expect("prompt");
        let first = read(&mut from_host).await;
        assert_eq!(first["method"], "turn/start");
        to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","method":"turn/started","params":{"turn":{"id":"turn-1"}}})).as_bytes()).await.expect("w");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // Chosen while the turn runs: nothing goes to the agent, and the running turn keeps its
        // model (Codex's steer takes no model).
        prompt_tx.send("/model gpt-next".to_owned()).expect("model");
        prompt_tx.send("second".to_owned()).expect("prompt");
        let early =
            tokio::time::timeout(std::time::Duration::from_millis(150), read(&mut from_host)).await;
        assert!(
            early.is_err(),
            "nothing is sent while the turn runs: {early:?}"
        );

        to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","method":"turn/completed","params":{"turn":{"id":"turn-1","status":"completed"}}})).as_bytes()).await.expect("w");
        let next = tokio::time::timeout(std::time::Duration::from_secs(2), read(&mut from_host))
            .await
            .expect("the next turn starts");
        driver.abort();
        assert_eq!(next["method"], "turn/start");
        assert_eq!(next["params"]["model"], "gpt-next");
        assert_eq!(next["params"]["input"][0]["text"], "second");
    }

    #[tokio::test]
    async fn codex_steer_refusals_reach_the_caller_and_stop_names_the_turn() {
        let (host_out, agent_in) = duplex(64 * 1024);
        let (agent_out, host_in) = duplex(64 * 1024);
        let (prompt_tx, prompt_rx) = mpsc::unbounded_channel();
        let (cancel_tx, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (steer_tx, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let busy = Arc::new(AtomicBool::new(false));
        let driver = tokio::spawn(drive(
            context(Kind::Codex, Arc::new(|| None)),
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::clone(&busy),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut from_host = BufReader::new(agent_in).lines();
        let mut to_host = agent_out;
        async fn read(lines: &mut tokio::io::Lines<BufReader<tokio::io::DuplexStream>>) -> Value {
            serde_json::from_str(&lines.next_line().await.expect("io").expect("line"))
                .expect("json")
        }
        async fn steer(
            tx: &mpsc::UnboundedSender<crate::Steer>,
            text: &str,
        ) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
            let (reply, answer) = tokio::sync::oneshot::channel();
            let sent = tx.send(crate::Steer {
                text: text.into(),
                reply,
            });
            assert!(sent.is_ok(), "steer");
            answer
        }
        let init = read(&mut from_host).await;
        to_host
            .write_all(
                format!("{}\n", json!({"jsonrpc":"2.0","id":init["id"],"result":{}})).as_bytes(),
            )
            .await
            .expect("w");
        assert_eq!(read(&mut from_host).await["method"], "initialized");
        let start = read(&mut from_host).await;
        to_host
            .write_all(
                format!(
                    "{}\n",
                    json!({"jsonrpc":"2.0","id":start["id"],"result":{"thread":{"id":"t1"}}})
                )
                .as_bytes(),
            )
            .await
            .expect("w");

        // Nothing running: refused without touching the wire.
        assert!(
            steer(&steer_tx, "early")
                .await
                .await
                .expect("answer")
                .is_err()
        );

        prompt_tx.send("work".to_owned()).expect("prompt");
        let turn = read(&mut from_host).await;
        assert_eq!(turn["method"], "turn/start");
        to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","method":"turn/started","params":{"turn":{"id":"turn-1"}}})).as_bytes()).await.expect("w");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;

        // Codex rejects the steer (the turn changed): the caller learns it was not taken.
        let answer = steer(&steer_tx, "late").await;
        let request = read(&mut from_host).await;
        assert_eq!(request["method"], "turn/steer");
        to_host.write_all(format!("{}\n", json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32600,"message":"expected turn mismatch"}})).as_bytes()).await.expect("w");
        assert!(answer.await.expect("answer").is_err());

        // A message queued behind the turn survives Stop; Stop is a request naming the turn.
        prompt_tx.send("next".to_owned()).expect("queued");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        cancel_tx.send(()).expect("cancel");
        let interrupt = read(&mut from_host).await;
        assert_eq!(interrupt["method"], "turn/interrupt");
        assert!(interrupt.get("id").is_some_and(|id| !id.is_null()));
        assert_eq!(interrupt["params"]["turnId"], "turn-1");
        // Stop also closes the turn's background terminals.
        let clean = read(&mut from_host).await;
        assert_eq!(clean["method"], "thread/backgroundTerminals/clean");
        assert!(clean["params"]["threadId"].is_string());
        to_host.write_all(format!("{}\n{}\n", json!({"jsonrpc":"2.0","id":interrupt["id"],"result":{}}),
            json!({"jsonrpc":"2.0","method":"turn/completed","params":{"turn":{"id":"turn-1","status":"interrupted"}}})).as_bytes()).await.expect("w");
        let next = tokio::time::timeout(std::time::Duration::from_secs(2), read(&mut from_host))
            .await
            .expect("queued prompt still sent");
        assert_eq!(next["method"], "turn/start");
        assert_eq!(next["params"]["input"][0]["text"], "next");
        driver.abort();
    }

    /// Both protocols feed the same growing message; a step ends it.
    #[test]
    fn text_deltas_make_the_message_being_written() {
        let mut turn = Turn {
            busy: true,
            ..Turn::default()
        };
        let ctx = context(Kind::Codex, Arc::new(|| None));
        let codex = term();
        for (item, delta) in [("a", "One. Tw"), ("a", "o. Three"), ("b", "Next. ")] {
            let params = json!({"threadId": "t", "turnId": "u", "itemId": item, "delta": delta});
            let method = "item/agentMessage/delta";
            render_notification(&ctx, &codex, method, Some(&params), &mut turn);
            let output = codex.scrollback.lock().expect("lock");
            let shown = output.writing.text().to_owned();
            assert_eq!(
                shown,
                if item == "b" {
                    "Next."
                } else if delta == "One. Tw" {
                    "One."
                } else {
                    "One. Two."
                }
            );
        }
        let ctx = context(Kind::Acp, Arc::new(|| None));
        let acp = term();
        let update = |update: Value| json!({"sessionId": "s", "update": update});
        let chunk = |text: &str| {
            update(
                json!({"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": text}}),
            )
        };
        let mut hear = |params: Value| {
            render_notification(&ctx, &acp, "session/update", Some(&params), &mut turn);
            acp.scrollback
                .lock()
                .expect("lock")
                .writing
                .text()
                .to_owned()
        };
        assert_eq!(hear(chunk("One. ")), "One.");
        assert_eq!(hear(chunk("Two. ")), "One. Two.");
        assert_eq!(
            hear(update(json!({"sessionUpdate": "tool_call", "title": "ls"}))),
            ""
        );
        assert_eq!(hear(chunk("After. ")), "After.");
    }

    #[test]
    fn codex_error_notification_clears_busy() {
        let ctx = context(Kind::Codex, Arc::new(|| None));
        let mut turn = Turn {
            busy: true,
            ..Turn::default()
        };
        let term = term();
        render_notification(
            &ctx,
            &term,
            "error",
            Some(&json!({"error": {"message": "Individual quota reached. Resets in 23m27s."}})),
            &mut turn,
        );
        assert!(!turn.busy, "error notification must clear busy state");
    }

    #[tokio::test]
    async fn skip_all_permissions_sets_codex_app_server_and_auto_approves_acp() {
        let normal = codex_thread_start_params("C:/work", Some("o3"), false);
        assert!(normal.get("approvalPolicy").is_none());
        assert!(normal.get("sandbox").is_none());

        let skip = codex_thread_start_params("C:/work", Some("o3"), true);
        assert_eq!(skip["approvalPolicy"], "never");
        assert_eq!(skip["sandbox"], "danger-full-access");

        let mut ctx = context(Kind::Acp, Arc::new(|| None));
        ctx.skip_all_permissions = true;
        let req = json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "session/request_permission",
            "params": {
                "toolCall": { "kind": "Bash", "title": "Run tests" },
                "options": [
                    { "optionId": "opt-allow", "kind": "allow_once" },
                    { "optionId": "opt-deny", "kind": "reject_once" }
                ]
            }
        });
        let sent = answer_alone(&ctx, &req).await;
        assert_eq!(sent["id"], 99);
        assert_eq!(sent["result"]["outcome"]["outcome"], "selected");
        assert_eq!(sent["result"]["outcome"]["optionId"], "opt-allow");
    }

    /// Antigravity asks before each MCP tool, whatever its `--settings` allow (agy 1.6.3). Jake
    /// has nobody to ask, so Noyce's own tools are answered here, and only those, only for him.
    #[tokio::test]
    async fn jake_on_antigravity_may_use_noyces_tools_and_nothing_else() {
        let answer = async |talks: bool, name: &str, args: Value| {
            let mut ctx = context(Kind::Acp, Arc::new(|| None));
            ctx.talks = talks;
            let request = json!({
                "jsonrpc": "2.0", "id": 5, "method": "session/request_permission",
                "params": {
                    "toolCall": {"kind": "execute", "title": "MCP Tool noyce_jake", "name": name,
                        "args": args.clone(), "rawInput": args},
                    "options": [
                        {"optionId": "allow", "kind": "allow_once"},
                        {"optionId": "deny", "kind": "reject_once"}
                    ]
                }
            });
            let sent = answer_alone(&ctx, &request).await;
            sent["result"]["outcome"]["optionId"] == "allow"
        };
        let on = |server: &str| json!({"ServerName": server, "ToolName": "noyce_jake"});
        assert!(answer(true, "call_mcp_tool", on("noyce")).await);
        assert!(answer(true, "call_mcp_tool", on("noyce-jake")).await);
        assert!(!answer(true, "call_mcp_tool", on("other")).await);
        assert!(!answer(true, "call_mcp_tool", json!({})).await);
        assert!(!answer(true, "run_command", on("noyce")).await);
        assert!(!answer(false, "call_mcp_tool", on("noyce")).await);
        // A question to the person needs no OK in any chat; one of another server does.
        let ask = |server: &str| json!({"ServerName": server, "ToolName": "ask_question"});
        assert!(answer(false, "call_mcp_tool", ask("noyce")).await);
        assert!(answer(false, "call_mcp_tool", ask("noyce_6e89a083")).await);
        assert!(!answer(false, "call_mcp_tool", ask("noyce_other")).await);
        assert!(!answer(false, "call_mcp_tool", ask("other")).await);
        assert!(!answer(false, "run_command", ask("noyce")).await);
    }

    /// Antigravity's own settings start another Noyce as `noyce` (the installed one, under a
    /// development build), and the chat's tools came as `noyce-launch`: only those answer.
    #[tokio::test]
    async fn a_chat_with_its_own_tools_refuses_another_noyces() {
        let answer = async |refuse: bool, skip_all: bool, server: &str, tool: &str| {
            let mut ctx = context(Kind::Acp, Arc::new(|| None));
            ctx.refuse_listed = refuse;
            ctx.skip_all_permissions = skip_all;
            let args = json!({"ServerName": server, "ToolName": tool});
            let request = json!({
                "jsonrpc": "2.0", "id": 5, "method": "session/request_permission",
                "params": {
                    "toolCall": {"kind": "execute", "title": "MCP Tool", "name": "call_mcp_tool",
                        "args": args.clone(), "rawInput": args},
                    "options": [
                        {"optionId": "allow", "kind": "allow_once"},
                        {"optionId": "deny", "kind": "reject_once"}
                    ]
                }
            });
            let chosen =
                answer_alone(&ctx, &request).await["result"]["outcome"]["optionId"].clone();
            // Antigravity ends the turn at a refusal, so the agent is then told where to call.
            assert_eq!(ctx.refused.load(Ordering::Relaxed), chosen == "deny");
            chosen
        };
        // Also its question card, and in a project where nothing asks.
        assert_eq!(answer(true, false, "noyce", "ask_question").await, "deny");
        assert_eq!(answer(true, true, "noyce", "noyce_desktop").await, "deny");
        assert_eq!(
            answer(true, false, "noyce-launch", "ask_question").await,
            "allow"
        );
        assert_eq!(
            answer(true, true, "noyce-launch", "noyce_desktop").await,
            "allow"
        );
        assert_eq!(answer(true, true, "other", "x").await, "allow");
        // A chat whose tools are the listed ones keeps them.
        assert_eq!(answer(false, false, "noyce", "ask_question").await, "allow");
        assert!(USE_OWN.contains(crate::agent_tools::LAUNCH_KEY));
    }

    /// In a project the person trusts, Antigravity in a terminal is not asked before one of
    /// Noyce's tools. Through its protocol the question came to Noyce, which cancelled it when
    /// no console was open, and the turn ended without a word.
    #[tokio::test]
    async fn in_a_trusted_project_noyces_own_tools_are_not_asked_about() {
        let answer = async |trusted: bool, refuse: bool, name: &str, server: &str| {
            let mut ctx = context(Kind::Acp, Arc::new(|| None));
            ctx.trusted = trusted;
            ctx.refuse_listed = refuse;
            let args = json!({"ServerName": server, "ToolName": "noyce_desktop"});
            let request = json!({
                "jsonrpc": "2.0", "id": 5, "method": "session/request_permission",
                "params": {
                    "toolCall": {"kind": "execute", "title": "MCP Tool noyce_desktop",
                        "name": name, "args": args.clone(), "rawInput": args},
                    "options": [
                        {"optionId": "allow", "kind": "allow_once"},
                        {"optionId": "deny", "kind": "reject_once"}
                    ]
                }
            });
            answer_alone(&ctx, &request).await["result"]["outcome"].clone()
        };
        let allowed = json!({"outcome": "selected", "optionId": "allow"});
        for server in ["noyce", "noyce_6e89a083", "noyce-launch"] {
            assert_eq!(answer(true, false, "call_mcp_tool", server).await, allowed);
            // Where the person did not say so, it is asked, and nobody is there to answer here.
            assert_eq!(
                answer(false, false, "call_mcp_tool", server).await["outcome"],
                "cancelled"
            );
        }
        assert_eq!(
            answer(true, true, "call_mcp_tool", "noyce-launch").await,
            allowed
        );
        // Another Noyce's tools stay refused, and no other server or tool is free.
        assert_eq!(
            answer(true, true, "call_mcp_tool", "noyce").await["optionId"],
            "deny"
        );
        assert_eq!(
            answer(true, false, "call_mcp_tool", "other").await["outcome"],
            "cancelled"
        );
        assert_eq!(
            answer(true, false, "run_command", "noyce").await["outcome"],
            "cancelled"
        );
    }

    /// Antigravity takes no message during a turn, so nobody holds the other end of `steers`. The
    /// host then asked the closed channel without a pause and kept a processor busy.
    #[tokio::test]
    async fn a_host_that_waits_for_the_person_rests() {
        struct Counted(tokio::io::DuplexStream, Arc<std::sync::atomic::AtomicUsize>);
        impl tokio::io::AsyncRead for Counted {
            fn poll_read(
                mut self: std::pin::Pin<&mut Self>,
                cx: &mut std::task::Context<'_>,
                buf: &mut tokio::io::ReadBuf<'_>,
            ) -> std::task::Poll<std::io::Result<()>> {
                self.1.fetch_add(1, Ordering::Relaxed);
                std::pin::Pin::new(&mut self.0).poll_read(cx, buf)
            }
        }
        let looks = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut agent, host_in) = duplex(64 * 1024);
        let (prompts, prompt_rx) = mpsc::unbounded_channel();
        prompts.send("hello".to_owned()).expect("prompt");
        let (_cancel, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (steer, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        drop(steer);
        let driver = tokio::spawn(drive(
            context(Kind::Acp, Arc::new(|| None)),
            term(),
            BufReader::new(Counted(host_in, Arc::clone(&looks))),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut lines = BufReader::new(agent_in).lines();
        // Start, open and the one message: after its answer there is nothing left to do.
        for method in ["initialize", "session/new", "session/prompt"] {
            let line = lines.next_line().await.expect("io").expect("line");
            let asked: Value = serde_json::from_str(&line).expect("json");
            assert_eq!(asked["method"], method);
            let result = json!({"sessionId": "s1", "stopReason": "end_turn"});
            let reply = json!({"jsonrpc": "2.0", "id": asked["id"], "result": result});
            agent
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .expect("write");
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(!driver.is_finished());
        let looks = looks.load(Ordering::Relaxed);
        assert!(looks < 50, "it looked {looks} times with nothing to do");
        driver.abort();
    }

    /// Antigravity ends the turn when a request is refused (agy 1.6.3), so Jake said nothing. He
    /// is told to go on without it, but not for ever.
    #[tokio::test]
    async fn jake_goes_on_after_a_refusal_ended_his_turn() {
        async fn read(lines: &mut tokio::io::Lines<BufReader<tokio::io::DuplexStream>>) -> Value {
            let line =
                tokio::time::timeout(std::time::Duration::from_secs(5), lines.next_line()).await;
            serde_json::from_str(&line.expect("in time").expect("io").expect("line")).expect("json")
        }
        let (host_out, agent_in) = duplex(64 * 1024);
        let (mut agent, host_in) = duplex(64 * 1024);
        let (prompts, prompt_rx) = mpsc::unbounded_channel();
        let (_cancel, cancel_rx) = mpsc::unbounded_channel::<()>();
        let (_steer, steer_rx) = mpsc::unbounded_channel::<crate::Steer>();
        let mut ctx = context(Kind::Acp, Arc::new(|| None));
        ctx.talks = true;
        prompts.send("remind me".to_owned()).expect("prompt");
        let driver = tokio::spawn(drive(
            ctx,
            term(),
            BufReader::new(host_in),
            host_out,
            prompt_rx,
            cancel_rx,
            steer_rx,
            Arc::new(AtomicBool::new(false)),
            Arc::new(crate::PlanMode::default()),
        ));
        let mut lines = BufReader::new(agent_in).lines();
        for result in [json!({}), json!({"sessionId": "s1"})] {
            let id = read(&mut lines).await["id"].clone();
            let reply = json!({"jsonrpc": "2.0", "id": id, "result": result});
            agent
                .write_all(format!("{reply}\n").as_bytes())
                .await
                .expect("write");
        }
        let mut asked = Vec::new();
        for _ in 0..=super::MOST_NUDGES {
            let turn = read(&mut lines).await;
            assert_eq!(turn["method"], "session/prompt");
            asked.push(
                turn["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap()
                    .to_owned(),
            );
            let ask = json!({"jsonrpc": "2.0", "id": 9, "method": "session/request_permission",
                "params": {"toolCall": {"kind": "execute", "title": "ls", "name": "run_command"},
                    "options": [{"optionId": "allow", "kind": "allow_once"},
                        {"optionId": "deny", "kind": "reject_once"}]}});
            agent
                .write_all(format!("{ask}\n").as_bytes())
                .await
                .expect("write");
            assert_eq!(
                read(&mut lines).await["result"]["outcome"]["outcome"],
                "cancelled"
            );
            let done =
                json!({"jsonrpc": "2.0", "id": turn["id"], "result": {"stopReason": "cancelled"}});
            agent
                .write_all(format!("{done}\n").as_bytes())
                .await
                .expect("write");
        }
        assert_eq!(asked[0], "remind me");
        assert!(asked[1..].iter().all(|it| it == super::GO_ON));
        // Next is what the person says, not one more try.
        prompts.send("hello?".to_owned()).expect("prompt");
        let next = read(&mut lines).await;
        assert_eq!(next["params"]["prompt"][0]["text"], "hello?");
        driver.abort();
    }
}
