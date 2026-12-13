//! Read-only, bounded subprocess collectors for local Docker and Kubernetes runtime status.
//!
//! Uses [`crate::executables::background_command`] so Windows never flashes a console window and
//! never invokes a shell. Hung or offline CLIs are terminated cleanly after `timeout` and mapped to
//! explicit `"unknown"` unavailable snapshots.

use crate::executables::background_command;
use noyce_core::containers::{
    DockerSnapshot, K8sMonitorConfig, K8sSnapshot, parse_docker_ps_json, parse_kubectl_pods_json,
};
use noyce_core::redact::redact_summary;
use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_STDOUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 64 * 1024;

#[derive(Debug, PartialEq, Eq)]
struct BoundedOutput {
    status_ok: bool,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
    truncated: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum BoundedError {
    NotFound,
    TimedOut,
    Failed(String),
}

fn read_capped(mut reader: impl Read, max_bytes: usize) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut truncated = false;
    let mut buf = [0_u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if out.len() < max_bytes {
                    let take = (max_bytes - out.len()).min(n);
                    out.extend_from_slice(&buf[..take]);
                    if take < n {
                        truncated = true;
                    }
                } else {
                    truncated = true;
                }
            }
            Err(_) => break,
        }
    }
    (out, truncated)
}

fn run_bounded_command(
    cmd: &mut Command,
    timeout: Duration,
    max_stdout: usize,
) -> Result<BoundedOutput, BoundedError> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Err(BoundedError::NotFound),
        Err(err) => {
            return Err(BoundedError::Failed(format!(
                "Failed to launch command: {err}"
            )));
        }
    };

    let stdout_pipe = child.stdout.take();
    let stderr_pipe = child.stderr.take();

    let stdout_handle =
        stdout_pipe.map(|pipe| std::thread::spawn(move || read_capped(pipe, max_stdout)));
    let stderr_handle =
        stderr_pipe.map(|pipe| std::thread::spawn(move || read_capped(pipe, MAX_STDERR_BYTES)));

    let start = Instant::now();
    let exit_status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break Err(BoundedError::TimedOut);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(BoundedError::Failed(format!(
                    "Failed waiting for command: {err}"
                )));
            }
        }
    }?;

    let (stdout, out_trunc) = stdout_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    let (stderr, err_trunc) = stderr_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();

    Ok(BoundedOutput {
        status_ok: exit_status.success(),
        stdout,
        stderr,
        truncated: out_trunc || err_trunc,
    })
}

fn first_redacted_line(bytes: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    let cleaned = redact_summary("", line);
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Collects local Docker containers via `docker ps --no-trunc --format json`, bounded by `timeout`.
///
/// Fails open with `DockerSnapshot::unavailable(...)` when `docker` is missing, the daemon is stopped,
/// or inspection times out.
#[must_use]
pub fn collect_docker_snapshot(timeout: Duration) -> DockerSnapshot {
    let mut cmd = background_command("docker");
    cmd.args(["ps", "--no-trunc", "--format", "json"]);
    collect_docker_with_cmd(&mut cmd, timeout)
}

fn collect_docker_with_cmd(cmd: &mut Command, timeout: Duration) -> DockerSnapshot {
    let output = match run_bounded_command(cmd, timeout, MAX_STDOUT_BYTES) {
        Ok(out) => out,
        Err(BoundedError::NotFound) => {
            return DockerSnapshot::unavailable("Docker CLI is not installed or not on PATH.");
        }
        Err(BoundedError::TimedOut) => {
            return DockerSnapshot::unavailable(
                "Docker daemon did not respond within the timeout.",
            );
        }
        Err(BoundedError::Failed(msg)) => {
            return DockerSnapshot::unavailable(redact_summary("", &msg));
        }
    };

    if !output.status_ok {
        let detail = first_redacted_line(&output.stderr)
            .or_else(|| first_redacted_line(&output.stdout))
            .unwrap_or_else(|| "Docker daemon is unavailable.".to_owned());
        return DockerSnapshot::unavailable(format!("Docker unavailable: {detail}"));
    }

    if output.truncated {
        return DockerSnapshot::unavailable("Docker output exceeded size limit.");
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    match parse_docker_ps_json(&raw) {
        Ok(containers) => DockerSnapshot {
            available: true,
            containers,
            notice: None,
            trust: "exact",
        },
        Err(err) => DockerSnapshot::unavailable(err),
    }
}

/// Collects Kubernetes pods via `kubectl get pods -o json` scoped to `config`, bounded by `timeout`.
///
/// Never modifies process environment or `~/.kube/config`. Validates fields fail-closed before launch
/// and returns `K8sSnapshot::unavailable(...)` if `kubectl` is missing, unreachable, or times out.
#[must_use]
pub fn collect_k8s_snapshot(config: &K8sMonitorConfig, timeout: Duration) -> K8sSnapshot {
    let cfg = config.normalized();
    if let Err(err) = cfg.validate() {
        return K8sSnapshot::unavailable(cfg.context.clone(), err);
    }

    let mut cmd = background_command("kubectl");
    if let Some(kubeconfig) = &cfg.kubeconfig {
        cmd.args(["--kubeconfig", kubeconfig]);
    }
    if let Some(context) = &cfg.context {
        cmd.args(["--context", context]);
    }
    cmd.args(["get", "pods"]);
    if let Some(namespace) = &cfg.namespace {
        cmd.args(["-n", namespace]);
    } else {
        cmd.arg("-A");
    }
    let req_secs = timeout.as_secs().clamp(1, 5);
    cmd.args(["-o", "json", &format!("--request-timeout={req_secs}s")]);

    collect_k8s_with_cmd(&mut cmd, cfg.context, timeout)
}

fn collect_k8s_with_cmd(
    cmd: &mut Command,
    context: Option<String>,
    timeout: Duration,
) -> K8sSnapshot {
    let output = match run_bounded_command(cmd, timeout, MAX_STDOUT_BYTES) {
        Ok(out) => out,
        Err(BoundedError::NotFound) => {
            return K8sSnapshot::unavailable(context, "kubectl is not installed or not on PATH.");
        }
        Err(BoundedError::TimedOut) => {
            return K8sSnapshot::unavailable(
                context,
                "Kubernetes API did not respond within the timeout.",
            );
        }
        Err(BoundedError::Failed(msg)) => {
            return K8sSnapshot::unavailable(context, redact_summary("", &msg));
        }
    };

    if !output.status_ok {
        let detail = first_redacted_line(&output.stderr)
            .or_else(|| first_redacted_line(&output.stdout))
            .unwrap_or_else(|| "Kubernetes cluster is unreachable.".to_owned());
        return K8sSnapshot::unavailable(context, format!("Kubernetes unavailable: {detail}"));
    }

    if output.truncated {
        return K8sSnapshot::unavailable(context, "Kubernetes output exceeded size limit.");
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    match parse_kubectl_pods_json(&raw) {
        Ok(pods) => K8sSnapshot {
            available: true,
            context,
            pods,
            notice: None,
            trust: "exact",
        },
        Err(err) => K8sSnapshot::unavailable(context, err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_binary_returns_not_found_and_k8s_rejects_flag_injection() {
        let mut cmd = background_command("noyce-nonexistent-container-cli-binary");
        assert_eq!(
            run_bounded_command(&mut cmd, Duration::from_secs(1), MAX_STDOUT_BYTES),
            Err(BoundedError::NotFound)
        );

        let bad_snap = collect_k8s_snapshot(
            &K8sMonitorConfig {
                context: Some("--server=https://evil".into()),
                ..Default::default()
            },
            Duration::from_secs(1),
        );
        assert!(!bad_snap.available);
        assert_eq!(bad_snap.trust, "unknown");
        assert!(
            bad_snap
                .notice
                .as_deref()
                .unwrap_or_default()
                .contains("cannot start with '-'")
        );
    }

    #[test]
    fn bounded_command_enforces_byte_cap_and_kills_slow_process() {
        #[cfg(windows)]
        let mut noisy = {
            let mut c = background_command("cmd");
            c.args(["/c", "echo 012345678901234567890123456789"]);
            c
        };
        #[cfg(not(windows))]
        let mut noisy = {
            let mut c = background_command("sh");
            c.args(["-c", "printf '012345678901234567890123456789'"]);
            c
        };

        let out = run_bounded_command(&mut noisy, Duration::from_secs(2), 10).expect("capped run");
        assert!(out.status_ok);
        assert!(out.truncated);
        assert_eq!(out.stdout.len(), 10);

        #[cfg(windows)]
        let mut slow = {
            let mut c = background_command("powershell");
            c.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Start-Sleep -Seconds 10",
            ]);
            c
        };
        #[cfg(not(windows))]
        let mut slow = {
            let mut c = background_command("sleep");
            c.arg("10");
            c
        };

        let start = Instant::now();
        let res = run_bounded_command(&mut slow, Duration::from_millis(120), MAX_STDOUT_BYTES);
        assert_eq!(res, Err(BoundedError::TimedOut));
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn docker_collector_redacts_stderr_and_marks_unknown_trust_on_failure() {
        #[cfg(windows)]
        let mut failing = {
            let mut c = background_command("cmd");
            c.args(["/c", "echo error API_KEY=sk_secret_999 1>&2 & exit 1"]);
            c
        };
        #[cfg(not(windows))]
        let mut failing = {
            let mut c = background_command("sh");
            c.args(["-c", "echo 'error API_KEY=sk_secret_999' >&2; exit 1"]);
            c
        };

        let snap = collect_docker_with_cmd(&mut failing, Duration::from_secs(2));
        assert!(!snap.available);
        assert_eq!(snap.trust, "unknown");
        let notice = snap.notice.expect("notice");
        assert!(!notice.contains("sk_secret_999"), "{notice}");
        assert!(notice.contains("<REDACTED>"), "{notice}");
    }
}
