//! OS-specific integration: paths, shared-mode file reading, process scanning,
//! window focus, and autostart (`SPEC §3.5`, `§3.12`, `§4.5`).

pub mod app_update;
pub mod containers;
pub mod desktop;
pub mod editor;
pub mod executables;
pub mod home_migration;
pub mod keepawake;
pub mod listening_ports;
pub mod media;
pub mod media_tools;
pub mod network;
pub mod ocr;
pub mod pictures;
pub mod power;
pub mod priority;
pub mod process_tree;
pub mod sandbox;
pub mod secrets;
pub mod shells;
pub mod workspaces;
pub mod wsl;

use noyce_core::AgentId;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Platform-layer error type.
#[derive(Debug, Error)]
pub enum Error {
    /// I/O failure when inspecting paths or reading log files.
    #[error("platform I/O error: {0}")]
    Io(#[from] io::Error),
    /// Computer use is not built for this system.
    #[error("Using desktop apps is not available on this system yet.")]
    DesktopUnsupported,
    /// There is no desktop a person can see, or it is locked.
    #[error("{0}")]
    DesktopNoSession(&'static str),
    /// The window is gone.
    #[error("That window is gone.")]
    DesktopWindowGone,
    /// The window runs with more rights than Noyce.
    #[error("That window runs as administrator, so Noyce cannot use it.")]
    DesktopElevated,
    /// The control is gone.
    #[error("That control is gone. Take a new snapshot.")]
    DesktopElementGone,
    /// The control cannot do what was asked.
    #[error("That control cannot do this.")]
    DesktopNoPattern,
    /// The app did not answer in time.
    #[error("The app did not answer in time.")]
    DesktopTimeout,
    /// A permission of the system is missing.
    #[error("{0}")]
    DesktopPermission(&'static str),
    /// A call into the system failed.
    #[error("The system refused ({call}, code {code}).")]
    DesktopOs {
        /// The call that failed.
        call: &'static str,
        /// The system's error code.
        code: i32,
    },
}

/// Discovered root directory for an AI coding agent on the current machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRoot {
    /// Agent identifier.
    pub agent: AgentId,
    /// Root directory where the agent stores session logs.
    pub path: PathBuf,
    /// Whether this root directory currently exists on disk.
    pub exists: bool,
}

/// Resolves the data directory: an explicit override, else `~/.noyce`, falling back to an
/// existing pre-rename `~/.gnomcode` (or older `~/.spawnt`) until it has been migrated.
#[must_use]
pub fn noyce_home() -> PathBuf {
    home_override().unwrap_or_else(|| home_migration::default_home_in(&user_home_dir()))
}

/// Explicit data folder from `NOYCE_HOME` (or the deprecated `GNOMCODE_HOME`, or `SPAWNT_HOME`).
#[must_use]
pub fn home_override() -> Option<PathBuf> {
    noyce_core::env::var_os("HOME")
        .and_then(|value| noyce_core::env::user_path(value.into()))
        .or_else(|| noyce_core::env::user_dir("SPAWNT_HOME"))
}

fn is_cargo_build_path(exe: &Path) -> bool {
    let mut prev: Option<&str> = None;
    for component in exe.components().rev() {
        let Some(name) = component.as_os_str().to_str() else {
            prev = None;
            continue;
        };
        if (name == "target" || name.ends_with("-target") || name.ends_with("-wintarget"))
            && matches!(prev, Some("debug" | "release"))
        {
            return true;
        }
        prev = Some(name);
    }
    false
}

/// Pure check for [`is_isolated_or_dev_copy`], taking the `NOYCE_HOME` override, executable
/// path, and `debug_assertions` flag explicitly for unit testing.
#[must_use]
pub fn is_isolated_or_dev_copy_for(
    home_override: Option<&Path>,
    exe: Option<&Path>,
    debug_build: bool,
) -> bool {
    home_override.is_some() || debug_build || exe.is_some_and(is_cargo_build_path)
}

/// Whether this process is running an isolated `NOYCE_HOME` or dev/test copy rather than the
/// user's installed Noyce, so it must not modify the user's global agent config files.
#[must_use]
pub fn is_isolated_or_dev_copy() -> bool {
    let override_dir = home_override();
    let exe = env::current_exe().ok();
    is_isolated_or_dev_copy_for(
        override_dir.as_deref(),
        exe.as_deref(),
        cfg!(debug_assertions),
    )
}

/// Moves `~/.gnomcode` to `~/.noyce` once, unless the data folder is overridden.
///
/// # Errors
/// See [`home_migration::migrate_home_in`]; on error the old folder stays in use.
pub fn migrate_legacy_home()
-> Result<home_migration::HomeMigration, home_migration::HomeMigrationError> {
    if home_override().is_some() {
        return Ok(home_migration::HomeMigration::NotNeeded);
    }
    home_migration::migrate_home_in(&user_home_dir())
}

/// Root of managed worktrees and their records. Worktrees made before the Noyce rename stay in
/// `~/.gnomcode/worktrees` (git and the agents hold their absolute paths), so an upgraded install
/// keeps using that folder; a fresh install uses `worktrees` in the data folder.
#[must_use]
pub fn worktrees_root() -> PathBuf {
    if let Some(dir) = home_override() {
        return dir.join(home_migration::WORKTREES);
    }
    home_migration::worktrees_root_in(&user_home_dir())
}

/// Folder holding every chat attachment (`~/.noyce/attachments`), outside any project.
#[must_use]
pub fn attachments_root() -> PathBuf {
    noyce_home().join("attachments")
}

/// One chat's attachment folder name: the session ID with anything but ASCII letters, digits,
/// `-` and `_` replaced by `_`, capped at 128 characters. Never empty, `.` or `..`.
#[must_use]
pub fn attachment_folder_name(session_id: &str) -> String {
    let clean: String = session_id
        .chars()
        .take(128)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "_".to_owned()
    } else {
        clean
    }
}

/// One chat's attachment folder inside `root` (normally [`attachments_root`]).
#[must_use]
pub fn session_attachments_dir_in(root: &Path, session_id: &str) -> PathBuf {
    root.join(attachment_folder_name(session_id))
}

#[cfg(test)]
mod attachment_folder_tests {
    use super::*;

    #[test]
    fn folder_names_are_single_safe_components() {
        assert_eq!(
            attachment_folder_name("claude-code:abc_1"),
            "claude-code_abc_1"
        );
        assert_eq!(attachment_folder_name("../../etc"), "______etc");
        assert_eq!(attachment_folder_name(""), "_");
        assert_eq!(attachment_folder_name(".."), "__");
        assert_eq!(attachment_folder_name(&"x".repeat(300)).len(), 128);
        let root = Path::new("root");
        assert_eq!(
            session_attachments_dir_in(root, "a/b\\c"),
            root.join("a_b_c")
        );
    }
}

/// Resolves the default SQLite database path (`~/.noyce/state.db`).
#[must_use]
pub fn default_db_path() -> PathBuf {
    noyce_home().join("state.db")
}

/// Lists modified and untracked repository paths for a handoff.
///
/// # Errors
/// Returns an error when Git cannot read the repository or a path is not UTF-8.
pub fn handoff_files(repo: &Path) -> Result<Vec<String>, Error> {
    if !repo.is_dir() {
        return Err(io::Error::other("workspace directory is unavailable").into());
    }
    let mut git_workspace = false;
    for ancestor in repo.ancestors() {
        if ancestor.join(".git").try_exists()? {
            git_workspace = true;
            break;
        }
    }
    if !git_workspace {
        return Ok(Vec::new());
    }
    let mut files = Vec::new();
    for args in [
        &["diff", "--name-only", "-z"][..],
        &["diff", "--cached", "--name-only", "-z"][..],
        &["ls-files", "--others", "--exclude-standard", "-z"][..],
    ] {
        let mut command = std::process::Command::new("git");
        command
            .args(executables::GIT_NO_BACKGROUND)
            .args(args)
            .current_dir(repo);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0800_0000);
        }
        let output = command.output()?;
        if !output.status.success() {
            return Err(io::Error::other("git could not inspect repository").into());
        }
        for path in output.stdout.split(|b| *b == 0).filter(|p| !p.is_empty()) {
            files.push(
                std::str::from_utf8(path)
                    .map_err(|_| io::Error::other("repository path is not UTF-8"))?
                    .to_owned(),
            );
        }
    }
    files.sort();
    files.dedup();
    Ok(files)
}

/// Returns the Unix start time (seconds) of a live process, or `None` when the PID is `0`,
/// missing, or a zombie awaiting reap.
#[must_use]
pub fn process_start_time(pid: u32) -> Option<u64> {
    if pid == 0 {
        return None;
    }
    // sysinfo snapshots every process on Windows for one PID; this is called many times a second.
    #[cfg(target_os = "windows")]
    if let Some(answer) = windows_process_start_time(pid) {
        return answer;
    }
    // On Linux it lists every process and thread for one PID.
    #[cfg(target_os = "linux")]
    if let Some(answer) = linux_process_start_time(pid) {
        return answer;
    }
    let mut system = sysinfo::System::new();
    system.refresh_processes(
        sysinfo::ProcessesToUpdate::Some(&[sysinfo::Pid::from_u32(pid)]),
        true,
    );
    // A zombie has exited and only awaits its parent's wait(); it can no longer run or be stopped.
    system
        .process(sysinfo::Pid::from_u32(pid))
        .filter(|process| process.status() != sysinfo::ProcessStatus::Zombie)
        .map(sysinfo::Process::start_time)
}

/// Start time of one process from its own `/proc` entry. The outer `None` means `/proc` would
/// not say: ask sysinfo instead.
#[cfg(target_os = "linux")]
fn linux_process_start_time(pid: u32) -> Option<Option<u64>> {
    // The kernel reports these times in hundredths of a second (`USER_HZ`) on every
    // architecture Noyce is built for.
    const TICKS_PER_SECOND: u64 = 100;
    let stat = match std::fs::read(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        // Only when `/proc` is there does a missing entry mean the process is gone.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Path::new("/proc/self/stat").exists().then_some(None);
        }
        // The process ended while its entry was being read.
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => return Some(None),
        Err(_) => return None,
    };
    let (ended, ticks) = linux_stat_state(&stat)?;
    if ended {
        return Some(None);
    }
    let system = std::fs::read_to_string("/proc/stat").ok()?;
    let boot: u64 = system
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    Some(Some(boot + ticks / TICKS_PER_SECOND))
}

/// Whether a `/proc/<pid>/stat` line is of an ended process, and its start in ticks after boot.
/// The name (field 2) is in brackets and may itself hold spaces and brackets.
#[cfg(target_os = "linux")]
fn linux_stat_state(stat: &[u8]) -> Option<(bool, u64)> {
    let name_end = stat.iter().rposition(|byte| *byte == b')')?;
    let mut fields = std::str::from_utf8(&stat[name_end + 1..])
        .ok()?
        .split_ascii_whitespace();
    let ended = matches!(fields.next()?, "Z" | "X" | "x");
    // Field 22; the state is field 3.
    Some((ended, fields.nth(18)?.parse().ok()?))
}

/// Start time of one process straight from Windows, without a snapshot of every process. The
/// outer `None` means Windows would not say (a protected process): ask sysinfo instead.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn windows_process_start_time(pid: u32) -> Option<Option<u64>> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn GetProcessTimes(
            process: isize,
            created: *mut u64,
            exited: *mut u64,
            kernel: *mut u64,
            user: *mut u64,
        ) -> i32;
        fn GetExitCodeProcess(process: isize, code: *mut u32) -> i32;
        fn GetLastError() -> u32;
        fn CloseHandle(handle: isize) -> i32;
    }
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const ERROR_INVALID_PARAMETER: u32 = 87;
    const STILL_ACTIVE: u32 = 259;
    // SAFETY: plain call; a zero handle is checked before use.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process == 0 {
        // SAFETY: reads this thread's last error, set by OpenProcess just above.
        return (unsafe { GetLastError() } == ERROR_INVALID_PARAMETER).then_some(None);
    }
    let (mut created, mut unused, mut code) = (0u64, 0u64, 0u32);
    // SAFETY: `process` is an open handle and every pointer is to a writable local (FILETIME is
    // two u32 words, the layout of a u64); the handle is closed once below.
    let answer = unsafe {
        let ok = GetProcessTimes(process, &mut created, &mut unused, &mut unused, &mut unused) != 0
            && GetExitCodeProcess(process, &mut code) != 0;
        CloseHandle(process);
        ok
    };
    // FILETIME counts 100 ns steps since 1601, as sysinfo converts it.
    answer.then(|| {
        (code == STILL_ACTIVE).then(|| (created / 10_000_000).saturating_sub(11_644_473_600))
    })
}

/// Returns whether the operating system reports a process as alive. An exited process that has not
/// been reaped yet (a zombie) is not alive.
#[must_use]
pub fn process_is_alive(pid: u32) -> bool {
    process_start_time(pid).is_some()
}

/// Stops a process that was explicitly launched and owned by Noyce.
///
/// # Errors
/// Returns an error if the process cannot be stopped.
pub fn stop_owned_process(pid: u32) -> Result<(), Error> {
    if pid == 0 {
        return Err(io::Error::other("invalid process ID").into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let pid_arg = pid.to_string();
        let status = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid_arg])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if status.success() || !process_is_alive(pid) {
            return Ok(());
        }
        // Fallback without `/T` in case a child process exited mid-tree-kill.
        let direct = std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid_arg])
            .creation_flags(0x0800_0000)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()?;
        if direct.success() || !process_is_alive(pid) {
            Ok(())
        } else {
            Err(io::Error::other("process termination failed").into())
        }
    }
    #[cfg(unix)]
    {
        unix_stop::stop_process_group(pid)
    }
}

#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnixStopSignal {
    Interrupt,
    Terminate,
    Kill,
}

#[cfg(any(unix, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnixStopTarget {
    ProcessGroup(i32),
    SingleProcess(i32),
}

#[cfg(any(unix, test))]
const UNIX_STOP_ESCALATION: [UnixStopSignal; 3] = [
    UnixStopSignal::Interrupt,
    UnixStopSignal::Terminate,
    UnixStopSignal::Kill,
];

#[cfg(any(unix, test))]
fn select_unix_stop_target(pid: i32, target_pgid: i32, own_pgid: i32) -> UnixStopTarget {
    if target_pgid > 0 && target_pgid != own_pgid {
        UnixStopTarget::ProcessGroup(target_pgid)
    } else {
        UnixStopTarget::SingleProcess(pid)
    }
}

#[cfg(unix)]
mod unix_stop {
    #![allow(unsafe_code)]

    use super::{
        UNIX_STOP_ESCALATION, UnixStopSignal, UnixStopTarget, process_is_alive,
        select_unix_stop_target,
    };
    use crate::Error;
    use std::io;
    use std::time::{Duration, Instant};

    const STAGE_WAIT: Duration = Duration::from_millis(250);
    const POLL_INTERVAL: Duration = Duration::from_millis(25);

    fn libc_signal(signal: UnixStopSignal) -> libc::c_int {
        match signal {
            UnixStopSignal::Interrupt => libc::SIGINT,
            UnixStopSignal::Terminate => libc::SIGTERM,
            UnixStopSignal::Kill => libc::SIGKILL,
        }
    }

    fn send_signal(target: UnixStopTarget, signal: UnixStopSignal) -> Result<(), io::Error> {
        let sig = libc_signal(signal);
        let rc = match target {
            // SAFETY: `pgid` is a positive process-group ID distinct from our own process group.
            UnixStopTarget::ProcessGroup(pgid) => unsafe { libc::killpg(pgid, sig) },
            // SAFETY: `raw_pid` is a positive process ID validated from `u32`.
            UnixStopTarget::SingleProcess(raw_pid) => unsafe { libc::kill(raw_pid, sig) },
        };
        if rc == 0 {
            return Ok(());
        }
        let err = io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(());
        }
        Err(err)
    }

    fn wait_for_exit(pid: u32, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        while process_is_alive(pid) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        true
    }

    pub(super) fn stop_process_group(pid: u32) -> Result<(), Error> {
        let raw_pid = i32::try_from(pid).map_err(|_| io::Error::other("invalid process ID"))?;
        if raw_pid <= 0 {
            return Err(io::Error::other("invalid process ID").into());
        }
        if !process_is_alive(pid) {
            return Err(io::Error::other("process not found").into());
        }
        // SAFETY: `getpgid` and `getpgrp` take a validated PID / no arguments and read kernel process-group IDs.
        let (target_pgid, own_pgid) = unsafe { (libc::getpgid(raw_pid), libc::getpgrp()) };
        let target = select_unix_stop_target(raw_pid, target_pgid, own_pgid);

        for signal in UNIX_STOP_ESCALATION {
            send_signal(target, signal)?;
            if wait_for_exit(pid, STAGE_WAIT) {
                return Ok(());
            }
        }

        if !process_is_alive(pid) {
            Ok(())
        } else {
            Err(io::Error::other("process termination failed").into())
        }
    }
}

/// Whether this process has administrator rights (root, or an elevated Windows process). A check
/// that does not answer counts as no. Blocking.
#[must_use]
pub fn runs_as_administrator() -> bool {
    let (program, args, marker) = if cfg!(windows) {
        // The integrity level of an elevated process, the same in every language.
        ("whoami", ["/groups"], "S-1-16-12288")
    } else {
        ("id", ["-u"], "0")
    };
    executables::background_command(program)
        .args(args)
        .output()
        .is_ok_and(|output| {
            let text = String::from_utf8_lossy(&output.stdout).into_owned();
            if cfg!(windows) {
                text.contains(marker)
            } else {
                text.trim() == marker
            }
        })
}

/// Resolves the user's home directory across Windows, macOS, and Linux.
#[must_use]
pub fn user_home_dir() -> PathBuf {
    noyce_core::env::home_dir()
}

/// Provider-owned document output folders, never credential or configuration roots.
#[must_use]
pub fn agent_document_roots() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for root in discover_agent_roots() {
        match root.agent {
            AgentId::ClaudeCode | AgentId::Codex => {
                if let Some(home) = root.path.parent() {
                    paths.push(home.join("plans"));
                    paths.push(home.join("artifacts"));
                }
            }
            AgentId::Antigravity => paths.push(root.path),
            AgentId::OpenCode | AgentId::GenericCli | AgentId::Acp => {}
        }
    }
    paths.sort();
    paths.dedup();
    paths
}

/// Resolves the current machine's hostname, or returns "local" if unknown.
///
/// `HOSTNAME` is a shell variable that is rarely exported, so a daemon started by the desktop app
/// on macOS or Linux asks the system for the name instead.
#[must_use]
pub fn hostname() -> String {
    env::var("COMPUTERNAME")
        .or_else(|_| env::var("HOSTNAME"))
        .ok()
        .or_else(sysinfo::System::host_name)
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "local".to_owned())
}

/// Returns the Antigravity artifact brain directories
/// (`~/.gemini/{antigravity,antigravity-ide,antigravity-cli}/brain`), respecting `GEMINI_HOME`.
#[must_use]
pub fn antigravity_brain_roots() -> Vec<PathBuf> {
    let home = user_home_dir();
    let gemini_base =
        noyce_core::env::user_dir("GEMINI_HOME").unwrap_or_else(|| home.join(".gemini"));
    vec![
        gemini_base.join("antigravity").join("brain"),
        // Older Antigravity IDE builds kept history in a separate home.
        gemini_base.join("antigravity-ide").join("brain"),
        gemini_base.join("antigravity-cli").join("brain"),
    ]
}

/// Returns the candidate log root directories for supported agents, respecting
/// environment variable overrides (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, and `GEMINI_HOME`, which locates Antigravity data).
#[must_use]
pub fn discover_agent_roots() -> Vec<AgentRoot> {
    let home = user_home_dir();
    let claude_root = noyce_core::env::user_dir("CLAUDE_CONFIG_DIR")
        .unwrap_or_else(|| home.join(".claude"))
        .join("projects");

    let codex_home = noyce_core::env::user_dir("CODEX_HOME").unwrap_or_else(|| home.join(".codex"));
    let codex_root = codex_home.join("sessions");
    let codex_archive_root = codex_home.join("archived_sessions");

    let opencode_root = noyce_core::env::user_dir("OPENCODE_HOME")
        .unwrap_or_else(|| home.join(".local").join("share").join("opencode"));

    let acp_root = noyce_home().join("acp");

    let mut roots = vec![
        AgentRoot {
            agent: AgentId::ClaudeCode,
            exists: claude_root.exists(),
            path: claude_root,
        },
        AgentRoot {
            agent: AgentId::Codex,
            exists: codex_root.exists(),
            path: codex_root,
        },
        AgentRoot {
            agent: AgentId::Codex,
            exists: codex_archive_root.exists(),
            path: codex_archive_root,
        },
        AgentRoot {
            agent: AgentId::OpenCode,
            exists: opencode_root.exists(),
            path: opencode_root,
        },
        // Noyce's own record of chats with agents that speak ACP.
        AgentRoot {
            agent: AgentId::Acp,
            exists: acp_root.exists(),
            path: acp_root,
        },
    ];
    for path in antigravity_brain_roots() {
        roots.push(AgentRoot {
            agent: AgentId::Antigravity,
            exists: path.exists(),
            path,
        });
    }
    // Running WSL distros only (ADR 0060); stopped ones are never touched.
    roots.extend(wsl::discover_wsl_roots());
    wsl::dedupe_roots(roots)
}

/// Resolves user application configuration / roaming directory across operating systems.
#[must_use]
pub fn app_config_dir() -> PathBuf {
    if let Some(appdata) = noyce_core::env::user_dir("APPDATA") {
        return appdata;
    }
    let home = user_home_dir();
    #[cfg(target_os = "macos")]
    {
        home.join("Library").join("Application Support")
    }
    #[cfg(not(target_os = "macos"))]
    {
        home.join(".config")
    }
}

/// Canonicalizes a path by resolving the git repository root and remote origin URL.
/// Handles standard git clones as well as git worktrees (`.git` pointing to `gitdir:`).
#[must_use]
pub fn resolve_git_repo_and_remote(path: &Path) -> (Option<PathBuf>, Option<String>) {
    let mut curr = if path.is_file() {
        path.parent()
    } else {
        Some(path)
    };

    while let Some(dir) = curr {
        let dot_git = dir.join(".git");
        if dot_git.is_dir() {
            let remote = read_git_remote_url(&dot_git.join("config"));
            return (
                Some(dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())),
                remote,
            );
        } else if dot_git.is_file()
            && let Ok(content) = fs::read_to_string(&dot_git)
            && let Some(gitdir_line) = content
                .lines()
                .find(|l| l.trim_start().starts_with("gitdir:"))
        {
            let gitdir_str = gitdir_line.trim_start()["gitdir:".len()..].trim();
            let gitdir = if Path::new(gitdir_str).is_absolute() {
                PathBuf::from(gitdir_str)
            } else {
                dir.join(gitdir_str)
            };
            let commondir_file = gitdir.join("commondir");
            let main_git_dir = if let Ok(common) = fs::read_to_string(&commondir_file) {
                let common_trimmed = common.trim();
                if Path::new(common_trimmed).is_absolute() {
                    PathBuf::from(common_trimmed)
                } else {
                    gitdir.join(common_trimmed)
                }
            } else if gitdir
                .parent()
                .and_then(Path::file_name)
                .is_some_and(|name| name == "worktrees")
            {
                // A linked worktree whose admin folder lost its `commondir` (pruned or half
                // removed): the main git dir is still two levels up, never the admin folder.
                gitdir
                    .parent()
                    .and_then(Path::parent)
                    .map_or_else(|| gitdir.clone(), Path::to_path_buf)
            } else {
                gitdir.clone()
            };
            let canonical_git_dir = main_git_dir.canonicalize().unwrap_or(main_git_dir);
            let remote = read_git_remote_url(&canonical_git_dir.join("config"));
            let main_repo_root = canonical_git_dir
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| dir.to_path_buf());
            // A project root is never inside a `.git` folder; fall back to the worktree itself.
            if main_repo_root
                .components()
                .any(|part| part.as_os_str() == ".git")
            {
                return (
                    Some(dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf())),
                    remote,
                );
            }
            return (Some(main_repo_root), remote);
        }
        curr = dir.parent();
    }
    (None, None)
}

fn read_git_remote_url(config_path: &Path) -> Option<String> {
    let content = fs::read_to_string(config_path).ok()?;
    let mut in_remote_origin = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_remote_origin = trimmed.eq_ignore_ascii_case("[remote \"origin\"]");
        } else if in_remote_origin
            && trimmed.starts_with("url")
            && let Some((_, val)) = trimmed.split_once('=')
        {
            let clean = val.trim();
            if !clean.is_empty() {
                return Some(clean.to_owned());
            }
        }
    }
    None
}

/// Locally detected subscription plan prices and tier labels.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DetectedSubscriptions {
    /// Detected Anthropic monthly plan USD and tier label (e.g. `(100.0, "Claude Max 5x")`).
    pub anthropic: Option<(f64, String)>,
    /// Detected Google monthly plan USD and tier label (e.g. `(20.0, "Google AI Pro")`).
    pub google: Option<(f64, String)>,
}

/// Detects the existing Antigravity installation marker without reading credentials.
/// Claude plans must be configured manually; its credentials file is never read.
#[must_use]
pub fn detect_local_subscriptions() -> DetectedSubscriptions {
    let home = user_home_dir();
    let anthropic = None;

    let gemini_base =
        noyce_core::env::user_dir("GEMINI_HOME").unwrap_or_else(|| home.join(".gemini"));
    let google = if gemini_base
        .join("antigravity")
        .join("installation_id")
        .exists()
    {
        Some((20.0, "Google AI Pro".to_owned()))
    } else {
        None
    };

    DetectedSubscriptions { anthropic, google }
}

/// Reads the fallback active model from `~/.gemini/antigravity/antigravity_state.pbtxt`
/// (`last_selected_agent_model: "..."`) if present (`SPEC §3.5`).
#[must_use]
pub fn read_antigravity_fallback_model() -> Option<String> {
    let gemini_base =
        noyce_core::env::user_dir("GEMINI_HOME").unwrap_or_else(|| user_home_dir().join(".gemini"));
    let pbtxt = gemini_base
        .join("antigravity")
        .join("antigravity_state.pbtxt");
    let content = fs::read_to_string(pbtxt).ok()?;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("last_selected_agent_model:") {
            let unquoted = rest.trim().trim_matches('"').trim();
            if !unquoted.is_empty() && !unquoted.contains("MODEL_PLACEHOLDER") {
                return Some(unquoted.to_owned());
            }
        }
    }
    None
}

/// Opens a file with shared read/write/delete permissions on Windows so Noyce
/// never blocks an active agent from appending or rotating its log (`SPEC §3.12`).
///
/// # Errors
/// Returns [`Error::Io`] if the file cannot be opened.
pub fn open_shared_read(path: &Path) -> Result<File, Error> {
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        // FILE_SHARE_READ (1) | FILE_SHARE_WRITE (2) | FILE_SHARE_DELETE (4) = 7
        opts.share_mode(0x0000_0007);
    }
    Ok(opts.open(path)?)
}

/// Result of reading a byte range from a log file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReadChunk {
    /// Bytes read starting at `start_offset`.
    pub bytes: Vec<u8>,
    /// Current total file size on disk when opened.
    pub file_size: u64,
    /// Effective offset from which reading started (`0` if file was truncated).
    pub effective_start_offset: u64,
}

/// Opens `path` using [`open_shared_read`], detects truncation (`file_size < offset`),
/// reads from `effective_start_offset` to EOF, and closes the handle immediately.
///
/// # Errors
/// Returns [`Error::Io`] if opening, seeking, or reading fails.
pub fn read_from_offset(path: &Path, offset: u64) -> Result<FileReadChunk, Error> {
    let mut file = open_shared_read(path)?;
    let meta = file.metadata()?;
    let file_size = meta.len();
    let effective_start_offset = if file_size < offset { 0 } else { offset };

    file.seek(SeekFrom::Start(effective_start_offset))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;

    Ok(FileReadChunk {
        bytes,
        file_size,
        effective_start_offset,
    })
}

/// Like [`read_from_offset`], but reads at most `limit` bytes, so one call never holds more than
/// `limit` bytes of a large log in memory. `file_size` is still the whole file's size, so the
/// caller can tell whether more remains after `effective_start_offset + bytes.len()`.
///
/// # Errors
/// Returns [`Error::Io`] if opening, seeking, or reading fails.
pub fn read_from_offset_limited(
    path: &Path,
    offset: u64,
    limit: u64,
) -> Result<FileReadChunk, Error> {
    let mut file = open_shared_read(path)?;
    let file_size = file.metadata()?.len();
    let effective_start_offset = if file_size < offset { 0 } else { offset };
    file.seek(SeekFrom::Start(effective_start_offset))?;
    let expected = file_size.saturating_sub(effective_start_offset).min(limit);
    let mut bytes = Vec::with_capacity(usize::try_from(expected).unwrap_or(0));
    file.take(limit).read_to_end(&mut bytes)?;
    Ok(FileReadChunk {
        bytes,
        file_size,
        effective_start_offset,
    })
}

/// Attaches to the parent console on Windows if invoked from a command prompt,
/// allowing CLI output while still running as a windowless GUI subsystem binary.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn attach_parent_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(dwProcessId: u32) -> i32;
    }
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    // SAFETY: AttachConsole attaches the current process to its parent console session.
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// No-op on non-Windows platforms.
#[cfg(not(target_os = "windows"))]
pub fn attach_parent_console() {}

/// Stops the terminal showing what is typed, for a password, until the returned guard is
/// dropped. Does nothing when standard input is not a terminal or console (a pipe, or Git Bash's
/// mintty on Windows). The Enter key is not echoed either, so callers print the line break.
#[must_use = "echo comes back when the guard is dropped"]
pub fn hide_input() -> EchoOff {
    EchoOff::new()
}

pub use echo::EchoOff;

impl EchoOff {
    /// Whether echo is really off. False when standard input is not a terminal or console, such
    /// as a pipe or Git Bash's mintty on Windows, where typed text still shows.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.0.is_some()
    }
}

#[cfg(test)]
mod echo_tests {
    #[test]
    fn hiding_input_reports_inactive_when_stdin_is_not_a_terminal() {
        // Run in a child with stdin from nothing, so the test never touches a real terminal.
        if std::env::var_os("NOYCE_ECHO_TEST").is_none() {
            let output = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "echo_tests::hiding_input_reports_inactive_when_stdin_is_not_a_terminal",
                    "--exact",
                ])
                .env("NOYCE_ECHO_TEST", "1")
                .stdin(std::process::Stdio::null())
                .output()
                .expect("child");
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(output.status.success(), "{stdout}");
            assert!(stdout.contains("1 passed"), "the child must run: {stdout}");
            return;
        }
        assert!(!super::hide_input().is_active());
    }
}

#[cfg(unix)]
#[allow(unsafe_code)]
mod echo {
    /// Restores terminal echo when dropped. See [`super::hide_input`].
    pub struct EchoOff(pub(crate) Option<libc::termios>);

    impl EchoOff {
        pub(crate) fn new() -> Self {
            // SAFETY: termios is plain data; tcgetattr fills it for fd 0 or fails without writing.
            let mut term: libc::termios = unsafe { std::mem::zeroed() };
            // SAFETY: fd 0 is this process's stdin; `term` is a valid, writable termios.
            if unsafe { libc::tcgetattr(0, &raw mut term) } != 0 {
                return Self(None);
            }
            let saved = term;
            term.c_lflag &= !libc::ECHO;
            // SAFETY: applies a copy of the settings just read, with echo cleared.
            let applied = unsafe { libc::tcsetattr(0, libc::TCSANOW, &raw const term) } == 0;
            Self(applied.then_some(saved))
        }
    }

    impl Drop for EchoOff {
        fn drop(&mut self) {
            if let Some(saved) = self.0 {
                // SAFETY: restores the settings read from fd 0 in `new`.
                unsafe {
                    let _ = libc::tcsetattr(0, libc::TCSANOW, &raw const saved);
                }
            }
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod echo {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> isize;
        fn GetConsoleMode(handle: isize, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: isize, mode: u32) -> i32;
    }
    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const ENABLE_ECHO_INPUT: u32 = 0x4;

    /// Restores console echo when dropped. See [`super::hide_input`].
    pub struct EchoOff(pub(crate) Option<(isize, u32)>);

    impl EchoOff {
        pub(crate) fn new() -> Self {
            // SAFETY: GetStdHandle only reads this process's standard handle table.
            let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
            let mut mode = 0u32;
            // SAFETY: `mode` is a valid u32 to write; a non-console handle makes the call fail.
            if unsafe { GetConsoleMode(handle, &raw mut mode) } == 0 {
                return Self(None);
            }
            // SAFETY: sets the mode just read on the same console handle, with echo cleared.
            let applied = unsafe { SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) } != 0;
            Self(applied.then_some((handle, mode)))
        }
    }

    impl Drop for EchoOff {
        fn drop(&mut self) {
            if let Some((handle, mode)) = self.0 {
                // SAFETY: restores the mode read from this console handle in `new`.
                unsafe {
                    let _ = SetConsoleMode(handle, mode);
                }
            }
        }
    }
}

/// Stops programs Noyce starts from inheriting any handle Noyce itself inherited, on Windows.
///
/// Windows hands every inheritable handle to a child, not only the ones set as its standard
/// streams, and Rust always starts children with inheritance on. Whatever the program that
/// started Noyce left inheritable (its pipes, its console) would pass on to long-lived
/// grandchildren such as the adb server, which then keep it open after Noyce exits, and whoever
/// reads that pipe waits forever. So at start every handle in this process is made
/// non-inheritable; handles Noyce opens later are non-inheritable already. Children that should
/// share the streams still get them: `Stdio::inherit` passes a fresh inheritable duplicate.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn keep_handles_private() {
    /// `PROCESS_HANDLE_TABLE_ENTRY_INFO`; only `handle` is read, the rest fixes the layout.
    #[repr(C)]
    #[allow(dead_code)]
    struct HandleEntry {
        handle: isize,
        handle_count: usize,
        pointer_count: usize,
        granted_access: u32,
        object_type_index: u32,
        attributes: u32,
        reserved: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> isize;
        fn GetCurrentProcess() -> isize;
        fn SetHandleInformation(handle: isize, mask: u32, flags: u32) -> i32;
    }
    #[link(name = "ntdll")]
    unsafe extern "system" {
        fn NtQueryInformationProcess(
            process: isize,
            class: u32,
            info: *mut u8,
            length: u32,
            returned: *mut u32,
        ) -> i32;
    }
    const HANDLE_FLAG_INHERIT: u32 = 0x1;
    const PROCESS_HANDLE_INFORMATION: u32 = 51;
    const HEADER: usize = 2 * std::mem::size_of::<usize>();
    let clear = |handle: isize| {
        if handle != 0 && handle != -1 {
            // SAFETY: clears one flag on a handle value of this process; an invalid value fails harmlessly.
            unsafe {
                let _ = SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
            }
        }
    };
    // STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE, also when the snapshot below fails.
    for id in [-10i32 as u32, -11i32 as u32, -12i32 as u32] {
        // SAFETY: GetStdHandle only reads this process's standard handle table.
        clear(unsafe { GetStdHandle(id) });
    }
    // usize words keep the buffer aligned for the entries.
    let mut buffer = vec![0usize; 4096];
    for _ in 0..4 {
        let bytes = buffer.len() * std::mem::size_of::<usize>();
        let mut needed = 0u32;
        // SAFETY: the buffer is writable for `bytes` bytes and outlives the call; the pseudo
        // handle from GetCurrentProcess needs no closing.
        let status = unsafe {
            NtQueryInformationProcess(
                GetCurrentProcess(),
                PROCESS_HANDLE_INFORMATION,
                buffer.as_mut_ptr().cast(),
                u32::try_from(bytes).unwrap_or(u32::MAX),
                &mut needed,
            )
        };
        if status >= 0 {
            let fits = (bytes - HEADER) / std::mem::size_of::<HandleEntry>();
            let count = buffer[0].min(fits);
            // SAFETY: the snapshot starts with two pointer-sized words followed by `count`
            // entries the call wrote into the buffer, within its length (`fits`).
            let entries = unsafe {
                std::slice::from_raw_parts(
                    buffer
                        .as_ptr()
                        .cast::<u8>()
                        .add(HEADER)
                        .cast::<HandleEntry>(),
                    count,
                )
            };
            for entry in entries {
                clear(entry.handle);
            }
            return;
        }
        // STATUS_INFO_LENGTH_MISMATCH: grow to the reported size and ask again.
        let words = (needed as usize).div_ceil(std::mem::size_of::<usize>()) + 256;
        if words <= buffer.len() {
            return;
        }
        buffer = vec![0usize; words];
    }
}

/// No-op on non-Windows platforms, where Rust opens files and sockets close-on-exec.
#[cfg(not(target_os = "windows"))]
pub fn keep_handles_private() {}

/// Points this process's standard error, and what programs it starts later inherit, at the null
/// device. A session host's stderr is its startup log, which the daemon reads and deletes once
/// the host is up; anything written after that would only fill a file nobody can open.
#[allow(unsafe_code)]
pub fn silence_stderr() {
    #[cfg(unix)]
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("/dev/null") {
        use std::os::fd::AsRawFd as _;
        // SAFETY: both descriptors are open; dup2 atomically replaces descriptor 2, and `null`
        // is closed when dropped, leaving descriptor 2 pointing at /dev/null.
        unsafe {
            libc::dup2(null.as_raw_fd(), libc::STDERR_FILENO);
        }
    }
    #[cfg(windows)]
    if let Ok(null) = std::fs::OpenOptions::new().write(true).open("NUL") {
        use std::os::windows::io::IntoRawHandle as _;
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetStdHandle(std_handle: u32) -> isize;
            fn SetStdHandle(std_handle: u32, handle: isize) -> i32;
            fn CloseHandle(handle: isize) -> i32;
        }
        const STD_ERROR_HANDLE: u32 = 0xFFFF_FFF4; // (DWORD)-12
        const INVALID_HANDLE_VALUE: isize = -1;
        // SAFETY: GetStdHandle only reads this process's standard error handle. The null device
        // handle is open and owned from here on (never closed, as standard handles are not); Rust
        // looks the standard error handle up on every write. Once the swap succeeded nothing in
        // this process uses the old handle (the startup log), so it is closed: otherwise the log
        // stays open, and on a volume without POSIX deletes cannot be removed, for the host's life.
        unsafe {
            let old = GetStdHandle(STD_ERROR_HANDLE);
            if SetStdHandle(STD_ERROR_HANDLE, null.into_raw_handle() as isize) != 0
                && old != 0
                && old != INVALID_HANDLE_VALUE
            {
                CloseHandle(old);
            }
        }
    }
}

#[cfg(target_os = "windows")]
fn windows_focus_prelude() -> &'static str {
    r#"$ErrorActionPreference='Stop'; Add-Type 'using System; using System.Runtime.InteropServices; public class NoyceFocus { [DllImport("user32.dll")] public static extern bool IsIconic(IntPtr h); [DllImport("user32.dll")] public static extern bool ShowWindowAsync(IntPtr h,int command); [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h); [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow(); }'; $shell=New-Object -ComObject WScript.Shell; $focus={ param([int]$targetId) $window=Get-Process -Id $targetId -ErrorAction SilentlyContinue; if(!$window -or $window.MainWindowHandle -eq 0){return $false}; if([NoyceFocus]::IsIconic($window.MainWindowHandle)){[NoyceFocus]::ShowWindowAsync($window.MainWindowHandle,9)|Out-Null}; $null=$shell.AppActivate($targetId); [NoyceFocus]::SetForegroundWindow($window.MainWindowHandle)|Out-Null; return ([NoyceFocus]::GetForegroundWindow() -eq $window.MainWindowHandle) }; "#
}

/// Dispatches a window focus request for a process ID across OS platforms (`SPEC §3.13`).
///
/// Returns `true` if a focus attempt was dispatched, or `false` if unsupported.
#[must_use]
pub fn bring_to_front(pid: u32) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        let prelude = windows_focus_prelude();
        let script = format!(
            "{prelude} $target={pid}; for($i=0;$i -lt 8 -and $target -gt 0;$i++) {{ if((& $focus ([int]$target))) {{ exit 0 }}; $process=Get-CimInstance Win32_Process -Filter \"ProcessId=$target\" -ErrorAction SilentlyContinue; if(!$process) {{ break }}; $target=$process.ParentProcessId }}; exit 1"
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"System Events\" to set frontmost of (every process whose unix id is {pid}) to true"
        );
        std::process::Command::new("osascript")
            .args(["-e", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(windows) = std::process::Command::new("wmctrl").args(["-lp"]).output() else {
            return false;
        };
        if !windows.status.success() {
            return false;
        }
        let pid_text = pid.to_string();
        let window = String::from_utf8_lossy(&windows.stdout)
            .lines()
            .find_map(|line| {
                let mut fields = line.split_whitespace();
                let id = fields.next()?;
                fields.next()?;
                (fields.next()? == pid_text).then(|| id.to_owned())
            });
        window.is_some_and(|id| {
            std::process::Command::new("wmctrl")
                .args(["-ia", &id])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = pid;
        false
    }
}

/// Activates a known desktop agent application without launching a new session.
/// Returns false for unsupported surfaces or unavailable windows.
#[must_use]
pub fn focus_agent_application(agent: &str, surface: &str) -> bool {
    let Some(app) = desktop_agent_name(agent, surface) else {
        return false;
    };
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        let prelude = windows_focus_prelude();
        let script = format!(
            "{prelude} foreach($process in (Get-Process -Name '{app}' -ErrorAction SilentlyContinue | Where-Object {{ $_.MainWindowHandle -ne 0 }})) {{ if((& $focus $process.Id)) {{ exit 0 }} }}; exit 1"
        );
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .creation_flags(0x0800_0000)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("osascript")
            .args(["-e", &format!("if application \"{app}\" is running then\ntell application \"{app}\" to activate\nelse\nerror \"Agent app is not running\"\nend if")])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("wmctrl")
            .args(["-xa", app])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = app;
        false
    }
}

fn desktop_agent_name(agent: &str, surface: &str) -> Option<&'static str> {
    match (agent, surface) {
        ("codex", "desktop_app") => Some(if cfg!(target_os = "windows") {
            "ChatGPT"
        } else {
            "Codex"
        }),
        ("claude-code" | "claude", "desktop_app") => Some("Claude"),
        // The IDE (1.x) and the 2.0 app are separate programs with separate process names.
        ("antigravity", "ide") => Some("Antigravity IDE"),
        ("antigravity", "desktop_app") => Some("Antigravity"),
        _ => None,
    }
}

#[cfg(test)]
mod focus_target_tests {
    #[test]
    fn desktop_targets_do_not_match_cli_or_untrusted_names() {
        assert_eq!(
            super::desktop_agent_name("codex", "desktop_app"),
            Some(if cfg!(target_os = "windows") {
                "ChatGPT"
            } else {
                "Codex"
            })
        );
        assert_eq!(super::desktop_agent_name("codex", "cli"), None);
        assert_eq!(
            super::desktop_agent_name("antigravity", "ide"),
            Some("Antigravity IDE")
        );
        assert_eq!(
            super::desktop_agent_name("antigravity", "desktop_app"),
            Some("Antigravity")
        );
        assert_eq!(super::desktop_agent_name("antigravity", "cli"), None);
        assert_eq!(
            super::desktop_agent_name("unknown;command", "desktop_app"),
            None
        );
    }
}

/// Maps an agent identifier to the `noyce launch` argument, or `None` when it cannot be launched
/// in a terminal. Claude Code, Codex and Antigravity (`agy`) are all relay-launchable targets.
#[must_use]
pub fn relay_launch_agent(agent: &str) -> Option<&'static str> {
    match agent {
        "claude" | "claude-code" => Some("claude"),
        "codex" => Some("codex"),
        "antigravity" | "agy" => Some("agy"),
        _ => None,
    }
}

/// Starts a CLI agent through the independent PTY owner without shell interpolation (`SPEC §3.14.1`).
/// Returns false for identifiers [`relay_launch_agent`] does not recognise.
#[must_use]
pub fn spawn_agent_in_terminal(agent: &str, cwd: &str) -> bool {
    let Some(clean_agent) = relay_launch_agent(agent) else {
        return false;
    };
    let Ok(exe) = executables::own_program() else {
        return false;
    };
    let mut command = std::process::Command::new(exe);
    command
        .args(["launch", clean_agent, "--repo", cwd])
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command.status().is_ok_and(|status| status.success())
}

/// Program and arguments of the operating system's own notification helper, used only when no
/// Noyce desktop app is running to show the notification itself (`SPEC §3.10`). `None` where the
/// system has no such helper (Windows), so nothing is shown there without the desktop app.
///
/// Title and body travel as separate arguments and are never put into a script: AppleScript reads
/// them from `argv`, and `--` ends the options so text starting with `-` is not read as one.
#[must_use]
pub fn notification_helper(
    os: &str,
    title: &str,
    body: &str,
) -> Option<(&'static str, Vec<String>)> {
    let text = [title.to_owned(), body.to_owned()];
    match os {
        "macos" => Some((
            "osascript",
            [
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "--",
            ]
            .into_iter()
            .map(str::to_owned)
            .chain(text)
            .collect(),
        )),
        "linux" => Some((
            "notify-send",
            std::iter::once("--".to_owned()).chain(text).collect(),
        )),
        _ => None,
    }
}

/// Whether this system has a notification helper for [`send_desktop_notification`].
#[must_use]
pub fn has_notification_helper() -> bool {
    notification_helper(std::env::consts::OS, "", "").is_some()
}

/// Longest wait for a notification helper before it is stopped.
const NOTIFICATION_HELPER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Shows a notification through the operating system's helper (macOS `osascript`, Linux
/// `notify-send`) for when no Noyce desktop app is running. The helper gets no input or output and
/// is waited for, so it neither writes into Noyce's log nor stays behind as a zombie. Blocks for
/// up to 10 seconds: call it off the async runtime. Returns false where there is no helper or it
/// failed.
#[must_use]
pub fn send_desktop_notification(title: &str, body: &str) -> bool {
    let Some((program, args)) = notification_helper(std::env::consts::OS, title, body) else {
        return false;
    };
    let mut command = executables::background_command(program);
    command.args(args);
    run_quietly(&mut command, NOTIFICATION_HELPER_TIMEOUT).is_ok_and(|status| status.success())
}

/// Runs a short helper with no input or output and waits for it, stopping it after `timeout`.
/// A helper that is waited for leaves no zombie process on macOS and Linux.
///
/// # Errors
/// Returns an error when the helper cannot start or does not finish in time.
pub fn run_quietly(
    command: &mut std::process::Command,
    timeout: std::time::Duration,
) -> io::Result<std::process::ExitStatus> {
    let mut child = command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "helper did not finish in time",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Waits for a started program on a background thread so it leaves no zombie process on macOS
/// and Linux once it exits. For programs Noyce starts and does not otherwise wait for, such as an
/// editor or a session host. The program keeps running after Noyce exits.
pub fn reap_in_background(mut child: std::process::Child) {
    let spawned = std::thread::Builder::new()
        .name("noyce-reap".into())
        .spawn(move || {
            let _ = child.wait();
        });
    if spawned.is_err() {
        tracing::debug!("could not start a thread to wait for a finished program");
    }
}

#[cfg(test)]
mod tests {
    /// A daemon the desktop app starts rarely has `HOSTNAME` exported: it still reports the
    /// computer's name (phones list it by that name), not "local".
    #[test]
    fn hostname_asks_the_system_when_the_shell_variable_is_not_exported() {
        if std::env::var_os("COMPUTERNAME").is_none()
            && std::env::var_os("HOSTNAME").is_none()
            && let Some(name) = sysinfo::System::host_name().filter(|n| !n.trim().is_empty())
        {
            assert_eq!(super::hostname(), name.trim());
        }
    }

    /// After a session host is up its startup log is deleted, so what it (or a program it starts)
    /// writes to stderr afterwards must go nowhere instead of filling that hidden file.
    #[test]
    fn stderr_goes_nowhere_once_silenced() {
        const CHILD: &str = "NOYCE_SILENCE_STDERR_TEST";
        if std::env::var_os(CHILD).is_some() {
            eprintln!("before");
            super::silence_stderr();
            eprintln!("after");
            let mut shell = if cfg!(windows) {
                let mut c = std::process::Command::new("cmd");
                c.args(["/c", "echo child-after 1>&2"]);
                c
            } else {
                let mut c = std::process::Command::new("sh");
                c.args(["-c", "echo child-after >&2"]);
                c
            };
            let _ = shell.status();
            return;
        }
        let dir = tempfile::tempdir().expect("dir");
        let log = dir.path().join("start.log");
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "tests::stderr_goes_nowhere_once_silenced",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&log).expect("log"))
            .status()
            .expect("child");
        assert!(status.success());
        let text = std::fs::read_to_string(&log).expect("read");
        assert!(text.contains("before"), "{text}");
        assert!(!text.contains("after"), "{text}");
    }

    /// Once silenced, a Windows host no longer holds its startup log open: the log can be opened
    /// without sharing, which fails while any handle to it is open.
    #[cfg(windows)]
    #[test]
    fn silencing_stderr_lets_go_of_the_startup_log() {
        use std::os::windows::fs::OpenOptionsExt as _;
        const CHILD: &str = "NOYCE_SILENCE_CLOSE_TEST";
        if let Some(log) = std::env::var_os(CHILD) {
            super::silence_stderr();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            let opened = loop {
                let opened = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(0)
                    .open(&log);
                if opened.is_ok() || std::time::Instant::now() > deadline {
                    break opened;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            };
            assert!(opened.is_ok(), "the startup log is still open: {opened:?}");
            return;
        }
        let dir = tempfile::tempdir().expect("dir");
        let log = dir.path().join("start.log");
        // The command (and this process's copy of the log handle) is dropped once started.
        let mut child = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "tests::silencing_stderr_lets_go_of_the_startup_log",
                "--nocapture",
            ])
            .env(CHILD, &log)
            .stdout(std::process::Stdio::null())
            .stderr(std::fs::File::create(&log).expect("log"))
            .spawn()
            .expect("child");
        assert!(child.wait().expect("wait").success());
    }

    #[test]
    fn relay_launches_all_three_supported_agents_and_rejects_others() {
        assert_eq!(super::relay_launch_agent("claude"), Some("claude"));
        assert_eq!(super::relay_launch_agent("claude-code"), Some("claude"));
        assert_eq!(super::relay_launch_agent("codex"), Some("codex"));
        assert_eq!(super::relay_launch_agent("antigravity"), Some("agy"));
        assert_eq!(super::relay_launch_agent("agy"), Some("agy"));
        assert_eq!(super::relay_launch_agent("gemini"), None);
    }

    #[test]
    fn antigravity_cli_and_ide_roots_respect_gemini_home() {
        const CHILD: &str = "NOYCE_TEST_AGY_ROOTS";
        if let Some(root) = std::env::var_os(CHILD) {
            let root = std::path::PathBuf::from(root);
            let roots = super::discover_agent_roots();
            for product in ["antigravity", "antigravity-cli"] {
                assert!(
                    roots
                        .iter()
                        .any(|entry| entry.agent == noyce_core::AgentId::Antigravity
                            && entry.path == root.join(product).join("brain"))
                );
            }
            return;
        }
        let root = tempfile::tempdir().expect("root");
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "tests::antigravity_cli_and_ide_roots_respect_gemini_home",
            ])
            .env(CHILD, root.path())
            .env("GEMINI_HOME", root.path())
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("APPDATA", root.path())
            .env("LOCALAPPDATA", root.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }
    #[test]
    fn notification_text_is_passed_as_arguments_never_as_script() {
        let title = "-t \"quoted\\";
        let body = "\\\" & (do shell script \"touch /tmp/x\") -- $(id) `id`";
        let (program, args) = super::notification_helper("macos", title, body).expect("macOS");
        assert_eq!(program, "osascript");
        assert_eq!(
            args[..7],
            [
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
                "--"
            ]
        );
        assert_eq!(args[7..], [title, body]);
        let (program, args) = super::notification_helper("linux", title, body).expect("Linux");
        assert_eq!(program, "notify-send");
        assert_eq!(args, ["--", title, body]);
        assert!(super::notification_helper("windows", title, body).is_none());
    }

    /// The Linux helper gets the text verbatim, writes nothing into Noyce's output and is reaped.
    #[cfg(target_os = "linux")]
    #[test]
    fn linux_notification_helper_is_quiet_and_reaped() {
        use std::os::unix::fs::PermissionsExt as _;
        const CHILD: &str = "NOYCE_TEST_NOTIFY_CHILD";
        const BODY: &str = "-rf $(touch pwned) \\\" `id`";
        if std::env::var_os(CHILD).is_some() {
            assert!(super::send_desktop_notification("Noyce", BODY));
            std::thread::sleep(std::time::Duration::from_millis(300));
            let children: String = std::fs::read_dir("/proc/self/task")
                .expect("tasks")
                .flatten()
                .filter_map(|task| std::fs::read_to_string(task.path().join("children")).ok())
                .collect();
            assert!(children.trim().is_empty(), "children left: {children}");
            return;
        }
        let dir = tempfile::tempdir().expect("dir");
        let argv = dir.path().join("argv");
        let helper = dir.path().join("notify-send");
        std::fs::write(
            &helper,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho HELPER-STDOUT\necho HELPER-STDERR >&2\n",
                argv.display()
            ),
        )
        .expect("helper");
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let path = format!(
            "{}:{}",
            dir.path().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "tests::linux_notification_helper_is_quiet_and_reaped",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env("PATH", path)
            .output()
            .expect("isolated test");
        let printed = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.status.success(), "{printed}");
        assert!(!printed.contains("HELPER-STD"), "{printed}");
        assert_eq!(
            std::fs::read_to_string(&argv).expect("argv"),
            format!("--\nNoyce\n{BODY}\n")
        );
    }

    /// A handle the process was given as inheritable (as from the program that started Noyce)
    /// no longer passes on to children.
    #[cfg(target_os = "windows")]
    #[test]
    #[allow(unsafe_code)]
    fn inherited_handles_stop_being_inheritable() {
        #[repr(C)]
        #[allow(dead_code)]
        struct SecurityAttributes {
            length: u32,
            descriptor: *mut u8,
            inherit: i32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateEventW(
                attributes: *const SecurityAttributes,
                manual: i32,
                initial: i32,
                name: *const u16,
            ) -> isize;
            fn GetHandleInformation(handle: isize, flags: *mut u32) -> i32;
            fn CloseHandle(handle: isize) -> i32;
        }
        let attributes = SecurityAttributes {
            length: u32::try_from(std::mem::size_of::<SecurityAttributes>()).expect("size"),
            descriptor: std::ptr::null_mut(),
            inherit: 1,
        };
        // SAFETY: valid attributes and a null name; the handle is closed below.
        let event = unsafe { CreateEventW(&attributes, 1, 0, std::ptr::null()) };
        assert_ne!(event, 0);
        let flags = || {
            let mut flags = 0u32;
            // SAFETY: `event` is open and `flags` is writable.
            assert_ne!(unsafe { GetHandleInformation(event, &mut flags) }, 0);
            flags
        };
        assert_eq!(flags() & 1, 1);
        super::keep_handles_private();
        assert_eq!(flags() & 1, 0);
        // SAFETY: closes the handle created above once.
        unsafe { CloseHandle(event) };
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_start_time_matches_sysinfo_without_a_snapshot() {
        let pid = sysinfo::Pid::from_u32(std::process::id());
        let mut system = sysinfo::System::new();
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
        let expected = system.process(pid).map(sysinfo::Process::start_time);
        assert_eq!(
            super::windows_process_start_time(std::process::id()),
            Some(expected)
        );
        assert_eq!(super::windows_process_start_time(0xFFFF_FFF0), Some(None));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_start_time_matches_sysinfo_without_listing_every_process() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .expect("sleep");
        let pid = child.id();
        let mut system = sysinfo::System::new();
        let id = sysinfo::Pid::from_u32(pid);
        system.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[id]), true);
        let expected = system.process(id).map(sysinfo::Process::start_time);
        let direct = super::linux_process_start_time(pid).expect("/proc answers");
        // The kernel works the boot time out again from the clock, so it may move by a second.
        assert!(
            direct.expect("alive").abs_diff(expected.expect("listed")) <= 2,
            "{direct:?} {expected:?}"
        );
        child.kill().expect("kill");
        let stat = format!("/proc/{pid}/stat");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !std::fs::read_to_string(&stat).is_ok_and(|text| text.contains(") Z "))
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            super::linux_process_start_time(pid),
            Some(None),
            "ended, not yet reaped"
        );
        child.wait().expect("reap");
        assert_eq!(super::linux_process_start_time(pid), Some(None), "gone");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_process_name_with_brackets_and_spaces_does_not_shift_the_fields() {
        let rest = "1 1 1 0 -1 4194304 1 0 0 0 5 6 0 0 20 0 3 0 4242 100 7";
        let stat = |name: &str, state: &str| format!("77 ({name}) {state} {rest}\n").into_bytes();
        assert_eq!(
            super::linux_stat_state(&stat("a) Z 1 (b", "S")),
            Some((false, 4242))
        );
        assert_eq!(
            super::linux_stat_state(&stat("sh", "Z")),
            Some((true, 4242))
        );
        assert_eq!(super::linux_stat_state(b"77 (sh) S 1"), None);
        assert_eq!(super::linux_stat_state(b""), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_reaped_child_leaves_no_zombie() {
        let child = std::process::Command::new("true").spawn().expect("true");
        let pid = child.id();
        super::reap_in_background(child);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let stat = format!("/proc/{pid}/stat");
        while std::path::Path::new(&stat).exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(
            !std::path::Path::new(&stat).exists(),
            "pid {pid} still listed"
        );
    }

    #[test]
    fn process_liveness_reports_current_process() {
        assert!(super::process_is_alive(std::process::id()));
        assert!(!super::process_is_alive(0));
    }

    #[test]
    fn stopping_invalid_process_is_rejected() {
        assert!(super::stop_owned_process(0).is_err());
    }

    #[test]
    fn unix_stop_plan_escalates_and_guards_own_process_group() {
        assert_eq!(
            super::UNIX_STOP_ESCALATION,
            [
                super::UnixStopSignal::Interrupt,
                super::UnixStopSignal::Terminate,
                super::UnixStopSignal::Kill,
            ]
        );
        assert_eq!(
            super::select_unix_stop_target(42, 42, 10),
            super::UnixStopTarget::ProcessGroup(42)
        );
        assert_eq!(
            super::select_unix_stop_target(42, 10, 10),
            super::UnixStopTarget::SingleProcess(42)
        );
        assert_eq!(
            super::select_unix_stop_target(42, -1, 10),
            super::UnixStopTarget::SingleProcess(42)
        );
    }

    #[cfg(unix)]
    #[test]
    fn unix_stop_escalates_past_ignored_sigint() {
        use std::os::unix::process::CommandExt as _;
        let mut child = std::process::Command::new("sh")
            .args(["-c", "trap '' INT; sleep 30"])
            .process_group(0)
            .spawn()
            .expect("spawn sh");
        let pid = child.id();
        assert!(super::process_is_alive(pid));
        super::stop_owned_process(pid).expect("stop owned process group");
        let _ = child.wait();
        assert!(!super::process_is_alive(pid));
    }

    #[cfg(windows)]
    #[test]
    fn windows_stop_succeeds_for_already_exited_process() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "exit 0"])
            .spawn()
            .expect("spawn cmd");
        let pid = child.id();
        let _ = child.wait().expect("wait exited");
        // Close our handle; Windows can list an exited process briefly while handles remain.
        drop(child);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while super::process_is_alive(pid) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(!super::process_is_alive(pid));
        super::stop_owned_process(pid).expect("stopping already-exited process should succeed");
    }
    #[test]
    fn handoff_files_include_modified_and_untracked_paths() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            std::process::Command::new("git")
                .args(args)
                .current_dir(repo.path())
                .output()
                .expect("git")
        };
        assert!(git(&["init", "-q"]).status.success());
        std::fs::write(repo.path().join("tracked file.txt"), "old").expect("write");
        assert!(git(&["add", "."]).status.success());
        assert!(
            git(&[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "initial"
            ])
            .status
            .success()
        );
        std::fs::write(repo.path().join("tracked file.txt"), "new").expect("write");
        std::fs::write(repo.path().join("new file.txt"), "new").expect("write");
        let files = super::handoff_files(repo.path()).expect("files");
        assert_eq!(files, ["new file.txt", "tracked file.txt"]);
    }

    #[test]
    fn handoff_files_support_repository_without_commits() {
        let repo = tempfile::tempdir().expect("repo");
        assert!(
            std::process::Command::new("git")
                .args(["init", "-q"])
                .current_dir(repo.path())
                .status()
                .expect("git")
                .success()
        );
        std::fs::write(repo.path().join("staged.txt"), "x").expect("write");
        assert!(
            std::process::Command::new("git")
                .args(["add", "staged.txt"])
                .current_dir(repo.path())
                .status()
                .expect("git")
                .success()
        );
        assert_eq!(
            super::handoff_files(repo.path()).expect("files"),
            ["staged.txt"]
        );
    }
    use super::{open_shared_read, read_from_offset, read_from_offset_limited};
    use std::io::Write as _;
    use tempfile::NamedTempFile;

    #[test]
    fn shared_read_from_offset_handles_append_and_truncation() {
        let mut tmp = NamedTempFile::new().expect("create temp file");
        tmp.write_all(b"line1\n").expect("write line1");
        tmp.flush().expect("flush");

        let chunk1 = read_from_offset(tmp.path(), 0).expect("read chunk 1");
        assert_eq!(chunk1.bytes, b"line1\n");
        assert_eq!(chunk1.file_size, 6);
        assert_eq!(chunk1.effective_start_offset, 0);

        // Append while another shared handle is open
        let _held_read = open_shared_read(tmp.path()).expect("open concurrent shared read");
        tmp.write_all(b"line2\n")
            .expect("append line2 while shared handle open");
        tmp.flush().expect("flush");

        let chunk2 = read_from_offset(tmp.path(), chunk1.file_size).expect("read chunk 2");
        assert_eq!(chunk2.bytes, b"line2\n");
        assert_eq!(chunk2.effective_start_offset, 6);

        // Simulate truncation (offset > file_size resets to 0)
        let chunk3 = read_from_offset(tmp.path(), 9999).expect("read after simulated truncation");
        assert_eq!(chunk3.effective_start_offset, 0);
        assert_eq!(chunk3.bytes, b"line1\nline2\n");
    }

    #[test]
    fn a_limited_read_stops_at_the_limit_and_reports_the_whole_size() {
        let mut tmp = NamedTempFile::new().expect("create temp file");
        tmp.write_all(b"line1\nline2\nline3\n").expect("write");
        tmp.flush().expect("flush");
        let first = read_from_offset_limited(tmp.path(), 0, 8).expect("first");
        assert_eq!(first.bytes, b"line1\nli");
        assert_eq!(first.file_size, 18);
        let rest = read_from_offset_limited(tmp.path(), 6, 100).expect("rest");
        assert_eq!(rest.bytes, b"line2\nline3\n");
        assert_eq!(rest.effective_start_offset, 6);
        let truncated = read_from_offset_limited(tmp.path(), 999, 4).expect("truncated");
        assert_eq!(truncated.effective_start_offset, 0);
        assert_eq!(truncated.bytes, b"line");
    }

    #[test]
    fn a_worktree_without_commondir_still_resolves_to_its_main_repo() {
        use super::resolve_git_repo_and_remote;
        use std::fs;
        let dir = tempfile::tempdir().expect("temp dir");
        let repo = dir.path().join("repo");
        let admin = repo.join(".git").join("worktrees").join("wt");
        fs::create_dir_all(&admin).expect("admin dir");
        fs::write(repo.join(".git").join("config"), "[core]\n").expect("config");
        let worktree = dir.path().join("wt");
        fs::create_dir_all(&worktree).expect("worktree");
        // The admin folder has no `commondir` file, as after a prune that left the folder.
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", admin.display()),
        )
        .expect(".git");
        let (root, _) = resolve_git_repo_and_remote(&worktree);
        let root = root.expect("root");
        assert!(
            !root.components().any(|part| part.as_os_str() == ".git"),
            "{}",
            root.display()
        );
        assert_eq!(root, repo.canonicalize().expect("canonical repo"));
    }

    #[test]
    fn git_repo_and_worktree_canonicalization_resolves_common_root_and_remote() {
        use super::resolve_git_repo_and_remote;
        use std::fs;
        use tempfile::tempdir;

        let dir = tempdir().expect("create temp dir");
        let repo_root = dir.path().join("my-repo");
        let dot_git = repo_root.join(".git");
        fs::create_dir_all(&dot_git).expect("create .git dir");

        let git_config = "[core]\n\trepositoryformatversion = 0\n[remote \"origin\"]\n\turl = git@github.com:mwahaj36/gnomcode.git\n\tfetch = +refs/heads/*:refs/remotes/origin/*\n";
        fs::write(dot_git.join("config"), git_config).expect("write git config");

        // 1. Direct repo lookup
        let subfolder = repo_root.join("src").join("inner");
        fs::create_dir_all(&subfolder).expect("create subfolder");
        let (resolved_root, remote) = resolve_git_repo_and_remote(&subfolder);
        let expected_root = repo_root.canonicalize().unwrap_or(repo_root.clone());
        let clean_path = |p: &std::path::Path| {
            p.to_str()
                .unwrap_or_default()
                .strip_prefix(r"\\?\")
                .unwrap_or(p.to_str().unwrap_or_default())
                .to_ascii_lowercase()
        };
        assert_eq!(
            resolved_root.as_deref().map(clean_path),
            Some(clean_path(expected_root.as_path()))
        );
        assert_eq!(
            remote.as_deref(),
            Some("git@github.com:mwahaj36/gnomcode.git")
        );

        #[cfg(unix)]
        {
            let alias = dir.path().join("repo-alias");
            std::os::unix::fs::symlink(&repo_root, &alias).expect("symlink");
            let (alias_root, _) = resolve_git_repo_and_remote(&alias.join("src"));
            assert_eq!(alias_root, Some(expected_root.clone()));
        }

        // 2. Worktree simulation
        let worktree_dir = dir.path().join("my-repo-worktree");
        fs::create_dir_all(&worktree_dir).expect("create worktree dir");
        let wt_gitdir = dot_git.join("worktrees").join("feature-branch");
        fs::create_dir_all(&wt_gitdir).expect("create wt gitdir");
        fs::write(wt_gitdir.join("commondir"), "../..\n").expect("write commondir");
        fs::write(
            worktree_dir.join(".git"),
            format!("gitdir: {}\n", wt_gitdir.display()),
        )
        .expect("write .git file");

        let (wt_root, wt_remote) = resolve_git_repo_and_remote(&worktree_dir);
        assert_eq!(
            wt_root.as_deref().map(clean_path),
            Some(clean_path(expected_root.as_path()))
        );
        assert_eq!(
            wt_remote.as_deref(),
            Some("git@github.com:mwahaj36/gnomcode.git")
        );
    }
}

/// Atomically writes account credentials with owner-only file access.
///
/// # Errors
/// Fails without replacing the existing file if permissions or writing fail.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_FILE: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Missing parent directory"))?;
    fs::create_dir_all(parent)?;
    let pending = parent.join(format!(
        ".noyce-private-{}-{}.tmp",
        std::process::id(),
        NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        opts.mode(0o600);
    }
    let result = (|| -> io::Result<()> {
        let mut file = opts.open(&pending)?;
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let account = match (env::var("USERDOMAIN"), env::var("USERNAME")) {
                (Ok(domain), Ok(user)) if !domain.is_empty() && !user.is_empty() => {
                    format!(r"{domain}\{user}:(F)")
                }
                (_, Ok(user)) if !user.is_empty() => format!("{user}:(F)"),
                _ => String::new(),
            };
            // Reset explicit grants before removing inheritance. Some Windows profiles
            // create files with explicit grants that /inheritance:r alone preserves.
            let fast_ok = !account.is_empty()
                && std::process::Command::new("icacls.exe")
                    .arg(&pending)
                    .args(["/reset", "/Q"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .is_ok_and(|out| out.status.success())
                && std::process::Command::new("icacls.exe")
                    .arg(&pending)
                    .args(["/inheritance:r", "/grant:r", &account, "/Q"])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
                    .is_ok_and(|out| out.status.success());
            if !fast_ok {
                let output = std::process::Command::new("powershell.exe")
                    .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; $acl=New-Object System.Security.AccessControl.FileSecurity; $sid=[System.Security.Principal.WindowsIdentity]::GetCurrent().User; $acl.SetOwner($sid); $acl.SetAccessRuleProtection($true,$false); $acl.AddAccessRule((New-Object System.Security.AccessControl.FileSystemAccessRule($sid,'FullControl','Allow'))); [IO.File]::SetAccessControl($env:NOYCE_PRIVATE_FILE,$acl)"])
                    .env("NOYCE_PRIVATE_FILE", &pending)
                    .creation_flags(CREATE_NO_WINDOW).output()?;
                if !output.status.success() {
                    return Err(io::Error::other("Cannot restrict credential file access"));
                }
            }
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&pending, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&pending);
    }
    result.map_err(Error::from)
}

#[cfg(target_os = "windows")]
mod disk_free {
    #![allow(unsafe_code)]

    use std::os::windows::ffi::OsStrExt as _;
    use std::path::Path;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            directory_name: *const u16,
            free_bytes_available_to_caller: *mut u64,
            total_number_of_bytes: *mut u64,
            total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    #[allow(clippy::useless_conversion, clippy::unnecessary_fallible_conversions)]
    pub(super) fn available_bytes(existing: &Path) -> Option<u64> {
        let wide: Vec<u16> = existing
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let mut available = 0u64;
        // SAFETY: `wide` is NUL-terminated UTF-16 for an existing path and `available` is a valid out-pointer.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                wide.as_ptr(),
                &mut available,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        (ok != 0).then_some(available)
    }
}

#[cfg(unix)]
mod disk_free {
    #![allow(unsafe_code)]

    use std::ffi::CString;
    use std::mem::MaybeUninit;
    use std::os::unix::ffi::OsStrExt as _;
    use std::path::Path;

    #[allow(clippy::useless_conversion, clippy::unnecessary_fallible_conversions)]
    pub(super) fn available_bytes(existing: &Path) -> Option<u64> {
        let c_path = CString::new(existing.as_os_str().as_bytes()).ok()?;
        let mut stats = MaybeUninit::<libc::statvfs>::uninit();
        // SAFETY: `c_path` is a NUL-terminated path and `stats` is valid uninitialized `statvfs` storage.
        let rc = unsafe { libc::statvfs(c_path.as_ptr(), stats.as_mut_ptr()) };
        if rc != 0 {
            return None;
        }
        // SAFETY: `statvfs` returned 0, so `stats` is initialized.
        let stats = unsafe { stats.assume_init() };
        let unit = if stats.f_frsize > 0 {
            stats.f_frsize
        } else {
            stats.f_bsize
        };
        u64::try_from(stats.f_bavail)
            .ok()
            .zip(u64::try_from(unit).ok())
            .and_then(|(blocks, size)| blocks.checked_mul(size))
    }
}

/// Returns available free bytes on the filesystem containing `path` (or its nearest existing ancestor).
#[must_use]
pub fn disk_free_bytes(path: &Path) -> Option<u64> {
    // Query only the target volume directly; enumerating all volumes hangs on virtual/cloud mounts.
    let existing = path.ancestors().find(|candidate| candidate.exists())?;
    disk_free::available_bytes(existing)
}

/// Returns whether an interactive desktop display is attached to this process.
#[must_use]
pub fn has_gui_environment() -> bool {
    let forced_headless = noyce_core::env::var_os("HEADLESS").is_some_and(|v| v == "1");
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        !forced_headless
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let non_empty = |key: &str| env::var_os(key).is_some_and(|v| !v.is_empty());
        !forced_headless && (non_empty("DISPLAY") || non_empty("WAYLAND_DISPLAY"))
    }
}

/// Returns `(total_memory_bytes, available_memory_bytes)` reported by the OS.
#[must_use]
pub fn memory_stats_bytes() -> (u64, u64) {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    (system.total_memory(), system.available_memory())
}

/// Resolves symlinks on the existing prefix of a watched path so OS file-watcher events match.
#[must_use]
pub fn canonical_watch_path(path: &Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        if let Some(existing) = path.ancestors().find(|candidate| candidate.exists())
            && let Ok(canon) = std::fs::canonicalize(existing)
            && let Ok(suffix) = path.strip_prefix(existing)
        {
            return if suffix.as_os_str().is_empty() {
                canon
            } else {
                canon.join(suffix)
            };
        }
    }
    path.to_path_buf()
}

/// Opens an OS-held exclusive file lock, released when the returned file closes.
///
/// # Errors
/// Returns an error when another process owns the lock or the file cannot be opened.
pub fn open_exclusive_lock(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(false);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        opts.share_mode(0);
    }
    let file = opts.open(path)?;
    #[cfg(unix)]
    file_lock::lock(&file)?;
    Ok(file)
}

#[cfg(unix)]
mod file_lock {
    #![allow(unsafe_code)]
    use std::os::fd::AsRawFd as _;
    pub(super) fn lock(file: &std::fs::File) -> std::io::Result<()> {
        // SAFETY: the file descriptor is valid for the call; flock retains no Rust pointer.
        if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            Ok(())
        } else {
            Err(std::io::Error::last_os_error())
        }
    }
}

#[cfg(test)]
mod subscription_privacy_tests {
    #[test]
    fn claude_credentials_do_not_set_subscription_plan() {
        if std::env::var_os("NOYCE_TEST_CREDENTIAL_CHILD").is_some() {
            assert!(super::detect_local_subscriptions().anthropic.is_none());
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join(".credentials.json"),
            br#"{"subscriptionType":"pro","token":"test-only"}"#,
        )
        .expect("fixture");
        let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
            .args([
                "subscription_privacy_tests::claude_credentials_do_not_set_subscription_plan",
                "--exact",
            ])
            .env("NOYCE_TEST_CREDENTIAL_CHILD", "1")
            .env("CLAUDE_CONFIG_DIR", dir.path())
            .env("GEMINI_HOME", dir.path())
            .output()
            .expect("child test");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}
#[cfg(test)]
mod private_file_tests {
    #[test]
    fn replaces_credentials_without_leaving_partial_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("session.json");
        super::write_private_file(&path, b"old").expect("write");
        super::write_private_file(&path, b"new").expect("replace");
        assert_eq!(std::fs::read(&path).expect("read"), b"new");
        assert_eq!(std::fs::read_dir(dir.path()).expect("files").count(), 1);
        #[cfg(target_os = "windows")]
        {
            let output = std::process::Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command", "$acl=[IO.File]::GetAccessControl($env:NOYCE_PRIVATE_FILE,[Security.AccessControl.AccessControlSections]::Access); $sid=[Security.Principal.WindowsIdentity]::GetCurrent().User; $rules=@($acl.GetAccessRules($true,$true,[Security.Principal.SecurityIdentifier])); if(!$acl.AreAccessRulesProtected -or $rules.Count -ne 1 -or $rules[0].IdentityReference.Value -ne $sid.Value){exit 1}; exit 0"]).env("NOYCE_PRIVATE_FILE",&path).output().expect("inspect private ACL");
            assert!(
                output.status.success(),
                "credentials must retain one owner-only protected access rule"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                std::fs::metadata(path)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
}

#[cfg(test)]
mod daemon_lock_tests {
    #[test]
    fn second_daemon_cannot_replace_a_running_daemons_credentials() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("daemon.lock");
        let first = super::open_exclusive_lock(&path).expect("first daemon");
        assert!(super::open_exclusive_lock(&path).is_err());
        drop(first);
        // Other tests in the same binary spawn child processes. A child forked
        // while the descriptor was open holds the flock until its exec closes
        // the close-on-exec descriptor, so allow that brief window to pass.
        let released = (0..100).any(|_| {
            if super::open_exclusive_lock(&path).is_ok() {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
            false
        });
        assert!(
            released,
            "lock was not released after the first daemon exited"
        );
    }
}

#[cfg(test)]
mod noyce_home_tests {
    #[test]
    fn honors_override_and_uses_noyce_default() {
        if let Ok(expected) = std::env::var("NOYCE_TEST_EXPECTED_HOME") {
            assert_eq!(super::noyce_home(), std::path::PathBuf::from(expected));
            return;
        }
        let root = tempfile::tempdir().expect("home");
        for (custom, legacy, legacy_override) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (true, true, true),
        ] {
            let legacy_home = root.path().join(".spawnt");
            if legacy {
                std::fs::create_dir_all(&legacy_home).expect("legacy history");
            }
            let expected = if custom {
                root.path().join("custom")
            } else if legacy {
                legacy_home.clone()
            } else if legacy_override {
                root.path().join("legacy-custom")
            } else {
                root.path().join(".noyce")
            };
            let mut child =
                std::process::Command::new(std::env::current_exe().expect("test executable"));
            child
                .args([
                    "noyce_home_tests::honors_override_and_uses_noyce_default",
                    "--exact",
                ])
                .env("NOYCE_TEST_EXPECTED_HOME", &expected)
                .env("HOME", root.path())
                .env("USERPROFILE", root.path())
                .env_remove("NOYCE_HOME")
                .env_remove("GNOMCODE_HOME")
                .env_remove("SPAWNT_HOME");
            if legacy_override {
                child.env("SPAWNT_HOME", root.path().join("legacy-custom"));
            }
            if custom {
                child.env("NOYCE_HOME", &expected);
            } else {
                child.env_remove("NOYCE_HOME");
            }
            let output = child.output().expect("child test");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
            if legacy {
                std::fs::remove_dir(&legacy_home).expect("remove empty fixture");
            }
        }
    }
}

/// Returns candidate non-empty user process names for window-scoped desktop QA selection.
#[must_use]
pub fn list_candidate_windows() -> Vec<(String, String)> {
    let mut system = sysinfo::System::new();
    system.refresh_processes(sysinfo::ProcessesToUpdate::All, true);
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::new();
    for proc_info in system.processes().values() {
        let name = proc_info.name().to_string_lossy().into_owned();
        if !name.is_empty() && seen.insert(name.clone()) {
            let title = name.trim_end_matches(".exe").to_owned();
            out.push((name, title));
        }
        if out.len() >= 25 {
            break;
        }
    }
    out
}

#[cfg(test)]
mod disk_space_tests {
    #[test]
    fn reports_free_space_for_existing_and_nonexistent_child_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let existing = super::disk_free_bytes(dir.path()).expect("disk free bytes");
        assert!(existing > 0);
        let nested = dir.path().join("does-not-exist-yet").join("state");
        let nested_bytes = super::disk_free_bytes(&nested).expect("ancestor disk free bytes");
        assert!(nested_bytes > 0);
    }
}

/// Returns the active default config root for `agent`, honoring provider env vars over home.
#[must_use]
pub fn default_profile_root(agent: &str) -> Option<PathBuf> {
    let canonical = noyce_core::canonical_profile_agent(agent)?;
    let env_key = noyce_core::provider_env_var(canonical)?;
    if let Ok(value) = env::var(env_key)
        && !value.trim().is_empty()
    {
        return Some(PathBuf::from(value));
    }
    let home = user_home_dir();
    Some(match canonical {
        "claude-code" => home.join(".claude"),
        "codex" => home.join(".codex"),
        "antigravity" => home.join(".gemini"),
        "opencode" => home.join(".local").join("share").join("opencode"),
        _ => return None,
    })
}

/// Validates a provider profile's config root against agent and optional workspace boundaries.
///
/// Returns the resolved env-var value for launching the agent (translating same-distro WSL UNC
/// paths to their Linux path when `workspace` is in WSL).
///
/// # Errors
/// Returns a user-facing error if the path is invalid, unavailable, or crosses a Windows/WSL boundary.
pub fn validate_profile_root(
    agent: &str,
    config_root: &str,
    workspace: Option<&Path>,
) -> Result<String, String> {
    if noyce_core::canonical_profile_agent(agent).is_none() {
        return Err(format!("Unsupported agent for profiles: {agent}"));
    }
    let trimmed = config_root.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == b'\0') {
        return Err("Profile config root cannot be empty or contain control characters".to_owned());
    }
    if Path::new(trimmed)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("Profile config root cannot contain '..' segments".to_owned());
    }

    if let Some((ws_distro, _)) =
        workspace.and_then(|w| noyce_core::wsl::unc_to_linux(&w.to_string_lossy()))
    {
        if let Some((root_distro, linux_path)) = noyce_core::wsl::unc_to_linux(trimmed) {
            if root_distro.eq_ignore_ascii_case(&ws_distro) {
                return Ok(linux_path);
            }
            return Err(format!(
                "Profile root belongs to WSL distro '{root_distro}', not '{ws_distro}'"
            ));
        }
        if trimmed.starts_with('/') {
            return Ok(trimmed.to_owned());
        }
        return Err("Windows profile path cannot be used with a WSL workspace".to_owned());
    }

    if noyce_core::wsl::distro_of(trimmed).is_some() || (cfg!(windows) && trimmed.starts_with('/'))
    {
        return Err(
            "WSL or Linux profile path cannot be used with a native Windows workspace".to_owned(),
        );
    }

    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err("Profile config root must be an absolute path".to_owned());
    }
    if !path.is_dir() {
        return Err(format!("Profile config root is unavailable: {trimmed}"));
    }
    Ok(trimmed.to_owned())
}

/// Probes CLI-owned sign-in state for `config_root` without reading credentials or modifying config.
#[must_use]
pub fn probe_profile_sign_in(agent: &str, config_root: &str) -> noyce_core::ProfileSignInState {
    use noyce_core::ProfileSignInState;
    let Some(canonical) = noyce_core::canonical_profile_agent(agent) else {
        return ProfileSignInState::Unknown;
    };
    let trimmed = config_root.trim();
    if trimmed.is_empty() {
        return ProfileSignInState::Unavailable;
    }
    if noyce_core::wsl::distro_of(trimmed).is_some() || (cfg!(windows) && trimmed.starts_with('/'))
    {
        return ProfileSignInState::Unknown;
    }
    let root = Path::new(trimmed);
    if !root.is_dir() {
        return ProfileSignInState::Unavailable;
    }
    let markers: &[&str] = match canonical {
        "claude-code" => &[".credentials.json", "credentials.json", ".claude.json"],
        "codex" => &["auth.json"],
        "antigravity" => &["oauth_creds.json", "antigravity"],
        "opencode" => &["auth.json"],
        _ => return ProfileSignInState::Unknown,
    };
    if markers.iter().any(|m| root.join(m).exists()) {
        ProfileSignInState::SignedIn
    } else {
        ProfileSignInState::SignedOut
    }
}

/// Returns the isolated storage directory for unified `profile_id` under `base`.
///
/// # Errors
/// Returns an error if `profile_id` is invalid.
pub fn profile_dir_in(base: &Path, profile_id: &str) -> Result<PathBuf, String> {
    noyce_core::profiles::validate_profile_id(profile_id)?;
    Ok(base.join("profiles").join(profile_id))
}

/// Returns the isolated storage directory for unified `profile_id` under [`noyce_home`].
///
/// # Errors
/// Returns an error if `profile_id` is invalid.
pub fn profile_dir(profile_id: &str) -> Result<PathBuf, String> {
    profile_dir_in(&noyce_home(), profile_id)
}

/// Returns the isolated CLI home directory for `(profile_id, agent)` under `base`.
///
/// # Errors
/// Returns an error if `profile_id` is invalid or `agent` does not support profiles.
pub fn profile_agent_home_in(
    base: &Path,
    profile_id: &str,
    agent: &str,
) -> Result<PathBuf, String> {
    let dir = profile_dir_in(base, profile_id)?;
    let canonical = noyce_core::canonical_profile_agent(agent)
        .ok_or_else(|| format!("Unsupported agent for profiles: {agent}"))?;
    Ok(dir.join("agents").join(canonical))
}

/// Returns the isolated CLI home directory for `(profile_id, agent)` under [`noyce_home`].
///
/// # Errors
/// Returns an error if `profile_id` is invalid or `agent` does not support profiles.
pub fn profile_agent_home(profile_id: &str, agent: &str) -> Result<PathBuf, String> {
    profile_agent_home_in(&noyce_home(), profile_id, agent)
}

#[cfg(unix)]
fn restrict_dir_mode_700(target: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    let Ok(meta) = fs::symlink_metadata(target) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Err("Refusing to restrict permissions on a symlinked directory".to_owned());
    }
    let mut perms = meta.permissions();
    perms.set_mode(0o700);
    fs::set_permissions(target, perms)
        .map_err(|e| format!("Could not restrict isolated directory permissions: {e}"))
}

fn ensure_private_dirs(parent: &Path, leaf: &Path, err_label: &str) -> Result<(), String> {
    fs::create_dir_all(leaf).map_err(|e| format!("{err_label}: {e}"))?;
    #[cfg(unix)]
    {
        restrict_dir_mode_700(parent)?;
        restrict_dir_mode_700(leaf)?;
    }
    #[cfg(not(unix))]
    let _ = parent;
    Ok(())
}

/// Creates (with owner-only permissions on Unix) and returns the isolated CLI home
/// directory for `(profile_id, agent)` under `base`.
///
/// # Errors
/// Returns an error if validation, directory creation, or permission hardening fails.
pub fn ensure_profile_agent_home_in(
    base: &Path,
    profile_id: &str,
    agent: &str,
) -> Result<PathBuf, String> {
    let dir = profile_dir_in(base, profile_id)?;
    let home = profile_agent_home_in(base, profile_id, agent)?;
    ensure_private_dirs(
        &dir,
        &home,
        "Could not create isolated agent home directory",
    )?;
    Ok(home)
}

/// Creates (with owner-only permissions on Unix) and returns the isolated headless browser
/// user-data directory for `profile_id` under `base`.
///
/// # Errors
/// Returns an error if validation, directory creation, or permission hardening fails.
pub fn ensure_profile_browser_data_dir_in(
    base: &Path,
    profile_id: &str,
) -> Result<PathBuf, String> {
    let dir = profile_dir_in(base, profile_id)?;
    let browser_dir = dir.join("browser-data");
    ensure_private_dirs(
        &dir,
        &browser_dir,
        "Could not create isolated browser data directory",
    )?;
    Ok(browser_dir)
}

/// Creates (with owner-only permissions on Unix) and returns the browser screenshot proof
/// directory under `base`.
///
/// # Errors
/// Returns an error if directory creation or permission hardening fails.
pub fn ensure_proof_browser_dir_in(base: &Path) -> Result<PathBuf, String> {
    let proof_dir = base.join("proof");
    let browser_dir = proof_dir.join("browser");
    ensure_private_dirs(
        &proof_dir,
        &browser_dir,
        "Could not create browser proof directory",
    )?;
    Ok(browser_dir)
}

/// Creates (with owner-only permissions on Unix) and returns the isolated CLI home
/// directory for `(profile_id, agent)` under [`noyce_home`].
///
/// # Errors
/// Returns an error if validation, directory creation, or permission hardening fails.
pub fn ensure_profile_agent_home(profile_id: &str, agent: &str) -> Result<PathBuf, String> {
    ensure_profile_agent_home_in(&noyce_home(), profile_id, agent)
}

/// Resolves a profile-scoped owner-private credential filename under `base`.
///
/// # Errors
/// Returns an error if `profile_id` is invalid or `file_name` contains path separators or traversal.
pub fn profile_secret_file_in(
    base: &Path,
    profile_id: &str,
    file_name: &str,
) -> Result<PathBuf, String> {
    let trimmed = file_name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains(['/', '\\', '\0'])
    {
        return Err("Profile credential file name is invalid.".to_owned());
    }
    Ok(profile_dir_in(base, profile_id)?.join(trimmed))
}

/// Resolves a profile-scoped owner-private credential filename under [`noyce_home`].
///
/// # Errors
/// Returns an error if `profile_id` is invalid or `file_name` contains path separators or traversal.
pub fn profile_secret_file(profile_id: &str, file_name: &str) -> Result<PathBuf, String> {
    profile_secret_file_in(&noyce_home(), profile_id, file_name)
}

/// Removes profile-scoped credential files under `base`, preserving isolated agent home
/// directories unless `delete_isolated_homes` is `true`.
///
/// # Errors
/// Returns an error if `profile_id` is invalid, the directory is a symlink, or deletion fails.
pub fn remove_profile_files_in(
    base: &Path,
    profile_id: &str,
    delete_isolated_homes: bool,
) -> Result<(), String> {
    let dir = profile_dir_in(base, profile_id)?;
    let meta = match fs::symlink_metadata(&dir) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("Could not inspect profile directory: {err}")),
    };
    if meta.file_type().is_symlink() {
        return Err("Refusing to remove symlinked profile directory.".to_owned());
    }
    for file_name in noyce_core::profiles::PROFILE_ALL_SECRET_FILES {
        let path = dir.join(file_name);
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(format!("Could not remove profile credential file: {err}"));
            }
        }
    }
    if delete_isolated_homes {
        fs::remove_dir_all(&dir).map_err(|e| format!("Could not remove profile directory: {e}"))?;
    } else if fs::read_dir(&dir)
        .map(|mut entries| entries.next().is_none())
        .unwrap_or(false)
    {
        let _ = fs::remove_dir(&dir);
    }
    Ok(())
}

/// Removes profile-scoped credential files under [`noyce_home`], preserving isolated agent
/// home directories unless `delete_isolated_homes` is `true`.
///
/// # Errors
/// Returns an error if `profile_id` is invalid, the directory is a symlink, or deletion fails.
pub fn remove_profile_files(profile_id: &str, delete_isolated_homes: bool) -> Result<(), String> {
    remove_profile_files_in(&noyce_home(), profile_id, delete_isolated_homes)
}

#[cfg(test)]
mod profile_tests {
    use super::*;
    use noyce_core::ProfileSignInState;

    #[test]
    fn validates_existing_profiles_and_probes_sign_in_without_modifying_config() {
        let dir = tempfile::tempdir().expect("tempdir");
        let work = dir.path().join("claude-work");
        let personal = dir.path().join("claude-personal");
        std::fs::create_dir_all(&work).expect("work dir");
        std::fs::create_dir_all(&personal).expect("personal dir");
        std::fs::write(work.join(".credentials.json"), "{}").expect("marker");

        assert_eq!(
            validate_profile_root("claude", work.to_str().unwrap(), Some(dir.path())).unwrap(),
            work.to_str().unwrap()
        );
        assert_eq!(
            probe_profile_sign_in("claude-code", work.to_str().unwrap()),
            ProfileSignInState::SignedIn
        );
        assert_eq!(
            probe_profile_sign_in("claude-code", personal.to_str().unwrap()),
            ProfileSignInState::SignedOut
        );

        let missing = dir.path().join("does-not-exist");
        assert!(validate_profile_root("claude", missing.to_str().unwrap(), None).is_err());
        assert_eq!(
            probe_profile_sign_in("claude-code", missing.to_str().unwrap()),
            ProfileSignInState::Unavailable
        );
    }

    #[test]
    fn rejects_windows_wsl_boundary_crossings_and_relative_paths() {
        assert!(validate_profile_root("codex", "relative/path", None).is_err());
        let wsl_ws = Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\dev\repo");
        assert_eq!(
            validate_profile_root(
                "codex",
                r"\\wsl.localhost\Ubuntu-22.04\home\dev\.codex-work",
                Some(wsl_ws)
            )
            .unwrap(),
            "/home/dev/.codex-work"
        );
        assert_eq!(
            validate_profile_root("codex", "/home/dev/.codex-work", Some(wsl_ws)).unwrap(),
            "/home/dev/.codex-work"
        );
        assert!(
            validate_profile_root(
                "codex",
                r"\\wsl.localhost\Debian\home\dev\.codex-work",
                Some(wsl_ws)
            )
            .is_err()
        );
        assert!(validate_profile_root("codex", r"C:\Users\dev\.codex", Some(wsl_ws)).is_err());
        assert!(
            validate_profile_root(
                "codex",
                r"\\wsl.localhost\Ubuntu-22.04\home\dev\.codex-work",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn default_profile_root_honors_env_precedence() {
        let dir = tempfile::tempdir().expect("tempdir");
        if std::env::var_os("NOYCE_TEST_PROFILE_PRECEDENCE").is_some() {
            let resolved = default_profile_root("codex").expect("codex root");
            assert_eq!(
                resolved,
                PathBuf::from(std::env::var("CODEX_HOME").unwrap())
            );
            return;
        }
        let custom = dir.path().join("custom-codex");
        let output = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "profile_tests::default_profile_root_honors_env_precedence",
            ])
            .env("NOYCE_TEST_PROFILE_PRECEDENCE", "1")
            .env("HOME", dir.path())
            .env("USERPROFILE", dir.path())
            .env("CODEX_HOME", &custom)
            .output()
            .expect("child");
        assert!(output.status.success());
    }

    #[test]
    fn isolated_or_dev_copy_detects_override_debug_and_cargo_targets() {
        let installed = Path::new(r"C:\Program Files\Noyce\noyce.exe");
        assert!(!super::is_isolated_or_dev_copy_for(
            None,
            Some(installed),
            false
        ));
        assert!(!super::is_isolated_or_dev_copy_for(
            None,
            Some(Path::new("/usr/local/bin/noyce")),
            false
        ));
        assert!(super::is_isolated_or_dev_copy_for(
            Some(Path::new(r"D:\noyce-build\f23-home")),
            Some(installed),
            false
        ));
        assert!(super::is_isolated_or_dev_copy_for(
            None,
            Some(installed),
            true
        ));
        // Backslashes only split a path on Windows; elsewhere the same layout uses slashes.
        #[cfg(windows)]
        assert!(super::is_isolated_or_dev_copy_for(
            None,
            Some(Path::new(r"D:\noyce-build\f23-wintarget\release\noyce.exe")),
            false
        ));
        assert!(super::is_isolated_or_dev_copy_for(
            None,
            Some(Path::new("/mnt/d/noyce-build/f23-wintarget/release/noyce")),
            false
        ));
        assert!(super::is_isolated_or_dev_copy_for(
            None,
            Some(Path::new("/repo/target/release/deps/noyce_pty-123")),
            false
        ));
    }

    #[test]
    fn manages_profile_isolated_homes_and_preserves_them_on_soft_delete() {
        let dir = tempfile::tempdir().expect("tempdir");
        let agent_home =
            super::ensure_profile_agent_home_in(dir.path(), "work", "claude").expect("ensure");
        assert!(agent_home.is_dir());
        assert!(
            agent_home.ends_with(
                Path::new("profiles")
                    .join("work")
                    .join("agents")
                    .join("claude-code")
            )
        );

        let cred_marker = agent_home.join(".credentials.json");
        std::fs::write(&cred_marker, "{}").expect("marker");

        let gitlab = super::profile_secret_file_in(dir.path(), "work", "gitlab-forge.json")
            .expect("secret path");
        std::fs::write(&gitlab, "{}").expect("secret");

        assert!(super::profile_secret_file_in(dir.path(), "work", "../escape").is_err());
        assert!(super::profile_dir_in(dir.path(), "bad__id").is_err());

        // Soft delete removes profile secret files while preserving isolated CLI homes.
        super::remove_profile_files_in(dir.path(), "work", false).expect("soft delete");
        assert!(!gitlab.exists());
        assert!(cred_marker.exists());

        // Hard delete removes the isolated agent homes as well.
        super::remove_profile_files_in(dir.path(), "work", true).expect("hard delete");
        assert!(
            !super::profile_dir_in(dir.path(), "work")
                .expect("dir")
                .exists()
        );
    }

    #[test]
    fn creates_isolated_browser_data_and_proof_dirs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let browser_dir =
            super::ensure_profile_browser_data_dir_in(dir.path(), "work").expect("browser dir");
        assert!(browser_dir.is_dir());
        assert!(browser_dir.ends_with(Path::new("profiles").join("work").join("browser-data")));
        assert!(super::ensure_profile_browser_data_dir_in(dir.path(), "../evil").is_err());
        assert!(super::ensure_profile_browser_data_dir_in(dir.path(), "bad__id").is_err());

        let proof_dir = super::ensure_proof_browser_dir_in(dir.path()).expect("proof dir");
        assert!(proof_dir.is_dir());
        assert!(proof_dir.ends_with(Path::new("proof").join("browser")));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(&browser_dir)
                .expect("meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o700);
            let proof_mode = std::fs::metadata(&proof_dir)
                .expect("proof meta")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(proof_mode, 0o700);
        }
    }
}
