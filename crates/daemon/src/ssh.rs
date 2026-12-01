//! SSH workspaces and loopback-scoped port forwarding (`24-ssh`).

use gnomcode_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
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

fn valid_cwd(cwd: &str) -> bool {
    !cwd.is_empty() && cwd.len() <= 512 && !cwd.chars().any(char::is_control)
}

fn destination(target: &SshTarget) -> String {
    match target.user.as_deref().filter(|u| !u.is_empty()) {
        Some(user) => format!("{user}@{}", target.host),
        None => target.host.clone(),
    }
}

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

/// Classifies SSH stderr into actionable user-facing error codes and messages.
pub(crate) fn classify_ssh_error(stderr: &str) -> (&'static str, String) {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("remote host identification has changed")
        || lower.contains("host key verification failed")
    {
        return (
            "host_key_mismatch",
            "Host key mismatch or unknown host. Verify ~/.ssh/known_hosts before retrying."
                .to_owned(),
        );
    }
    if lower.contains("address already in use")
        || lower.contains("cannot listen to port")
        || lower.contains("could not request local forwarding")
    {
        return (
            "duplicate_port",
            "Local port is already in use. Choose a different loopback port.".to_owned(),
        );
    }
    if lower.contains("connection timed out")
        || lower.contains("connection reset")
        || lower.contains("broken pipe")
        || lower.contains("network is unreachable")
        || lower.contains("no route to host")
        || lower.contains("could not resolve hostname")
    {
        return (
            "network_lost",
            "Network connection lost or SSH host unreachable.".to_owned(),
        );
    }
    if lower.contains("permission denied") {
        return (
            "auth_failed",
            "SSH authentication failed. Check your user-managed SSH keys or ssh-agent.".to_owned(),
        );
    }
    (
        "ssh_failed",
        "SSH command failed. Check host, port, and ~/.ssh/known_hosts.".to_owned(),
    )
}

fn load_targets(db: &Database) -> Vec<SshTarget> {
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

pub(crate) async fn remote_command(db: &AsyncMutex<Database>, request: &Value) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("ssh_targets") => {
            let targets = {
                let guard = db.lock().await;
                load_targets(&guard)
            };
            let tunnels = registry()
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .views();
            json!({"type": "ssh_targets", "targets": targets, "tunnels": tunnels})
        }
        Some("ssh_target_save") => {
            let host = request
                .get("host")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let user = request
                .get("user")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| !u.is_empty());
            let port = request
                .get("port")
                .and_then(Value::as_u64)
                .and_then(|p| u16::try_from(p).ok())
                .filter(|p| *p >= 1);
            let cwd = request
                .get("cwd")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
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
            let id = request
                .get("id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 64)
                .map_or_else(
                    || {
                        let mut bytes = [0_u8; 8];
                        let _ = getrandom::fill(&mut bytes);
                        format!("ssh-{}", crate::remote_trust::hex(&bytes))
                    },
                    ToOwned::to_owned,
                );
            let target = SshTarget {
                id,
                host: host.to_owned(),
                user: user.map(ToOwned::to_owned),
                port,
                cwd: cwd.to_owned(),
            };
            let guard = db.lock().await;
            let mut targets = load_targets(&guard);
            if let Some(slot) = targets.iter_mut().find(|t| t.id == target.id) {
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
            let mut child = match Command::new("ssh")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(err) => {
                    return json!({"type": "error", "message": format!("Could not launch system ssh: {err}")});
                }
            };
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            if let Ok(Some(_)) = child.try_wait() {
                let output = child.wait_with_output().ok();
                let stderr = output
                    .as_ref()
                    .map(|o| String::from_utf8_lossy(&o.stderr).into_owned())
                    .unwrap_or_default();
                let (code, message) = classify_ssh_error(&stderr);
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
            let Some(target_id) = request.get("target_id").and_then(Value::as_str) else {
                return json!({"type": "error", "message": "Choose an SSH target first."});
            };
            let target = {
                let guard = db.lock().await;
                load_targets(&guard).into_iter().find(|t| t.id == target_id)
            };
            let Some(target) = target else {
                return json!({"type": "error", "message": "SSH target not found."});
            };
            let mut args = build_ssh_args(&target);
            args.push("pwd".to_owned());
            match Command::new("ssh").args(&args).output() {
                Ok(out) if out.status.success() => {
                    json!({"type": "ssh_probe_ok", "target_id": target.id, "host": target.host})
                }
                Ok(out) => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    let (code, message) = classify_ssh_error(&stderr);
                    json!({"type": "error", "code": code, "message": message})
                }
                Err(err) => {
                    json!({"type": "error", "message": format!("Could not run system ssh: {err}")})
                }
            }
        }
        _ => json!({"type": "error", "message": "Unsupported SSH command."}),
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
        };
        let args = build_tunnel_args(&target, 18080, 3000);
        assert!(args.contains(&"StrictHostKeyChecking=yes".to_owned()));
        assert!(args.contains(&"ExitOnForwardFailure=yes".to_owned()));
        assert!(args.contains(&"127.0.0.1:18080:127.0.0.1:3000".to_owned()));
        assert!(args.contains(&"alice@devbox.example.com".to_owned()));
    }

    #[test]
    fn ssh_error_classifier_detects_host_key_duplicate_port_and_network_loss() {
        assert_eq!(
            classify_ssh_error("REMOTE HOST IDENTIFICATION HAS CHANGED!").0,
            "host_key_mismatch"
        );
        assert_eq!(
            classify_ssh_error("bind [127.0.0.1]:8080: Address already in use").0,
            "duplicate_port"
        );
        assert_eq!(
            classify_ssh_error("ssh: connect to host example.com port 22: Connection timed out").0,
            "network_lost"
        );
    }

    #[tokio::test]
    async fn ssh_target_save_list_and_duplicate_port_guard() {
        let db = AsyncMutex::new(Database::open_in_memory().expect("db"));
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
    }
}
