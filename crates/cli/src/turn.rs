//! `noyce turn -- <command>`: runs a heavy command when no other one runs on this computer. The
//! queue is in the daemon (`turns.rs` there), and this side only asks it every two seconds. It
//! never stands in the way: without an answer the command simply runs.

use noyce_daemon::approvals::client::{Endpoint, call};
use serde_json::{Value, json};
use std::io::Write as _;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_secs(2);
const REPLY: Duration = Duration::from_secs(5);
/// How long Noyce may be gone (an update restarts it) before a waiting command runs anyway.
const PATIENCE: Duration = Duration::from_secs(10);
/// Set for a command that has its turn: what it starts in turn does not wait for it.
const INSIDE: &str = "NOYCE_TURN";
const NOT_FOUND: i32 = 127;
const INTERRUPTED: i32 = 130;

#[derive(Debug, clap::Args)]
pub(crate) struct TurnArgs {
    /// Hold a place until standard input closes, for a script that runs the command itself.
    #[arg(long, hide = true)]
    hold: bool,
    /// The command to run. Left out, it shows who runs and who waits.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    command: Vec<String>,
}

pub(crate) async fn run(args: TurnArgs) -> i32 {
    if args.hold {
        return hold(&args.command).await;
    }
    let Some((program, rest)) = args.command.split_first() else {
        return list().await;
    };
    let turn = Turn::new(&args.command);
    if let Some(turn) = &turn {
        tokio::select! {
            () = turn.wait() => {}
            () = stopped() => {
                turn.free().await;
                return INTERRUPTED;
            }
        }
    }
    let code = tokio::select! {
        code = child(program, rest) => code,
        () = keep(turn.as_ref()) => 0,
    };
    if let Some(turn) = turn {
        turn.free().await;
    }
    code
}

/// Runs the command with this terminal's input and output, and gives its exit code.
async fn child(program: &str, args: &[String]) -> i32 {
    let resolved = noyce_platform::executables::resolve_command(program);
    let started = tokio::process::Command::new(resolved)
        .args(args)
        .env(INSIDE, "1")
        .kill_on_drop(true)
        .spawn();
    let mut child = match started {
        Ok(child) => child,
        Err(error) => {
            eprintln!("noyce turn: {program} could not be started: {error}");
            return NOT_FOUND;
        }
    };
    let status = loop {
        tokio::select! {
            status = child.wait() => break status,
            // Ctrl+C reaches the command too; how it ends is up to it.
            _ = tokio::signal::ctrl_c() => {}
            () = terminated() => pass_on(child.id()).await,
        }
    };
    status.map_or(1, code_of)
}

fn code_of(status: std::process::ExitStatus) -> i32 {
    #[cfg(unix)]
    if let Some(signal) = std::os::unix::process::ExitStatusExt::signal(&status) {
        return 128 + signal;
    }
    status.code().unwrap_or(1)
}

async fn stopped() {
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminated() => {}
    }
}

async fn terminated() {
    #[cfg(unix)]
    if let Ok(mut signal) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        signal.recv().await;
        return;
    }
    std::future::pending().await
}

/// Asks the command to end, as this program was asked.
async fn pass_on(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = tokio::process::Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .status()
            .await;
    }
}

/// One place in the queue.
struct Turn {
    id: String,
    chat: Option<String>,
    command: String,
    since: Instant,
}

impl Turn {
    /// `None` when there is nothing to wait for: Noyce is not running, or this command was
    /// started by one that has its turn.
    fn new(command: &[String]) -> Option<Self> {
        if std::env::var_os(INSIDE).is_some() {
            return None;
        }
        Endpoint::from_daemon_info()?;
        let started = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default();
        Some(Self {
            id: format!("{}-{}", std::process::id(), started.as_nanos()),
            chat: std::env::var(noyce_pty::agent_tools::SESSION_ENV).ok(),
            command: command.join(" "),
            since: Instant::now(),
        })
    }

    async fn ask(&self, kind: &str, running: Option<Duration>) -> Option<Value> {
        // Read anew each time: a restarted Noyce listens elsewhere.
        send(json!({
            "type": kind,
            "id": self.id,
            "chat": self.chat,
            "command": self.command,
            "waited_s": self.since.elapsed().as_secs(),
            "running_s": running.map(|it| it.as_secs()),
        }))
        .await
    }

    /// Returns when the command may run.
    async fn wait(&self) {
        let mut heard: Option<Instant> = None;
        let mut said = String::new();
        loop {
            match self.ask("turn_take", None).await {
                Some(reply) if reply["go"] == false => {
                    heard = Some(Instant::now());
                    let now = waiting(&reply);
                    if now != said {
                        eprintln!("noyce turn: {now}");
                        said = now;
                    }
                }
                // Its turn, or a Noyce that knows no turns.
                Some(_) => return,
                None if heard.is_none_or(|at| at.elapsed() >= PATIENCE) => {
                    if heard.is_some() {
                        eprintln!(
                            "noyce turn: Noyce does not answer any more, so the command runs now."
                        );
                    }
                    return;
                }
                None => {}
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn free(&self) {
        let _ = self.ask("turn_free", None).await;
    }
}

/// Keeps the place for as long as this is polled.
async fn keep(turn: Option<&Turn>) {
    let Some(turn) = turn else {
        return std::future::pending().await;
    };
    let since = Instant::now();
    loop {
        tokio::time::sleep(POLL).await;
        let _ = turn.ask("turn_take", Some(since.elapsed())).await;
    }
}

fn waiting(reply: &Value) -> String {
    let ahead = match reply["ahead"].as_u64() {
        Some(0) | None => "waiting for a moment".to_owned(),
        Some(1) => "waiting for its turn, 1 command is ahead".to_owned(),
        Some(n) => format!("waiting for its turn, {n} commands are ahead"),
    };
    match reply["running"].as_str() {
        Some(running) => format!("{ahead}. Running now: {running}"),
        None => ahead,
    }
}

async fn send(request: Value) -> Option<Value> {
    let asked = tokio::task::spawn_blocking(move || {
        let endpoint = Endpoint::from_daemon_info()?;
        call(&endpoint, "POST", "/api/v1/command", Some(&request), REPLY)
    });
    asked.await.ok().flatten()
}

/// Says "go" on standard output when the turn has come, and holds it until standard input
/// closes: whoever holds the other end has ended by then, in whatever way.
async fn hold(command: &[String]) -> i32 {
    let (ended, closed) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        drop(ended);
    });
    let turn = Turn::new(command);
    let turns = async {
        if let Some(turn) = &turn {
            turn.wait().await;
        }
        let mut output = std::io::stdout();
        let _ = writeln!(output, "go").and_then(|()| output.flush());
        keep(turn.as_ref()).await;
    };
    tokio::select! {
        _ = closed => {}
        () = turns => {}
    }
    if let Some(turn) = &turn {
        turn.free().await;
    }
    0
}

async fn list() -> i32 {
    let Some(reply) = send(json!({"type": "turns_list"})).await else {
        println!("Noyce is not running, so heavy commands do not wait for each other.");
        return 0;
    };
    print!("{}", text(&reply));
    0
}

fn text(reply: &Value) -> String {
    let turns = reply["turns"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if turns.is_empty() {
        return "No heavy command is running or waiting.\n".to_owned();
    }
    turns
        .iter()
        .map(|turn| {
            let state = if turn["state"] == "running" {
                "Running"
            } else {
                "Waiting"
            };
            let worker = turn["worker"]
                .as_str()
                .map(|worker| format!(" ({worker})"))
                .unwrap_or_default();
            let minutes = turn["seconds"].as_u64().unwrap_or_default() / 60;
            let time = match minutes {
                0 => "less than a minute".to_owned(),
                n => format!("{n} min"),
            };
            let command = turn["command"].as_str().unwrap_or("a command");
            format!("{state}: {command}{worker}, {time}\n")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_who_runs_and_who_waits() {
        assert_eq!(
            text(&json!({"turns": []})),
            "No heavy command is running or waiting.\n"
        );
        let turns = json!({"turns": [
            {"state": "running", "command": "cargo test", "worker": "Fix login", "seconds": 190},
            {"state": "waiting", "command": "npm test", "worker": null, "seconds": 20},
        ]});
        assert_eq!(
            text(&turns),
            "Running: cargo test (Fix login), 3 min\nWaiting: npm test, less than a minute\n"
        );
        let reply = json!({"go": false, "ahead": 2, "running": "cargo test"});
        assert_eq!(
            waiting(&reply),
            "waiting for its turn, 2 commands are ahead. Running now: cargo test"
        );
    }
}
