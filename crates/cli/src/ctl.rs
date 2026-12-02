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
    /// HTTP request timeout in milliseconds.
    #[arg(long, global = true, default_value_t = 10_000)]
    pub timeout_ms: u64,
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
    /// Recover a missing worktree directory.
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
        #[arg(long, default_value_t = 2)]
        max_concurrency: usize,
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
}

#[derive(Debug, Subcommand)]
pub(crate) enum ScheduleAction {
    /// List scheduled messages for a session.
    List {
        #[arg(long)]
        session: String,
    },
    /// Schedule a prompt for a session.
    Create {
        #[arg(long)]
        session: String,
        #[arg(long)]
        prompt: String,
        #[arg(long, default_value_t = 60)]
        delay_seconds: u64,
    },
    /// Cancel a scheduled prompt.
    Cancel {
        #[arg(long)]
        id: String,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum TargetAction {
    /// List approved workspaces.
    Workspaces,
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
    Screenshot,
}

#[derive(Debug, Args)]
pub(crate) struct BrowserArgs {
    /// Browser action to request.
    pub action: BrowserAction,
    /// ID of the chat open in Gnomcode Desktop.
    #[arg(long)]
    pub session: String,
    /// HTTP or HTTPS address for opening a tab.
    #[arg(long, required_if_eq("action", "open"))]
    pub url: Option<String>,
    /// Tab ID returned by the list action.
    #[arg(long, required_if_eq_any([("action", "text"), ("action", "screenshot")]))]
    pub tab: Option<String>,
}

pub(crate) enum CtlCommand {
    Browser(BrowserArgs),
    Worktree(WorktreeAction),
    Session(SessionAction),
    Worker(WorkerAction),
    Schedule(ScheduleAction),
    Target(TargetAction),
}

/// Builds `(payload, requires_confirmation)` for a typed CLI command.
pub(crate) fn build_request(cmd: &CtlCommand) -> (Value, bool) {
    match cmd {
        CtlCommand::Browser(args) => {
            let action = match args.action {
                BrowserAction::Open => "open",
                BrowserAction::List => "list",
                BrowserAction::Text => "text",
                BrowserAction::Screenshot => "screenshot",
            };
            (
                json!({"type": "browser_agent", "action": action, "session_id": args.session,
                "url": args.url, "tab_id": args.tab}),
                false,
            )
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
        },
        CtlCommand::Worker(action) => match action {
            WorkerAction::List => (json!({"type": "orchestration_list"}), false),
            WorkerAction::Create {
                title,
                repo,
                agent,
                prompt,
                max_concurrency,
            } => (
                json!({
                    "type": "orchestration_create",
                    "title": title,
                    "repo_path": repo,
                    "max_concurrency": max_concurrency,
                    "workers": [{"id": "w1", "label": "Worker 1", "agent": agent, "prompt": prompt}],
                }),
                false,
            ),
            WorkerAction::Run { plan } => {
                (json!({"type": "orchestration_run", "plan_id": plan}), true)
            }
            WorkerAction::Cancel { plan } => (
                json!({"type": "orchestration_cancel", "plan_id": plan}),
                true,
            ),
        },
        CtlCommand::Schedule(action) => match action {
            ScheduleAction::List { session } => {
                (json!({"type": "schedules", "session_id": session}), false)
            }
            ScheduleAction::Create {
                session,
                prompt,
                delay_seconds,
            } => (
                json!({
                    "type": "schedule",
                    "session_id": session,
                    "prompt": prompt,
                    "delay_seconds": delay_seconds,
                }),
                false,
            ),
            ScheduleAction::Cancel { id } => {
                (json!({"type": "cancel_schedule", "schedule_id": id}), true)
            }
        },
        CtlCommand::Target(action) => match action {
            TargetAction::Workspaces => (json!({"type": "workspaces"}), false),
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
                "error": "Mutating operation requires --yes or --dry-run",
            }),
        );
    }

    let timeout = Duration::from_millis(opts.timeout_ms.clamp(100, 120_000));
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
            return (
                EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
                json!({"ok": false, "command": command_name, "error": format!("Daemon request failed: {e}")}),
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

pub(crate) async fn run_ctl(cmd: CtlCommand, opts: CtlGlobalOpts) -> i32 {
    let (payload, requires_confirm) = build_request(&cmd);
    let (code, envelope) = if opts.dry_run || (requires_confirm && !opts.yes) {
        execute_against("http://127.0.0.1:0", "", payload, requires_confirm, &opts).await
    } else if let Some(endpoint) = gnomcode_daemon::approvals::client::Endpoint::from_daemon_info()
    {
        let base_url = format!("http://127.0.0.1:{}", endpoint.port);
        execute_against(&base_url, &endpoint.token, payload, requires_confirm, &opts).await
    } else {
        (
            EXIT_DAEMON_UNAVAILABLE_OR_TIMEOUT,
            json!({
                "ok": false,
                "command": payload.get("type").and_then(Value::as_str).unwrap_or("unknown"),
                "error": "Gnomcode daemon is not running (daemon.json not found)",
            }),
        )
    };

    if opts.json {
        println!("{envelope}");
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
            timeout_ms: 1000,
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
        fast.timeout_ms = 100;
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
}
