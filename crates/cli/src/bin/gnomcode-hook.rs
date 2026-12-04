//! Deprecated `gnomcode-hook` launcher, kept for two releases after Gnomcode became Noyce.
//!
//! Agent settings written by Gnomcode 1.x point here until Noyce rewrites them to
//! `noyce-hook` on its next start. It behaves exactly like `noyce-hook`: no console,
//! starts the sibling `noyce` binary, prints nothing of its own, and fails open.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    let engine = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name(if cfg!(windows) { "noyce.exe" } else { "noyce" }));
    let Some(engine) = engine else {
        std::process::exit(0);
    };
    let mut command = std::process::Command::new(engine);
    command.args(std::env::args_os().skip(1));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    let code = command
        .status()
        .ok()
        .and_then(|status| status.code())
        .unwrap_or(0);
    std::process::exit(code);
}
