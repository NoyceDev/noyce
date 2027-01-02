//! Long-lived Noyce processes never hold the folder they were started from, and the daemon writes
//! its own log after moving an old data folder.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

mod common;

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

/// Ends every process that still runs a program in `folder`: a daemon that started again after
/// the test stopped waiting for it, or a session host. Windows keeps the file of a program that
/// runs, and the folder with it.
fn stop_programs_in(folder: &Path) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let Ok(folder) = folder.canonicalize() else {
        return;
    };
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::Always),
    );
    for process in system.processes().values() {
        let runs_there = process
            .exe()
            .and_then(|exe| exe.canonicalize().ok())
            .is_some_and(|exe| exe.starts_with(&folder));
        if runs_there && process.kill() {
            process.wait();
        }
    }
}

/// Removes a test's home when the test is done, and says what is left when it cannot be removed.
/// Dropping the folder would hide that, and the home of the update test holds the program twice,
/// which is over 2 GB of the temp folder for every run of a debug build. A program that was ended
/// a moment ago can hold its file or its folder for a little longer, so this tries for a while.
fn remove(home: tempfile::TempDir) -> Result<(), String> {
    remove_within(home, Duration::from_secs(30))
}

fn remove_within(home: tempfile::TempDir, patience: Duration) -> Result<(), String> {
    stop_programs_in(home.path());
    let deadline = Instant::now() + patience;
    loop {
        let Err(error) = std::fs::remove_dir_all(home.path()) else {
            return Ok(());
        };
        if !home.path().exists() {
            return Ok(());
        }
        if Instant::now() >= deadline {
            let mut left = Vec::new();
            list(home.path(), &mut left);
            return Err(format!("{error}; left in the temp folder: {left:#?}"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn list(folder: &Path, files: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            list(&path, files);
        } else {
            files.push(path);
        }
    }
}

fn isolated(command: &mut Command) -> &mut Command {
    command
        .env("NOYCE_AUTO_UPDATE", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// The agents installed on this computer are not started by a program under test: in the test's
/// home they would outlive the daemon and keep the home from being removed.
#[test]
fn a_program_under_test_has_no_folder_with_an_installed_agent_on_its_path() {
    let folders = tempfile::tempdir().expect("folders");
    let folder = |name: &str, files: &[&str]| {
        let path = folders.path().join(name);
        std::fs::create_dir_all(&path).expect("folder");
        for file in files {
            std::fs::write(path.join(file), "").expect("file");
        }
        path
    };
    let tools = folder("tools", &["git", "git.exe", "agy-helper.exe"]);
    let antigravity = folder("antigravity", &["agy.exe"]);
    let npm = folder("npm", &["codex", "codex.cmd", "codex.ps1", "tsc.cmd"]);
    let native = folder("native", &["claude"]);
    let system = folder("system", &["sh", "opencode"]);
    let windows = folder("windows", &["cmd.exe", "aider.exe"]);
    let missing = folders.path().join("missing");
    let path = std::env::join_paths([
        &tools,
        &antigravity,
        &npm,
        &native,
        &system,
        &windows,
        &missing,
    ])
    .expect("path");
    let kept: Vec<PathBuf> = std::env::split_paths(&common::without_agents(&path)).collect();
    assert_eq!(kept, [tools, system, windows, missing]);
}

/// A home that stays is a failed test that names what is left, not a folder nobody hears of.
#[cfg(windows)]
#[test]
fn a_home_that_cannot_be_removed_is_reported_with_what_is_left() {
    use std::os::windows::fs::OpenOptionsExt as _;
    let home = tempfile::tempdir().expect("home");
    let path = home.path().to_path_buf();
    std::fs::create_dir_all(path.join("bin")).expect("folder");
    // As a program that still runs holds its file: nobody else may delete it.
    let held = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .share_mode(0)
        .open(path.join("bin").join("noyce.exe"))
        .expect("held file");
    let left = remove_within(home, Duration::from_millis(600)).expect_err("it is held");
    assert!(left.contains("noyce.exe"), "{left}");
    drop(held);
    std::fs::remove_dir_all(&path).expect("removed once it is let go");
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
        isolated(common::noyce(home.path()).args(["daemon", "--port", &port.to_string()]))
            .current_dir(start.path())
            .spawn()
            .expect("daemon"),
    );
    let data = home.path().join(".noyce");
    wait_for("daemon.json", || data.join("daemon.json").is_file());
    // It says that it started a moment after the file is there.
    let path = data.join("logs").join("daemon.log");
    let read = || std::fs::read_to_string(&path).unwrap_or_default();
    wait_for("the log", || read().contains("daemon started"));
    let cwd = working_dir(daemon.0.id());
    // The start folder can go while the daemon runs (Windows refuses a folder in use).
    let removed = std::fs::remove_dir(start.path());
    drop(daemon);
    assert!(data.join("kept.txt").is_file());
    assert!(!home.path().join(".gnomcode").exists());
    assert_eq!(cwd, data.canonicalize().ok());
    removed.expect("start folder removed while the daemon runs");
    remove(home).expect("the test's home is removed");
}

#[test]
fn a_session_host_launched_with_a_relative_folder_leaves_the_terminal_folder() {
    let home = tempfile::tempdir().expect("home");
    let data = home.path().join("data");
    let repo = tempfile::tempdir().expect("repo");
    let noyce = |args: &[&str]| {
        let mut command = common::noyce(home.path());
        isolated(command.args(args))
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
    // The host works in the data folder until it has written how it ended.
    remove(home).expect("the test's home is removed");
}

/// An ssh chat's workspace is the label `ssh://user@host:port/folder`: the host keeps it as given,
/// not as a folder under the one it started in, so project trust still finds the ssh project.
#[test]
fn a_session_host_keeps_an_ssh_workspace_label_as_given() {
    let home = tempfile::tempdir().expect("home");
    let data = home.path().join("data");
    let label = "ssh://dev@box:2222/srv/app";
    let session = "ssh-label";
    #[cfg(windows)]
    let (program, arguments) = ("cmd.exe", ["/c", "ping -n 30 127.0.0.1 >nul"]);
    #[cfg(not(windows))]
    let (program, arguments) = ("sh", ["-c", "sleep 30"]);
    let launch = serde_json::json!({
        "command": {"executable": program, "arguments": arguments},
        "cwd": home.path(),
        "env": [],
    });
    let noyce = |args: &[&str]| {
        let mut command = common::noyce(home.path());
        isolated(command.args(args)).env("NOYCE_HOME", &data);
        command
    };
    let host = Stop(
        noyce(&["pty-host", session, "generic-cli", label])
            .env("NOYCE_INTERNAL_GENERIC_LAUNCH", launch.to_string())
            .spawn()
            .expect("host"),
    );
    let path = data.join("sessions").join(format!("{session}.json"));
    let mut record = serde_json::Value::Null;
    wait_for("the session record", || {
        record = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        !record.is_null()
    });
    let _ = noyce(&["stop", session]).status();
    drop(host);
    assert_eq!(record["repo_path"], label);
    remove(home).expect("the test's home is removed");
}

/// `noyce update` puts a new program in the place of the one a daemon runs from, and removes the
/// old one. The daemon runs on until it is restarted, and still starts agents.
#[tokio::test]
async fn a_daemon_whose_program_was_replaced_starts_agents_and_again_as_the_new_one() {
    let home = tempfile::tempdir().expect("home");
    let repo = tempfile::tempdir().expect("repo");
    let name = format!("noyce{}", std::env::consts::EXE_SUFFIX);
    let program = home.path().join("bin").join(&name);
    let old = home.path().join("bin").join("old").join(&name);
    std::fs::create_dir_all(old.parent().expect("folder")).expect("folders");
    let built = common::noyce(home.path()).get_program().to_owned();
    std::fs::copy(&built, &program).expect("installed program");
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let daemon = Stop(
        isolated(common::noyce_from(&program, home.path()).args([
            "daemon",
            "--headless",
            "--port",
            &port.to_string(),
        ]))
        .spawn()
        .expect("daemon"),
    );
    let info_file = home.path().join(".noyce").join("daemon.json");
    wait_for("daemon.json", || info_file.is_file());
    let info: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&info_file).expect("info")).expect("info");

    std::fs::rename(&program, &old).expect("move the running program away");
    std::fs::copy(&built, &program).expect("new program");
    // Windows keeps a program that runs.
    let _ = std::fs::remove_file(&old);

    let launched = reqwest::Client::new()
        .post(format!("http://127.0.0.1:{port}/api/v1/sessions/launch"))
        .bearer_auth(info["token"].as_str().expect("token"))
        .json(&serde_json::json!({"agent": "terminal", "repo_path": repo.path()}))
        .send()
        .await
        .expect("answer");
    let ok = launched.status().is_success();
    let said = launched.text().await.unwrap_or_default();
    let session = serde_json::from_str::<serde_json::Value>(&said)
        .ok()
        .and_then(|it| it["session_id"].as_str().map(str::to_owned));
    // It ends as `noyce update` asks, and only for its own program.
    let ask = |port: u16, token: String, program: PathBuf| async move {
        reqwest::Client::new()
            .post(format!("http://127.0.0.1:{port}/api/v1/update/restart"))
            .bearer_auth(token)
            .json(&serde_json::json!({ "program": program }))
            .send()
            .await
            .expect("answer")
            .status()
    };
    let read = || {
        std::fs::read(&info_file)
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
    };
    let token = info["token"].as_str().expect("token").to_owned();
    let other = ask(port, token.clone(), PathBuf::from(&built)).await;
    let own = ask(port, token.clone(), program.clone()).await;
    let deadline = Instant::now() + Duration::from_secs(60);
    let mut again = None;
    while again.is_none() && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(100)).await;
        again = read().filter(|it| it["token"] != token.as_str());
    }
    let record = |session: &str| {
        std::fs::read(home.path().join(format!(".noyce/sessions/{session}.json")))
            .ok()
            .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
    };
    let lives = session
        .as_deref()
        .and_then(record)
        .and_then(|it| it["host_pid"].as_u64())
        .is_some_and(|pid| working_dir(u32::try_from(pid).expect("pid")).is_some());
    let pid = again.as_ref().and_then(|it| it["pid"].as_u64());
    if let Some(session) = &session {
        let _ = isolated(common::noyce(home.path()).args(["stop", session])).status();
    }
    #[cfg(windows)]
    if let Some(pid) = pid {
        let _ = Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .status();
    }
    let first = u64::from(daemon.0.id());
    drop(daemon);
    let removed = remove(home);
    assert!(ok && session.is_some(), "{said}");
    assert_eq!(other.as_u16(), 409);
    assert!(own.is_success(), "{own}");
    assert!(again.is_some(), "it did not start again");
    // Windows has no way to go on as the same process.
    assert_eq!(pid == Some(first), cfg!(unix));
    assert!(lives, "the agent ended with the restart");
    removed.expect("the test's home, with two copies of the program, is removed");
}
