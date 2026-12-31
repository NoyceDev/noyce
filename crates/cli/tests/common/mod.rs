//! The `noyce` binary for integration tests, kept off the person's own folders.

use std::path::Path;
use std::process::Command;

/// `noyce` with every per-user folder inside `home`: the home folder, the app data and XDG
/// folders point there, and no data-folder or agent-folder override from this shell is kept.
/// The data folder is `<home>/.noyce` unless the test sets `NOYCE_HOME`.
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
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local").join("share"))
        .env("XDG_STATE_HOME", home.join(".local").join("state"))
        .env("XDG_CACHE_HOME", home.join(".cache"));
    command
}
