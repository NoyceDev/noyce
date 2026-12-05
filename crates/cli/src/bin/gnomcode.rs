//! Deprecated pre-rename command name, kept for two releases so existing scripts and hooks keep working.
//!
//! Prints a one-line notice to stderr at most once a day (never on stdout, never for the
//! internal hook, status line, session host or MCP subcommands), then runs the sibling
//! `noyce` binary with the same arguments, stdio and exit code.
#![allow(clippy::print_stderr)]

use std::process::{Command, exit};

const INTERNAL: [&str; 4] = ["hook", "statusline", "pty-host", "mcp-server"];

fn main() {
    let first = std::env::args().nth(1);
    if !first.as_deref().is_some_and(|arg| INTERNAL.contains(&arg)) {
        notice_once_a_day();
    }
    let engine = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(if cfg!(windows) { "noyce.exe" } else { "noyce" }));
    let Some(engine) = engine else {
        eprintln!(
            "This command name has been replaced by noyce, but the location of this program could not be read. Run noyce directly."
        );
        exit(1);
    };
    match Command::new(&engine)
        .args(std::env::args_os().skip(1))
        .status()
    {
        Ok(status) => exit(status.code().unwrap_or(1)),
        Err(error) => {
            eprintln!(
                "This command name has been replaced by noyce, but {} could not be started ({error}). Reinstall Noyce, then run noyce.",
                engine.display()
            );
            exit(1);
        }
    }
}

fn notice_once_a_day() {
    let stamp = noyce_platform::noyce_home().join("gnomcode-command-notice");
    let today = chrono::Utc::now().date_naive().to_string();
    if std::fs::read_to_string(&stamp).is_ok_and(|day| day.trim() == today) {
        return;
    }
    if let Some(parent) = stamp.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&stamp, &today);
    eprintln!(
        "Note: this command name still works for now but will be removed in a future release; use noyce instead."
    );
}
