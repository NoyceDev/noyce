//! Long-lived Noyce processes never hold the folder they were started from, and the daemon writes
//! its own log after moving an old data folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn working_dir(pid: u32) -> Option<PathBuf> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    let pid = Pid::from_u32(pid);
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        true,
        ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always),
    );
    system.process(pid)?.cwd()?.canonicalize().ok()
}

fn wait_for(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !ready() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Stops the daemon when the test ends, also when an assertion or `wait_for` panics first.
struct Stop(std::process::Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn isolated<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command
        .env_remove("NOYCE_HOME")
        .env_remove("GNOMCODE_HOME")
        .env_remove("SPAWNT_HOME")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("NOYCE_AUTO_UPDATE", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

#[test]
fn daemon_moves_the_old_data_folder_logs_there_and_leaves_its_start_folder() {
    let home = tempfile::tempdir().expect("home");
    let start = tempfile::tempdir().expect("start folder");
    std::fs::create_dir_all(home.path().join(".gnomcode")).expect("old data folder");
    std::fs::write(home.path().join(".gnomcode").join("kept.txt"), "x").expect("old data");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let daemon = Stop(
        isolated(
            Command::new(env!("CARGO_BIN_EXE_noyce")).args(["daemon", "--port", &port.to_string()]),
            home.path(),
        )
        .current_dir(start.path())
        .spawn()
        .expect("daemon"),
    );
    let data = home.path().join(".noyce");
    wait_for("daemon.json", || data.join("daemon.json").is_file());
    let cwd = working_dir(daemon.0.id());
    // The start folder can go while the daemon runs (Windows refuses a folder in use).
    let removed = std::fs::remove_dir(start.path());
    let log = std::fs::read_to_string(data.join("logs").join("daemon.log")).unwrap_or_default();
    drop(daemon);
    assert!(data.join("kept.txt").is_file());
    assert!(!home.path().join(".gnomcode").exists());
    assert!(log.contains("daemon started"), "{log}");
    assert_eq!(cwd, data.canonicalize().ok());
    removed.expect("start folder removed while the daemon runs");
}

#[test]
fn a_session_host_launched_with_a_relative_folder_leaves_the_terminal_folder() {
    let home = tempfile::tempdir().expect("home");
    let data = home.path().join("data");
    let repo = tempfile::tempdir().expect("repo");
    let noyce = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_noyce"));
        isolated(command.args(args), home.path())
            .env("NOYCE_HOME", &data)
            .current_dir(repo.path())
            .stdout(Stdio::piped())
            .output()
            .expect("noyce")
    };
    let launched = noyce(&["launch", "terminal", "--repo", "."]);
    let stdout = String::from_utf8_lossy(&launched.stdout);
    assert!(launched.status.success(), "{stdout}");
    let field = |name: &str| {
        stdout
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .map(|value| value.trim().to_owned())
            .unwrap_or_default()
    };
    let session = field("Session ID:");
    // Stops the host when the test ends, also when an assertion panics first.
    struct StopHost<'a>(&'a dyn Fn(&[&str]) -> std::process::Output, &'a str);
    impl Drop for StopHost<'_> {
        fn drop(&mut self) {
            (self.0)(&["stop", self.1]);
        }
    }
    let host_guard = StopHost(&noyce, &session);
    let host: u32 = field("Host PID:").parse().expect("host pid");
    let cwd = working_dir(host);
    let record = std::fs::read_to_string(data.join("sessions").join(format!("{session}.json")))
        .unwrap_or_default();
    drop(host_guard);
    assert_eq!(cwd, data.canonicalize().ok());
    let record: serde_json::Value = serde_json::from_str(&record).expect("record");
    assert_eq!(
        Path::new(record["repo_path"].as_str().expect("repo"))
            .canonicalize()
            .ok(),
        repo.path().canonicalize().ok()
    );
}
