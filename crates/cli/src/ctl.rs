//! Scriptable typed CLI verbs for worktrees, sessions, workers, schedules, and targets (IDE Step 14).

use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use std::time::Duration;

/// Exit codes for scriptable CLI invocations.
pub(crate) const EXIT_OK: i32 = 0;
pub(crate) const EXIT_CONFIRM_OR_INPUT: i32 = 2;
pub(crate) const EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT: i32 = 3;
pub(crate) const EXIT_REMOTE_OR_MALFORMED: i32 = 4;

#[derive(Debug, Args)]
pub(crate) struct CtlGlobalOpts {
    /// Emit machine-readable JSON envelope on stdout.
    #[arg(long, global = true)]
    pub json: bool,
    /// Print the request payload without executing it.
    #[arg(long, global = true)]
    pub dry_run: bool,
    /// Confirm mutating/destructive operations non-interactively.
    #[arg(long, short = 'y', global = true)]
    pub yes: bool,
    /// HTTP request timeout in milliseconds (default 10000; 35000 for browser actions).
    #[arg(long, global = true)]
    pub timeout_ms: Option<u64>,
}

/// Shown when no daemon has published its address (`daemon.json`) on this machine.
pub(crate) const DAEMON_NOT_RUNNING: &str = "The Noyce daemon is not running, so this command has nothing to talk to. Open the Noyce app, or run `noyce daemon` in another terminal, then retry.";

const DEFAULT_TIMEOUT_MS: u64 = 10_000;
/// The daemon waits up to 30 s for the app to run a browser action; wait longer than that so
/// its own clear "expired" reply arrives instead of a bare CLI timeout.
const BROWSER_TIMEOUT_MS: u64 = 35_000;

const JAKE_TIMEOUT_MS: u64 = 120_000;

impl CtlGlobalOpts {
    fn timeout_for(&self, command: &str) -> Duration {
        let default = if command == "browser_agent" {
            BROWSER_TIMEOUT_MS
        } else if command == "jake" {
            // Approving pushes a branch and opens a pull request.
            JAKE_TIMEOUT_MS
        } else {
            DEFAULT_TIMEOUT_MS
        };
        Duration::from_millis(self.timeout_ms.unwrap_or(default).clamp(100, 120_000))
    }
}

#[derive(Debug, Subcommand)]
pub(crate) enum WorktreeAction {
    /// Inspect worktree status for a session.
    Status {
        #[arg(long)]
        session: String,
    },
    /// Merge a session's worktree back into the base branch.
    Merge {
        #[arg(long)]
        session: String,
    },
    /// Discard a session's worktree.
    Discard {
        #[arg(long)]
        session: String,
    },
    /// Archive a session's worktree.
    Archive {
        #[arg(long)]
        session: String,
    },
    /// Reconcile a worktree changed outside Noyce: forget it if its folder was deleted (files are
    /// not restored), or record its new branch.
    Recover {
        #[arg(long)]
        session: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum SessionAction {
    /// List active and recent sessions.
    List,
    /// Launch a new agent session.
    Launch {
        #[arg(long)]
        agent: String,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        profile: Option<String>,
        #[arg(long)]
        worktree: bool,
    },
    /// Resume a stopped session.
    Resume {
        #[arg(long)]
        session: String,
    },
    /// Export a whole chat as Markdown (for a manual handoff to another agent).
    Export(crate::export::ExportArgs),
}

#[derive(Debug, Subcommand)]
pub(crate) enum WorkerAction {
    /// List orchestration plans and workers.
    List,
    /// Create a draft orchestration plan.
    Create {
        #[arg(long)]
        title: String,
        #[arg(long)]
        repo: String,
        #[arg(long)]
        agent: String,
        #[arg(long)]
        prompt: String,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        #[arg(long)]
        session_id: Option<String>,
        #[arg(long, default_value_t = 2)]
        max_concurrency: usize,
        /// Spending limit in US dollars: at the limit nothing new starts.
        #[arg(long, value_name = "USD")]
        budget: Option<f64>,
    },
    /// Change the spending limit of a plan. Run the plan again if it was paused at the old one.
    Limit {
        #[arg(long)]
        plan: String,
        /// The new limit in US dollars.
        #[arg(long, value_name = "USD", required_unless_present = "none")]
        usd: Option<f64>,
        /// Take the limit away.
        #[arg(long, conflicts_with = "usd")]
        none: bool,
    },
    /// Take the next step with a finished worker: run its checks, open its pull request, merge.
    Step {
        /// Its plan; leave it out for a one-task worker.
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        worker: String,
        #[arg(value_parser = ["checks", "pr", "merge"])]
        step: String,
    },
    /// Run or resume an orchestration plan.
    Run {
        #[arg(long)]
        plan: String,
    },
    /// Cancel an orchestration plan and stop live workers.
    Cancel {
        #[arg(long)]
        plan: String,
    },
    /// Write to a worker this chat started. A busy one gets it next, a finished one goes on.
    Message {
        /// Its plan; leave it out for a one-task worker.
        #[arg(long)]
        plan: Option<String>,
        /// The worker; every running worker of the plan when left out.
        #[arg(long, required_unless_present = "plan")]
        worker: Option<String>,
        #[arg(long)]
        text: String,
    },
    /// Read the last messages and steps of a worker this chat started.
    Read {
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        worker: String,
        #[arg(long, default_value_t = 10, value_parser = clap::value_parser!(u64).range(1..=50))]
        limit: u64,
        /// The `before` value of the last page, to read further back.
        #[arg(long)]
        before: Option<String>,
    },
    /// Stop one worker this chat started. Its worktree stays, and its plan goes on.
    Stop {
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        worker: String,
    },
    /// Pause workers this chat started: they end their step, save their work and close.
    Pause {
        /// All workers of this plan; every worker of this chat when both are left out.
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        worker: Option<String>,
        /// Stop them at once, without waiting for the end of their step.
        #[arg(long)]
        now: bool,
    },
    /// Go on with paused workers, in the same chats.
    Resume {
        #[arg(long)]
        plan: Option<String>,
        #[arg(long)]
        worker: Option<String>,
    },
    /// Add a worker to a plan this chat started; a finished plan runs again.
    Add {
        #[arg(long)]
        plan: String,
        #[arg(long)]
        agent: String,
        #[arg(long)]
        prompt: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long)]
        model: Option<String>,
        #[arg(long)]
        effort: Option<String>,
        /// Workers of the plan it waits for, separated by commas.
        #[arg(long, value_delimiter = ',')]
        depends_on: Vec<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ScheduleAction {
    /// List scheduled messages for a session.
    List {
        #[arg(long)]
        session: String,
    },
    /// Schedule a prompt to send to a session after a delay.
    Create {
        #[arg(long)]
        session: String,
        #[arg(long)]
        prompt: String,
        /// Seconds from now until the prompt is sent (1 to one year).
        #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=MAX_SCHEDULE_DELAY_SECONDS))]
        delay_seconds: u64,
    },
    /// Cancel a scheduled prompt by the ID that `schedule create` or `schedule list` shows.
    Cancel {
        #[arg(long)]
        id: String,
        /// Conversation the prompt belongs to (found from the ID when omitted).
        #[arg(long)]
        session: Option<String>,
    },
}

/// The daemon accepts delivery times up to 366 days ahead; stay inside that.
const MAX_SCHEDULE_DELAY_SECONDS: u64 = 365 * 86_400;

/// A fresh scheduled-message ID in the form the daemon accepts (letters, digits, `-`).
fn new_schedule_id() -> String {
    let nanos = chrono::Utc::now()
        .timestamp_nanos_opt()
        .unwrap_or_default()
        .unsigned_abs();
    format!("cli-{nanos:x}-{:x}", std::process::id())
}

#[derive(Debug, Subcommand)]
pub(crate) enum TargetAction {
    /// List the folders you can open as a workspace: your home folder's subfolders, or --path's.
    Workspaces {
        /// Folder to list (defaults to your home folder).
        #[arg(long)]
        path: Option<String>,
    },
    /// List provider account profiles.
    Profiles,
    /// List GitHub or Linear tasks.
    Tasks {
        #[arg(long, default_value = "github")]
        provider: String,
        #[arg(long)]
        session: Option<String>,
    },
}

#[derive(Debug, Clone, ValueEnum)]
pub(crate) enum BrowserAction {
    Open,
    List,
    Text,
    Snapshot,
    Screenshot,
    Console,
    Click,
    Type,
    Press,
    Scroll,
    Select,
    Wait,
    Layout,
    Viewport,
}

#[derive(Debug, Args)]
pub(crate) struct BrowserArgs {
    /// Browser action to request.
    pub action: BrowserAction,
    /// ID of the chat open in Noyce Desktop (defaults to the chat that started this agent, or `cli` when run standalone).
    #[arg(long, env = "NOYCE_HOST_SESSION_ID")]
    pub session: Option<String>,
    /// Profile ID whose isolated browser storage to use (defaults to the chat's profile or active profile).
    #[arg(long, env = "NOYCE_PROFILE_ID")]
    pub profile: Option<String>,
    /// HTTP or HTTPS address for opening a tab.
    #[arg(long, required_if_eq("action", "open"))]
    pub url: Option<String>,
    /// Tab ID returned by the open or list action.
    #[arg(
        long,
        visible_alias = "tab-id",
        required_if_eq_any([
            ("action", "text"),
            ("action", "snapshot"),
            ("action", "screenshot"),
            ("action", "console"),
            ("action", "click"),
            ("action", "type"),
            ("action", "press"),
            ("action", "scroll"),
            ("action", "select"),
            ("action", "wait"),
        ])
    )]
    pub tab: Option<String>,
    /// Element ref from the latest snapshot (such as e12).
    #[arg(long = "ref")]
    pub element_ref: Option<String>,
    /// CSS selector for the element, instead of --ref.
    #[arg(long)]
    pub selector: Option<String>,
    /// Text to type (for type) or wait for (for wait).
    #[arg(long)]
    pub text: Option<String>,
    /// Press Enter after typing (for type).
    #[arg(long)]
    pub submit: bool,
    /// Named key to press (for press: Enter, Tab, Shift+Tab, Escape, Backspace, Delete, Space, ArrowUp, ArrowDown, ArrowLeft, ArrowRight, Home, End, PageUp, PageDown).
    #[arg(long, required_if_eq("action", "press"))]
    pub key: Option<String>,
    /// Scroll direction without an element (up, down, top, bottom).
    #[arg(long)]
    pub direction: Option<String>,
    /// Option value or visible label (for select).
    #[arg(long, required_if_eq("action", "select"))]
    pub value: Option<String>,
    /// Capture the whole page instead of only the viewport (for screenshot).
    #[arg(long)]
    pub full_page: bool,
    /// Wait timeout in milliseconds, up to 15000 (for wait).
    #[arg(long)]
    pub timeout_ms: Option<u64>,
    /// Page width in CSS pixels, 200 to 4000 (for viewport).
    #[arg(long)]
    pub width: Option<u64>,
    /// Page height in CSS pixels, 200 to 4000 (for viewport).
    #[arg(long)]
    pub height: Option<u64>,
    /// Go back to the pane's own size (for viewport).
    #[arg(long)]
    pub reset: bool,
}

pub(crate) enum CtlCommand {
    Browser(BrowserArgs),
    Worktree(WorktreeAction),
    Session(SessionAction),
    Worker(WorkerAction),
    Schedule(ScheduleAction),
    Target(TargetAction),
    Jake(crate::jake::JakeAction),
}

/// Builds `(payload, requires_confirmation)` for a typed CLI command.
pub(crate) fn build_request(cmd: &CtlCommand) -> (Value, bool) {
    match cmd {
        CtlCommand::Browser(args) => {
            let action = match args.action {
                BrowserAction::Open => "open",
                BrowserAction::List => "list",
                BrowserAction::Text => "text",
                BrowserAction::Snapshot => "snapshot",
                BrowserAction::Screenshot => "screenshot",
                BrowserAction::Console => "console",
                BrowserAction::Click => "click",
                BrowserAction::Type => "type",
                BrowserAction::Press => "press",
                BrowserAction::Scroll => "scroll",
                BrowserAction::Select => "select",
                BrowserAction::Wait => "wait",
                BrowserAction::Layout => "layout",
                BrowserAction::Viewport => "viewport",
            };
            let session = args
                .session
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("cli");
            let mut payload = json!({
                "type": "browser_agent",
                "action": action,
                "session_id": session,
            });
            if let Some(profile) = args
                .profile
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                payload["profile_id"] = json!(profile);
            }
            if let Some(url) = &args.url {
                payload["url"] = json!(url);
            }
            if let Some(tab) = &args.tab {
                payload["tab_id"] = json!(tab);
            }
            if let Some(element_ref) = &args.element_ref {
                payload["ref"] = json!(element_ref);
            }
            if let Some(selector) = &args.selector {
                payload["selector"] = json!(selector);
            }
            if let Some(text) = &args.text {
                payload["text"] = json!(text);
            }
            if args.submit {
                payload["submit"] = json!(true);
            }
            if let Some(key) = &args.key {
                payload["key"] = json!(key);
            }
            if let Some(direction) = &args.direction {
                payload["direction"] = json!(direction);
            }
            if let Some(value) = &args.value {
                payload["value"] = json!(value);
            }
            if args.full_page {
                payload["full_page"] = json!(true);
            }
            if let Some(timeout_ms) = args.timeout_ms {
                payload["timeout_ms"] = json!(timeout_ms);
            }
            if let Some(width) = args.width {
                payload["width"] = json!(width);
            }
            if let Some(height) = args.height {
                payload["height"] = json!(height);
            }
            if args.reset {
                payload["reset"] = json!(true);
            }
            (payload, false)
        }
        CtlCommand::Worktree(action) => match action {
            WorktreeAction::Status { session } => (
                json!({"type": "worktree_status", "session_id": session}),
                false,
            ),
            WorktreeAction::Merge { session } => (
                json!({"type": "worktree_merge", "session_id": session}),
                true,
            ),
            WorktreeAction::Discard { session } => (
                json!({"type": "worktree_discard", "session_id": session}),
                true,
            ),
            WorktreeAction::Archive { session } => (
                json!({"type": "worktree_archive", "session_id": session}),
                true,
            ),
            WorktreeAction::Recover { session } => (
                json!({"type": "worktree_recover", "session_id": session}),
                false,
            ),
        },
        CtlCommand::Session(action) => match action {
            SessionAction::List => (json!({"type": "sessions"}), false),
            SessionAction::Launch {
                agent,
                repo,
                model,
                profile,
                worktree,
            } => {
                let mut payload = json!({
                    "type": "launch",
                    "agent": agent,
                    "repo_path": repo,
                    "worktree": worktree,
                });
                if let Some(m) = model {
                    payload["model"] = json!(m);
                }
                if let Some(p) = profile {
                    payload["profile_id"] = json!(p);
                }
                (payload, false)
            }
            SessionAction::Resume { session } => (
                json!({"type": "resume_session", "session_id": session}),
                false,
            ),
            SessionAction::Export(args) => (crate::export::request(args), false),
        },
        CtlCommand::Worker(action) => match action {
            WorkerAction::List => (json!({"type": "orchestration_list"}), false),
            WorkerAction::Create {
                title,
                repo,
                agent,
                prompt,
                model,
                effort,
                session_id,
                max_concurrency,
                budget,
            } => {
                let mut worker = json!({
                    "id": "w1",
                    "agent": agent,
                    "prompt": prompt,
                });
                if let Some(m) = model.as_deref().filter(|s| !s.trim().is_empty()) {
                    worker["model"] = json!(m);
                }
                if let Some(e) = effort.as_deref().filter(|s| !s.trim().is_empty()) {
                    worker["effort"] = json!(e);
                }
                let mut payload = json!({
                    "type": "orchestration_create",
                    "title": title,
                    "repo_path": repo,
                    "max_concurrency": max_concurrency,
                    "workers": [worker],
                });
                if let Some(sid) = session_id.as_deref().filter(|s| !s.trim().is_empty()) {
                    payload["session_id"] = json!(sid);
                }
                if let Some(limit) = budget {
                    payload["budget_usd"] = json!(limit);
                }
                (payload, false)
            }
            WorkerAction::Limit { plan, usd, .. } => (
                json!({"type": "orchestration_budget", "plan_id": plan, "budget_usd": usd}),
                true,
            ),
            WorkerAction::Step { plan, worker, step } => (
                json!({"type": "workers_step", "plan_id": plan, "worker_id": worker, "step": step}),
                step != "checks",
            ),
            WorkerAction::Run { plan } => {
                (json!({"type": "orchestration_run", "plan_id": plan}), true)
            }
            WorkerAction::Cancel { plan } => (
                json!({"type": "orchestration_cancel", "plan_id": plan}),
                true,
            ),
            WorkerAction::Message { plan, worker, text } => (
                json!({"type": "workers_message", "plan_id": plan, "worker_id": worker, "text": text}),
                false,
            ),
            WorkerAction::Read {
                plan,
                worker,
                limit,
                before,
            } => (
                json!({"type": "workers_read", "plan_id": plan, "worker_id": worker, "limit": limit, "before": before}),
                false,
            ),
            WorkerAction::Stop { plan, worker } => (
                json!({"type": "workers_stop", "plan_id": plan, "worker_id": worker}),
                true,
            ),
            WorkerAction::Pause { plan, worker, now } => (
                json!({"type": "workers_pause", "plan_id": plan, "worker_id": worker, "now": now}),
                false,
            ),
            WorkerAction::Resume { plan, worker } => (
                json!({"type": "workers_resume", "plan_id": plan, "worker_id": worker}),
                false,
            ),
            WorkerAction::Add {
                plan,
                agent,
                prompt,
                label,
                model,
                effort,
                depends_on,
            } => {
                let mut worker =
                    json!({"agent": agent, "prompt": prompt, "depends_on": depends_on});
                for (key, value) in [("label", label), ("model", model), ("effort", effort)] {
                    if let Some(value) = value {
                        worker[key] = json!(value);
                    }
                }
                (
                    json!({"type": "orchestration_add", "plan_id": plan, "workers": [worker]}),
                    false,
                )
            }
        },
        CtlCommand::Schedule(action) => match action {
            ScheduleAction::List { session } => {
                (json!({"type": "schedules", "session_id": session}), false)
            }
            ScheduleAction::Create {
                session,
                prompt,
                delay_seconds,
            } => {
                let delay = i64::try_from(*delay_seconds).unwrap_or(i64::MAX);
                (
                    json!({
                        "type": "schedule",
                        "session_id": session,
                        "id": new_schedule_id(),
                        "text": prompt,
                        "due_at": chrono::Utc::now().timestamp().saturating_add(delay),
                    }),
                    false,
                )
            }
            ScheduleAction::Cancel { id, session } => {
                let mut payload = json!({"type": "cancel_schedule", "id": id});
                if let Some(session) = session {
                    payload["session_id"] = json!(session);
                }
                (payload, true)
            }
        },
        CtlCommand::Jake(action) => crate::jake::request(action),
        CtlCommand::Target(action) => match action {
            TargetAction::Workspaces { path } => {
                let mut payload = json!({"type": "workspaces"});
                if let Some(path) = path {
                    payload["path"] = json!(path);
                }
                (payload, false)
            }
            TargetAction::Profiles => (json!({"type": "profiles"}), false),
            TargetAction::Tasks { provider, session } => {
                let mut payload = json!({"type": "tasks", "provider": provider});
                if let Some(s) = session {
                    payload["session_id"] = json!(s);
                }
                (payload, false)
            }
        },
    }
}

/// Sends a command to a daemon HTTP endpoint and returns `(exit_code, json_envelope)`.
pub(crate) async fn execute_against(
    base_url: &str,
    token: &str,
    payload: Value,
    requires_confirm: bool,
    opts: &CtlGlobalOpts,
) -> (i32, Value) {
    let command_name = payload
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();

    if command_name == "browser_agent"
        && let Err(msg) = noyce_daemon::browser_commands::agent_request(&payload)
    {
        return (
            EXIT_CONFIRM_OR_INPUT,
            json!({"ok": false, "command": command_name, "error": msg}),
        );
    }

    if opts.dry_run {
        return (
            EXIT_OK,
            json!({
                "ok": true,
                "dry_run": true,
                "command": command_name,
                "request": payload,
            }),
        );
    }

    if requires_confirm && !opts.yes {
        return (
            EXIT_CONFIRM_OR_INPUT,
            json!({
                "ok": false,
                "command": command_name,
                "error": "This command changes data. Add --yes to run it, or --dry-run to print the request without sending it.",
            }),
        );
    }

    let timeout = opts.timeout_for(&command_name);
    let client = match reqwest::Client::builder()
        .timeout(timeout)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return (
                EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
                json!({"ok": false, "command": command_name, "error": e.to_string()}),
            );
        }
    };

    let url = format!("{base_url}/api/v1/command");
    let resp = match client
        .post(&url)
        .bearer_auth(token)
        .json(&payload)
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            let error = if e.is_timeout() {
                format!(
                    "The Noyce daemon did not answer within {} ms. Retry with a larger --timeout-ms, or restart the Noyce app if it keeps happening.",
                    timeout.as_millis()
                )
            } else {
                format!(
                    "Could not reach the Noyce daemon: {e}. Open the Noyce app (or run `noyce daemon`) and retry."
                )
            };
            return (
                EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
                json!({"ok": false, "command": command_name, "error": error}),
            );
        }
    };

    let status = resp.status();
    let text = match resp.text().await {
        Ok(t) => t,
        Err(e) => {
            return (
                EXIT_REMOTE_OR_MALFORMED,
                json!({"ok": false, "command": command_name, "error": format!("Could not read daemon response: {e}")}),
            );
        }
    };

    let parsed: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            return (
                EXIT_REMOTE_OR_MALFORMED,
                json!({"ok": false, "command": command_name, "error": format!("Malformed JSON from daemon (HTTP {status}): {e}")}),
            );
        }
    };

    if !status.is_success() || parsed.get("type").and_then(Value::as_str) == Some("error") {
        let msg = parsed
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Daemon returned an error")
            .to_owned();
        return (
            EXIT_REMOTE_OR_MALFORMED,
            json!({"ok": false, "command": command_name, "error": msg, "data": parsed}),
        );
    }

    (
        EXIT_OK,
        json!({
            "ok": true,
            "command": command_name,
            "data": parsed,
        }),
    )
}

/// Says which chat the command runs in, as Noyce told the agent it started there. It is never an
/// option: only the chat that started a worker may write to it, read it or stop it.
fn name_chat(payload: &mut Value, chat: Option<&str>) {
    let Some(chat) = chat.map(str::trim).filter(|chat| !chat.is_empty()) else {
        return;
    };
    match payload["type"].as_str() {
        Some(
            "workers_message"
            | "workers_read"
            | "workers_stop"
            | "workers_pause"
            | "workers_resume"
            | "workers_step"
            | "orchestration_add"
            | "orchestration_budget",
        ) => {
            payload["lead_id"] = json!(chat);
        }
        // A plan started in a chat belongs to it, so that chat can steer it.
        Some("orchestration_create") if payload.get("session_id").is_none() => {
            payload["session_id"] = json!(chat);
        }
        _ => {}
    }
}

/// Sends one request to the daemon on this computer, or says why it was not sent.
pub(crate) async fn send(
    payload: Value,
    requires_confirm: bool,
    opts: &CtlGlobalOpts,
) -> (i32, Value) {
    if opts.dry_run || (requires_confirm && !opts.yes) {
        execute_against("http://127.0.0.1:0", "", payload, requires_confirm, opts).await
    } else if let Some(endpoint) = noyce_daemon::approvals::client::Endpoint::from_daemon_info() {
        let base_url = format!("http://127.0.0.1:{}", endpoint.port);
        execute_against(&base_url, &endpoint.token, payload, requires_confirm, opts).await
    } else {
        (
            EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
            json!({
                "ok": false,
                "command": payload.get("type").and_then(Value::as_str).unwrap_or("unknown"),
                "error": DAEMON_NOT_RUNNING,
            }),
        )
    }
}

pub(crate) async fn run_ctl(cmd: CtlCommand, opts: CtlGlobalOpts) -> i32 {
    let (mut payload, requires_confirm) = build_request(&cmd);
    let chat = std::env::var(noyce_pty::agent_tools::SESSION_ENV).ok();
    name_chat(&mut payload, chat.as_deref());
    // Only for a request that is really sent: a code is asked for, and a removal shows who stays.
    let sent = !(opts.dry_run || (requires_confirm && !opts.yes));
    let by_hand = if sent {
        crate::jake::by_hand(&mut payload, &opts).await
    } else {
        None
    };
    let (code, envelope) = match by_hand {
        Some(done) => done,
        None => send(payload, requires_confirm, &opts).await,
    };

    if opts.json {
        println!("{envelope}");
    } else if code == EXIT_OK && envelope.pointer("/data/type") == Some(&json!("jake")) {
        print!("{}", crate::jake::text(&envelope["data"]));
    } else if code == EXIT_OK && envelope.pointer("/data/type") == Some(&json!("jake_devices")) {
        print!("{}", crate::jake::devices_text(&envelope["data"]));
    } else if code == EXIT_OK {
        println!(
            "{}",
            serde_json::to_string_pretty(&envelope).unwrap_or_else(|_| envelope.to_string())
        );
    } else {
        let err = envelope
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("Command failed");
        eprintln!("[ERROR] {err}");
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn default_opts() -> CtlGlobalOpts {
        CtlGlobalOpts {
            json: true,
            dry_run: false,
            yes: false,
            timeout_ms: Some(1000),
        }
    }

    #[tokio::test]
    async fn dry_run_and_confirmation_gates_work() {
        let (payload, confirm) = build_request(&CtlCommand::Worktree(WorktreeAction::Merge {
            session: "s1".into(),
        }));
        assert!(confirm);

        // Missing --yes -> EXIT_CONFIRM_OR_INPUT
        let (code, env) = execute_against(
            "http://127.0.0.1:1",
            "tok",
            payload.clone(),
            confirm,
            &default_opts(),
        )
        .await;
        assert_eq!(code, EXIT_CONFIRM_OR_INPUT);
        assert_eq!(env["ok"], false);

        // With --dry-run -> EXIT_OK without network
        let mut dry = default_opts();
        dry.dry_run = true;
        let (code, env) =
            execute_against("http://127.0.0.1:1", "tok", payload, confirm, &dry).await;
        assert_eq!(code, EXIT_OK);
        assert_eq!(env["dry_run"], true);
        assert_eq!(env["request"]["type"], "worktree_merge");
    }

    #[tokio::test]
    async fn handles_malformed_output_unsupported_action_and_timeout() {
        // 1. Malformed JSON from daemon
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 1024];
                let _ = sock.read(&mut buf).await;
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nnot-json!")
                    .await;
            }
        });
        let (code, env) = execute_against(
            &format!("http://127.0.0.1:{port}"),
            "tok",
            json!({"type": "profiles"}),
            false,
            &default_opts(),
        )
        .await;
        assert_eq!(code, EXIT_REMOTE_OR_MALFORMED);
        assert!(env["error"].as_str().unwrap().contains("Malformed JSON"));

        // 2. Timeout
        let listener2 = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port2 = listener2.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((_sock, _)) = listener2.accept().await {
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
        });
        let mut fast = default_opts();
        fast.timeout_ms = Some(100);
        let (code, _) = execute_against(
            &format!("http://127.0.0.1:{port2}"),
            "tok",
            json!({"type": "profiles"}),
            false,
            &fast,
        )
        .await;
        assert_eq!(code, EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT);
    }

    #[tokio::test]
    async fn daemon_parity_against_real_command_dispatch() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = [0u8; 2048];
                let _ = sock.read(&mut buf).await;
                let body = r#"{"type":"profiles","profiles":[],"defaults":[]}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = sock.write_all(resp.as_bytes()).await;
            }
        });
        let (payload, confirm) = build_request(&CtlCommand::Target(TargetAction::Profiles));
        let (code, env) = execute_against(
            &format!("http://127.0.0.1:{port}"),
            "secret-tok",
            payload,
            confirm,
            &default_opts(),
        )
        .await;
        assert_eq!(code, EXIT_OK);
        assert_eq!(env["ok"], true);
        assert_eq!(env["data"]["type"], "profiles");
    }

    #[test]
    fn schedule_requests_carry_what_the_daemon_reads() {
        let before = chrono::Utc::now().timestamp();
        let (create, confirm) = build_request(&CtlCommand::Schedule(ScheduleAction::Create {
            session: "chat-1".into(),
            prompt: "run the tests".into(),
            delay_seconds: 90,
        }));
        assert!(!confirm);
        assert_eq!(create["type"], "schedule");
        assert_eq!(create["session_id"], "chat-1");
        assert_eq!(create["text"], "run the tests");
        let due = create["due_at"].as_i64().expect("due_at");
        assert!((before + 90..=chrono::Utc::now().timestamp() + 90).contains(&due));
        // The daemon accepts 1 to 128 letters, digits, '-' or '_'.
        let id = create["id"].as_str().expect("id");
        assert!(!id.is_empty() && id.len() <= 128);
        assert!(
            id.bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        );

        let (cancel, confirm) = build_request(&CtlCommand::Schedule(ScheduleAction::Cancel {
            id: id.to_owned(),
            session: None,
        }));
        assert!(confirm);
        assert_eq!(cancel, json!({"type": "cancel_schedule", "id": id}));
        let (cancel, _) = build_request(&CtlCommand::Schedule(ScheduleAction::Cancel {
            id: id.to_owned(),
            session: Some("chat-1".into()),
        }));
        assert_eq!(cancel["session_id"], "chat-1");
    }

    #[test]
    fn schedule_delay_is_checked_before_sending() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            action: ScheduleAction,
        }
        let parse = |delay: &str| {
            Cli::try_parse_from([
                "schedule",
                "create",
                "--session",
                "s",
                "--prompt",
                "p",
                "--delay-seconds",
                delay,
            ])
        };
        assert!(parse("0").is_err());
        assert!(parse("31536001").is_err());
        assert!(parse("60").is_ok());
    }

    #[test]
    fn browser_waits_longer_than_the_daemon_and_workspaces_take_a_path() {
        let opts = default_opts();
        let defaults = CtlGlobalOpts {
            timeout_ms: None,
            ..opts
        };
        assert!(defaults.timeout_for("browser_agent") > Duration::from_secs(30));
        assert_eq!(defaults.timeout_for("profiles"), Duration::from_secs(10));
        let explicit = CtlGlobalOpts {
            timeout_ms: Some(2_000),
            ..defaults
        };
        assert_eq!(
            explicit.timeout_for("browser_agent"),
            Duration::from_secs(2)
        );
        let (payload, _) = build_request(&CtlCommand::Target(TargetAction::Workspaces {
            path: Some("/home/me/src".into()),
        }));
        assert_eq!(
            payload,
            json!({"type": "workspaces", "path": "/home/me/src"})
        );
    }

    #[test]
    fn browser_cli_supports_all_mcp_actions_and_shares_validation() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(flatten)]
            args: BrowserArgs,
        }
        for act in noyce_daemon::browser_commands::ACTIONS {
            assert!(
                BrowserAction::from_str(act, true).is_ok(),
                "missing CLI action: {act}"
            );
        }
        let parsed = Cli::try_parse_from([
            "browser",
            "click",
            "--session",
            "chat-1",
            "--tab",
            "t-1",
            "--ref",
            "e4",
        ]);
        assert!(parsed.is_ok());

        let (payload, confirm) = build_request(&CtlCommand::Browser(BrowserArgs {
            action: BrowserAction::Type,
            session: Some("chat-1".into()),
            profile: Some("work".into()),
            url: None,
            tab: Some("t-1".into()),
            element_ref: Some("e4".into()),
            selector: None,
            text: Some("hello".into()),
            submit: true,
            key: None,
            direction: None,
            value: None,
            full_page: false,
            timeout_ms: None,
            width: None,
            height: None,
            reset: false,
        }));
        assert!(!confirm);
        assert_eq!(payload["action"], "type");
        assert_eq!(payload["session_id"], "chat-1");
        assert_eq!(payload["profile_id"], "work");
        assert_eq!(payload["ref"], "e4");
        assert_eq!(payload["text"], "hello");
        assert_eq!(payload["submit"], true);
        assert!(noyce_daemon::browser_commands::agent_request(&payload).is_ok());

        let (cli_default_payload, _) = build_request(&CtlCommand::Browser(BrowserArgs {
            action: BrowserAction::List,
            session: None,
            profile: None,
            url: None,
            tab: None,
            element_ref: None,
            selector: None,
            text: None,
            submit: false,
            key: None,
            direction: None,
            value: None,
            full_page: false,
            timeout_ms: None,
            width: None,
            height: None,
            reset: false,
        }));
        assert_eq!(cli_default_payload["session_id"], "cli");
        assert!(cli_default_payload.get("profile_id").is_none());

        let (bad_payload, _) = build_request(&CtlCommand::Browser(BrowserArgs {
            action: BrowserAction::Click,
            session: Some("chat-1".into()),
            profile: None,
            url: None,
            tab: Some("t-1".into()),
            element_ref: None,
            selector: None,
            text: None,
            submit: false,
            key: None,
            direction: None,
            value: None,
            full_page: false,
            timeout_ms: None,
            width: None,
            height: None,
            reset: false,
        }));
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let (code, env) = rt.block_on(execute_against(
            "http://127.0.0.1:1",
            "tok",
            bad_payload,
            false,
            &default_opts(),
        ));
        assert_eq!(code, EXIT_CONFIRM_OR_INPUT);
        assert_eq!(env["ok"], false);
    }

    #[test]
    fn a_worker_command_names_its_chat_from_the_launch_and_from_nothing_else() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            action: WorkerAction,
        }
        let build = |args: &[&str]| {
            let line = std::iter::once("worker").chain(args.iter().copied());
            Cli::try_parse_from(line).map(|cli| build_request(&CtlCommand::Worker(cli.action)))
        };
        let (mut message, confirm) = build(&[
            "message", "--plan", "p", "--worker", "w1", "--text", "Go on",
        ])
        .expect("message");
        assert!(!confirm);
        assert!(
            message.get("lead_id").is_none(),
            "it says who asks only from the launch"
        );
        name_chat(&mut message, Some("lead-1"));
        assert_eq!(
            message,
            json!({"type": "workers_message", "plan_id": "p", "worker_id": "w1", "text": "Go on", "lead_id": "lead-1"})
        );
        assert!(build(&["message", "--text", "to whom"]).is_err());
        for args in [
            &[
                "message",
                "--worker",
                "w1",
                "--text",
                "x",
                "--lead-id",
                "other",
            ][..],
            &["read", "--worker", "w1", "--session-id", "other"],
            &["stop", "--worker", "w1", "--session-id", "other"],
        ] {
            assert!(build(args).is_err(), "no option names the chat: {args:?}");
        }
        let (read, _) = build(&["read", "--worker", "one", "--limit", "3"]).expect("read");
        assert_eq!(read["type"], "workers_read");
        assert_eq!(read["limit"], 3);
        assert!(build(&["read", "--worker", "one", "--limit", "51"]).is_err());
        let (stop, confirm) = build(&["stop", "--plan", "p", "--worker", "w1"]).expect("stop");
        assert!(confirm, "stopping asks for --yes");
        assert_eq!(stop["type"], "workers_stop");
        let (mut pause, _) = build(&["pause", "--plan", "p", "--now"]).expect("pause");
        name_chat(&mut pause, Some("lead-1"));
        assert_eq!(
            pause,
            json!({"type": "workers_pause", "plan_id": "p", "worker_id": null, "now": true, "lead_id": "lead-1"})
        );
        let (checks, confirm) = build(&["step", "--worker", "one", "checks"]).expect("checks");
        assert!(!confirm);
        assert_eq!(
            checks,
            json!({"type": "workers_step", "plan_id": null, "worker_id": "one", "step": "checks"})
        );
        let (mut merge, confirm) =
            build(&["step", "--plan", "p", "--worker", "w1", "merge"]).expect("merge");
        assert!(confirm, "merging asks for --yes");
        name_chat(&mut merge, Some("lead-1"));
        assert_eq!(
            merge["lead_id"], "lead-1",
            "an agent does not pass as the person"
        );
        assert!(build(&["step", "--worker", "w1", "deploy"]).is_err());
        let (mut limit, confirm) = build(&["limit", "--plan", "p", "--usd", "5"]).expect("limit");
        assert!(confirm);
        name_chat(&mut limit, Some("lead-1"));
        assert_eq!(
            limit,
            json!({"type": "orchestration_budget", "plan_id": "p", "budget_usd": 5.0, "lead_id": "lead-1"})
        );
        let (none, _) = build(&["limit", "--plan", "p", "--none"]).expect("no limit");
        assert_eq!(none["budget_usd"], Value::Null);
        assert!(build(&["limit", "--plan", "p"]).is_err());
        let (mut resume, _) = build(&["resume"]).expect("all of this chat");
        name_chat(&mut resume, Some("lead-1"));
        assert_eq!(resume["type"], "workers_resume");
        assert_eq!(resume["lead_id"], "lead-1");
        let (mut add, _) = build(&[
            "add",
            "--plan",
            "p",
            "--agent",
            "codex",
            "--prompt",
            "Test it",
            "--depends-on",
            "w1,w2",
        ])
        .expect("add");
        name_chat(&mut add, Some("lead-1"));
        assert_eq!(
            add,
            json!({"type": "orchestration_add", "plan_id": "p", "lead_id": "lead-1",
                "workers": [{"agent": "codex", "prompt": "Test it", "depends_on": ["w1", "w2"]}]})
        );
        // Started in a chat, a plan is that chat's; a chat named on the line wins.
        let mut create = json!({"type": "orchestration_create"});
        name_chat(&mut create, Some("lead-1"));
        assert_eq!(create["session_id"], "lead-1");
        let mut named = json!({"type": "orchestration_create", "session_id": "other"});
        name_chat(&mut named, Some("lead-1"));
        assert_eq!(named["session_id"], "other");
        let mut outside = json!({"type": "workers_read"});
        name_chat(&mut outside, None);
        assert_eq!(outside, json!({"type": "workers_read"}));
    }

    #[tokio::test]
    async fn worker_create_serializes_optional_model_effort_and_session_id() {
        use clap::Parser;
        #[derive(Parser)]
        struct Cli {
            #[command(subcommand)]
            action: WorkerAction,
        }

        // Backwards-compatible invocation without optional flags.
        let base = Cli::try_parse_from([
            "worker",
            "create",
            "--title",
            "T",
            "--repo",
            "/repo",
            "--agent",
            "claude-code",
            "--prompt",
            "Do work",
        ])
        .expect("base parse");
        let (base_payload, confirm) = build_request(&CtlCommand::Worker(base.action));
        assert!(!confirm);
        assert_eq!(base_payload["type"], "orchestration_create");
        assert!(base_payload.get("session_id").is_none());
        assert!(base_payload["workers"][0].get("model").is_none());
        assert!(base_payload["workers"][0].get("effort").is_none());

        // Full invocation with --model, --effort, --session-id.
        let full = Cli::try_parse_from([
            "worker",
            "create",
            "--title",
            "Pinned",
            "--repo",
            "/repo",
            "--agent",
            "codex",
            "--prompt",
            "Fix bug",
            "--model",
            "gpt-5",
            "--effort",
            "high",
            "--session-id",
            "lead-42",
            "--max-concurrency",
            "4",
        ])
        .expect("full parse");
        let (payload, confirm) = build_request(&CtlCommand::Worker(full.action));
        assert!(!confirm);
        assert_eq!(payload["session_id"], "lead-42");
        assert_eq!(payload["max_concurrency"], 4);
        assert_eq!(payload["workers"][0]["model"], "gpt-5");
        assert_eq!(payload["workers"][0]["effort"], "high");

        let mut dry = default_opts();
        dry.dry_run = true;
        let (code, env) =
            execute_against("http://127.0.0.1:1", "tok", payload, confirm, &dry).await;
        assert_eq!(code, EXIT_OK);
        assert_eq!(env["dry_run"], true);
        assert_eq!(env["request"]["session_id"], "lead-42");
        assert_eq!(env["request"]["workers"][0]["model"], "gpt-5");
        assert_eq!(env["request"]["workers"][0]["effort"], "high");
    }
}
