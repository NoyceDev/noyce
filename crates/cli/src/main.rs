//! Noyce CLI entry point (`SPEC §3.6`, `§4.6`).
//!
//! Provides read-only CLI commands:
//! - `noyce status`: live & recent agent sessions, state, model, surface.
//! - `noyce report`: usage & cost breakdown by project/agent/model + quota pools + Plan Value ROI.
//! - `noyce doctor`: environment diagnostics, detected agent roots, and network requirements.

#![allow(clippy::print_stdout, clippy::print_stderr)]

mod copies;
mod ctl;
mod daemon_log;
mod evals;
mod export;
mod integrate;
mod jake;
mod turn;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use noyce_core::pricing::calculate_plan_roi;
use noyce_ingest::ingest_all;
use noyce_platform::{attach_parent_console, default_db_path, discover_agent_roots, noyce_home};
use noyce_store::Database;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Parser, Debug)]
#[command(
    name = "noyce",
    version,
    about = "Noyce, the open-source Agentic Development Environment."
)]
struct Cli {
    /// Custom path to the SQLite database.
    #[arg(long, global = true)]
    db: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Show live and recent active agent sessions and current status.
    Status {
        /// Maximum number of sessions to display.
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Show token usage, API-equivalent spend, prompt cache savings, and quota pools.
    Report {
        /// Optional monthly subscription price in USD to calculate Plan Value ROI (e.g. 20.0).
        #[arg(long)]
        plan_usd: Option<f64>,
        /// Optional timeline range filter (`today`, `7d`, `30d`, `all`).
        #[arg(long, default_value = "all")]
        range: String,
    },
    /// Run diagnostic checks on local agent log directories and system environment.
    Doctor {
        /// List every network destination Noyce itself contacts, and whether this install uses it.
        #[arg(long)]
        network: bool,
        /// Output diagnostic report as JSON.
        #[arg(long)]
        json: bool,
        /// Evaluate headless server readiness (>= 2 GB free disk, git, ssh, RAM, secret backend).
        #[arg(long)]
        headless: bool,
    },
    /// Start the noyce background daemon and local web console.
    Daemon {
        /// Port to bind the local HTTP server to.
        #[arg(long, default_value_t = 41738)]
        port: u16,
        /// Open the web console in the default browser.
        #[arg(long)]
        open: bool,
        /// Run in headless server mode without GUI dependencies or opening a browser.
        #[arg(long, conflicts_with = "open")]
        headless: bool,
    },
    /// Update the noyce command to the newest version.
    Update {
        /// Go back to the version that ran before this one.
        #[arg(long)]
        back: bool,
        /// With --back: go back to the copy of your chats from before the update as well.
        #[arg(long, requires = "back")]
        with_copy: bool,
    },
    /// List the copies of your chats that Noyce keeps before an update, go back to one or delete one.
    Copies {
        #[command(subcommand)]
        action: Option<copies::CopiesAction>,
    },
    /// Install a downloaded update of the desktop app and check that it starts.
    #[command(hide = true)]
    UpdateInstall {
        /// The downloaded and verified package.
        #[arg(long)]
        package: PathBuf,
        /// Its SHA-256.
        #[arg(long)]
        sha256: String,
        /// The version in the package.
        #[arg(long)]
        to: String,
        /// The version that runs now.
        #[arg(long)]
        from: String,
        /// The noyce binary inside the installed app.
        #[arg(long)]
        app_binary: PathBuf,
        /// The person quits the app: do not leave it open afterwards.
        #[arg(long)]
        quitting: bool,
    },
    /// Convenience shortcut: start the daemon and open the local console in your browser.
    Console {
        /// Port to bind the local HTTP server to.
        #[arg(long, default_value_t = 41738)]
        port: u16,
    },
    /// Open the local console, starting the daemon when needed.
    Open {
        /// Port to bind the local HTTP server to.
        #[arg(long, default_value_t = 41738)]
        port: u16,
    },
    /// Backwards compatible alias for `noyce console`.
    #[command(hide = true)]
    Dashboard {
        /// Port to bind the local HTTP server to.
        #[arg(long, default_value_t = 41738)]
        port: u16,
    },
    /// Install noyce for your user. On Windows it also adds Desktop/Start Menu shortcuts and starts
    /// at sign-in; on macOS and Linux it copies `noyce` to ~/.local/bin only.
    Install,
    /// Remove what Noyce added outside its own folder: the Claude Code hooks, status line and MCP
    /// entry, and the `noyce` links on PATH. Prints how to remove the app for the way you installed it.
    /// Your chats, settings and projects in the Noyce data folder stay unless you pass --purge.
    Uninstall {
        /// Also delete the Noyce data folder (chats, settings, projects, logs). This cannot be undone.
        #[arg(long)]
        purge: bool,
    },
    /// Print this machine's sign-in sync code. Type it on your other computer to approve this
    /// machine there (for a VM or server you reach over SSH).
    SignInCode,
    /// Add or remove the optional Claude Code hooks (guardrail and phone approvals).
    Integrate {
        /// Agent to integrate (currently `claude`).
        agent: String,
        /// Remove noyce's hooks without changing other hooks.
        #[arg(long)]
        remove: bool,
        /// Do not install the approval hooks (phone and console approve/deny).
        #[arg(long)]
        no_approvals: bool,
        /// Also add (or with --remove, remove) the Noyce MCP server in Claude Code's user config
        /// (~/.claude.json), for Claude Code sessions started outside Noyce. Sessions Noyce
        /// starts get it without this.
        #[arg(long)]
        mcp: bool,
    },
    /// Run repeatable quality evaluations (reports only).
    Evals {
        #[command(subcommand)]
        action: evals::EvalsCommands,
    },
    /// Internal fail-open hook callback.
    #[command(hide = true)]
    Hook {
        /// Set by the per-launch settings Noyce passes to a Claude chat it starts.
        #[arg(long, hide = true)]
        launch: bool,
    },
    /// Opt in or out of exact limits read from a provider API with the agent's own sign-in.
    Limits {
        /// `enable`, `disable`, `status` or `check` (fetch once and print).
        action: String,
        /// Provider (`claude`, `codex` or `antigravity`).
        provider: String,
        /// With `enable claude`: do not run the official `claude` CLI to refresh an expiring sign-in.
        #[arg(long)]
        no_refresh: bool,
    },
    /// Opt Codex or Antigravity launches in or out of protocol mode, where approvals go to the
    /// console and phone instead of the terminal (off by default).
    ProtocolApprovals {
        /// `enable`, `disable` or `status`.
        action: String,
        /// Agent (`codex` or `antigravity`).
        agent: String,
    },
    /// Internal Claude Code status line: records account limits and prints them.
    #[command(hide = true)]
    Statusline {
        /// Where this Claude Code runs (`wsl:<distro>`); readings are kept per origin.
        #[arg(long)]
        origin: Option<String>,
    },
    /// Launch an agent in a workspace using an independently owned PTY session.
    Launch {
        /// Agent to launch: claude (or claude-code), codex, antigravity (or agy), opencode,
        /// terminal (or shell), or generic-cli:<program> for another CLI on your PATH.
        agent: String,
        /// Repository directory (defaults to current working directory).
        #[arg(short, long)]
        repo: Option<PathBuf>,
        /// Model identifier.
        #[arg(short, long)]
        model: Option<String>,
    },
    /// Stop an active agent session.
    Stop {
        /// Session ID to stop.
        session_id: String,
    },
    /// Attach to an active agent terminal session.
    Attach {
        /// Session ID to attach to.
        session_id: String,
    },
    /// List models reported by signed-in coding-agent CLI accounts.
    Models,
    /// Switch an ongoing session to another model using zero-token handoff.
    Switch {
        /// Session ID to switch.
        session_id: String,
        /// Target model identifier.
        #[arg(short, long)]
        model: String,
    },
    /// Queue a Claude Code or Codex session at its usage limit to continue when the limit
    /// resets: Noyce reopens it and sends one message asking the agent to continue. Noyce needs
    /// a recent reading at the limit. Antigravity sessions cannot be queued.
    Resume {
        /// Session ID to resume.
        session_id: String,
        /// Only `continue` (the default) is accepted: Noyce sends its own fixed message, so no
        /// chat text is stored while the session waits.
        #[arg(short, long)]
        prompt: Option<String>,
    },
    /// View or configure the model failover and routing policy.
    Policy {
        /// Set routing policy: ask_first, automatic, or deny_cross_provider.
        #[arg(long)]
        set: Option<String>,
    },
    /// Scriptable git worktree control against the running daemon.
    Worktree {
        #[command(subcommand)]
        action: ctl::WorktreeAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Scriptable session control against the running daemon.
    Session {
        #[command(subcommand)]
        action: ctl::SessionAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Scriptable worker orchestration control against the running daemon.
    Worker {
        #[command(subcommand)]
        action: ctl::WorkerAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Scriptable automation schedule control against the running daemon.
    Schedule {
        #[command(subcommand)]
        action: ctl::ScheduleAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Run a heavy command when no other one runs: noyce turn -- cargo test. Alone, it shows who
    /// runs and who waits. When Noyce is closed the command simply runs.
    Turn(turn::TurnArgs),
    /// Jake, the assistant that works on your tickets: what he does, and what waits for you.
    Jake {
        #[command(subcommand)]
        action: jake::JakeAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Scriptable target, profile, and task queries against the running daemon.
    Target {
        #[command(subcommand)]
        action: ctl::TargetAction,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Request a browser action in Noyce Desktop or its isolated headless Chromium fallback.
    Browser {
        #[command(flatten)]
        args: ctl::BrowserArgs,
        #[command(flatten)]
        opts: ctl::CtlGlobalOpts,
    },
    /// Sign this machine in to or out of your Noyce account, without the desktop app.
    Account {
        #[command(subcommand)]
        action: AccountAction,
    },
    /// Manage headless remote host identity, explicit enrollment, and revocation.
    Host {
        #[command(subcommand)]
        action: HostAction,
    },
    /// Manage Remote web console pairing and QR links for this host.
    Remote {
        #[command(subcommand)]
        action: RemoteAction,
    },
    /// Export or import passphrase-encrypted profile and secret bundles.
    Profile {
        #[command(subcommand)]
        action: ProfileAction,
    },
    /// Run the local MCP server for browser actions, session status, quota and handoff proposals.
    McpServer,
    /// Read a video or a recording on this computer: its frames, what changes in it and what is
    /// said. Needs ffmpeg; a transcript of speech needs whisper.cpp with a model.
    Media {
        #[command(subcommand)]
        action: MediaAction,
    },
    /// Internal: prints what a document says, or a picture inside it.
    #[command(hide = true)]
    ReadDocument {
        file: PathBuf,
        /// A file inside it to read instead, and again for one inside that.
        #[arg(long = "in", value_name = "NAME")]
        within: Vec<String>,
        /// A picture inside it.
        #[arg(long)]
        entry: Option<String>,
        /// The file is a picture: a PNG or JPEG of it.
        #[arg(long)]
        shown: bool,
        /// The same, only when an agent cannot open the file itself.
        #[arg(long)]
        copy: bool,
    },
    /// Internal session host process.
    #[command(hide = true)]
    PtyHost {
        session_id: String,
        agent: String,
        repo: PathBuf,
        model: Option<String>,
        #[arg(long)]
        resume_session: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long = "env")]
        env: Vec<String>,
    },
}

/// The app's own commands are deep futures: one that an agent sends through several others came
/// to 2 MB, all a thread has by default, and running out ends the daemon. Reserved, not used.
fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(8 * 1024 * 1024)
        .build()
}

/// `noyce media`: times are written like `0:01.25`, or in seconds.
#[derive(Debug, clap::Subcommand)]
enum MediaAction {
    /// Save the frame shown at a time at full size, and print where it is.
    Frame {
        file: String,
        #[arg(value_parser = moment)]
        time: u64,
        /// Where to save it, as a png file.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Look closer at a part: save sheets of its frames and print what changes in it.
    Look {
        file: String,
        /// Where the part starts.
        #[arg(long, value_parser = moment, default_value = "0")]
        from: u64,
        /// Where it ends; the end of the video when left out.
        #[arg(long, value_parser = moment)]
        to: Option<u64>,
        /// Seconds between two frames on the sheets.
        #[arg(long, value_parser = moment)]
        every: Option<u64>,
        /// Folder to save the sheets in.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Read all of it: save sheets, what changes and a transcript, and print where the text is.
    Read {
        file: String,
        /// Folder to save them in.
        #[arg(long)]
        out: Option<PathBuf>,
    },
}

fn moment(text: &str) -> Result<u64, String> {
    noyce_core::media::moment(text)
        .ok_or_else(|| "write a time like 0:01.25, or seconds like 1.25".to_owned())
}

async fn cmd_media(action: MediaAction) -> Result<()> {
    use noyce_daemon::media;
    let done = match action {
        MediaAction::Frame { file, time, out } => {
            let file = media::named(&file).map_err(anyhow::Error::msg)?;
            let saved = media::save_frame(&file, time, out.as_deref()).await;
            saved.map(|(path, drawn)| {
                let at = noyce_core::media::clock(drawn);
                format!("{}\nThis frame is on screen from {at}.", path.display())
            })
        }
        MediaAction::Look {
            file,
            from,
            to,
            every,
            out,
        } => {
            let file = media::named(&file).map_err(anyhow::Error::msg)?;
            media::save_look(&file, (from, to), every, out.as_deref()).await
        }
        MediaAction::Read { file, out } => {
            let file = media::named(&file).map_err(anyhow::Error::msg)?;
            let saved = media::save_all(&file, out.as_deref()).await;
            saved.map(|path| path.display().to_string())
        }
    };
    println!("{}", done.map_err(anyhow::Error::msg)?.trim_end());
    Ok(())
}

/// The daemon ended because a new version is in its place.
static START_AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn main() -> Result<()> {
    let runtime = runtime()?;
    let result = runtime.block_on(run());
    end(runtime);
    if START_AGAIN.load(std::sync::atomic::Ordering::Relaxed) {
        // An error, so that a service manager starts it when it could not start itself.
        noyce_platform::executables::start_again().context("Noyce could not start again")?;
    }
    result
}

/// Ends without waiting for background work such as reading a long history. Dropping the runtime
/// would wait for it however long it takes, and the daemon then outlived Ctrl+C and a stop
/// signal. SQLite undoes a write that is cut off.
fn end(runtime: tokio::runtime::Runtime) {
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
}

async fn run() -> Result<()> {
    if !matches!(
        std::env::args().nth(1).as_deref(),
        Some("daemon" | "pty-host" | "hook" | "statusline" | "update-install")
    ) {
        attach_parent_console();
    }
    // Remembers where this program is, before an update can put another in its place.
    let _ = noyce_platform::executables::own_program();
    noyce_platform::keep_handles_private();
    noyce_store::measure_free_space_with(noyce_platform::disk_free_bytes);

    let exe_is_installer = std::env::current_exe()
        .ok()
        .and_then(|p| {
            p.file_stem()
                .map(|s| s.to_string_lossy().to_ascii_lowercase())
        })
        .is_some_and(|name| name.contains("install") || name.contains("setup"));

    let cli = Cli::parse();
    if !matches!(
        std::env::args().nth(1).as_deref(),
        Some("hook" | "statusline" | "pty-host" | "mcp-server")
    ) {
        let note = match noyce_platform::migrate_legacy_home() {
            Ok(noyce_platform::home_migration::HomeMigration::Deferred { from }) => Some(format!(
                "Noyce did not move your data from {} yet: an older version is still running from that folder. \
                 Quit it from its tray or menu bar icon, then start Noyce again to finish.",
                from.display()
            )),
            Ok(_) => None,
            Err(error) => Some(error.to_string()),
        };
        if let Some(note) = note {
            eprintln!("{note}");
            // The daemon repeats it in its own log, where the app's users can find it.
            let _ = MIGRATION_NOTE.set(note);
        }
    }
    // Absolute before a long-lived command leaves the folder it was started from.
    let db_path = cli.db.unwrap_or_else(default_db_path);
    let db_path = std::path::absolute(&db_path).unwrap_or(db_path);
    let default_cmd = if exe_is_installer {
        Commands::Install
    } else {
        Commands::Console { port: 41738 }
    };
    let command = cli.command.unwrap_or(default_cmd);

    match command {
        Commands::Status { limit } => cmd_status(&db_path, limit),
        Commands::Report { plan_usd, range } => cmd_report(&db_path, plan_usd, &range),
        Commands::Doctor {
            network,
            json,
            headless,
        } => cmd_doctor(&db_path, network, json, headless).await,
        Commands::Daemon {
            port,
            open,
            headless,
        } => cmd_daemon(&db_path, port, open, headless).await,
        Commands::Console { port } => cmd_daemon(&db_path, port, true, false).await,
        Commands::Open { port } => cmd_daemon(&db_path, port, true, false).await,
        Commands::Dashboard { port } => cmd_daemon(&db_path, port, true, false).await,
        Commands::Update { back, with_copy } => {
            noyce_daemon::update::install::update_command(back, |copy| {
                with_copy || copies::wanted(copy)
            })
            .await
            .map(|said| println!("{said}"))
            .map_err(anyhow::Error::msg)
        }
        Commands::Copies { action } => copies::run(&db_path, action),
        Commands::UpdateInstall {
            package,
            sha256,
            to,
            from,
            app_binary,
            quitting,
        } => {
            let done = noyce_daemon::update::install::run(noyce_daemon::update::install::Job {
                package,
                sha256,
                version: to,
                from,
                exe: app_binary,
                quitting,
            })
            .await;
            std::process::exit(i32::from(!done));
        }
        Commands::Install => cmd_install(&db_path),
        Commands::SignInCode => noyce_daemon::sign_in_sync_code()
            .map(|code| println!("This machine's sign-in sync code: {code}\nType it on the computer that approves this machine, under Settings > Machines > Sign-in sync."))
            .map_err(anyhow::Error::msg),
        Commands::Uninstall { purge } => cmd_uninstall(purge),
        Commands::Integrate {
            agent,
            remove,
            no_approvals,
            mcp,
        } => cmd_integrate(&agent, remove, !no_approvals, mcp),
        Commands::Evals { action } => Box::pin(evals::run(action)).await,
        Commands::Hook { launch } => cmd_hook(launch),
        Commands::Limits {
            action,
            provider,
            no_refresh,
        } => cmd_limits(&action, &provider, no_refresh, &db_path).await,
        Commands::ProtocolApprovals { action, agent } => cmd_protocol_approvals(&action, &agent),
        Commands::Statusline { origin } => {
            cmd_statusline(origin.as_deref());
            Ok(())
        }
        Commands::Launch { agent, repo, model } => cmd_launch(&agent, repo, model).await,
        Commands::Stop { session_id } => cmd_stop(&session_id, &db_path).await,
        Commands::Attach { session_id } => cmd_attach(&session_id).await,
        Commands::Models => cmd_models().await,
        Commands::Switch { session_id, model } => cmd_switch(&session_id, &model, &db_path).await,
        Commands::Resume { session_id, prompt } => cmd_resume(&session_id, prompt, &db_path).await,
        Commands::Policy { set } => cmd_policy(set, &db_path).await,
        Commands::Worktree { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Worktree(action), opts).await)
        }
        Commands::Session {
            action: ctl::SessionAction::Export(args),
            opts,
        } => exit_ctl(export::run(args, opts).await),
        Commands::Session { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Session(action), opts).await)
        }
        Commands::Worker { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Worker(action), opts).await)
        }
        Commands::Turn(args) => exit_ctl(turn::run(args).await),
        Commands::Jake { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Jake(action), opts).await)
        }
        Commands::Schedule { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Schedule(action), opts).await)
        }
        Commands::Target { action, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Target(action), opts).await)
        }
        Commands::Browser { args, opts } => {
            exit_ctl(ctl::run_ctl(ctl::CtlCommand::Browser(args), opts).await)
        }
        Commands::Account { action } => cmd_account(action).await,
        Commands::Host { action } => cmd_host(action).await,
        Commands::Remote { action } => cmd_remote(action).await,
        Commands::Profile { action } => cmd_profile(&db_path, action),
        Commands::McpServer => {
            let db = noyce_store::Database::open(&db_path)?;
            let shared = std::sync::Arc::new(tokio::sync::Mutex::new(db));
            noyce_daemon::mcp_server::run_stdio(&shared)
                .await
                .map_err(Into::into)
        }
        Commands::Media { action } => cmd_media(action).await,
        Commands::ReadDocument {
            file,
            within,
            entry,
            shown,
            copy,
        } => {
            use noyce_daemon::documents::{CANNOT, Piece, extract};
            let piece = match &entry {
                Some(entry) => Piece::Entry(entry),
                None if shown => Piece::Shown,
                None if copy => Piece::Copy,
                None => Piece::Words,
            };
            let read = extract(&file, &within, piece).map_err(|why| anyhow::anyhow!("{CANNOT}{why}"))?;
            std::io::Write::write_all(&mut std::io::stdout(), &read).map_err(Into::into)
        }
        Commands::PtyHost {
            session_id,
            agent,
            repo,
            model,
            resume_session,
            effort,
            env,
        } => {
            // `repo` stays as given: absolute from the daemon and `noyce launch`, or an ssh:// label.
            leave_start_folder();
            cmd_pty_host(
                &db_path,
                &session_id,
                &agent,
                &repo,
                model.as_deref(),
                resume_session.as_deref(),
                effort.as_deref(),
                &env,
            )
            .await
        }
    }
}

/// Data-folder migration problem, repeated in the daemon's log.
static MIGRATION_NOTE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Moves a long-lived process (the daemon, a session host) and everything it starts into the
/// data folder, so it never holds the folder it was started from: a terminal's folder, or the
/// install folder that shortcuts start in. Path arguments must be absolute before this.
fn leave_start_folder() {
    let home = noyce_home();
    if !home.is_absolute() {
        return;
    }
    if let Err(error) =
        std::fs::create_dir_all(&home).and_then(|()| std::env::set_current_dir(&home))
    {
        tracing::warn!(%error, "could not leave the folder Noyce was started from");
    }
}

fn exit_ctl(code: i32) -> Result<()> {
    if code == ctl::EXIT_OK {
        Ok(())
    } else {
        std::process::exit(code);
    }
}

fn cmd_hook(launch: bool) -> Result<()> {
    use std::io::Read as _;
    let mut input = String::new();
    if std::io::stdin()
        .take(1024 * 1024)
        .read_to_string(&mut input)
        .is_err()
    {
        return Ok(());
    }
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&input) else {
        return Ok(());
    };
    match payload.get("hook_event_name").and_then(|e| e.as_str()) {
        Some("PermissionRequest") => {
            if !launch && launch_hook_present() {
                // Noyce started this chat with its own hook; it answers, so this one stays out.
                return Ok(());
            }
            hook_permission_request(&payload);
            return Ok(());
        }
        Some("Notification") => {
            hook_notification(&payload);
            return Ok(());
        }
        Some("SubagentStop") => {
            if let Some(text) = noyce_core::suggestion::from_claude_hook(&payload) {
                tell_host("/suggestion", &serde_json::json!({"text": text}));
            }
            return Ok(());
        }
        Some("MessageDisplay") => {
            if let Some(piece) = noyce_core::writing::from_claude_hook(&payload) {
                tell_host("/writing", &serde_json::json!(piece));
            }
            return Ok(());
        }
        _ => {}
    }
    let Some(id) = payload
        .get("session_id")
        .and_then(|id| id.as_str())
        .map(str::to_owned)
    else {
        return Ok(());
    };

    let session_key = format!("claude-code:{id}");

    // Invariant 3: Fail open. Check whether daemon is alive and blocked-sessions.json is fresh (< 30s)
    let block_file = noyce_home().join("blocked-sessions.json");
    let is_stale = match std::fs::metadata(&block_file) {
        Ok(meta) => match meta.modified() {
            Ok(mtime) => match std::time::SystemTime::now().duration_since(mtime) {
                Ok(elapsed) => elapsed > std::time::Duration::from_secs(30),
                Err(_) => false,
            },
            Err(_) => true,
        },
        Err(_) => true,
    };

    // If file is stale or absent, fail open immediately
    if is_stale {
        return Ok(());
    }

    let Ok(raw) = std::fs::read(&block_file) else {
        return Ok(());
    };
    let Ok(blocked) = serde_json::from_slice::<Vec<String>>(&raw) else {
        return Ok(());
    };
    if blocked.iter().any(|session| session == &session_key) {
        eprintln!(
            "noyce guardrail: session threshold reached. Remove or raise the rule to continue."
        );
        std::process::exit(2);
    }
    Ok(())
}

/// Whether the chat running this hook was started by Noyce with the per-launch approval hook,
/// which then answers in place of a hook from `noyce integrate claude`. The flag comes with
/// the agent process, so it holds whichever Noyce home this hook reads (WSL included).
fn launch_hook_present() -> bool {
    std::env::var(noyce_pty::agent_tools::LAUNCH_HOOK_ENV).as_deref() == Ok("1")
}

/// Hands what a Claude Code hook heard (the message it suggests next, a piece of the reply it is
/// writing) to the host of its chat, which keeps it in memory. Every failure is silent: it is then
/// not shown in Noyce.
fn tell_host(path: &str, body: &serde_json::Value) {
    use noyce_daemon::approvals::client::{Endpoint, REPLY_BUDGET, call};
    let Some(host) = std::env::var(noyce_pty::agent_tools::SESSION_ENV)
        .ok()
        .and_then(|id| noyce_pty::load_session_record(&id).ok())
    else {
        return;
    };
    let _ = call(
        &Endpoint {
            port: host.port,
            token: host.token,
        },
        "POST",
        path,
        Some(body),
        REPLY_BUDGET,
    );
}

/// `PermissionRequest` hook: ask the daemon whether a phone or the console can answer.
///
/// Prints a decision only when one arrives in time. Every other path (no daemon, slow
/// daemon, nobody watching, timeout, error) prints nothing and exits 0, so Claude shows its
/// own prompt (invariants 3 and 7). Nothing is ever allowed by default.
fn hook_permission_request(payload: &serde_json::Value) {
    use noyce_core::approval::{self, Decision};
    use noyce_daemon::approvals::client::{Endpoint, REPLY_BUDGET, call};
    let (Some(session), Some(tool)) = (
        payload.get("session_id").and_then(|v| v.as_str()),
        payload.get("tool_name").and_then(|v| v.as_str()),
    ) else {
        return;
    };
    let Some(endpoint) = Endpoint::from_daemon_info() else {
        return;
    };
    let tool_input = payload
        .get("tool_input")
        .unwrap_or(&serde_json::Value::Null);
    // A question goes to a card only when every part of it translates; otherwise Claude
    // asks in its own terminal.
    let asking = tool == noyce_core::question::CLAUDE_TOOL;
    let questions = if asking {
        match noyce_core::question::claude_questions(tool_input) {
            Some(questions) => questions,
            None => return,
        }
    } else {
        Vec::new()
    };
    let summary = approval::summarize_tool(tool, tool_input);
    // The file an edit writes, as given, so a trusted project answers only edits inside it.
    // The daemon reads its real path: nothing here touches the disk before the connect budget.
    let paths: Vec<&str> = ["file_path", "notebook_path"]
        .iter()
        .filter_map(|key| tool_input.get(*key).and_then(|v| v.as_str()))
        .collect();
    // Noyce's id for the chat, so the console and phone can put the card in it.
    let session = format!("claude-code:{session}");
    let request = serde_json::json!({
        "agent": "claude-code", "session_id": session, "tool": tool, "summary": summary,
        "questions": questions, "paths": paths,
    });
    let Some(created) = call(
        &endpoint,
        "POST",
        "/api/v1/approvals",
        Some(&request),
        REPLY_BUDGET,
    ) else {
        return;
    };
    let Some(id) = created.get("id").and_then(|v| v.as_str()).filter(|id| {
        created.get("hold") == Some(&serde_json::Value::Bool(true)) && approval::valid_id(id)
    }) else {
        return;
    };
    let wait = std::time::Duration::from_secs(approval::HOLD_SECS + 5);
    let path = format!("/api/v1/approvals/{id}/wait");
    let (reply_tx, reply_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = reply_tx.send(call(&endpoint, "GET", &path, None, wait));
    });
    let mut transcript = TranscriptWatch::new(payload.get("transcript_path"));
    let reply = loop {
        match reply_rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(reply) => break reply,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                // Answered at the terminal: stop waiting. Exiting closes the socket, which
                // cancels the request in the daemon. Claude keeps its own result.
                if transcript.answered() {
                    std::process::exit(0);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break None,
        }
    };
    let outcome = reply
        .as_ref()
        .and_then(|r| r.get("outcome").and_then(|v| v.as_str()));
    if asking {
        // Only answers that came back are sent on; anything else leaves Claude's own dialog.
        let answers = reply
            .as_ref()
            .and_then(|r| r.get("answers"))
            .and_then(|a| {
                serde_json::from_value::<Vec<noyce_core::question::Answer>>(a.clone()).ok()
            })
            .and_then(|a| noyce_core::question::validate(&questions, &a));
        match (outcome, answers) {
            (Some("allow"), Some(answers)) => println!(
                "{}",
                noyce_core::question::claude_answer_output(tool_input, &answers)
            ),
            (Some("deny"), _) => println!("{}", approval::claude_hook_output(Decision::Deny)),
            _ => {}
        }
        return;
    }
    match outcome {
        Some("allow") => println!("{}", approval::claude_hook_output(Decision::Allow)),
        Some("deny") => println!("{}", approval::claude_hook_output(Decision::Deny)),
        _ => {}
    }
}

/// Follows the agent transcript from where it was when the prompt appeared.
struct TranscriptWatch {
    path: Option<PathBuf>,
    offset: u64,
}

impl TranscriptWatch {
    fn new(path: Option<&serde_json::Value>) -> Self {
        let path = path.and_then(|v| v.as_str()).map(PathBuf::from);
        let offset = path
            .as_ref()
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(0, |meta| meta.len());
        Self { path, offset }
    }

    /// True once a tool result was appended after the prompt appeared.
    fn answered(&mut self) -> bool {
        use std::io::Seek as _;
        let Some(path) = &self.path else { return false };
        let Ok(mut file) = std::fs::File::open(path) else {
            return false;
        };
        let len = file.metadata().map_or(0, |meta| meta.len());
        if len <= self.offset || file.seek(std::io::SeekFrom::Start(self.offset)).is_err() {
            return false;
        }
        let mut chunk = Vec::new();
        if file.take(256 * 1024).read_to_end(&mut chunk).is_err() {
            return false;
        }
        self.offset += chunk.len() as u64;
        noyce_core::approval::transcript_shows_answer(&String::from_utf8_lossy(&chunk))
    }
}

/// `Notification` hook for permission prompts: detection only, no decision.
fn hook_notification(payload: &serde_json::Value) {
    use noyce_daemon::approvals::client::{Endpoint, REPLY_BUDGET, call};
    if payload.get("notification_type").and_then(|v| v.as_str()) != Some("permission_prompt") {
        return;
    }
    let (Some(session), Some(endpoint)) = (
        payload.get("session_id").and_then(|v| v.as_str()),
        Endpoint::from_daemon_info(),
    ) else {
        return;
    };
    let _ = call(
        &endpoint,
        "POST",
        "/api/v1/approvals/notify",
        Some(&serde_json::json!({"session_id": session})),
        REPLY_BUDGET,
    );
}

fn cmd_protocol_approvals(action: &str, agent: &str) -> Result<()> {
    match action {
        "enable" | "disable" => {
            noyce_pty::protocol_host::set_protocol_approvals(agent, action == "enable")?;
            println!(
                "{agent} protocol approvals {action}d. New and resumed {agent} sessions {} run through the agent's JSON-RPC protocol in a plain-text terminal; approvals are answered from the console or phone and anything unanswered is cancelled.",
                if action == "enable" {
                    "will"
                } else {
                    "will not"
                }
            );
        }
        "status" => println!(
            "{agent} protocol approvals {}",
            if noyce_pty::protocol_host::protocol_approvals_enabled(agent) {
                "enabled"
            } else {
                "disabled"
            }
        ),
        _ => anyhow::bail!("action must be enable, disable or status"),
    }
    Ok(())
}

/// What turning on exact limits can risk, as the Exact limits setting says it.
fn limits_risk(name: &str) -> String {
    format!(
        "Noyce, not {name}'s own app, uses your {name} sign-in for this. The provider may not allow that, and it could affect your account. Without it, Noyce estimates your limits."
    )
}

async fn cmd_limits(
    action: &str,
    provider: &str,
    no_refresh: bool,
    db_path: &std::path::Path,
) -> Result<()> {
    use noyce_daemon::vendor_limits;
    anyhow::ensure!(
        vendor_limits::PROVIDERS.contains(&provider),
        "supported providers: {}",
        vendor_limits::PROVIDERS.join(", ")
    );
    match action {
        "enable" | "disable" => {
            vendor_limits::set_enabled(provider, action == "enable")?;
            if provider == "claude" && action == "enable" {
                vendor_limits::set_refresh_enabled(!no_refresh)?;
            }
            println!(
                "{provider} API limits {action}d. When enabled, Noyce reads {provider}'s local sign-in only to request your limits from the provider every minute; the token is never stored or logged."
            );
            if action == "enable"
                && let Some(source) = vendor_limits::source(provider)
            {
                println!("{}", limits_risk(source.name));
            }
            if provider == "claude" && action == "enable" {
                println!(
                    "{}",
                    if no_refresh {
                        "Sign-in refresh is off: run `claude` in a terminal when the sign-in expires."
                    } else {
                        "When the sign-in is about to expire, Noyce runs the official `claude auth status` in the background to refresh it (no model usage). Use `--no-refresh` to turn this off."
                    }
                );
            }
        }
        "status" => {
            println!(
                "{provider} API limits {}",
                if vendor_limits::enabled(provider) {
                    "enabled"
                } else {
                    "disabled"
                }
            );
            if provider == "claude" && vendor_limits::enabled(provider) {
                println!(
                    "claude sign-in refresh {}",
                    if vendor_limits::refresh_enabled(provider) {
                        "on"
                    } else {
                        "off"
                    }
                );
            }
        }
        "check" => {
            let outcome = vendor_limits::check(provider).await;
            let db = std::sync::Arc::new(tokio::sync::Mutex::new(Database::open(db_path)?));
            vendor_limits::record_outcome(&db, provider, outcome.clone()).await;
            if let Some(info) = noyce_daemon::read_daemon_info()
                && let Ok(client) = reqwest::Client::builder()
                    .timeout(std::time::Duration::from_millis(500))
                    .build()
            {
                let _ = client
                    .post(format!(
                        "http://127.0.0.1:{}/api/v1/limits/changed",
                        info.port
                    ))
                    .bearer_auth(info.token)
                    .send()
                    .await;
            }
            match outcome {
                Ok(quota) if quota.is_empty() => {
                    println!("{provider}: signed in, but no limit windows reported")
                }
                Ok(quota) => {
                    for pool in quota {
                        let origin = pool
                            .origin
                            .strip_prefix("wsl:")
                            .map(|distro| format!(" (WSL {distro})"))
                            .unwrap_or_default();
                        println!(
                            "{provider}{origin} {} {:?}: {:.0}% left{}",
                            pool.limit_id,
                            pool.window,
                            100.0 - pool.used_pct,
                            pool.resets_at
                                .map(|at| format!(
                                    ", resets {}",
                                    at.with_timezone(&chrono::Local).format("%a %H:%M")
                                ))
                                .unwrap_or_default()
                        );
                    }
                }
                Err(reason) => println!("{provider}: {reason}"),
            }
        }
        _ => anyhow::bail!("action must be enable, disable, status or check"),
    }
    Ok(())
}

/// Fail open: any problem prints nothing, so Claude Code's status line never breaks.
fn cmd_statusline(origin: Option<&str>) {
    use std::io::Read as _;
    let mut input = Vec::new();
    if std::io::stdin()
        .take(1024 * 1024)
        .read_to_end(&mut input)
        .is_err()
    {
        return;
    }
    let Some(limits) = serde_json::from_slice::<serde_json::Value>(&input)
        .ok()
        .and_then(|status| status.get("rate_limits").cloned())
    else {
        return;
    };
    // Persist only the limits, never the session, cwd or cost fields of the status input.
    let origin = origin
        .filter(|o| noyce_ingest::valid_limits_origin(o))
        .unwrap_or("");
    let record = serde_json::json!({
        "observed_at": chrono::Utc::now().to_rfc3339(),
        "rate_limits": limits,
        "origin": origin,
    });
    let path = noyce_home().join(noyce_ingest::claude_limits_file(origin));
    let temp = path.with_extension("json.tmp");
    if std::fs::create_dir_all(noyce_home()).is_ok()
        && std::fs::write(&temp, record.to_string()).is_ok()
    {
        let _ = std::fs::rename(&temp, &path);
    }
    let window = |key: &str, label: &str| {
        let used = limits.get(key)?.get("used_percentage")?.as_f64()?;
        Some(format!(
            "{label} {:.0}% left",
            (100.0 - used).clamp(0.0, 100.0)
        ))
    };
    let line: Vec<_> = [window("five_hour", "5h"), window("seven_day", "week")]
        .into_iter()
        .flatten()
        .collect();
    println!("{}", line.join(" · "));
}

/// Noyce owns the status line only when it (or Gnomcode before the rename) installed it.
fn is_noyce_status_line(settings: &serde_json::Value) -> bool {
    settings
        .pointer("/statusLine/command")
        .and_then(|command| command.as_str())
        .is_some_and(noyce_core::integration::is_own_status_line)
}

fn cmd_integrate(agent: &str, remove: bool, approvals: bool, mcp: bool) -> Result<()> {
    anyhow::ensure!(
        agent == "claude",
        "Only Claude Code needs this step: run `noyce integrate claude`. Noyce reads Codex, Antigravity and OpenCode without it."
    );
    // A WSL distro integrated from Windows tags its readings, so they never overwrite the host's.
    // A tag that cannot be used fails before anything is written: falling back to no tag would
    // send this distro's limits onto the host's card.
    let origin_arg = match noyce_core::env::var("STATUS_ORIGIN") {
        Ok(origin) if !origin.is_empty() => {
            anyhow::ensure!(
                noyce_ingest::valid_limits_origin(&origin),
                "Cannot keep Claude limits apart for \"{}\": a WSL distro name may use only letters, digits, dot, dash and underscore, up to 64 characters. Rename the distro with `wsl --export` and `wsl --import`, then set it up again.",
                origin.strip_prefix("wsl:").unwrap_or(&origin)
            );
            Some(origin)
        }
        _ => None,
    };
    let custom_dir = noyce_core::env::user_dir("CLAUDE_CONFIG_DIR");
    let home = noyce_platform::user_home_dir();
    let config_dir = custom_dir.clone().unwrap_or_else(|| home.join(".claude"));
    std::fs::create_dir_all(&config_dir)?;
    let path = config_dir.join("settings.json");
    let mut settings: serde_json::Value = if path.exists() {
        serde_json::from_slice(&std::fs::read(&path)?)
            .context("Claude settings contain invalid JSON")?
    } else {
        serde_json::json!({})
    };
    anyhow::ensure!(
        settings.is_object(),
        "Claude settings must be a JSON object"
    );
    // Integrating a WSL distro from Windows writes the interop path the distro can run.
    let exe = match noyce_core::env::var("HOOK_EXE") {
        Ok(path) if !path.trim().is_empty() => path,
        _ => noyce_platform::executables::hook_launcher(&std::env::current_exe()?)
            .to_string_lossy()
            .into_owned(),
    };
    // Hooks that name a program in a folder that goes away fail silently once it is gone.
    anyhow::ensure!(
        remove || !noyce_core::integration::is_transient_program(&exe),
        "This Noyce runs from a temporary folder ({exe}), so hooks set up from it would stop working when it goes away. Install Noyce first (move Noyce to Applications, or install it with npm), then run this again."
    );
    // Gnomcode-era MCP tool choices keep applying under the new name. Only setting up changes
    // agent settings; Noyce starting never does (invariant 2).
    noyce_core::integration::rewrite_legacy_claude_settings(
        &mut settings,
        |_: &std::path::Path| false,
        None,
    );
    integrate::apply_hooks(&mut settings, &exe, remove, approvals)?;
    let mcp_change = if mcp {
        // Older versions wrote the entry into settings.json, which Claude Code never reads
        // MCP servers from: drop it, and register in the user config Claude Code does read.
        integrate::apply_mcp_server(&mut settings, &exe, true)?;
        let user_config =
            noyce_core::integration::claude_user_config_path(custom_dir.as_deref(), &home);
        Some((integrate_user_mcp(&user_config, &exe, remove)?, user_config))
    } else {
        None
    };
    let status_line = if remove {
        if is_noyce_status_line(&settings) {
            settings
                .as_object_mut()
                .context("Claude settings must be a JSON object")?
                .remove("statusLine");
        }
        "removed"
    } else if settings.get("statusLine").is_none() || is_noyce_status_line(&settings) {
        let origin = origin_arg
            .as_deref()
            .map(|o| format!(" --origin {o}"))
            .unwrap_or_default();
        settings["statusLine"] = serde_json::json!({"type": "command", "command": format!("\"{exe}\" statusline{origin}")});
        "installed"
    } else {
        "skipped: you already have a custom status line, so Claude limits stay unavailable"
    };
    // Keep the first backup: it holds the person's settings from before Noyce, and setting up
    // again (say, to upgrade a WSL distro) must not replace it with a copy Noyce already changed.
    let backup = config_dir.join("settings.json.noyce.bak");
    let gnomcode_backup = config_dir.join("settings.json.gnomcode.bak");
    if path.exists() && !backup.exists() && !gnomcode_backup.exists() {
        std::fs::copy(&path, &backup)?;
    }
    std::fs::write(&path, serde_json::to_vec_pretty(&settings)?)?;
    println!(
        "Claude Code guardrail hook {}. Limits status line {status_line}.",
        if remove { "removed" } else { "installed" }
    );
    if let Some((change, path)) = mcp_change {
        println!("{}", change.describe(&path));
    }
    if !remove {
        println!(
            "{}",
            if approvals {
                "Phone and console approvals installed. They wait only while a paired phone or the console is available; otherwise Claude's own prompt appears. Use --no-approvals to skip."
            } else {
                "Phone and console approvals not installed (--no-approvals)."
            }
        );
    }
    Ok(())
}

/// Undoes what Noyce set up outside its data folder, then says how to remove the program itself.
fn cmd_uninstall(purge: bool) -> Result<()> {
    let home = noyce_platform::user_home_dir();
    let claude_dir =
        noyce_core::env::user_dir("CLAUDE_CONFIG_DIR").unwrap_or_else(|| home.join(".claude"));
    if claude_dir.join("settings.json").exists() {
        if let Err(error) = cmd_integrate("claude", true, true, true) {
            eprintln!(
                "Could not remove Noyce from Claude Code's settings: {error:#}. Run `noyce integrate claude --remove --mcp` after fixing the file."
            );
        }
    } else {
        println!("Claude Code has no settings file; nothing of Noyce's to remove there.");
    }

    // Links and copies of `noyce` that Noyce itself created. A link elsewhere, or someone else's
    // program with the same name, is left alone.
    #[cfg(unix)]
    for link in [
        home.join(".local/bin/noyce"),
        PathBuf::from("/usr/local/bin/noyce"),
    ] {
        let Ok(meta) = std::fs::symlink_metadata(&link) else {
            continue;
        };
        let ours = if meta.file_type().is_symlink() {
            std::fs::read_link(&link)
                .map(|target| {
                    let t = target.to_string_lossy();
                    t.contains("Noyce.app/")
                        || t.contains("noyce-desktop")
                        || t.contains("/.local/share/noyce")
                })
                .unwrap_or(false)
        } else {
            // `noyce install` copies the binary to ~/.local/bin.
            link.starts_with(home.join(".local/bin"))
        };
        if !ours {
            println!(
                "Left {} alone: it is not a link Noyce made.",
                link.display()
            );
            continue;
        }
        match std::fs::remove_file(&link) {
            Ok(()) => println!("Removed {}.", link.display()),
            Err(error) => println!(
                "Could not remove {} ({error}). Remove it with: sudo rm {}",
                link.display(),
                link.display()
            ),
        }
    }

    let data = noyce_platform::noyce_home();
    if purge {
        match std::fs::remove_dir_all(&data) {
            Ok(()) => println!("Deleted the Noyce data folder {}.", data.display()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                println!("No Noyce data folder at {}.", data.display())
            }
            Err(error) => println!(
                "Could not delete {} ({error}). Quit Noyce (tray menu > Quit) and run this again.",
                data.display()
            ),
        }
    } else {
        println!(
            "Kept your chats, settings and projects in {}. Run `noyce uninstall --purge` to delete them too.",
            data.display()
        );
    }

    println!();
    println!("To remove the program itself:");
    println!("  npm:     npm uninstall -g @noycedev/cli");
    if cfg!(windows) {
        println!("  Windows: Settings > Apps > Installed apps > Noyce > Uninstall");
    } else if cfg!(target_os = "macos") {
        println!(
            "  macOS:   quit Noyce from the menu bar, then move Noyce from Applications to the Trash"
        );
    } else {
        println!("  Debian or Ubuntu: sudo apt remove noyce-desktop");
        println!("  Zip or install script: delete the folder you unpacked, or ~/.local/bin/noyce");
    }
    println!("Full guide: https://noyce.dev/docs/uninstall");
    Ok(())
}

/// Adds or removes Noyce's MCP server in Claude Code's user config (`.claude.json`), keeping
/// everything else in that file. Writes only when something changes, through a temporary file
/// so the config is never left half-written, and keeps one backup from before Noyce changed it.
fn integrate_user_mcp(path: &Path, exe: &str, remove: bool) -> Result<integrate::McpChange> {
    let mut config: serde_json::Value = match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| {
            format!(
                "Claude Code's user config ({}) is not valid JSON, so the Noyce MCP server was not changed. Open Claude Code once to repair it, or fix the file, then retry.",
                path.display()
            )
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => serde_json::json!({}),
        Err(error) => {
            return Err(error).with_context(|| {
                format!("Could not read Claude Code's user config ({}). Check its permissions, then retry.", path.display())
            });
        }
    };
    anyhow::ensure!(
        config.is_object(),
        "Claude Code's user config ({}) is not a JSON object, so the Noyce MCP server was not changed. Fix the file, then retry.",
        path.display()
    );
    let change = integrate::change_mcp_server(&mut config, exe, remove)?;
    if change.changed() {
        let backup = path.with_file_name(".claude.json.noyce.bak");
        if path.exists() && !backup.exists() {
            std::fs::copy(path, &backup)?;
        }
        let staged = path.with_file_name(".claude.json.noyce-tmp");
        std::fs::write(&staged, serde_json::to_vec_pretty(&config)?)?;
        std::fs::rename(&staged, path).with_context(|| {
            format!(
                "Could not save Claude Code's user config ({}). Close Claude Code, then retry.",
                path.display()
            )
        })?;
    }
    Ok(change)
}

fn cmd_status(db_path: &std::path::Path, limit: usize) -> Result<()> {
    let mut db = Database::open(db_path).context("failed to open database")?;
    let _ = ingest_all(&mut db);

    let (sessions, _) = db
        .list_sessions_paginated(None, Some("ongoing"), 0, limit)
        .context("failed to query active sessions")?;

    println!("=== NOYCE ACTIVE SESSIONS ===");
    if sessions.is_empty() {
        println!("No active or recent agent sessions found.");
        println!("Run an agent (Claude Code, Codex, Antigravity) to populate.");
        return Ok(());
    }

    println!(
        "{:<20} {:<12} {:<10} {:<24} {:<10} {:<20}",
        "SESSION ID", "AGENT", "SURFACE", "MODEL", "STATE", "LAST ACTIVE"
    );
    println!("{}", "-".repeat(100));

    for s in sessions {
        let model = &s.model;
        let last_active = &s.last_event_at;
        println!(
            "{:<20} {:<12} {:<10} {:<24} {:<10} {:<20}",
            truncate_str(&s.id, 20),
            s.agent.as_str(),
            s.surface.as_str(),
            truncate_str(model, 24),
            s.state.as_str(),
            last_active
        );
    }
    println!();
    Ok(())
}

/// One report cost: "not known" when none of its usage has a known price, never a zero.
fn cost_cell(usd: f64, unpriced: u64, turns: u64) -> String {
    if unpriced > 0 && unpriced == turns {
        "not known".to_owned()
    } else {
        format!("~{usd:.2}")
    }
}

/// The report total, saying so when it leaves out usage with no known price.
fn cost_total(usd: f64, unpriced: u64, turns: u64) -> String {
    match unpriced {
        0 => format!("~${usd:.2}"),
        n if n == turns => "not known (no usage here has a known price)".to_owned(),
        1 => format!("~${usd:.2}, not counting 1 call with no known price"),
        n => format!("~${usd:.2}, not counting {n} calls with no known price"),
    }
}

fn cmd_report(db_path: &std::path::Path, plan_usd: Option<f64>, range: &str) -> Result<()> {
    let mut db = Database::open(db_path).context("failed to open database")?;
    let _ = ingest_all(&mut db);

    if range != "all" {
        let tl = db
            .generate_usage_report_timeline(range, None, None)
            .context("failed to generate timeline report")?;

        println!(
            "=== NOYCE USAGE & COST REPORT ({}) ===",
            tl.range_label.to_uppercase()
        );
        if tl.providers.is_empty() {
            println!("No usage data recorded for this timeframe.");
            return Ok(());
        }

        println!(
            "{:<20} {:<24} {:>10} {:>10} {:>10} {:>10}",
            "PROVIDER", "MODEL", "IN (TOK)", "CACHED", "OUT (TOK)", "COST ($)"
        );
        println!("{}", "-".repeat(90));
        for prov in &tl.providers {
            for m in &prov.models {
                println!(
                    "{:<20} {:<24} {:>10} {:>10} {:>10} {:>10}",
                    truncate_str(&prov.provider, 20),
                    truncate_str(&m.model, 24),
                    format_tokens(m.input_tokens),
                    format_tokens(m.cache_read_tokens),
                    format_tokens(m.output_tokens),
                    cost_cell(m.cost_usd, m.unpriced_turns, m.turn_count),
                );
            }
        }
        println!("{}", "-".repeat(90));
        println!(
            "TOTAL: API-equivalent spend: {}  |  Prompt cache savings: ~${:.2}",
            cost_total(tl.total_cost_usd, tl.unpriced_turns, tl.total_turns),
            tl.total_cache_savings_usd
        );

        if let Some(price) = plan_usd.filter(|_| tl.priced_turns > 0) {
            let (time_factor, period_label): (f64, &str) = match range {
                "today" | "24h" => (1.0 / 30.0, "day"),
                "7d" => (7.0 / 30.0, "7d"),
                "30d" => (1.0, "mo"),
                _ => (1.0, "period"),
            };
            let eff_plan = price * time_factor;
            let roi = calculate_plan_roi(tl.total_cost_usd, eff_plan);
            println!(
                "PLAN VALUE ROI: ${:.2}/{} Plan -> ~{:.1}x Value (Net Value: ~+${:.2})",
                eff_plan, period_label, roi.multiplier, roi.net_savings_usd
            );
        }

        let quota = db
            .get_latest_quota_snapshots()
            .context("failed to get quota pools")?;
        if !quota.is_empty() {
            println!("\n=== PER-MODEL QUOTA POOLS ===");
            println!(
                "{:<12} {:<16} {:<10} {:>10} {:<25}",
                "PROVIDER", "LIMIT ID", "WINDOW", "USED %", "RESETS AT"
            );
            println!("{}", "-".repeat(78));
            for q in quota {
                let win_str = match q.window {
                    noyce_core::QuotaWindow::FiveHour => "5-hour",
                    noyce_core::QuotaWindow::Weekly => "weekly",
                    noyce_core::QuotaWindow::Monthly => "monthly",
                };
                let reset_str = q.resets_at.map_or_else(
                    || "N/A".to_owned(),
                    |dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                );
                println!(
                    "{:<12} {:<16} {:<10} {:>9.1}% {:<25}",
                    q.provider, q.limit_id, win_str, q.used_pct, reset_str
                );
            }
        }
        println!();
        return Ok(());
    }

    let report_rows = db
        .generate_usage_report()
        .context("failed to generate usage report")?;

    println!("=== NOYCE USAGE & COST REPORT ===");
    if report_rows.is_empty() {
        println!("No usage data recorded yet.");
        return Ok(());
    }

    println!(
        "{:<20} {:<12} {:<22} {:>10} {:>10} {:>10} {:>10} {:>10}",
        "PROJECT", "AGENT", "MODEL", "IN (TOK)", "CACHED", "OUT (TOK)", "COST ($)", "SAVINGS"
    );
    println!("{}", "-".repeat(110));

    let mut total_cost = 0.0;
    let mut total_savings = 0.0;
    let (mut unpriced, mut turns) = (0, 0);

    for r in &report_rows {
        total_cost += r.total_cost_usd;
        total_savings += r.total_cache_savings_usd;
        unpriced += r.unpriced_turns;
        turns += r.turn_count;
        println!(
            "{:<20} {:<12} {:<22} {:>10} {:>10} {:>10} {:>10} {:>10}",
            truncate_str(&r.project_name, 20),
            r.agent.as_str(),
            truncate_str(&r.model, 22),
            format_tokens(r.input_tokens),
            format_tokens(r.cache_read_tokens),
            format_tokens(r.output_tokens),
            cost_cell(r.total_cost_usd, r.unpriced_turns, r.turn_count),
            format!("~{:.2}", r.total_cache_savings_usd)
        );
    }
    println!("{}", "-".repeat(110));
    println!(
        "TOTAL: API-equivalent spend: {}  |  Prompt cache savings: ~${:.2}",
        cost_total(total_cost, unpriced, turns),
        total_savings
    );

    if let Some(price) = plan_usd.filter(|_| unpriced < turns) {
        let roi = calculate_plan_roi(total_cost, price);
        println!(
            "PLAN VALUE ROI: ${:.2}/mo Plan -> ~{:.1}x Value (Net Value: ~+${:.2})",
            price, roi.multiplier, roi.net_savings_usd
        );
    }

    let quota = db
        .get_latest_quota_snapshots()
        .context("failed to get quota pools")?;
    if !quota.is_empty() {
        println!("\n=== PER-MODEL QUOTA POOLS ===");
        println!(
            "{:<12} {:<16} {:<10} {:>10} {:<25}",
            "PROVIDER", "LIMIT ID", "WINDOW", "USED %", "RESETS AT"
        );
        println!("{}", "-".repeat(78));
        for q in quota {
            let win_str = match q.window {
                noyce_core::QuotaWindow::FiveHour => "5-hour",
                noyce_core::QuotaWindow::Weekly => "weekly",
                noyce_core::QuotaWindow::Monthly => "monthly",
            };
            let reset_str = q.resets_at.map_or_else(
                || "N/A".to_owned(),
                |dt| dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            );
            println!(
                "{:<12} {:<16} {:<10} {:>9.1}% {:<25}",
                q.provider, q.limit_id, win_str, q.used_pct, reset_str
            );
        }
    }
    println!();
    Ok(())
}

async fn cmd_doctor(
    db_path: &std::path::Path,
    network: bool,
    json: bool,
    headless: bool,
) -> Result<()> {
    use noyce_daemon::doctor::CheckStatus;

    let report = noyce_daemon::doctor::run_for_cli_with_options(
        db_path,
        std::env::current_dir().ok(),
        headless,
    )
    .await;
    let destinations = network.then(|| noyce_daemon::doctor::network::for_cli(db_path));
    if json {
        let mut value = serde_json::to_value(&report)?;
        if let (Some(destinations), Some(object)) = (&destinations, value.as_object_mut()) {
            object.insert("network".into(), serde_json::to_value(destinations)?);
        }
        println!("{}", serde_json::to_string_pretty(&value)?);
        if report.status == CheckStatus::Fail {
            std::process::exit(1);
        }
        return Ok(());
    }

    println!("=== NOYCE DOCTOR DIAGNOSTICS ===");
    println!("Home Directory: {}", report.noyce_home);
    println!("Database Path:  {}", report.db_path);
    let db_status = if db_path.exists() {
        "EXISTS (OK)"
    } else {
        "NOT FOUND (Will be initialized on first run)"
    };
    println!("Database File:  {}", db_status);

    println!("\nChecks:");
    for check in &report.checks {
        let badge = match check.status {
            CheckStatus::Ok => "OK",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
        };
        println!("  [{badge:<4}] {:<20} {}", check.label, check.summary);
        if let Some(fix) = &check.fix {
            println!("         Fix: {fix}");
        }
    }
    println!("\nAgent setup with live checks: in the Noyce app, open Settings > Agents.");

    println!("\nDetected Agent Log Roots:");
    let roots = discover_agent_roots();
    for r in roots {
        let status = if r.exists { "FOUND" } else { "NOT FOUND" };
        println!(
            "  [{:<9}] {:<12} : {}",
            status,
            r.agent.as_str(),
            r.path.display()
        );
    }

    if let Some(destinations) = destinations {
        println!("\nNetwork destinations Noyce itself contacts (state for this install):");
        for destination in destinations {
            println!(
                "  [{:<10}] {:<21} {}",
                destination.state.label(),
                destination.name,
                destination.hosts.join(", ")
            );
            println!("               {:<21} {}", "", destination.purpose);
        }
        println!("  127.0.0.1 only: the local service, terminals and agent hooks.");
        println!("  Agents, the embedded browser and commands you run use their own connections.");
        println!("  No connections are tested by this report.");
    }

    println!("\nDiagnostics complete.");
    if report.status == CheckStatus::Fail {
        std::process::exit(1);
    }
    Ok(())
}

fn format_tokens(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1}M", n as f64 / 1_000_000.0)
    } else if n >= 1_000 {
        format!("{:.1}k", n as f64 / 1_000.0)
    } else {
        n.to_string()
    }
}

fn truncate_str(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        return s.to_owned();
    }
    let keep = max_len.saturating_sub(3);
    let mut out: String = s.chars().take(keep).collect();
    out.push_str("...");
    out
}

async fn daemon_shutdown_signal() {
    #[cfg(unix)]
    {
        let mut term =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        match term.as_mut() {
            Some(sigterm) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = sigterm.recv() => {}
                }
            }
            None => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

async fn cmd_daemon(
    db_path: &std::path::Path,
    port: u16,
    open: bool,
    headless: bool,
) -> Result<()> {
    let headless = headless || noyce_daemon::byovm::is_headless_mode();
    if headless {
        noyce_daemon::byovm::set_headless_mode(true);
    }
    leave_start_folder();
    let (mut lock, info) = match noyce_daemon::DaemonLock::hold(port) {
        Ok(res) => res,
        Err(noyce_daemon::Error::AlreadyRunning) => {
            if let Some(existing) = noyce_daemon::read_daemon_info() {
                let local_url = format!(
                    "http://127.0.0.1:{}/?token={}",
                    existing.port, existing.token
                );
                let console_url =
                    noyce_core::env::var("CONSOLE_URL").unwrap_or_else(|_| local_url.clone());
                println!("noyce is already active (PID {}).", existing.pid);
                if open && !headless {
                    open_browser(&console_url);
                    println!("Opened the local console.");
                }
                return Ok(());
            }
            return Err(anyhow::anyhow!(
                "Another Noyce daemon is already running, but its connection file (daemon.json in {}) could not be read. Quit the Noyce app (or stop the other `noyce daemon`), then run this again.",
                noyce_home().display()
            ));
        }
        Err(e) => return Err(e.into()),
    };
    // Opened only once this is the one daemon, and after the data folder moved.
    if let Err(error) = daemon_log::init(&noyce_home().join("logs")) {
        eprintln!("Noyce could not open its log file: {error}");
    }
    if let Some(note) = MIGRATION_NOTE.get() {
        tracing::warn!("{note}");
    }

    let orchestrator =
        noyce_daemon::DaemonOrchestrator::new(db_path, std::time::Duration::from_secs(2))
            .context("failed to initialize daemon orchestrator")?;
    let _reconciler_handle = orchestrator.spawn_reconciler();
    let _hibernation_handle = orchestrator.spawn_hibernation_reaper();
    let _automation_handle = orchestrator.spawn_automation();
    let _conflicts_handle = orchestrator.spawn_conflicts();
    let _workers_handle = orchestrator.spawn_workers();
    let _orchestration_handle = orchestrator.spawn_orchestration();
    let _vendor_limits_handle = noyce_daemon::vendor_limits::spawn(orchestrator.db());
    let remote = Arc::new(noyce_daemon::remote::RemoteManager::new());
    let restore_remote = remote.clone();
    let restore_db = orchestrator.db();
    tokio::spawn(async move {
        if restore_remote.restore(restore_db).await.is_err() {
            tracing::warn!("Saved remote connection could not be restored");
        }
    });
    tokio::spawn(noyce_daemon::guest_link::restore(orchestrator.db()));
    let _cloud_sync_handle =
        noyce_daemon::sync::spawn_cloud_sync(orchestrator.db(), remote.clone());
    let _update_handle = noyce_daemon::update::spawn(orchestrator.db());
    let _prices_handle = noyce_daemon::prices::spawn(orchestrator.db());
    let _connections_handle = noyce_daemon::spawn_connection_refresher(orchestrator.db());
    noyce_daemon::model_catalog::warm();

    let state = noyce_daemon::api::AppState {
        db: orchestrator.db(),
        bearer_token: info.token.clone(),
        orchestrator: Some(Arc::new(orchestrator)),
        remote,
    };

    let router = noyce_daemon::api::build_router(state);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr)
        .await
        .context(format!("failed to bind loopback TCP listener on {addr}"))?;
    // Publish daemon.json only after SQLite initialization and TCP bind succeed so /health is ready immediately.
    lock.publish(&info)?;
    tracing::info!(
        port,
        pid = info.pid,
        version = env!("CARGO_PKG_VERSION"),
        headless,
        "daemon started"
    );

    let local_url = format!("http://127.0.0.1:{port}/?token={}", info.token);
    let console_url = noyce_core::env::var("CONSOLE_URL").unwrap_or_else(|_| local_url.clone());
    println!("=== NOYCE DAEMON STARTED ===");
    println!("Status: Running");
    if headless {
        println!("Mode: Headless (loopback only, no GUI)");
    }
    println!("Loopback Port: {port}");
    println!("PID: {}", info.pid);
    println!("Local console is available on loopback.");
    println!("Press Ctrl+C to terminate the daemon.");

    if open && !headless {
        open_browser(&console_url);
    }

    let mut goes_back = false;
    let served = tokio::select! {
        res = axum::serve(listener, router) => Some(res),
        _ = daemon_shutdown_signal() => None,
        _ = noyce_daemon::api::stop_asked() => {
            goes_back = true;
            None
        }
        _ = noyce_daemon::api::restart_asked() => {
            tracing::info!("starting again as the version that was installed");
            START_AGAIN.store(true, std::sync::atomic::Ordering::Relaxed);
            None
        }
    };
    // Each gets a moment: a stop must not wait on a busy database, a network or a phone.
    let moment = std::time::Duration::from_secs(5);
    let _ = tokio::time::timeout(moment, noyce_daemon::rest_jake()).await;
    // Kill scrcpy servers, remove adb forwards, and close headless Chromium workers before exit.
    let _ = tokio::time::timeout(moment, noyce_daemon::shutdown_device_streams()).await;
    let _ = tokio::time::timeout(moment, noyce_daemon::shutdown_headless_browser()).await;
    if let Some(res) = served {
        if let Err(error) = &res {
            tracing::error!(%error, "daemon HTTP server stopped unexpectedly");
        }
        res.context("daemon HTTP server terminated unexpectedly")?;
    }
    tracing::info!("daemon stopped");
    drop(lock);
    // An error, so that a service manager starts it again like the app does.
    anyhow::ensure!(
        !goes_back,
        "Noyce stopped to go back to a copy of your chats. It does that when it starts: run this again."
    );
    Ok(())
}

fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let local_app_data =
            noyce_core::env::user_dir("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from("."));
        // The install folder keeps its Gnomcode-era name so upgrades replace it in place.
        let install_dir = local_app_data.join("Gnomcode");

        let desktop = std::env::current_exe()
            .ok()
            .and_then(|exe| {
                exe.parent()
                    .map(|base| base.join("desktop").join("noyce-desktop.exe"))
            })
            .filter(|exe| exe.is_file())
            .unwrap_or_else(|| install_dir.join("desktop").join("noyce-desktop.exe"));
        if desktop.is_file()
            && std::process::Command::new(desktop)
                .args(
                    url.find('#')
                        .map(|index| vec!["--noyce-open-hash", &url[index..]])
                        .unwrap_or_default(),
                )
                // A running app answers and this copy quits; its Chromium start-up lines go nowhere.
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .is_ok()
        {
            return;
        }
        // Ensure tray background service is running
        let run_tray = install_dir.join("run-tray.vbs");
        if run_tray.exists() {
            let _ = std::process::Command::new("wscript.exe")
                .args(["//B", &run_tray.to_string_lossy()])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }

        let app_arg = format!("--app={url}");
        // Same browser profile as before the rename, so its sign-in carries over.
        let profile_arg = format!(
            "--user-data-dir={}",
            install_dir.join("AppProfile").display()
        );
        let candidate_paths = [
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
            "msedge",
            r"C:\Program Files\Google\Chrome\Application\chrome.exe",
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            "chrome",
        ];
        let mut opened = false;
        for exe in candidate_paths {
            if std::process::Command::new(exe)
                .args([
                    &app_arg,
                    &profile_arg,
                    "--window-name=Noyce",
                    "--window-size=1280,850",
                    "--no-first-run",
                    "--no-default-browser-check",
                ])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok()
            {
                opened = true;
                break;
            }
        }
        if !opened {
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", url])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
    }
    #[cfg(target_os = "macos")]
    let opener = "open";
    #[cfg(target_os = "linux")]
    let opener = "xdg-open";
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    if let Ok(child) = std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        noyce_platform::reap_in_background(child);
    }
}

#[cfg(target_os = "windows")]
const NOYCE_ICO: &[u8] = include_bytes!("../../../scripts/noyce.ico");
#[cfg(target_os = "windows")]
const TRAY_PS1: &str = include_str!("../../../scripts/tray.ps1");
#[cfg(target_os = "windows")]
const RUN_TRAY_VBS: &str = include_str!("../../../scripts/run-tray.vbs");
#[cfg(target_os = "windows")]
const OPEN_CONSOLE_VBS: &str = include_str!("../../../scripts/open-console.vbs");
#[cfg(target_os = "windows")]
const OPEN_DASH_VBS: &str = include_str!("../../../scripts/open-dashboard.vbs");

fn cmd_install(db_path: &std::path::Path) -> Result<()> {
    println!("=== Noyce native installer ===");
    if let Ok(mut db) = Database::open(db_path) {
        let _ = ingest_all(&mut db);
    }

    let current_exe = std::env::current_exe().context("failed to locate running executable")?;

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;

        let local_app_data = noyce_core::env::user_dir("LOCALAPPDATA").unwrap_or_else(|| {
            noyce_home()
                .parent()
                .unwrap_or_else(|| std::path::Path::new("."))
                .join("AppData")
                .join("Local")
        });
        // Same folder, Run value and process names as Gnomcode 1.x, so this upgrades it in place.
        let install_dir = local_app_data.join("Gnomcode");
        std::fs::create_dir_all(&install_dir).context("failed to create installation directory")?;

        let dest_exe = install_dir.join("noyce.exe");
        if current_exe != dest_exe {
            let my_pid = std::process::id();
            let kill_cmd = format!(
                "Get-Process -Name noyce,gnomcode -ErrorAction SilentlyContinue | Where-Object {{ $_.Id -ne {my_pid} }} | Stop-Process -Force -ErrorAction SilentlyContinue"
            );
            let _ = std::process::Command::new("powershell")
                .args(["-NoProfile", "-Command", &kill_cmd])
                .creation_flags(CREATE_NO_WINDOW)
                .status();
            std::thread::sleep(std::time::Duration::from_millis(300));
            std::fs::copy(&current_exe, &dest_exe)
                .context("failed to copy noyce.exe to install directory")?;
        }

        std::fs::write(install_dir.join("noyce.ico"), NOYCE_ICO)?;
        std::fs::write(install_dir.join("tray.ps1"), TRAY_PS1)?;
        std::fs::write(install_dir.join("run-tray.vbs"), RUN_TRAY_VBS)?;
        std::fs::write(install_dir.join("open-console.vbs"), OPEN_CONSOLE_VBS)?;
        std::fs::write(install_dir.join("open-dashboard.vbs"), OPEN_DASH_VBS)?;

        let dir_str = install_dir.to_string_lossy();
        let ps_setup = format!(
            r#"
$InstallDir = '{dir_str}'
$ExeDest = "$InstallDir\noyce.exe"
$IcoDest = "$InstallDir\noyce.ico"
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
if ($UserPath -notlike "*$InstallDir*") {{
    [Environment]::SetEnvironmentVariable("Path", "$UserPath;$InstallDir", "User")
}}
$RunKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run"
$DesktopExe = "$InstallDir\desktop\noyce-desktop.exe"
$AutostartCmd = if (Test-Path $DesktopExe) {{ "`"$DesktopExe`" --background" }} else {{ "wscript.exe `"$InstallDir\run-tray.vbs`"" }}
Set-ItemProperty -Path $RunKey -Name "Noyce" -Value $AutostartCmd -Force
Remove-ItemProperty -Path $RunKey -Name "Gnomcode" -ErrorAction SilentlyContinue
$ApprovedKey = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
if (Test-Path $ApprovedKey) {{ Remove-ItemProperty -Path $ApprovedKey -Name "Gnomcode" -ErrorAction SilentlyContinue; Remove-ItemProperty -Path $ApprovedKey -Name "Noyce" -ErrorAction SilentlyContinue }}
$WshShell = New-Object -ComObject WScript.Shell
$DesktopDir = [Environment]::GetFolderPath("Desktop")
foreach ($old in @("$DesktopDir\Gnomcode Console.lnk", "$DesktopDir\Gnomcode.lnk", "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Gnomcode Console.lnk")) {{
    Remove-Item -LiteralPath $old -Force -ErrorAction SilentlyContinue
}}
foreach ($lnkPath in @("$DesktopDir\Noyce Console.lnk", "$DesktopDir\Noyce.lnk", "$env:APPDATA\Microsoft\Windows\Start Menu\Programs\Noyce Console.lnk")) {{
    $Shortcut = $WshShell.CreateShortcut($lnkPath)
    $Shortcut.TargetPath = "wscript.exe"
    $Shortcut.Arguments = "`"$InstallDir\open-console.vbs`""
    $Shortcut.WorkingDirectory = $InstallDir
    $Shortcut.IconLocation = "$IcoDest,0"
    $Shortcut.Description = "Noyce console"
    $Shortcut.Save()
}}
Start-Process -FilePath "wscript.exe" -ArgumentList "//B `"$InstallDir\run-tray.vbs`"" -WindowStyle Hidden
Start-Process -FilePath "wscript.exe" -ArgumentList "//B `"$InstallDir\open-console.vbs`"" -WindowStyle Hidden
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.MessageBox]::Show("Noyce has been installed to $InstallDir.`n`n- Desktop & Start Menu shortcuts created for Noyce Console`n- Configured to start automatically on login`n- Noyce is now running in your system tray.", "Noyce Setup Complete", [System.Windows.Forms.MessageBoxButtons]::OK, [System.Windows.Forms.MessageBoxIcon]::Information) | Out-Null
"#
        );

        let _ = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &ps_setup,
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status();

        println!("Installed noyce to {}", install_dir.display());
    }

    #[cfg(not(target_os = "windows"))]
    {
        let bin_dir = noyce_platform::user_home_dir().join(".local").join("bin");
        std::fs::create_dir_all(&bin_dir)?;
        let dest = bin_dir.join("noyce");
        if current_exe != dest {
            std::fs::copy(&current_exe, &dest)?;
        }
        println!("Installed noyce to {}", dest.display());
    }

    Ok(())
}

async fn cmd_launch(agent: &str, repo: Option<PathBuf>, model: Option<String>) -> Result<()> {
    // Absolute: the session host does not stay in this terminal's folder.
    let repo_path = match repo {
        Some(r) => std::path::absolute(r)?,
        None => std::env::current_dir()?,
    };

    let session_id = format!(
        "{}-{}",
        agent,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    );

    println!(
        "[WAIT] Launching {} session in {}...",
        agent,
        repo_path.display()
    );

    let record =
        noyce_pty::launch_session(&session_id, agent, &repo_path, model.as_deref()).await?;

    println!("[RUN] Session launched successfully");
    println!("Session ID: {}", record.session_id);
    println!("Agent:      {}", record.agent);
    if let Some(m) = &record.model {
        println!("Model:      {}", m);
    }
    println!("Host PID:   {}", record.host_pid);
    println!("Child PID:  {}", record.child_pid);
    println!("Stream:     ws://127.0.0.1:{}/stream", record.port);
    println!();
    println!("To attach to the terminal:");
    println!("  noyce attach {}", record.session_id);
    println!("To stop the session:");
    println!("  noyce stop {}", record.session_id);

    Ok(())
}

async fn cmd_stop(session_id: &str, db_path: &Path) -> Result<()> {
    println!("[WAIT] Stopping session {}...", session_id);
    // A chat whose agent was started again runs in a terminal host with a name of its own.
    let host = if noyce_pty::load_session_record(session_id).is_ok() {
        None
    } else {
        noyce_store::Database::open(db_path)?.conversation_target(session_id)?
    };
    let host = host.map_or_else(|| session_id.to_owned(), |(host, _, _)| host);
    noyce_pty::stop_session(&host).await?;
    println!("[IDLE] Session {} stopped", session_id);
    Ok(())
}

async fn cmd_attach(session_id: &str) -> Result<()> {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::Message;

    let record = noyce_pty::load_session_record(session_id)?;
    let url = format!(
        "ws://127.0.0.1:{}/stream?token={}",
        record.port, record.token
    );

    println!("Connecting to session {}...", session_id);
    println!("Press Ctrl+C to detach without stopping the agent.\n");

    let (ws_stream, _) = connect_async(&url).await?;
    let (mut write_half, mut read_half) = ws_stream.split();

    // Spawn task to read stdout from WS
    let read_task = tokio::spawn(async move {
        while let Some(Ok(msg)) = read_half.next().await {
            match msg {
                Message::Binary(bytes) => {
                    let _ = std::io::stdout().write_all(&bytes);
                    let _ = std::io::stdout().flush();
                }
                Message::Text(text) => {
                    let _ = std::io::stdout().write_all(text.as_bytes());
                    let _ = std::io::stdout().flush();
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
    });

    // Read user stdin on a blocking thread
    let (stdin_tx, mut stdin_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(32);
    std::thread::spawn(move || {
        let mut buffer = [0u8; 1024];
        let mut stdin = std::io::stdin();
        while let Ok(n) = stdin.read(&mut buffer) {
            if n == 0 || stdin_tx.blocking_send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                println!("\nDetached from session {}. The agent process is still running.", session_id);
                break;
            }
            Some(input) = stdin_rx.recv() => {
                if write_half.send(Message::Binary(input.into())).await.is_err() {
                    break;
                }
            }
        }
    }

    read_task.abort();
    Ok(())
}

async fn cmd_models() -> Result<()> {
    for provider in noyce_daemon::model_catalog::discover().await {
        println!(
            "{} [{}]: {}",
            provider.name, provider.status, provider.message
        );
        for model in provider.models {
            println!("  {:<28} {}", model.model, model.availability_source);
        }
    }
    Ok(())
}

async fn cmd_switch(session_id: &str, model: &str, db_path: &Path) -> Result<()> {
    let db = noyce_store::Database::open(db_path)?;
    let record =
        noyce_daemon::switch_session(&tokio::sync::Mutex::new(db), session_id, model, None).await?;
    println!(
        "[RUN] Switched to {} in session {}",
        model, record.session_id
    );
    println!("Attach with: noyce attach {}", record.session_id);
    Ok(())
}

async fn cmd_resume(session_id: &str, prompt: Option<String>, db_path: &Path) -> Result<()> {
    anyhow::ensure!(
        prompt.as_deref().is_none_or(|p| p == "continue"),
        "Only the resume prompt `continue` is supported, because Noyce does not store chat text while a session waits. Run the command again without --prompt."
    );
    println!("[WAIT] Arming resume queue for session {}...", session_id);
    let db = noyce_store::Database::open(db_path)?;
    db.get_session_focus_target(session_id)?
        .context("No session has that ID. Run `noyce session list` to see session IDs.")?;
    if let Some(refused) = noyce_daemon::arm_resume_on_reset(&db, session_id, false)? {
        anyhow::bail!(refused);
    }
    println!("[RUN] Session {} armed in Resume Queue", session_id);
    println!(
        "When the limit resets, Noyce reopens the session and sends one message asking the agent to continue."
    );
    Ok(())
}

async fn cmd_policy(set: Option<String>, db_path: &Path) -> Result<()> {
    let db = noyce_store::Database::open(db_path)?;
    if let Some(new_policy) = set {
        let policy = noyce_core::RoutingPolicy::parse_policy(&new_policy).ok_or_else(|| {
            anyhow::anyhow!(
                "Invalid policy: {new_policy}. Valid options: ask_first, automatic, deny_cross_provider"
            )
        })?;
        db.save_routing_policy(policy)?;
        println!("[RUN] Routing policy updated to: {}", policy.as_str());
    } else {
        let policy = db
            .get_routing_policy()
            .unwrap_or(noyce_core::RoutingPolicy::AskFirst);
        println!("Current routing policy: {}", policy.as_str());
        println!("Available policies:     ask_first, automatic, deny_cross_provider");
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn cmd_pty_host(
    db_path: &Path,
    session_id: &str,
    agent: &str,
    repo: &Path,
    model: Option<&str>,
    resume_session: Option<&str>,
    effort: Option<&str>,
    env: &[String],
) -> Result<()> {
    let env_pairs: Vec<(String, String)> = env
        .iter()
        .filter_map(|entry| {
            let (k, v) = entry.split_once('=')?;
            (!k.is_empty()).then(|| (k.to_owned(), v.to_owned()))
        })
        .collect();
    // "Give agents Noyce tools": when the setting cannot be read the agent still starts, without
    // them, and Antigravity's config is left as it is.
    // "Let agents use the web" is on unless the setting says otherwise; a launch (a bot request
    // from a channel open to everyone) may still turn it off for this agent.
    let mut web = true;
    match Database::open(db_path).and_then(|db| db.get_feature_toggles()) {
        Ok(toggles) => {
            noyce_pty::agent_tools::set_enabled(toggles.agent_tools_enabled);
            noyce_pty::agent_tools::set_suggestions(toggles.suggested_messages_enabled);
            noyce_pty::agent_tools::set_desktop(toggles.agent_desktop_control_enabled);
            web = toggles.agent_web_enabled;
        }
        Err(error) => {
            tracing::warn!("Noyce tools not attached: the setting could not be read: {error}");
        }
    }
    noyce_pty::set_web_enabled(noyce_pty::web_allowed(web, &env_pairs));
    // MCP servers Noyce manages (Settings > MCP servers); unreadable means none are attached.
    let profile_id = env_pairs
        .iter()
        .find(|(k, _)| k == noyce_core::profiles::PROFILE_ENV_VAR)
        .map(|(_, v)| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| noyce_core::profiles::DEFAULT_PROFILE_ID.to_owned());
    match Database::open(db_path)
        .and_then(|db| db.get_profile_pref(&profile_id, noyce_pty::mcp_servers::PREF_KEY))
    {
        Ok(saved) => noyce_pty::mcp_servers::set_configured_for_profile(
            profile_id,
            saved
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default(),
        ),
        Err(error) => {
            tracing::warn!("MCP servers not attached: the list could not be read: {error}");
        }
    }
    // Opt-in protocol mode (ADR 0057); the terminal stays the default. A resumed chat stays in
    // protocol mode too (Codex `thread/resume`, Antigravity `session/resume`), so approvals keep
    // coming to the console and phone after a wake. A run nobody is watching (a scheduled task)
    // takes the terminal with its own permission arguments: protocol mode would hold each tool
    // call for an answer that never comes.
    let unattended = env_pairs
        .iter()
        .any(|(key, _)| key == noyce_pty::UNATTENDED_ENV);
    // An agent of the person's own that speaks ACP (`acp`) has no other way to run.
    if agent == "acp" || !unattended && noyce_pty::protocol_host::protocol_approvals_enabled(agent)
    {
        let daemon: noyce_pty::protocol_host::DaemonEndpoint = std::sync::Arc::new(|| {
            noyce_daemon::approvals::client::Endpoint::from_daemon_info()
                .map(|endpoint| (endpoint.port, endpoint.token))
        });
        return noyce_pty::protocol_host::run_protocol_host(
            session_id,
            agent,
            repo,
            model,
            effort,
            resume_session,
            daemon,
        )
        .await
        .map_err(|e| anyhow::anyhow!("Protocol session host failed: {e}"));
    }
    noyce_pty::run_pty_host_with_env(
        session_id,
        agent,
        repo,
        model,
        None,
        resume_session,
        effort,
        &env_pairs,
    )
    .await
    .map_err(|e| anyhow::anyhow!("Session host failed: {e}"))
}

#[derive(Subcommand, Debug)]
enum AccountAction {
    /// Sign in with GitHub: open the printed link on any device, then paste the code it shows.
    Login {
        /// Sign in with this email address and its password instead.
        #[arg(long)]
        email: Option<String>,
    },
    /// Sign out, which also turns off phone access to this machine.
    Logout,
}

#[derive(Subcommand, Debug)]
enum HostAction {
    /// Show host identity, version, capabilities, and paired devices.
    Status,
    /// Explicitly enroll this headless host for account-paired Remote access.
    Enroll {
        /// Required explicit confirmation to enable remote access on this host.
        #[arg(long)]
        confirm: bool,
    },
    /// Revoke a specific paired device or disable remote access on this host.
    Revoke {
        /// Optional 32-char hex device ID to remove; omit to revoke all and disable remote access.
        #[arg(long)]
        device: Option<String>,
    },
    /// Let a waiting device in, after a device was removed as lost. Compare the code on its screen first.
    LetIn {
        /// The code the device shows, for example `ABCDE-12345`. `noyce host status` lists who waits.
        code: String,
    },
}

#[derive(Subcommand, Debug)]
enum RemoteAction {
    /// Print the Remote web console URL and a terminal QR code for pairing your phone or browser.
    Pair {
        /// Explicitly enable account-wide remote access on this host before printing the link.
        #[arg(long)]
        confirm: bool,
        /// Render a pure ASCII QR code instead of Unicode block characters.
        #[arg(long)]
        ascii: bool,
    },
}

#[derive(Subcommand, Debug)]
enum ProfileAction {
    /// Export a unified profile, its preferences, and its secrets into an encrypted bundle file.
    Export {
        /// Profile ID to export (for example `work` or `default`).
        #[arg(long)]
        id: String,
        /// Destination path for the encrypted `.noyce-profile` bundle file.
        #[arg(long)]
        out: PathBuf,
        /// Passphrase used to encrypt the bundle (prefer `--passphrase-env` or stdin).
        #[arg(long, env = "NOYCE_PROFILE_PASSPHRASE")]
        passphrase: Option<String>,
        /// Name of an environment variable containing the passphrase.
        #[arg(long)]
        passphrase_env: Option<String>,
    },
    /// Import a passphrase-encrypted profile bundle onto this host.
    Import {
        /// Path to the encrypted `.noyce-profile` bundle file.
        #[arg(long)]
        file: PathBuf,
        /// Overwrite an existing profile with the same ID on this host.
        #[arg(long)]
        overwrite: bool,
        /// Passphrase used to decrypt the bundle (prefer `--passphrase-env` or stdin).
        #[arg(long, env = "NOYCE_PROFILE_PASSPHRASE")]
        passphrase: Option<String>,
        /// Name of an environment variable containing the passphrase.
        #[arg(long)]
        passphrase_env: Option<String>,
    },
}

const HOST_UNREACHABLE: &str =
    "Could not reach the Noyce daemon. Open the Noyce app (or run `noyce daemon`), then retry.";

/// Reads a daemon reply to `noyce host`, turning a refusal into the daemon's own explanation.
async fn daemon_reply(response: reqwest::Response) -> Result<serde_json::Value> {
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    let body: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
    if status.is_success() {
        anyhow::ensure!(
            !body.is_null(),
            "The Noyce daemon sent a reply this CLI could not read. Update Noyce so the CLI and app match, then retry."
        );
        return Ok(body);
    }
    if let Some(error) = body["error"].as_str() {
        anyhow::bail!("{error}");
    }
    anyhow::bail!(
        "The Noyce daemon refused the request (HTTP {status}). Run `noyce doctor` to check the setup, then retry."
    )
}

/// Said when the daemon predates `noyce account login`.
const UPDATE_NOYCE: &str = "This Noyce daemon cannot sign in from a terminal yet. Update Noyce so the CLI and app match, then retry.";

/// Whether an authorize URL returns to the website's code page, which only a daemon that knows
/// `noyce account login` asks for; an older one returns to its own loopback port.
fn returns_to_code_page(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|url| {
        url.query_pairs()
            .any(|(key, value)| key == "redirect_to" && value.ends_with("/auth/cli"))
    })
}

/// Asks for a password and reads it with echo off. Ctrl+C turns echo back on before exiting,
/// and from then on still exits 130.
async fn read_password(prompt: &str) -> Result<String> {
    let echo = noyce_platform::hide_input();
    if !echo.is_active() {
        eprintln!(
            "Echo cannot be turned off here, so the password will show as you type. In Git Bash on Windows, run `winpty noyce account login --email ADDRESS`, or sign in with GitHub using `noyce account login`."
        );
    }
    print!("{prompt}");
    std::io::Write::flush(&mut std::io::stdout())?;
    let read = tokio::task::spawn_blocking(|| {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line).map(|_| line)
    });
    let line = tokio::select! {
        line = read => line,
        Ok(()) = tokio::signal::ctrl_c() => {
            drop(echo);
            println!();
            std::process::exit(130);
        }
    };
    drop(echo);
    println!();
    // The handler above stays installed and would swallow Ctrl+C for the rest of the run.
    tokio::spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            std::process::exit(130);
        }
    });
    Ok(line??.trim_end_matches(['\r', '\n']).to_owned())
}

/// `noyce account`: the desktop's Settings > Account sign-in for a machine with no desktop. The
/// daemon does the work and saves the session exactly as the app does (ADR 0068).
async fn cmd_account(action: AccountAction) -> Result<()> {
    let endpoint = noyce_daemon::approvals::client::Endpoint::from_daemon_info()
        .context(ctl::DAEMON_NOT_RUNNING)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()?;
    let base = format!("http://127.0.0.1:{}", endpoint.port);
    let request = |method: reqwest::Method, path: &str| {
        client
            .request(method, format!("{base}{path}"))
            .bearer_auth(&endpoint.token)
    };
    let prompt = |text: &str| {
        print!("{text}");
        std::io::Write::flush(&mut std::io::stdout())
    };
    match action {
        AccountAction::Logout => {
            let reply = request(reqwest::Method::DELETE, "/api/v1/auth/session").send();
            daemon_reply(reply.await.context(HOST_UNREACHABLE)?).await?;
            println!("Signed out. Phones can no longer reach this machine.");
            return Ok(());
        }
        AccountAction::Login { email: Some(email) } => {
            // Check the daemon accepts this CLI first, so a later 401 can only mean the password.
            let reply = request(reqwest::Method::GET, "/api/v1/auth/session").send();
            daemon_reply(reply.await.context(HOST_UNREACHABLE)?).await?;
            let password = read_password(&format!("Password for {email}: ")).await?;
            anyhow::ensure!(
                !password.is_empty(),
                "No password entered. Run `noyce account login --email {email}` again."
            );
            let response = request(reqwest::Method::POST, "/api/v1/auth/signin")
                .json(&serde_json::json!({"email": email, "password": password}))
                .send()
                .await
                .context(HOST_UNREACHABLE)?;
            match response.status() {
                reqwest::StatusCode::BAD_REQUEST => {
                    anyhow::bail!("Enter a full email address and a password, then retry.")
                }
                reqwest::StatusCode::UNAUTHORIZED => anyhow::bail!(
                    "That email and password did not sign in. Check them, or confirm the address from the email Noyce sent, then retry. A GitHub account signs in with `noyce account login` alone."
                ),
                reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    anyhow::bail!("Too many sign-in attempts. Wait a minute, then retry.")
                }
                reqwest::StatusCode::INTERNAL_SERVER_ERROR => anyhow::bail!(
                    "Signed in, but this computer could not save the session. Check that the Noyce data folder is writable, then retry."
                ),
                reqwest::StatusCode::UNPROCESSABLE_ENTITY => anyhow::bail!(
                    "Your account answered with a session this version of Noyce cannot read. Update Noyce, then retry."
                ),
                reqwest::StatusCode::BAD_GATEWAY | reqwest::StatusCode::SERVICE_UNAVAILABLE => {
                    anyhow::bail!(
                        "Noyce could not reach your account. Check your internet connection, then retry."
                    )
                }
                _ => daemon_reply(response).await?,
            };
        }
        AccountAction::Login { email: None } => {
            let reply = request(reqwest::Method::POST, "/api/v1/auth/oauth/start")
                .json(&serde_json::json!({"provider": "github", "out_of_band": true}))
                .send();
            let start = daemon_reply(reply.await.context(HOST_UNREACHABLE)?).await?;
            let url = start["url"]
                .as_str()
                .filter(|url| returns_to_code_page(url));
            let url = url.context(UPDATE_NOYCE)?;
            println!("Open this link on any device and sign in with GitHub:\n\n{url}\n");
            // A paste that is not a code keeps the sign-in waiting, so offer a few more tries.
            for attempt in 1..=3 {
                prompt("Paste the code the page shows, then press Enter: ")?;
                let mut code = String::new();
                std::io::stdin().read_line(&mut code)?;
                anyhow::ensure!(
                    !code.trim().is_empty(),
                    "No code was pasted. Run `noyce account login` again."
                );
                let reply = request(reqwest::Method::POST, "/api/v1/auth/oauth/finish")
                    .json(&serde_json::json!({"code": code.trim()}))
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?;
                match reply.status() {
                    reqwest::StatusCode::NOT_FOUND => anyhow::bail!(UPDATE_NOYCE),
                    reqwest::StatusCode::BAD_REQUEST if attempt < 3 => println!(
                        "That is not the code the sign-in page shows. Copy the whole code and try again."
                    ),
                    _ => {
                        daemon_reply(reply).await?;
                        break;
                    }
                }
            }
        }
    }
    let reply = request(reqwest::Method::GET, "/api/v1/auth/session").send();
    let session = daemon_reply(reply.await.context(HOST_UNREACHABLE)?).await?;
    let who = session["email"].as_str().unwrap_or("your Noyce account");
    println!("Signed in as {who}.");
    println!("To reach this machine from your phone, run `noyce host enroll --confirm`.");
    Ok(())
}

async fn cmd_host(action: HostAction) -> Result<()> {
    let endpoint = noyce_daemon::approvals::client::Endpoint::from_daemon_info()
        .context(ctl::DAEMON_NOT_RUNNING)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;
    let base = format!("http://127.0.0.1:{}", endpoint.port);
    match action {
        HostAction::Status => {
            let devices = daemon_reply(
                client
                    .get(format!("{base}/api/v1/remote/devices"))
                    .bearer_auth(&endpoint.token)
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?,
            )
            .await?;
            let caps = daemon_reply(
                client
                    .post(format!("{base}/api/v1/command"))
                    .bearer_auth(&endpoint.token)
                    .json(&serde_json::json!({"type": "host_capabilities"}))
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?,
            )
            .await?;
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "loopback_port": endpoint.port,
                    "capabilities": caps,
                    "devices": devices,
                }))?
            );
        }
        HostAction::Enroll { confirm } => {
            if !confirm {
                anyhow::bail!(
                    "Refusing implicit enrollment. Pass `--confirm` to enable remote access on this host."
                );
            }
            let res = daemon_reply(
                client
                    .post(format!("{base}/api/v1/remote/devices"))
                    .bearer_auth(&endpoint.token)
                    .json(&serde_json::json!({"type": "enable_account_access", "remote_access_confirmed": true}))
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?,
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        HostAction::LetIn { code } => {
            daemon_reply(
                client
                    .post(format!("{base}/api/v1/remote/devices"))
                    .bearer_auth(&endpoint.token)
                    .json(&serde_json::json!({"type": "let_in", "code": code}))
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?,
            )
            .await?;
            println!("The device with the code {code} is let in. It connects in a few seconds.");
        }
        HostAction::Revoke { device } => {
            if let Some(device_id) = device {
                let res = daemon_reply(
                    client
                        .post(format!("{base}/api/v1/remote/devices"))
                        .bearer_auth(&endpoint.token)
                        .json(&serde_json::json!({"type": "remove_device", "device_id": device_id}))
                        .send()
                        .await
                        .context(HOST_UNREACHABLE)?,
                )
                .await?;
                println!("{}", serde_json::to_string_pretty(&res)?);
            } else {
                let revoked = daemon_reply(
                    client
                        .post(format!("{base}/api/v1/remote/revoke"))
                        .bearer_auth(&endpoint.token)
                        .send()
                        .await
                        .context(HOST_UNREACHABLE)?,
                )
                .await?;
                println!("{}", serde_json::to_string_pretty(&revoked)?);
            }
        }
    }
    Ok(())
}

async fn cmd_remote(action: RemoteAction) -> Result<()> {
    match action {
        RemoteAction::Pair { confirm, ascii } => {
            let endpoint = noyce_daemon::approvals::client::Endpoint::from_daemon_info()
                .context(ctl::DAEMON_NOT_RUNNING)?;
            let client = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?;
            let base = format!("http://127.0.0.1:{}", endpoint.port);
            if confirm {
                let _ = daemon_reply(
                    client
                        .post(format!("{base}/api/v1/remote/devices"))
                        .bearer_auth(&endpoint.token)
                        .json(&serde_json::json!({
                            "type": "enable_account_access",
                            "remote_access_confirmed": true
                        }))
                        .send()
                        .await
                        .context(HOST_UNREACHABLE)?,
                )
                .await?;
            }
            let devices = daemon_reply(
                client
                    .get(format!("{base}/api/v1/remote/devices"))
                    .bearer_auth(&endpoint.token)
                    .send()
                    .await
                    .context(HOST_UNREACHABLE)?,
            )
            .await?;
            let desktop_id = devices["desktop"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let url = match desktop_id {
                Some(id) => format!("https://noyce.dev/remote?host={id}"),
                None => "https://noyce.dev/remote".to_owned(),
            };
            let qr = noyce_core::byovm::render_qr_terminal(&url, ascii)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            let account_access = devices["account_access"].as_bool().unwrap_or(false);
            println!("=== NOYCE REMOTE PAIRING ===");
            println!(
                "Remote Access: {}",
                if account_access {
                    "ENABLED"
                } else {
                    "DISABLED"
                }
            );
            println!("Remote URL:    {url}");
            println!();
            print!("{qr}");
            println!();
            if !account_access {
                println!(
                    "Remote access is off on this host. If it is not signed in, run `noyce account login`; then run `noyce remote pair --confirm`."
                );
            } else {
                println!(
                    "Open the URL on your phone and sign in to your Noyce account to connect."
                );
            }
        }
    }
    Ok(())
}

fn resolve_bundle_passphrase(
    passphrase: Option<String>,
    passphrase_env: Option<String>,
) -> Result<String> {
    if let Some(var) = passphrase_env {
        let val = std::env::var(&var)
            .with_context(|| format!("Environment variable '{var}' for passphrase is not set."))?;
        if !val.is_empty() {
            return Ok(val);
        }
        anyhow::bail!("Environment variable '{var}' is empty.");
    }
    if let Some(p) = passphrase
        && !p.is_empty()
    {
        return Ok(p);
    }
    if !std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .context("Failed to read bundle passphrase from stdin")?;
        let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    anyhow::bail!(
        "Missing bundle passphrase. Set NOYCE_PROFILE_PASSPHRASE, pass `--passphrase-env <VAR>`, or pipe it via stdin."
    )
}

fn cmd_profile(db_path: &std::path::Path, action: ProfileAction) -> Result<()> {
    match action {
        ProfileAction::Export {
            id,
            out,
            passphrase,
            passphrase_env,
        } => {
            let pass = resolve_bundle_passphrase(passphrase, passphrase_env)?;
            noyce_daemon::byovm::export_profile_bundle_file(db_path, &id, &out, &pass)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!(
                "Exported encrypted profile bundle for '{}' to {}",
                id,
                out.display()
            );
        }
        ProfileAction::Import {
            file,
            overwrite,
            passphrase,
            passphrase_env,
        } => {
            let pass = resolve_bundle_passphrase(passphrase, passphrase_env)?;
            let profile =
                noyce_daemon::byovm::import_profile_bundle_file(db_path, &file, &pass, overwrite)
                    .map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("Imported profile '{}' ({}).", profile.name, profile.id);
        }
    }
    Ok(())
}

#[cfg(test)]
mod host_cli_tests {
    use super::*;

    #[test]
    fn enabling_exact_limits_says_what_it_can_risk() {
        assert_eq!(
            limits_risk(
                noyce_daemon::vendor_limits::source("codex")
                    .expect("codex")
                    .name
            ),
            "Noyce, not Codex's own app, uses your Codex sign-in for this. The provider may not allow that, and it could affect your account. Without it, Noyce estimates your limits."
        );
    }

    #[test]
    fn report_never_shows_unpriced_usage_as_zero() {
        assert_eq!(cost_total(1.5, 0, 3), "~$1.50");
        assert_eq!(
            cost_total(0.0, 3, 3),
            "not known (no usage here has a known price)"
        );
        assert_eq!(
            cost_total(1.5, 1, 3),
            "~$1.50, not counting 1 call with no known price"
        );
        assert_eq!(
            cost_total(1.5, 2, 3),
            "~$1.50, not counting 2 calls with no known price"
        );
        assert_eq!(cost_cell(0.0, 2, 2), "not known");
        assert_eq!(cost_cell(1.5, 1, 2), "~1.50");
    }

    #[test]
    fn host_subcommand_parses_status_enroll_and_revoke() {
        let enroll = Cli::try_parse_from(["noyce", "host", "enroll", "--confirm"]).expect("parse");
        assert!(matches!(
            enroll.command,
            Some(Commands::Host {
                action: HostAction::Enroll { confirm: true }
            })
        ));
        let revoke = Cli::try_parse_from([
            "noyce",
            "host",
            "revoke",
            "--device",
            "0123456789abcdef0123456789abcdef",
        ])
        .expect("parse");
        assert!(matches!(
            revoke.command,
            Some(Commands::Host {
                action: HostAction::Revoke { device: Some(_) }
            })
        ));
        let let_in =
            Cli::try_parse_from(["noyce", "host", "let-in", "ABCDE-12345"]).expect("parse");
        assert!(matches!(
            let_in.command,
            Some(Commands::Host { action: HostAction::LetIn { code } }) if code == "ABCDE-12345"
        ));
    }

    #[test]
    fn login_needs_a_daemon_that_returns_to_the_code_page() {
        let authorize = |redirect: &str| {
            reqwest::Url::parse_with_params(
                "https://example.supabase.co/auth/v1/authorize",
                &[("provider", "github"), ("redirect_to", redirect)],
            )
            .expect("url")
            .to_string()
        };
        assert!(returns_to_code_page(&authorize(
            "https://noyce.dev/auth/cli"
        )));
        assert!(!returns_to_code_page(&authorize(
            "http://127.0.0.1:41738/auth/callback"
        )));
        assert!(!returns_to_code_page("not a url"));
    }

    #[test]
    fn account_subcommand_parses_login_and_logout() {
        let parse = |args: &[&str]| {
            Cli::try_parse_from([&["noyce", "account"], args].concat())
                .expect("parse")
                .command
        };
        assert!(matches!(
            parse(&["login"]),
            Some(Commands::Account {
                action: AccountAction::Login { email: None }
            })
        ));
        assert!(matches!(
            parse(&["login", "--email", "me@example.com"]),
            Some(Commands::Account {
                action: AccountAction::Login { email: Some(e) }
            }) if e == "me@example.com"
        ));
        assert!(matches!(
            parse(&["logout"]),
            Some(Commands::Account {
                action: AccountAction::Logout
            })
        ));
    }

    #[test]
    fn byovm_cli_commands_parse_cleanly() {
        let daemon =
            Cli::try_parse_from(["noyce", "daemon", "--headless"]).expect("daemon headless");
        assert!(matches!(
            daemon.command,
            Some(Commands::Daemon {
                headless: true,
                open: false,
                ..
            })
        ));
        assert!(Cli::try_parse_from(["noyce", "daemon", "--headless", "--open"]).is_err());
        // A VM or server without a screen shows its sign-in sync code here.
        assert!(matches!(
            Cli::try_parse_from(["noyce", "sign-in-code"])
                .expect("sign-in-code")
                .command,
            Some(Commands::SignInCode)
        ));

        let doctor =
            Cli::try_parse_from(["noyce", "doctor", "--headless", "--json"]).expect("doctor");
        assert!(matches!(
            doctor.command,
            Some(Commands::Doctor {
                headless: true,
                json: true,
                ..
            })
        ));

        let pair = Cli::try_parse_from(["noyce", "remote", "pair", "--confirm", "--ascii"])
            .expect("remote pair");
        assert!(matches!(
            pair.command,
            Some(Commands::Remote {
                action: RemoteAction::Pair {
                    confirm: true,
                    ascii: true
                }
            })
        ));

        let export = Cli::try_parse_from([
            "noyce",
            "profile",
            "export",
            "--id",
            "work",
            "--out",
            "work.noyce-profile",
            "--passphrase-env",
            "MY_PASS",
        ])
        .expect("export");
        assert!(matches!(
            export.command,
            Some(Commands::Profile {
                action: ProfileAction::Export { .. }
            })
        ));

        let import = Cli::try_parse_from([
            "noyce",
            "profile",
            "import",
            "--file",
            "work.noyce-profile",
            "--overwrite",
        ])
        .expect("import");
        assert!(matches!(
            import.command,
            Some(Commands::Profile {
                action: ProfileAction::Import {
                    overwrite: true,
                    ..
                }
            })
        ));
    }
    /// The daemon outlived a stop signal for as long as it read a long history.
    #[test]
    fn the_end_does_not_wait_for_background_work() {
        let runtime = super::runtime().expect("runtime");
        let (go, stop) = std::sync::mpsc::channel::<()>();
        runtime.block_on(async {
            tokio::task::spawn_blocking(move || {
                let _ = stop.recv_timeout(std::time::Duration::from_secs(30));
            });
        });
        let began = std::time::Instant::now();
        super::end(runtime);
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
        drop(go);
    }

    #[test]
    fn a_thread_has_room_for_the_deepest_command() {
        // About 4 MB, twice what a thread has by default.
        fn deep(left: usize) -> usize {
            let frame = [0_u8; 4096];
            let used = std::hint::black_box(&frame).len() / 4096;
            if left == 1 {
                used
            } else {
                used + deep(left - 1)
            }
        }
        let runtime = runtime().expect("runtime");
        let went = runtime.block_on(async { tokio::spawn(async { deep(1000) }).await });
        assert_eq!(went.expect("room"), 1000);
    }
}
