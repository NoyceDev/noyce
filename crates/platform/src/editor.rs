//! Opens a workspace file in the user's IDE, or in the system's default app for it.

use std::path::Path;
use std::process::{Command, Stdio};

/// IDE command-line launchers, most common first, with the name shown to the user.
const EDITORS: &[(&str, &str)] = &[
    ("code", "VS Code"),
    ("cursor", "Cursor"),
    ("antigravity", "Antigravity"),
    ("windsurf", "Windsurf"),
    ("zed", "Zed"),
    ("subl", "Sublime Text"),
];

/// Finds the first installed IDE launcher on `PATH`.
fn find_editor() -> Option<(std::path::PathBuf, &'static str)> {
    let paths = std::env::var_os("PATH")?;
    EDITORS.iter().find_map(|(command, label)| {
        std::env::split_paths(&paths)
            .find_map(|dir| crate::executables::find_executable(&dir, command))
            .map(|found| (found, *label))
    })
}

/// Opens `file` inside `workspace` in an installed IDE (the folder and the file together), or
/// with the system's default app when no IDE launcher is found. Returns the app's name.
///
/// # Errors
/// Returns an error when no app could be started.
pub fn open_in_editor(workspace: &Path, file: &Path) -> std::io::Result<&'static str> {
    let (mut command, label) = match find_editor() {
        Some((program, label)) => {
            let mut command = Command::new(program);
            command.arg(workspace).arg(file);
            (command, label)
        }
        None => (default_opener(file), "your default app"),
    };
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: launcher scripts must not flash a console.
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map(|_| label)
}

#[cfg(windows)]
fn default_opener(file: &Path) -> Command {
    let mut command = Command::new("explorer.exe");
    command.arg(file);
    command
}

#[cfg(target_os = "macos")]
fn default_opener(file: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg(file);
    command
}

#[cfg(all(unix, not(target_os = "macos")))]
fn default_opener(file: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(file);
    command
}
