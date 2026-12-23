//! Persistent per-profile headless Playwright browser fallback for `browser_commands`.
//!
//! Eliminates the Desktop `NO_PANE` dead-end when an agent or remote caller uses `noyce_browser`
//! or `noyce browser` without an open Desktop pane for that chat. Keeps one headless Chromium
//! context per resolved `profile_id` inside `<NOYCE_HOME>/profiles/<id>/browser-data/`.

use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio::sync::Mutex;

const WORKER_SCRIPT: &str = include_str!("browser_headless_worker.mjs");
const REQUEST_TIMEOUT: Duration = Duration::from_secs(25);
const SHUTDOWN_WAIT: Duration = Duration::from_millis(1500);

static NEXT_REQ_ID: AtomicU64 = AtomicU64::new(1);

struct WorkerProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

#[derive(Default)]
pub(crate) struct WorkerState {
    process: Option<WorkerProcess>,
}

static WORKER: LazyLock<Mutex<WorkerState>> = LazyLock::new(|| Mutex::new(WorkerState::default()));

/// Returns `true` unless `NOYCE_HEADLESS_BROWSER=0` disables headless browser fallback.
pub(crate) fn enabled() -> bool {
    std::env::var("NOYCE_HEADLESS_BROWSER").ok().as_deref() != Some("0")
}

/// Returns `true` when `NOYCE_HEADLESS=1` or headless daemon mode forces headless execution immediately.
pub(crate) fn force_headless_env() -> bool {
    crate::byovm::is_headless_mode() || std::env::var("NOYCE_HEADLESS").ok().as_deref() == Some("1")
}

/// Gracefully shuts down any active headless worker and its Chromium contexts.
pub(crate) async fn shutdown() {
    shutdown_state(&WORKER).await;
}

async fn shutdown_state(state: &Mutex<WorkerState>) {
    let process = {
        let mut guard = state.lock().await;
        guard.process.take()
    };
    let Some(mut proc) = process else {
        return;
    };
    drop(proc.stdin);
    drop(proc.stdout);
    if tokio::time::timeout(SHUTDOWN_WAIT, proc.child.wait())
        .await
        .is_err()
    {
        let _ = proc.child.kill().await;
        let _ = proc.child.wait().await;
    }
}

fn err_reply(message: impl Into<String>) -> Value {
    json!({ "type": "error", "message": message.into() })
}

fn spawn_worker(script_path: &Path) -> Result<WorkerProcess, String> {
    let mut cmd = noyce_platform::executables::background_command("node");
    cmd.arg(script_path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = tokio::process::Command::from(cmd)
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Could not start headless browser worker (node): {e}"))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| "Could not open stdin pipe to headless browser worker.".to_owned())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "Could not open stdout pipe to headless browser worker.".to_owned())?;
    Ok(WorkerProcess {
        child,
        stdin,
        stdout: BufReader::new(stdout),
    })
}

async fn kill_worker(process: Option<WorkerProcess>) {
    if let Some(mut proc) = process {
        let _ = proc.child.kill().await;
        let _ = proc.child.wait().await;
    }
}

async fn send_request(
    state: &Mutex<WorkerState>,
    script_path: &Path,
    payload: &Value,
    timeout: Duration,
) -> Result<Value, String> {
    let mut guard = state.lock().await;
    let needs_spawn = !matches!(
        guard.process.as_mut().map(|p| p.child.try_wait()),
        Some(Ok(None))
    );
    if needs_spawn {
        kill_worker(guard.process.take()).await;
        guard.process = Some(spawn_worker(script_path)?);
    }
    let proc = guard
        .process
        .as_mut()
        .ok_or_else(|| "Headless browser worker did not initialize.".to_owned())?;

    let req_id = payload["id"].as_str().unwrap_or_default();
    let mut line = serde_json::to_string(payload)
        .map_err(|e| format!("Could not serialize headless browser request: {e}"))?;
    line.push('\n');

    let write_res = tokio::time::timeout(timeout, async {
        proc.stdin.write_all(line.as_bytes()).await?;
        proc.stdin.flush().await
    })
    .await;
    match write_res {
        Ok(Ok(())) => {}
        _ => {
            kill_worker(guard.process.take()).await;
            return Err("Headless browser worker closed while accepting the request.".to_owned());
        }
    }

    let read_res = tokio::time::timeout(timeout, async {
        loop {
            let mut raw = String::new();
            let n = proc.stdout.read_line(&mut raw).await?;
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "headless worker exited",
                ));
            }
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Ok(parsed) = serde_json::from_str::<Value>(trimmed)
                && parsed["id"].as_str() == Some(req_id)
            {
                return Ok(parsed);
            }
        }
    })
    .await;

    match read_res {
        Ok(Ok(reply)) => Ok(reply),
        Ok(Err(e)) => {
            kill_worker(guard.process.take()).await;
            Err(format!(
                "Headless browser worker stopped before replying: {e}"
            ))
        }
        Err(_) => {
            kill_worker(guard.process.take()).await;
            Err("Headless browser action did not finish within 25 seconds.".to_owned())
        }
    }
}

/// Runs one validated `browser_commands` job in an isolated headless Chromium context for `profile_id`.
pub(crate) async fn execute(profile_id: &str, session_id: &str, job: Value, home: &Path) -> Value {
    let script_path = home.join("runtime").join("browser-headless-worker.mjs");
    if let Err(e) = noyce_platform::write_private_file(&script_path, WORKER_SCRIPT.as_bytes()) {
        return err_reply(format!(
            "Could not prepare headless browser worker script: {e}"
        ));
    }
    execute_with_state(
        &WORKER,
        &script_path,
        profile_id,
        session_id,
        job,
        home,
        REQUEST_TIMEOUT,
    )
    .await
}

pub(crate) async fn execute_with_state(
    state: &Mutex<WorkerState>,
    script_path: &Path,
    profile_id: &str,
    session_id: &str,
    job: Value,
    home: &Path,
    timeout: Duration,
) -> Value {
    let user_data_dir = match noyce_platform::ensure_profile_browser_data_dir_in(home, profile_id) {
        Ok(dir) => dir,
        Err(msg) => return err_reply(msg),
    };
    let proof_dir = match noyce_platform::ensure_proof_browser_dir_in(home) {
        Ok(dir) => dir,
        Err(msg) => return err_reply(msg),
    };
    let req_id = format!("hl-{}", NEXT_REQ_ID.fetch_add(1, Ordering::Relaxed));
    let payload = json!({
        "id": req_id,
        "profile_id": profile_id,
        "user_data_dir": user_data_dir,
        "proof_dir": proof_dir,
        "session_id": session_id,
        "job": job,
    });
    match send_request(state, script_path, &payload, timeout).await {
        Ok(reply) if reply["ok"] == true => json!({
            "type": "browser_agent",
            "result": reply["result"].clone(),
        }),
        Ok(reply) => err_reply(
            reply["error"]
                .as_str()
                .unwrap_or("Headless browser action failed."),
        ),
        Err(msg) => err_reply(msg),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn rejects_invalid_profile_id_before_spawning_worker() {
        let dir = tempfile::tempdir().expect("tempdir");
        let script = dir.path().join("never-called.mjs");
        let state = Mutex::new(WorkerState::default());
        let reply = execute_with_state(
            &state,
            &script,
            "../evil",
            "chat-1",
            json!({ "action": "list" }),
            dir.path(),
            Duration::from_secs(2),
        )
        .await;
        assert_eq!(reply["type"], "error");
        assert!(
            reply["message"]
                .as_str()
                .unwrap_or_default()
                .contains("Profile")
        );
    }

    #[tokio::test]
    async fn mock_worker_handles_success_error_and_timeout_recovery() {
        let dir = tempfile::tempdir().expect("tempdir");
        let script = dir.path().join("mock-worker.mjs");
        std::fs::write(
            &script,
            r#"
            import { createInterface } from 'node:readline';
            const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
            for await (const line of rl) {
              if (!line.trim()) continue;
              const req = JSON.parse(line);
              if (req.job.action === 'hang') {
                await new Promise((r) => setTimeout(r, 5000));
              } else if (req.job.action === 'fail') {
                process.stdout.write(JSON.stringify({ id: req.id, ok: false, error: 'boom' }) + '\n');
              } else {
                process.stdout.write(JSON.stringify({
                  id: req.id,
                  ok: true,
                  result: { profile: req.profile_id, session: req.session_id, action: req.job.action }
                }) + '\n');
              }
            }
            "#,
        )
        .expect("write mock worker");
        let state = Mutex::new(WorkerState::default());

        let ok = execute_with_state(
            &state,
            &script,
            "work",
            "chat-1",
            json!({ "action": "list" }),
            dir.path(),
            REQUEST_TIMEOUT,
        )
        .await;
        assert_eq!(ok["type"], "browser_agent", "{ok}");
        assert_eq!(ok["result"]["profile"], "work");
        assert_eq!(ok["result"]["session"], "chat-1");
        assert!(
            dir.path()
                .join("profiles")
                .join("work")
                .join("browser-data")
                .is_dir()
        );

        let err = execute_with_state(
            &state,
            &script,
            "work",
            "chat-1",
            json!({ "action": "fail" }),
            dir.path(),
            REQUEST_TIMEOUT,
        )
        .await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["message"], "boom");

        let timed_out = execute_with_state(
            &state,
            &script,
            "work",
            "chat-1",
            json!({ "action": "hang" }),
            dir.path(),
            Duration::from_millis(120),
        )
        .await;
        assert_eq!(timed_out["type"], "error");
        assert!(
            timed_out["message"]
                .as_str()
                .unwrap_or_default()
                .contains("did not finish")
        );

        // Next call recovers cleanly with a fresh worker after timeout.
        let recovered = execute_with_state(
            &state,
            &script,
            "default",
            "chat-2",
            json!({ "action": "open" }),
            dir.path(),
            REQUEST_TIMEOUT,
        )
        .await;
        assert_eq!(recovered["type"], "browser_agent", "{recovered}");
        assert_eq!(recovered["result"]["profile"], "default");

        shutdown_state(&state).await;
    }
}
