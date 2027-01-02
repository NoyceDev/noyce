//! The `noyce` binary for integration tests, kept off the person's own folders.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

/// `noyce` with every per-user folder inside `home`: the home folder, the app data and XDG
/// folders point there, and no data-folder or agent-folder override from this shell is kept.
/// The data folder is `<home>/.noyce` unless the test sets `NOYCE_HOME`. The agents installed on
/// this computer are not on its PATH (see [`without_agents`]), and it asks the website for
/// nothing: no update and no price list.
pub(crate) fn noyce(home: &Path) -> Command {
    noyce_from(Path::new(env!("CARGO_BIN_EXE_noyce")), home)
}

/// [`noyce`], started from a copy of the binary at `program`.
pub(crate) fn noyce_from(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    for var in [
        "NOYCE_HOME",
        "GNOMCODE_HOME",
        "SPAWNT_HOME",
        "CLAUDE_CONFIG_DIR",
        "CODEX_HOME",
        "GEMINI_HOME",
        "OPENCODE_HOME",
    ] {
        command.env_remove(var);
    }
    command
        // A distro on this computer has chats of the person too.
        .env("NOYCE_DISABLE_WSL", "1")
        // Also for a release build, which checks for an update and downloads the price list
        // unless it is told not to.
        .env("NOYCE_AUTO_UPDATE", "0")
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local").join("share"))
        .env("XDG_STATE_HOME", home.join(".local").join("state"))
        .env("XDG_CACHE_HOME", home.join(".cache"));
    if let Some(path) = std::env::var_os("PATH") {
        command.env("PATH", without_agents(&path));
    }
    command
}

/// `path` without the folders that hold an agent's program (`claude`, `codex`, `agy`, ...).
///
/// A daemon reads the models and limits of every agent it finds when it starts. With the PATH of
/// this shell it would start the ones installed on this computer in the test's home, where they
/// make their own folders, ask their own services, and run on for seconds after the test has
/// ended the daemon. On Windows the files they hold open keep the whole home from being removed:
/// with a copy of the program in it that was over 2 GB left in the temp folder by one test run.
/// A test that needs an agent puts a stand-in on a PATH of its own.
///
/// A folder with the system's shell in it stays, since nothing runs without it. On Linux and macOS
/// the daemon also looks in `/usr/local/bin` and Homebrew's folder by itself, so an agent
/// installed there is still found.
pub(crate) fn without_agents(path: &OsStr) -> OsString {
    let holds = |folder: &Path, name: &str| {
        ["", ".exe", ".cmd", ".bat", ".ps1"]
            .iter()
            .any(|ending| folder.join(format!("{name}{ending}")).is_file())
    };
    let kept = std::env::split_paths(path).filter(|folder| {
        ["sh", "cmd"].iter().any(|shell| holds(folder, shell))
            || !noyce_core::agent_cli::scan_programs().any(|agent| holds(folder, agent))
    });
    std::env::join_paths(kept).unwrap_or_else(|_| path.to_owned())
}
