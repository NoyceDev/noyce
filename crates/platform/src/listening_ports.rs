//! TCP listeners and process ownership from the local operating system.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
#[cfg(any(test, target_os = "linux", target_os = "macos"))]
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// An observed TCP listener. Some OS tools omit the PID for other users' processes.
#[derive(Debug)]
pub struct Listener {
    /// Local address of the listening socket.
    pub address: SocketAddr,
    /// Owning process ID, when visible.
    pub pid: Option<u32>,
}

/// Minimal process metadata. Command lines and environments are never collected.
#[derive(Debug)]
pub struct Process {
    /// Operating system process ID.
    pub pid: u32,
    /// Redacted executable name.
    pub name: String,
    /// OS-reported process start, in Unix seconds.
    pub started_at: u64,
}

/// A point-in-time view of TCP listeners and process ancestry.
pub struct Snapshot {
    /// TCP sockets in the listening state.
    pub listeners: Vec<Listener>,
    parents: HashMap<u32, u32>,
    processes: Vec<Process>,
}

impl Snapshot {
    /// Constructs a snapshot directly from raw listener and process lists.
    #[must_use]
    pub fn from_entries(listeners: Vec<Listener>, processes: Vec<Process>) -> Self {
        Self {
            listeners,
            parents: HashMap::new(),
            processes,
        }
    }

    /// Returns the redacted process name for `pid`, when visible in this snapshot.
    #[must_use]
    pub fn process_name(&self, pid: u32) -> Option<&str> {
        self.processes
            .iter()
            .find(|process| process.pid == pid)
            .map(|process| process.name.as_str())
    }

    /// Returns live roots and descendants from this snapshot, in PID order.
    #[must_use]
    pub fn owned_processes(&self, roots: &HashSet<u32>) -> Vec<&Process> {
        let mut processes: Vec<_> = self
            .processes
            .iter()
            .filter(|process| belongs(process.pid, roots, &self.parents))
            .collect();
        processes.sort_by_key(|process| process.pid);
        processes
    }

    /// Checks whether a listener belongs to one of the lane's live PTY children.
    #[must_use]
    pub fn owned_by(&self, listener: &Listener, roots: &HashSet<u32>) -> bool {
        listener
            .pid
            .is_some_and(|pid| belongs(pid, roots, &self.parents))
    }
}

fn belongs(mut pid: u32, roots: &HashSet<u32>, parents: &HashMap<u32, u32>) -> bool {
    // Bound traversal even if a PID was reused while the OS was enumerating processes.
    for _ in 0..=parents.len() {
        if roots.contains(&pid) {
            return true;
        }
        let Some(parent) = parents.get(&pid) else {
            return false;
        };
        pid = *parent;
    }
    false
}

/// Reads native TCP listeners and process parent IDs without querying process environments.
///
/// # Errors
/// Returns an error when the platform's listener tool is unavailable or fails.
pub fn snapshot() -> std::io::Result<Snapshot> {
    let mut snapshot = process_snapshot();
    snapshot.listeners = native_listeners()?;
    Ok(snapshot)
}

/// Reads native process metadata even when a listener tool is unavailable.
#[must_use]
pub fn process_snapshot() -> Snapshot {
    let mut system = sysinfo::System::new();
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::All,
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    let parents = system
        .processes()
        .iter()
        .filter_map(|(pid, process)| {
            process
                .parent()
                .map(|parent| (pid.as_u32(), parent.as_u32()))
        })
        .collect();
    let processes = system
        .processes()
        .iter()
        .map(|(pid, process)| Process {
            pid: pid.as_u32(),
            name: noyce_core::redact::redact_summary("", &process.name().to_string_lossy()),
            started_at: process.start_time(),
        })
        .collect();
    Snapshot {
        listeners: Vec::new(),
        parents,
        processes,
    }
}

#[cfg(target_os = "windows")]
fn native_listeners() -> std::io::Result<Vec<Listener>> {
    use std::os::windows::process::CommandExt as _;
    let output = std::process::Command::new("netstat.exe")
        .args(["-ano", "-p", "tcp"])
        .creation_flags(0x0800_0000)
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other(
            "netstat could not read TCP listeners",
        ));
    }
    // Windows splits TCP and TCPv6 when -p is specified.
    let output_v6 = std::process::Command::new("netstat.exe")
        .args(["-ano", "-p", "tcpv6"])
        .creation_flags(0x0800_0000)
        .output()?;
    if !output_v6.status.success() {
        return Err(std::io::Error::other(
            "netstat could not read IPv6 listeners",
        ));
    }
    let mut listeners = parse_windows(&String::from_utf8_lossy(&output.stdout));
    listeners.extend(parse_windows(&String::from_utf8_lossy(&output_v6.stdout)));
    Ok(listeners)
}

#[cfg(target_os = "linux")]
fn native_listeners() -> std::io::Result<Vec<Listener>> {
    let output = std::process::Command::new("ss")
        .args(["-Hltpn"])
        .env("LC_ALL", "C")
        .output()?;
    if !output.status.success() {
        return Err(std::io::Error::other("ss could not read TCP listeners"));
    }
    Ok(parse_linux(&String::from_utf8_lossy(&output.stdout)))
}

#[cfg(target_os = "macos")]
fn native_listeners() -> std::io::Result<Vec<Listener>> {
    let output = std::process::Command::new("lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpfnt"])
        .env("LC_ALL", "C")
        .output()?;
    if output.status.success() || (output.status.code() == Some(1) && output.stderr.is_empty()) {
        Ok(parse_macos(&String::from_utf8_lossy(&output.stdout)))
    } else {
        Err(std::io::Error::other("lsof could not read TCP listeners"))
    }
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
fn native_listeners() -> std::io::Result<Vec<Listener>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "TCP listener lookup is unavailable",
    ))
}

#[cfg(any(test, target_os = "windows"))]
fn parse_windows(text: &str) -> Vec<Listener> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != "TCP" {
                return None;
            }
            let address = fields.next()?.parse().ok()?;
            let peer = fields.next()?;
            // The zero remote endpoint identifies a listener independently of the localized state.
            if !matches!(peer, "0.0.0.0:0" | "[::]:0") {
                return None;
            }
            fields.next()?;
            Some(Listener {
                address,
                pid: fields.next()?.parse().ok().filter(|pid| *pid != 0),
            })
        })
        .collect()
}

#[cfg(any(test, target_os = "linux", target_os = "macos"))]
fn parse_address(value: &str, ipv6: bool) -> Option<SocketAddr> {
    if let Some(port) = value.strip_prefix("*:") {
        let ip = if ipv6 {
            IpAddr::V6(Ipv6Addr::UNSPECIFIED)
        } else {
            IpAddr::V4(Ipv4Addr::UNSPECIFIED)
        };
        return Some(SocketAddr::new(ip, port.parse().ok()?));
    }
    value.parse().ok()
}

#[cfg(any(test, target_os = "linux"))]
fn parse_linux(text: &str) -> Vec<Listener> {
    let mut rows = Vec::new();
    for line in text.lines() {
        let mut fields = line.split_whitespace();
        let Some(address) = fields.nth(3).and_then(|field| parse_address(field, true)) else {
            continue;
        };
        let mut pids = fields
            .skip(1)
            .flat_map(|field| field.split(",pid=").skip(1))
            .filter_map(|value| value.split(',').next()?.parse().ok())
            .peekable();
        if pids.peek().is_none() {
            rows.push(Listener { address, pid: None });
        }
        rows.extend(pids.map(|pid| Listener {
            address,
            pid: Some(pid),
        }));
    }
    rows
}

#[cfg(any(test, target_os = "macos"))]
fn parse_macos(text: &str) -> Vec<Listener> {
    let mut pid = None;
    let mut ipv6 = false;
    let mut rows = Vec::new();
    for line in text.lines() {
        if let Some(value) = line.strip_prefix('p') {
            pid = value.parse().ok();
        } else if let Some(value) = line.strip_prefix('t') {
            ipv6 = value == "IPv6";
        } else if let Some(address) = line
            .strip_prefix('n')
            .and_then(|value| parse_address(value, ipv6))
        {
            rows.push(Listener { address, pid });
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_observes_real_tcp_listener() {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = socket.local_addr().unwrap();
        let rows = native_listeners().unwrap();
        assert!(
            rows.iter()
                .any(|row| { row.address == address && row.pid == Some(std::process::id()) })
        );
    }

    #[test]
    fn windows_snapshot_skips_outbound_and_keeps_ipv6() {
        let rows = parse_windows(
            "TCP 0.0.0.0:20000 0.0.0.0:0 LISTENING 31\r\nTCP [::1]:20001 [::]:0 LISTENING 32\r\nTCP 127.0.0.1:20002 127.0.0.1:443 ESTABLISHED 33",
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].pid, Some(31));
        assert_eq!(rows[1].address, "[::1]:20001".parse().unwrap());
    }

    #[test]
    fn linux_snapshot_keeps_shared_and_unknown_owners() {
        let rows = parse_linux(
            "LISTEN 0 511 127.0.0.1:20000 0.0.0.0:* users:((\"node\",pid=31,fd=19),(\"node\",pid=32,fd=19))\nLISTEN 0 8 *:20001 *:*",
        );
        assert_eq!(
            rows.iter().map(|row| row.pid).collect::<Vec<_>>(),
            [Some(31), Some(32), None]
        );
    }

    #[test]
    fn mac_snapshot_associates_each_address_with_its_process() {
        let rows = parse_macos("p31\nf10\ntIPv6\nn[::1]:20000\np92\nf5\ntIPv4\nn*:20001\n");
        assert_eq!(rows[0].pid, Some(31));
        assert_eq!(rows[0].address, "[::1]:20000".parse().unwrap());
        assert_eq!(rows[1].address, "0.0.0.0:20001".parse().unwrap());
    }

    #[test]
    fn only_descendants_of_lane_roots_are_owned() {
        let parents = HashMap::from([(20, 10), (30, 20), (50, 40), (60, 70), (70, 60)]);
        let roots = HashSet::from([10]);
        assert!(belongs(10, &roots, &parents));
        assert!(belongs(30, &roots, &parents));
        assert!(!belongs(50, &roots, &parents));
        assert!(!belongs(60, &roots, &parents));
    }
}

#[cfg(test)]
mod running_tests {
    use super::*;
    #[test]
    fn selects_descendants_without_cycles_or_unrelated_processes() {
        let snapshot = Snapshot {
            listeners: vec![],
            parents: HashMap::from([(20, 10), (30, 20), (99, 98), (98, 99)]),
            processes: vec![
                Process {
                    pid: 10,
                    name: "agent".into(),
                    started_at: 100,
                },
                Process {
                    pid: 30,
                    name: "server".into(),
                    started_at: 101,
                },
                Process {
                    pid: 99,
                    name: "other".into(),
                    started_at: 101,
                },
            ],
        };
        let owned = snapshot.owned_processes(&HashSet::from([10]));
        assert_eq!(owned.iter().map(|p| p.pid).collect::<Vec<_>>(), [10, 30]);
    }
}
