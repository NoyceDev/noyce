use crate::worktree_session::WorktreeRecord;
use gnomcode_platform::listening_ports;
use gnomcode_store::WorktreePorts;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};

pub(crate) async fn inspect(root: PathBuf, record: WorktreeRecord) -> Value {
    tokio::task::spawn_blocking(move || read(&root, &record))
        .await
        .unwrap_or_else(|_| json!({
            "type":"error",
            "message":"Could not check preview ports because the inspection stopped. Refresh to try again."
        }))
}

fn read(root: &Path, record: &WorktreeRecord) -> Value {
    let workspace = Path::new(&record.path);
    if !workspace.is_dir() {
        return json!({"type":"error","message":"Could not check preview ports because the worktree folder is unavailable. Reconnect its drive or use Recover in the worktree menu."});
    }
    let range = match WorktreePorts::open(root)
        .and_then(|mut ports| ports.allocate(&record.session_id))
    {
        Ok(range) => range,
        Err(error @ gnomcode_store::Error::WorktreePortsExhausted) => {
            return json!({"type":"error","message":error.to_string()});
        }
        Err(_) => {
            return json!({"type":"error","message":"Could not read the reserved port range because the local database is unavailable. Check that Gnomcode can write to its data folder, then refresh."});
        }
    };
    let mut reply =
        json!({"type":"worktree_ports","range":range,"previews":[],"busy":[],"trust":"exact"});
    let sessions = gnomcode_pty::list_active_sessions();
    let mut roots = HashSet::new();
    let mut has_wsl = gnomcode_platform::wsl::is_wsl_path(workspace);
    for session in sessions {
        let cwd = Path::new(&session.repo_path);
        if gnomcode_pty::worktree_lane(root, cwd).as_deref() != Some(record.session_id.as_str()) {
            continue;
        }
        if gnomcode_platform::wsl::is_wsl_path(cwd) {
            has_wsl = true;
        } else if session.child_pid != 0 {
            roots.insert(session.child_pid);
        }
    }
    if has_wsl {
        reply["notice"] = json!(
            "Could not attribute WSL listeners because Windows cannot match them to your lane. Check listening ports with ss -ltnp in the worktree terminal."
        );
    }
    let Ok(snapshot) = listening_ports::snapshot() else {
        reply["notice"] = json!(
            "Could not detect listening ports because the system's TCP listener tool is unavailable. Check netstat on Windows, ss on Linux, or lsof on macOS, then refresh."
        );
        return reply;
    };
    let mut previews = BTreeMap::new();
    let mut busy = BTreeSet::new();
    let assigned = range.base..=range.end;
    for listener in &snapshot.listeners {
        let port = listener.address.port();
        if snapshot.owned_by(listener, &roots) {
            let address = preview_address(listener.address);
            previews.insert((port, address), json!({
                "port":port,"url":format!("http://{address}"),"outside_range":!assigned.contains(&port)
            }));
        } else if assigned.contains(&port) {
            busy.insert(port);
        }
    }
    reply["previews"] = json!(previews.into_values().collect::<Vec<_>>());
    reply["busy"] = json!(busy);
    reply
}

fn preview_address(mut address: SocketAddr) -> SocketAddr {
    match address.ip() {
        IpAddr::V4(ip) if ip.is_unspecified() => address.set_ip(Ipv4Addr::LOCALHOST.into()),
        IpAddr::V6(ip) if ip.is_unspecified() => address.set_ip(Ipv6Addr::LOCALHOST.into()),
        _ => {}
    }
    address
}
