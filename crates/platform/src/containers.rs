//! Read-only, bounded subprocess collectors for local Docker and Kubernetes runtime status.
//!
//! Uses [`crate::executables::background_command`] so Windows never flashes a console window and
//! never invokes a shell. Hung or offline CLIs are terminated cleanly after `timeout` and mapped to
//! explicit `"unknown"` unavailable snapshots.

use crate::executables::background_command;
use noyce_core::containers::{
    DockerSnapshot, K8sSnapshot, MACHINE_SNAPSHOT_SCRIPT, MACHINE_STOP_SCRIPT,
    docker_failure_notice, kubectl_failure_notice, parse_docker_ps_json, parse_kubectl_pods_json,
    parse_machine_snapshot,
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

/// This computer's container tools, in order: `docker`, then `podman` when there is no `docker`,
/// as on SSH machines.
const LOCAL_TOOLS: [&str; 2] = ["docker", "podman"];

/// Runs the first of [`LOCAL_TOOLS`] this computer has, with `args`.
fn run_local(args: &[&str], timeout: Duration, max: usize) -> Result<BoundedOutput, BoundedError> {
    let mut result = Err(BoundedError::NotFound);
    for tool in LOCAL_TOOLS {
        result = run_bounded_command(background_command(tool).args(args), timeout, max);
        if result != Err(BoundedError::NotFound) {
            break;
        }
    }
    result
}

/// `script` with `args` in the user's login shell in a WSL distro, so a rootless engine's
/// `DOCKER_HOST` from their profile applies. `None` for an unsafe distro name.
fn wsl_command(distro: &str, script: &str, args: &[&str]) -> Option<Command> {
    let mut cmd = background_command("wsl.exe");
    cmd.args(crate::wsl::login_shell_args(
        distro,
        script,
        args.iter().copied(),
    )?);
    Some(cmd)
}

/// One distro's containers, read with the script SSH machines use (`docker`, or `podman`).
/// The login shell gets its own time on top of the tool's.
fn wsl_docker_snapshot(distro: &str, timeout: Duration) -> DockerSnapshot {
    let Some(mut cmd) = wsl_command(distro, MACHINE_SNAPSHOT_SCRIPT, &["docker-only"]) else {
        return DockerSnapshot::unavailable("That is not a WSL distribution name.");
    };
    match run_bounded_command(&mut cmd, timeout * 2, MAX_STDOUT_BYTES) {
        Ok(out) => parse_machine_snapshot(&String::from_utf8_lossy(&out.stdout)).map_or_else(
            || DockerSnapshot::unavailable("WSL did not run the container check."),
            |(docker, _)| docker,
        ),
        Err(_) => DockerSnapshot::unavailable("WSL did not answer in time."),
    }
}

/// Collects running containers via `docker ps --no-trunc --format json` (or `podman ps` when this
/// computer has no `docker`), bounded by `timeout`.
///
/// Fails open with `DockerSnapshot::unavailable(...)` when neither is installed, the engine is
/// stopped, or inspection times out. On Windows every running WSL distro is asked too, through the
/// user's login shell, since a distro can run its own engine beside Docker Desktop; a container
/// Docker Desktop's WSL integration also shows in a distro is listed once, as this computer's. A
/// distro is never started for this.
#[must_use]
pub fn collect_docker_snapshot(timeout: Duration) -> DockerSnapshot {
    #[cfg(windows)]
    let distros = crate::wsl::running_distros_recent();
    #[cfg(not(windows))]
    let distros: Vec<String> = Vec::new();
    with_distros(
        || collect_docker_with(|| run_local(&PS_ARGS, timeout, MAX_STDOUT_BYTES)),
        &distros,
        |engine| wsl_docker_snapshot(engine.trim_start_matches("wsl:"), timeout),
    )
}

const PS_ARGS: [&str; 4] = ["ps", "--no-trunc", "--format", "json"];

/// This computer's containers with those of every running distro, all read at the same time.
fn with_distros(
    host: impl FnOnce() -> DockerSnapshot + Send,
    distros: &[String],
    collect: impl Fn(&str) -> DockerSnapshot + Sync,
) -> DockerSnapshot {
    let (mut host, found) = std::thread::scope(|scope| {
        let host = scope.spawn(host);
        let found = merge_engines(distros, collect);
        let host = host
            .join()
            .unwrap_or_else(|_| DockerSnapshot::unavailable("Docker collector failed."));
        (host, found)
    });
    let Some(mut found) = found else {
        return host;
    };
    if !host.available {
        return found;
    }
    found
        .containers
        .retain(|c| !host.containers.iter().any(|h| h.id == c.id));
    host.containers.append(&mut found.containers);
    host
}

/// The containers of every distro whose `docker` answered, asked at the same time, each tagged
/// `wsl:<distro>`; `None` when none did. Docker Desktop's own distros are skipped: the Windows CLI already serves them.
fn merge_engines(
    distros: &[String],
    collect: impl Fn(&str) -> DockerSnapshot + Sync,
) -> Option<DockerSnapshot> {
    let collect = &collect;
    let read: Vec<(String, DockerSnapshot)> = std::thread::scope(|scope| {
        let jobs: Vec<_> = distros
            .iter()
            .filter(|distro| !distro.starts_with("docker-desktop"))
            .map(|distro| {
                let engine = format!("wsl:{distro}");
                scope.spawn(move || {
                    let snapshot = collect(&engine);
                    (engine, snapshot)
                })
            })
            .collect();
        jobs.into_iter().filter_map(|job| job.join().ok()).collect()
    });
    let mut merged: Option<DockerSnapshot> = None;
    for (engine, mut snapshot) in read {
        if !snapshot.available {
            continue;
        }
        for container in &mut snapshot.containers {
            container.engine.clone_from(&engine);
        }
        match &mut merged {
            Some(all) => all.containers.extend(snapshot.containers),
            None => merged = Some(snapshot),
        }
    }
    merged
}

/// Runs `docker stop` (or `podman stop`) for one container of `engine`, bounded by `timeout`.
///
/// # Errors
/// Returns plain words when the id or engine is malformed, or Docker refuses or does not answer.
pub fn stop_docker_container(engine: &str, id: &str, timeout: Duration) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err("That is not a Docker container id.".to_owned());
    }
    if !engine.is_empty() && !noyce_core::wsl::valid_origin(engine) {
        return Err("That is not a Docker engine Noyce knows.".to_owned());
    }
    let ran = match engine.strip_prefix("wsl:") {
        Some(distro) => match wsl_command(distro, MACHINE_STOP_SCRIPT, &[id]) {
            Some(mut cmd) => run_bounded_command(&mut cmd, timeout, MAX_STDERR_BYTES),
            None => Err(BoundedError::NotFound),
        },
        None => run_local(&["stop", "--time", "10", id], timeout, MAX_STDERR_BYTES),
    };
    match ran {
        Ok(out) if out.status_ok => Ok(()),
        Ok(out) => Err(docker_failure_notice(
            &first_redacted_line(&out.stderr).unwrap_or_default(),
        )),
        Err(BoundedError::NotFound) => Err(DOCKER_MISSING.to_owned()),
        Err(BoundedError::TimedOut) => Err(
            "Docker did not finish stopping the container in time. Refresh to see whether it stopped."
                .to_owned(),
        ),
        Err(BoundedError::Failed(msg)) => Err(redact_summary("", &msg)),
    }
}

const DOCKER_MISSING: &str = "Neither Docker nor Podman is installed on this computer, or Noyce cannot find them on the PATH.";

#[cfg(test)]
fn collect_docker_with_cmd(cmd: &mut Command, timeout: Duration) -> DockerSnapshot {
    collect_docker_with(|| run_bounded_command(cmd, timeout, MAX_STDOUT_BYTES))
}

fn collect_docker_with(
    run: impl FnOnce() -> Result<BoundedOutput, BoundedError>,
) -> DockerSnapshot {
    let output = match run() {
        Ok(out) => out,
        Err(BoundedError::NotFound) => {
            return DockerSnapshot::unavailable(DOCKER_MISSING);
        }
        Err(BoundedError::TimedOut) => {
            return DockerSnapshot::unavailable(
                "Docker did not answer in time. It may still be starting; refresh to try again.",
            );
        }
        Err(BoundedError::Failed(msg)) => {
            return DockerSnapshot::unavailable(redact_summary("", &msg));
        }
    };

    if !output.status_ok {
        let detail = first_redacted_line(&output.stderr)
            .or_else(|| first_redacted_line(&output.stdout))
            .unwrap_or_default();
        return DockerSnapshot::unavailable(docker_failure_notice(&detail));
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

/// Collects pods in every namespace of kubectl's current context, bounded by `timeout` per call.
///
/// Reads the current context first, so the snapshot names the cluster it shows and a computer with
/// no cluster set up is told so without a network attempt. The pod list is pinned to that context.
/// Never changes `~/.kube/config` or the environment. Returns `K8sSnapshot::unavailable(...)` if
/// `kubectl` is missing, has no context, is unreachable, or times out.
#[must_use]
pub fn collect_k8s_snapshot(timeout: Duration) -> K8sSnapshot {
    collect_k8s_from("kubectl", timeout)
}

const KUBECTL_MISSING: &str =
    "kubectl is not installed on this computer, or Noyce cannot find it on the PATH.";

fn collect_k8s_from(kubectl: &str, timeout: Duration) -> K8sSnapshot {
    let mut current = background_command(kubectl);
    current.args(["config", "current-context"]);
    let context = match run_bounded_command(&mut current, timeout, MAX_STDERR_BYTES) {
        Ok(out) if out.status_ok => String::from_utf8_lossy(&out.stdout).trim().to_owned(),
        Ok(_) => String::new(),
        Err(BoundedError::NotFound) => return K8sSnapshot::unavailable(None, KUBECTL_MISSING),
        Err(BoundedError::TimedOut) => {
            return K8sSnapshot::unavailable(
                None,
                "kubectl did not answer in time. Refresh to try again.",
            );
        }
        Err(BoundedError::Failed(msg)) => {
            return K8sSnapshot::unavailable(None, redact_summary("", &msg));
        }
    };
    if context.is_empty() {
        return K8sSnapshot::unavailable(None, noyce_core::containers::NO_KUBE_CONTEXT);
    }
    let mut cmd = background_command(kubectl);
    // One argument, so a context name can never be read as another flag.
    cmd.arg(format!("--context={context}"));
    let req_secs = timeout.as_secs().clamp(1, 5);
    cmd.args([
        "get",
        "pods",
        "-A",
        "-o",
        "json",
        &format!("--request-timeout={req_secs}s"),
    ]);
    collect_k8s_with_cmd(&mut cmd, Some(redact_summary("", &context)), timeout)
}

fn collect_k8s_with_cmd(
    cmd: &mut Command,
    context: Option<String>,
    timeout: Duration,
) -> K8sSnapshot {
    let output = match run_bounded_command(cmd, timeout, MAX_STDOUT_BYTES) {
        Ok(out) => out,
        Err(BoundedError::NotFound) => {
            return K8sSnapshot::unavailable(context, KUBECTL_MISSING);
        }
        Err(BoundedError::TimedOut) => {
            return K8sSnapshot::unavailable(
                context,
                "The Kubernetes cluster did not answer in time. Refresh to try again.",
            );
        }
        Err(BoundedError::Failed(msg)) => {
            return K8sSnapshot::unavailable(context, redact_summary("", &msg));
        }
    };

    if !output.status_ok {
        let detail = first_redacted_line(&output.stderr)
            .or_else(|| first_redacted_line(&output.stdout))
            .unwrap_or_default();
        return K8sSnapshot::unavailable(context, kubectl_failure_notice(&detail));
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

    /// Docker inside WSL is asked for in every running distro, not looked up in the agent scan
    /// (which never lists `docker`); a distro without a working `docker` is skipped.
    #[test]
    fn docker_is_asked_in_every_running_distro() {
        assert!(!noyce_core::agent_cli::scan_programs().any(|p| p == "docker"));
        let distros = ["Ubuntu", "docker-desktop", "Debian", "Alpine"].map(str::to_owned);
        let asked = std::sync::Mutex::new(Vec::new());
        let merged = merge_engines(&distros, |engine| {
            asked.lock().unwrap().push(engine.to_owned());
            if engine == "wsl:Debian" {
                return DockerSnapshot::unavailable("not installed");
            }
            let mut snap = DockerSnapshot::unavailable("");
            snap.available = true;
            snap.notice = None;
            snap.containers = parse_docker_ps_json(
                r#"{"ID":"abc123","Names":"web","Image":"nginx","State":"running","Status":"Up"}"#,
            )
            .unwrap();
            snap
        })
        .expect("containers");
        // Asked at the same time, so in any order.
        let mut asked = asked.into_inner().unwrap();
        asked.sort();
        assert_eq!(asked, ["wsl:Alpine", "wsl:Debian", "wsl:Ubuntu"]);
        let engines: Vec<_> = merged
            .containers
            .iter()
            .map(|c| c.engine.as_str())
            .collect();
        assert_eq!(engines, ["wsl:Ubuntu", "wsl:Alpine"]);
        assert!(merge_engines(&[], |_| unreachable!()).is_none());
    }

    fn running(ids: &[&str]) -> DockerSnapshot {
        let rows: Vec<String> = ids
            .iter()
            .map(|id| format!(r#"{{"ID":"{id}","Names":"c{id}","Image":"nginx","State":"running","Status":"Up"}}"#))
            .collect();
        DockerSnapshot {
            available: true,
            containers: parse_docker_ps_json(&rows.join("\n")).unwrap(),
            notice: None,
            trust: "exact",
        }
    }

    /// Every running distro is asked even when this computer's Docker answers (a distro can run
    /// its own engine beside Docker Desktop); a container Docker Desktop's WSL integration shows
    /// in a distro too is listed once, as this computer's.
    #[test]
    fn distros_are_asked_beside_docker_desktop_and_shared_containers_listed_once() {
        let distros = ["Ubuntu", "docker-desktop"].map(str::to_owned);
        let both = with_distros(
            || running(&["aaaaaaaaaaaa"]),
            &distros,
            |engine| {
                assert_eq!(engine, "wsl:Ubuntu");
                running(&["aaaaaaaaaaaa", "bbbbbbbbbbbb"])
            },
        );
        let seen: Vec<_> = both
            .containers
            .iter()
            .map(|c| (c.id.as_str(), c.engine.as_str()))
            .collect();
        assert_eq!(seen, [("aaaaaaaaaaaa", ""), ("bbbbbbbbbbbb", "wsl:Ubuntu")]);
        // Without Docker on this computer, the distros' engines are what there is.
        let only = with_distros(
            || DockerSnapshot::unavailable(DOCKER_MISSING),
            &distros,
            |_| running(&["bbbbbbbbbbbb"]),
        );
        assert!(only.available && only.containers[0].engine == "wsl:Ubuntu");
        let none = with_distros(
            || DockerSnapshot::unavailable(DOCKER_MISSING),
            &[],
            |_| unreachable!(),
        );
        assert_eq!(none.notice.as_deref(), Some(DOCKER_MISSING));
    }

    /// Docker inside a distro runs in the user's login shell (so a rootless engine's DOCKER_HOST
    /// from their profile applies) through the same script SSH machines use, which falls back to
    /// Podman; stop goes the same way.
    #[test]
    fn wsl_docker_runs_in_a_login_shell_with_podman_fallback() {
        let args = |cmd: Command| -> Vec<String> {
            cmd.get_args()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let read = args(wsl_command("Ubuntu", MACHINE_SNAPSHOT_SCRIPT, &["docker-only"]).unwrap());
        assert_eq!(read[..5], ["-d", "Ubuntu", "--exec", "sh", "-c"]);
        assert!(read[5].contains("-lc"), "{read:?}");
        assert_eq!(read[6..], [MACHINE_SNAPSHOT_SCRIPT, "docker-only"]);
        assert!(MACHINE_SNAPSHOT_SCRIPT.contains("docker podman"));
        assert!(wsl_command("-x", MACHINE_SNAPSHOT_SCRIPT, &[]).is_none());
    }

    /// Writes an executable script from a child process. Written by this process, a program another
    /// test thread starts meanwhile inherits the open file, and running it fails: "Text file busy".
    #[cfg(unix)]
    fn write_program(path: &std::path::Path, script: &str) {
        let status = Command::new("/bin/sh")
            .args(["-c", r#"printf '%s' "$2" > "$1" && chmod 755 "$1""#, "sh"])
            .arg(path)
            .arg(script)
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// With no `docker` on this computer, Podman is read and stopped, as on SSH machines.
    #[cfg(unix)]
    #[test]
    fn this_computer_falls_back_to_podman() {
        const CHILD: &str = "NOYCE_PODMAN_FALLBACK_TEST";
        let Some(bin) = std::env::var_os(CHILD) else {
            let dir = tempfile::tempdir().unwrap();
            let podman = dir.path().join("podman");
            write_program(
                &podman,
                r#"#!/bin/sh
if [ "$1" = stop ]; then echo "$@" > "$0.stopped"; exit 0; fi
echo '[{"Id":"5e6f7a8b9c0d1e2f","Names":["site_web_1"],"Image":"node:22","State":"running","Status":"Up 2 minutes"}]'
"#,
            );
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "containers::tests::this_computer_falls_back_to_podman",
                ])
                .env(CHILD, dir.path())
                .env("PATH", dir.path())
                .status()
                .unwrap();
            assert!(status.success());
            return;
        };
        let snap = collect_docker_snapshot(Duration::from_secs(2));
        assert!(snap.available, "{:?}", snap.notice);
        assert_eq!(snap.containers[0].name, "site_web_1");
        stop_docker_container("", "5e6f7a8b9c0d", Duration::from_secs(2)).unwrap();
        let args = std::fs::read_to_string(std::path::Path::new(&bin).join("podman.stopped"));
        assert_eq!(args.unwrap().trim(), "stop --time 10 5e6f7a8b9c0d");
    }

    #[test]
    fn missing_binary_returns_not_found() {
        let mut cmd = background_command("noyce-nonexistent-container-cli-binary");
        assert_eq!(
            run_bounded_command(&mut cmd, Duration::from_secs(1), MAX_STDOUT_BYTES),
            Err(BoundedError::NotFound)
        );
    }

    /// A stand-in kubectl: answers `config current-context` with `context` (failing when empty)
    /// and any other call with an empty pod list, saving that call's arguments beside itself.
    #[cfg(unix)]
    fn fake_kubectl(dir: &std::path::Path, context: &str) -> String {
        let path = dir.join("kubectl");
        let script = r#"#!/bin/sh
if [ "$1" = config ]; then
  [ -n 'CONTEXT' ] || { echo 'error: current-context is not set' >&2; exit 1; }
  echo 'CONTEXT'; exit 0
fi
echo "$*" > "$0.args"
echo '{"kind":"List","items":[]}'
"#
        .replace("CONTEXT", context);
        write_program(&path, &script);
        path.to_string_lossy().into_owned()
    }

    #[cfg(unix)]
    #[test]
    fn pods_come_from_the_named_current_context_or_say_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let none = collect_k8s_from(&fake_kubectl(dir.path(), ""), Duration::from_secs(2));
        assert_eq!((none.available, none.context.as_deref()), (false, None));
        assert!(none.notice.unwrap().contains("no current context"));
        let kubectl = fake_kubectl(dir.path(), "kind-dev");
        let snap = collect_k8s_from(&kubectl, Duration::from_secs(2));
        assert_eq!(
            (snap.available, snap.context.as_deref()),
            (true, Some("kind-dev"))
        );
        let args = std::fs::read_to_string(format!("{kubectl}.args")).unwrap();
        assert!(
            args.contains("--context=kind-dev get pods -A -o json"),
            "{args}"
        );
    }

    #[test]
    fn missing_docker_or_kubectl_is_unknown_in_plain_words_and_stop_validates_input() {
        let mut docker = background_command("noyce-nonexistent-docker");
        let snap = collect_docker_with_cmd(&mut docker, Duration::from_secs(1));
        assert_eq!((snap.available, snap.trust), (false, "unknown"));
        assert!(snap.containers.is_empty());
        assert_eq!(snap.notice.as_deref(), Some(DOCKER_MISSING));
        let mut kubectl = background_command("noyce-nonexistent-kubectl");
        let pods = collect_k8s_with_cmd(&mut kubectl, None, Duration::from_secs(1));
        assert_eq!((pods.available, pods.trust), (false, "unknown"));
        assert!(pods.notice.unwrap().starts_with("kubectl is not installed"));
        // Nothing reaches docker unless the id is hex and the engine a plain distro name.
        for (engine, id) in [
            ("", "--all"),
            ("", ""),
            ("", "abc def"),
            ("wsl:../x", "abc123"),
            ("ssh:box", "abc123"),
        ] {
            assert!(stop_docker_container(engine, id, Duration::from_secs(1)).is_err());
        }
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
