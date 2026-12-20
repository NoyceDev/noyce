//! SSH targets and loopback-scoped port forwarding (`24-ssh`). Agents, worktrees and
//! changes on a target live in [`crate::ssh_remote`].

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use tokio::sync::Mutex as AsyncMutex;

const PREF_KEY: &str = "ssh_targets";

/// Structured SSH workspace target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SshTarget {
    /// Stable target identifier.
    pub id: String,
    /// Hostname or SSH config alias (never starts with `-`).
    pub host: String,
    /// Optional SSH username.
    #[serde(default)]
    pub user: Option<String>,
    /// Optional SSH port (`1..=65535`).
    #[serde(default)]
    pub port: Option<u16>,
    /// Remote workspace directory.
    pub cwd: String,
    /// Name the user gave this machine; the address is shown when there is none.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Serialize)]
struct TunnelView {
    id: String,
    target_id: String,
    host: String,
    local_port: u16,
    remote_port: u16,
    status: &'static str,
}

struct ActiveTunnel {
    id: String,
    target_id: String,
    host: String,
    local_port: u16,
    remote_port: u16,
    child: Option<Child>,
    stale: bool,
}

#[derive(Default)]
struct TunnelRegistry {
    tunnels: HashMap<String, ActiveTunnel>,
    next_id: u64,
}

impl TunnelRegistry {
    fn refresh(&mut self) {
        for tunnel in self.tunnels.values_mut() {
            if let Some(child) = tunnel.child.as_mut()
                && let Ok(Some(_)) = child.try_wait()
            {
                tunnel.stale = true;
                tunnel.child = None;
            }
        }
    }

    fn views(&mut self) -> Vec<TunnelView> {
        self.refresh();
        self.tunnels
            .values()
            .map(|t| TunnelView {
                id: t.id.clone(),
                target_id: t.target_id.clone(),
                host: t.host.clone(),
                local_port: t.local_port,
                remote_port: t.remote_port,
                status: if t.stale { "stale" } else { "active" },
            })
            .collect()
    }

    fn has_active_port(&mut self, local_port: u16) -> bool {
        self.refresh();
        self.tunnels
            .values()
            .any(|t| !t.stale && t.local_port == local_port)
    }

    fn close(&mut self, tunnel_id: &str) -> bool {
        if let Some(mut tunnel) = self.tunnels.remove(tunnel_id) {
            if let Some(mut child) = tunnel.child.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
            return true;
        }
        false
    }

    fn close_for_target(&mut self, target_id: &str) {
        let ids: Vec<String> = self
            .tunnels
            .iter()
            .filter(|(_, t)| t.target_id == target_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.close(&id);
        }
    }
}

fn registry() -> &'static Mutex<TunnelRegistry> {
    static REG: OnceLock<Mutex<TunnelRegistry>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(TunnelRegistry::default()))
}

fn valid_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 128
        && !host.starts_with('-')
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn valid_user(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= 64
        && !user.starts_with('-')
        && user
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The host, user, port and folder an `ssh_target_save` asks for, trimmed (not yet checked).
fn target_fields(request: &Value) -> (&str, Option<&str>, Option<u16>, &str) {
    let text = |field| request.get(field).and_then(Value::as_str).map(str::trim);
    let port = request
        .get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok())
        .filter(|p| *p >= 1);
    (
        text("host").unwrap_or(""),
        text("user").filter(|u| !u.is_empty()),
        port,
        text("cwd").unwrap_or(""),
    )
}

/// The saved machine an `ssh_target_save` changes, by id; `None` adds a new one.
fn saved_id(request: &Value) -> Option<&str> {
    request
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 64)
}

/// The machine an `ssh_target_save` would save (a new one has an empty id), or `None` when the
/// request is not valid and the save would refuse it anyway.
pub(crate) fn requested_target(request: &Value) -> Option<SshTarget> {
    let (host, user, port, cwd) = target_fields(request);
    (valid_host(host) && user.is_none_or(valid_user) && valid_cwd(cwd)).then(|| SshTarget {
        id: saved_id(request).unwrap_or_default().to_owned(),
        host: host.to_owned(),
        user: user.map(ToOwned::to_owned),
        port,
        cwd: cwd.to_owned(),
        name: None,
    })
}

fn valid_cwd(cwd: &str) -> bool {
    !cwd.is_empty() && cwd.len() <= 512 && !cwd.chars().any(char::is_control)
}

pub(crate) fn destination(target: &SshTarget) -> String {
    match target.user.as_deref().filter(|u| !u.is_empty()) {
        Some(user) => format!("{user}@{}", target.host),
        None => target.host.clone(),
    }
}

/// The machine's own name, as Settings > Machines shows it: the name given, else the host.
pub(crate) fn machine_name(target: &SshTarget) -> String {
    target
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map_or_else(|| target.host.clone(), str::to_owned)
}

/// How a target is named in the UI: `user@host`, plus `:port` when it is not the default.
pub(crate) fn label(target: &SshTarget) -> String {
    match target.port.filter(|port| *port != 22) {
        Some(port) => format!("{}:{port}", destination(target)),
        None => destination(target),
    }
}

/// The command a person runs in their own terminal to connect (and trust a host key).
pub(crate) fn manual_command(target: &SshTarget) -> String {
    match target.port.filter(|port| *port != 22) {
        Some(port) => format!("ssh -p {port} {}", destination(target)),
        None => format!("ssh {}", destination(target)),
    }
}

/// The system `ssh` client on PATH (Noyce uses the person's own OpenSSH, config and agent).
pub(crate) fn ssh_program() -> Option<String> {
    noyce_platform::executables::resolve_terminal_executable("ssh")
        .map(|path| path.to_string_lossy().into_owned())
}

/// Plain reason, with the fix, when the ssh client itself is missing.
pub(crate) const SSH_MISSING: &str = "The ssh command is not installed on this computer, so Noyce cannot connect. Install the OpenSSH client (on Windows: Settings > System > Optional features > OpenSSH Client), then try again.";

/// Builds strict system `ssh` arguments for verified host identity (never disables host-key checking).
pub(crate) fn build_ssh_args(target: &SshTarget) -> Vec<String> {
    let mut args = vec![
        "-o".to_owned(),
        "BatchMode=yes".to_owned(),
        "-o".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        "-o".to_owned(),
        "ConnectTimeout=10".to_owned(),
        "-o".to_owned(),
        "ServerAliveInterval=15".to_owned(),
        "-o".to_owned(),
        "ServerAliveCountMax=3".to_owned(),
    ];
    if let Some(port) = target.port {
        args.push("-p".to_owned());
        args.push(port.to_string());
    }
    args.push(destination(target));
    args
}

/// Builds loopback-only `-L 127.0.0.1:<local>:127.0.0.1:<remote>` tunnel arguments.
pub(crate) fn build_tunnel_args(
    target: &SshTarget,
    local_port: u16,
    remote_port: u16,
) -> Vec<String> {
    let mut args = vec![
        "-N".to_owned(),
        "-o".to_owned(),
        "ExitOnForwardFailure=yes".to_owned(),
        "-L".to_owned(),
        format!("127.0.0.1:{local_port}:127.0.0.1:{remote_port}"),
    ];
    args.extend(build_ssh_args(target));
    args
}

/// Classifies SSH stderr into an error code and a plain message for `target`, with the fix.
/// Unknown and changed host keys are never accepted on the person's behalf.
pub(crate) fn classify(target: &SshTarget, stderr: &str) -> (&'static str, String) {
    let lower = stderr.to_ascii_lowercase();
    let name = label(target);
    let command = manual_command(target);
    if lower.contains("remote host identification has changed")
        || (lower.contains("host key for") && lower.contains("has changed"))
    {
        let known = match target.port.filter(|port| *port != 22) {
            Some(port) => format!("'[{}]:{port}'", target.host),
            None => target.host.clone(),
        };
        return (
            "host_key_changed",
            format!(
                "The host key of {name} changed since the last connection, so Noyce did not connect. This happens when a server is reinstalled, and also when someone intercepts the connection. Check with the owner of {name} first. If the change is expected, run `ssh-keygen -R {known}` and then `{command}` in a terminal on this computer to trust the new key, then press Test again."
            ),
        );
    }
    if lower.contains("host key verification failed")
        || lower.contains("no matching host key")
        || lower.contains("host key is known for")
    {
        return (
            "host_key_unknown",
            format!(
                "Noyce has not seen the host key of {name} before, so it did not connect. Noyce never trusts a new host key on its own. To trust it, run `{command}` in a terminal on this computer, check that the fingerprint matches the server, and answer yes. Then press Test again."
            ),
        );
    }
    if lower.contains("address already in use")
        || lower.contains("cannot listen to port")
        || lower.contains("could not request local forwarding")
    {
        return (
            "duplicate_port",
            "That port on this computer is already in use. Choose a different port here."
                .to_owned(),
        );
    }
    let unreachable = [
        (
            "could not resolve hostname",
            "the host name could not be found",
        ),
        (
            "name or service not known",
            "the host name could not be found",
        ),
        ("connection refused", "the connection was refused"),
        ("connection timed out", "the connection timed out"),
        ("operation timed out", "the connection timed out"),
        ("no route to host", "there is no route to it"),
        ("network is unreachable", "the network is unreachable"),
        ("connection reset", "the connection was reset"),
        ("broken pipe", "the connection broke"),
        ("connection closed", "the connection was closed"),
        ("timeout, server", "the connection stopped answering"),
        ("closed by remote host", "the connection was closed"),
    ];
    if let Some((_, why)) = unreachable
        .iter()
        .find(|(needle, _)| lower.contains(needle))
    {
        return (
            "unreachable",
            format!(
                "Noyce could not reach {name}: {why}. Check the host name and port, that the machine is on and runs SSH, and your network or VPN. Then try again."
            ),
        );
    }
    if lower.contains("permission denied") || lower.contains("too many authentication failures") {
        return (
            "auth_failed",
            format!(
                "{name} refused the sign-in. Noyce signs in with your own SSH keys, ssh-agent and SSH config, and never asks for or stores a password. Add your public key to ~/.ssh/authorized_keys on that machine (for example with ssh-copy-id), or load your key into ssh-agent. To check, run `{command}` in a terminal, then press Test again."
            ),
        );
    }
    let detail = stderr
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or("no error text")
        .chars()
        .take(200)
        .collect::<String>();
    (
        "ssh_failed",
        format!(
            "SSH to {name} failed ({detail}). Run `{command}` in a terminal on this computer to see the whole error."
        ),
    )
}

pub(crate) fn load_targets(db: &Database) -> Vec<SshTarget> {
    db.conn_query_pref(PREF_KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str::<Vec<SshTarget>>(&raw).ok())
        .unwrap_or_default()
}

fn save_targets(db: &Database, targets: &[SshTarget]) -> Result<(), String> {
    let encoded = serde_json::to_string(targets).map_err(|e| e.to_string())?;
    db.conn_execute_pref(PREF_KEY, &encoded)
        .map_err(|e| e.to_string())
}

pub(crate) async fn remote_command(db: &Arc<AsyncMutex<Database>>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some(kind) if crate::ssh_remote::handles(kind) => {
            crate::ssh_remote::remote_command(db, request).await
        }
        Some("ssh_targets") => {
            let (targets, found, sessions, always_on) = {
                let guard = db.lock().await;
                (
                    load_targets(&guard),
                    crate::ssh_remote::load_checks(&guard),
                    crate::ssh_remote::session_summaries(&guard),
                    crate::ssh_always_on::load_records(&guard),
                )
            };
            let checks = found
                .iter()
                .map(|(id, check)| (id.clone(), crate::ssh_remote::check_view(check)))
                .collect::<std::collections::BTreeMap<_, _>>();
            // Whether a new chat may start on each target: decided here, shown by the console.
            let launch = targets
                .iter()
                .map(|t| {
                    let view = crate::ssh_remote::launch_view(found.get(&t.id));
                    (t.id.clone(), view)
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            let tunnels = registry()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .views();
            // Opening the app lists targets: remote agents left running reconnect from here.
            crate::ssh_remote::resume_watchers(db).await;
            json!({"type": "ssh_targets", "targets": targets, "tunnels": tunnels, "checks": checks, "launch": launch, "sessions": sessions, "always_on": always_on})
        }
        Some("ssh_target_save") => {
            let (host, user, port, cwd) = target_fields(request);
            if !valid_host(host) {
                return json!({"type": "error", "message": "Invalid SSH host name."});
            }
            if let Some(u) = user
                && !valid_user(u)
            {
                return json!({"type": "error", "message": "Invalid SSH user name."});
            }
            if !valid_cwd(cwd) {
                return json!({"type": "error", "message": "Enter a valid remote workspace directory."});
            }
            let id = saved_id(request).map_or_else(
                || {
                    let mut bytes = [0_u8; 8];
                    let _ = getrandom::fill(&mut bytes);
                    format!("ssh-{}", crate::remote_trust::hex(&bytes))
                },
                ToOwned::to_owned,
            );
            // `name` absent keeps the saved name; empty clears it.
            let name = request.get("name").map(|v| {
                v.as_str()
                    .map(|n| n.chars().filter(|c| !c.is_control()).collect::<String>())
                    .map(|n| n.trim().chars().take(64).collect::<String>())
                    .filter(|n| !n.is_empty())
            });
            let mut target = SshTarget {
                id,
                host: host.to_owned(),
                user: user.map(ToOwned::to_owned),
                port,
                cwd: cwd.to_owned(),
                name: name.clone().flatten(),
            };
            let guard = db.lock().await;
            let mut targets = load_targets(&guard);
            if let Some(slot) = targets.iter_mut().find(|t| t.id == target.id) {
                if name.is_none() {
                    target.name.clone_from(&slot.name);
                }
                let other_machine = slot.host != target.host
                    || slot.user != target.user
                    || slot.port != target.port;
                let open = crate::ssh_remote::open_chats_on(&guard, &target.id);
                if other_machine && open > 0 {
                    return json!({"type": "error", "message": format!(
                        "{open} chat{} still run on {}. Changing the machine would move {} to another computer. End {} first, or add the new machine as a separate target.",
                        if open == 1 { "" } else { "s" },
                        slot.host,
                        if open == 1 { "it" } else { "them" },
                        if open == 1 { "it" } else { "them" },
                    )});
                }
                if other_machine || slot.cwd != target.cwd {
                    // The old result describes another machine or folder; a new name keeps it.
                    crate::ssh_remote::forget_check(&guard, &target.id);
                }
                if other_machine {
                    crate::ssh_always_on::forget_record(&guard, &target.id);
                }
                *slot = target.clone();
            } else {
                targets.push(target.clone());
            }
            if let Err(err) = save_targets(&guard, &targets) {
                return json!({"type": "error", "message": err});
            }
            json!({"type": "ssh_target_saved", "target": target, "targets": targets})
        }
        Some("ssh_target_delete") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing SSH target id."});
            };
            registry()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .close_for_target(id);
            let guard = db.lock().await;
            let mut targets = load_targets(&guard);
            targets.retain(|t| t.id != id);
            if let Err(err) = save_targets(&guard, &targets) {
                return json!({"type": "error", "message": err});
            }
            crate::ssh_remote::forget_check(&guard, id);
            crate::ssh_always_on::forget_record(&guard, id);
            json!({"type": "ssh_target_deleted", "id": id, "targets": targets})
        }
        Some("ssh_tunnel_open") => {
            let Some(target_id) = request.get("target_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose an SSH target first."});
            };
            let Some(local_port) = request
                .get("local_port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p >= 1024)
            else {
                return json!({"type": "error", "message": "Local port must be between 1024 and 65535."});
            };
            let Some(remote_port) = request
                .get("remote_port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p >= 1)
            else {
                return json!({"type": "error", "message": "Remote port must be between 1 and 65535."});
            };
            let target = {
                let guard = db.lock().await;
                load_targets(&guard).into_iter().find(|t| t.id == target_id)
            };
            let Some(target) = target else {
                return json!({"type": "error", "message": "SSH target not found."});
            };
            {
                let mut reg = registry().lock().unwrap_or_else(PoisonError::into_inner);
                if reg.has_active_port(local_port) {
                    return json!({
                        "type": "error",
                        "code": "duplicate_port",
                        "message": "Local port is already in use by an active tunnel."
                    });
                }
            }
            let args = build_tunnel_args(&target, local_port, remote_port);
            let Some(program) = ssh_program() else {
                return json!({"type": "error", "code": "ssh_missing", "message": SSH_MISSING});
            };
            let mut command = Command::new(program);
            hide_window(&mut command);
            let mut child = match command
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(err) => {
                    return json!({"type": "error", "message": format!("Noyce could not start ssh ({err}). Check that the OpenSSH client is installed, then try again.")});
                }
            };
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if let Ok(Some(_)) = child.try_wait() {
                let output = child.wait_with_output().ok();
                let stderr = output
                    .as_ref()
                    .map(|o| String::from_utf8_lossy(&o.stderr).into_owned())
                    .unwrap_or_default();
                let (code, message) = classify(&target, &stderr);
                return json!({"type": "error", "code": code, "message": message});
            }
            let mut reg = registry().lock().unwrap_or_else(PoisonError::into_inner);
            reg.next_id += 1;
            let id = format!("tun-{}", reg.next_id);
            reg.tunnels.insert(
                id.clone(),
                ActiveTunnel {
                    id: id.clone(),
                    target_id: target.id.clone(),
                    host: target.host.clone(),
                    local_port,
                    remote_port,
                    child: Some(child),
                    stale: false,
                },
            );
            json!({
                "type": "ssh_tunnel_opened",
                "tunnel": {
                    "id": id,
                    "target_id": target.id,
                    "host": target.host,
                    "local_port": local_port,
                    "remote_port": remote_port,
                    "bind": "127.0.0.1",
                    "status": "active",
                }
            })
        }
        Some("ssh_tunnel_close") => {
            let Some(tunnel_id) = request.get("id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Missing tunnel id."});
            };
            let closed = registry()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .close(tunnel_id);
            if !closed {
                return json!({"type": "error", "message": "Tunnel not found or already closed."});
            }
            json!({"type": "ssh_tunnel_closed", "id": tunnel_id})
        }
        Some("ssh_probe") => {
            // Older apps ask for a probe; it runs the same checks as Test.
            let Some(target_id) = request.get("target_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose an SSH target first."});
            };
            let reply = crate::ssh_remote::remote_command(
                db,
                &json!({"type": "ssh_check", "target_id": target_id}),
            )
            .await;
            match reply["check"].as_object() {
                Some(check) if check.get("reachable") == Some(&Value::Bool(true)) => {
                    json!({"type": "ssh_probe_ok", "target_id": target_id})
                }
                Some(check) => {
                    json!({"type": "error", "code": check.get("error_code"), "message": check.get("error")})
                }
                None => reply,
            }
        }
        _ => json!({"type": "error", "message": "Unsupported SSH command."}),
    }
}

/// Keeps a console window from flashing when the Windows app runs ssh.
pub(crate) fn hide_window(command: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = command;
}

/// Shared by tests in other modules.
#[cfg(all(test, unix))]
pub(crate) mod test_ssh {
    /// A PATH whose `ssh` runs the remote command on this computer instead (`sh -c` with the last
    /// argument), so tests reach a "machine" without a network: `dir` first, then the system folders.
    pub(crate) fn local_ssh_path(dir: &std::path::Path) -> std::io::Result<String> {
        use std::os::unix::fs::PermissionsExt as _;
        let ssh = dir.join("ssh");
        std::fs::write(
            &ssh,
            "#!/bin/sh\nfor a; do last=$a; done\nexec /bin/sh -c \"$last\"\n",
        )?;
        std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755))?;
        Ok(format!("{}:/usr/bin:/bin", dir.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_args_enforce_strict_host_key_and_loopback_forward() {
        let target = SshTarget {
            id: "t1".to_owned(),
            host: "devbox.example.com".to_owned(),
            user: Some("alice".to_owned()),
            port: Some(2222),
            cwd: "/srv/repo".to_owned(),
            name: None,
        };
        let args = build_tunnel_args(&target, 18080, 3000);
        assert!(args.contains(&"StrictHostKeyChecking=yes".to_owned()));
        assert!(args.contains(&"ExitOnForwardFailure=yes".to_owned()));
        assert!(args.contains(&"127.0.0.1:18080:127.0.0.1:3000".to_owned()));
        assert!(args.contains(&"alice@devbox.example.com".to_owned()));
    }

    fn box_target(port: Option<u16>) -> SshTarget {
        SshTarget {
            id: "t1".to_owned(),
            host: "devbox".to_owned(),
            user: Some("dev".to_owned()),
            port,
            cwd: "/srv/app".to_owned(),
            name: None,
        }
    }

    #[test]
    fn ssh_error_classifier_names_each_failure_with_its_fix() {
        let target = box_target(Some(2222));
        let changed = classify(
            &target,
            "@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@",
        );
        assert_eq!(changed.0, "host_key_changed");
        assert!(
            changed.1.contains("ssh-keygen -R '[devbox]:2222'"),
            "{}",
            changed.1
        );
        let unknown = classify(
            &target,
            "No ED25519 host key is known for [127.0.0.1]:42222 and you have requested strict checking.\r\nHost key verification failed.",
        );
        assert_eq!(unknown.0, "host_key_unknown");
        assert!(
            unknown.1.contains("ssh -p 2222 dev@devbox"),
            "{}",
            unknown.1
        );
        assert!(unknown.1.contains("never trusts a new host key"));
        let auth = classify(&target, "dev@devbox: Permission denied (publickey).");
        assert_eq!(auth.0, "auth_failed");
        assert!(auth.1.contains("never asks for or stores a password"));
        for (stderr, why) in [
            (
                "ssh: connect to host devbox port 22: Connection refused",
                "refused",
            ),
            (
                "ssh: connect to host devbox port 22: Connection timed out",
                "timed out",
            ),
            (
                "ssh: Could not resolve hostname devbox: Name or service not known",
                "could not be found",
            ),
            (
                "Timeout, server devbox not responding.",
                "stopped answering",
            ),
        ] {
            let (code, message) = classify(&target, stderr);
            assert_eq!(code, "unreachable", "{stderr}");
            assert!(message.contains(why), "{message}");
        }
        assert_eq!(
            classify(&target, "bind [127.0.0.1]:8080: Address already in use").0,
            "duplicate_port"
        );
        let other = classify(
            &box_target(None),
            "kex_exchange_identification: banner exchange\n",
        );
        assert_eq!(other.0, "ssh_failed");
        assert!(other.1.contains("ssh dev@devbox"), "{}", other.1);
        assert!(!other.1.contains('\u{2014}'));
    }

    #[test]
    fn labels_hide_the_default_port() {
        assert_eq!(label(&box_target(Some(22))), "dev@devbox");
        assert_eq!(label(&box_target(Some(2200))), "dev@devbox:2200");
        assert_eq!(manual_command(&box_target(None)), "ssh dev@devbox");
    }

    #[tokio::test]
    async fn ssh_target_save_list_and_duplicate_port_guard() {
        let db = Arc::new(AsyncMutex::new(Database::open_in_memory().expect("db")));
        let bad = remote_command(
            &db,
            &json!({"type": "ssh_target_save", "host": "-oProxyCommand=evil", "cwd": "/tmp"}),
        )
        .await;
        assert_eq!(bad["type"], "error");

        let saved = remote_command(
            &db,
            &json!({"type": "ssh_target_save", "id": "t1", "host": "buildbox", "user": "dev", "cwd": "/work/app"}),
        )
        .await;
        assert_eq!(saved["type"], "ssh_target_saved");

        let listed = remote_command(&db, &json!({"type": "ssh_targets"})).await;
        assert_eq!(listed["targets"].as_array().expect("arr").len(), 1);
        assert_eq!(listed["sessions"], json!([]));
        // Whether a new chat may start there is the daemon's answer, for untested targets too.
        assert_eq!(listed["launch"]["t1"]["agents"], json!([]));
        assert!(
            listed["launch"]["t1"]["blocked"]
                .as_str()
                .is_some_and(|why| why.starts_with("Not tested yet"))
        );
    }

    #[tokio::test]
    async fn renaming_a_target_keeps_its_address_and_name_survives_edits() {
        let db = Arc::new(AsyncMutex::new(Database::open_in_memory().expect("db")));
        let save = |extra: Value| {
            let mut body = json!({"type": "ssh_target_save", "id": "t1", "host": "buildbox", "user": "dev", "cwd": "/work/app"});
            if let (Some(map), Some(more)) = (body.as_object_mut(), extra.as_object()) {
                map.extend(more.clone());
            }
            body
        };
        remote_command(&db, &save(json!({}))).await;
        let named = remote_command(&db, &save(json!({"name": "  Build\u{7}box  "}))).await;
        assert_eq!(named["target"]["name"], "Buildbox");
        assert_eq!(named["target"]["host"], "buildbox");
        // A save without a name (an older console) keeps the one already chosen.
        let kept = remote_command(&db, &save(json!({"cwd": "/work/other"}))).await;
        assert_eq!(kept["target"]["name"], "Buildbox");
        let cleared = remote_command(&db, &save(json!({"name": ""}))).await;
        assert_eq!(cleared["target"]["name"], Value::Null);
    }
}
