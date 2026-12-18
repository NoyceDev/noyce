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
    command.spawn().map(|child| {
        crate::reap_in_background(child);
        label
    })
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

/// What to do with a file: open it in its default app, or show it in the file manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenKind {
    /// Open with the system's default app for the file type.
    Open,
    /// Show the file selected in the system's file manager.
    Reveal,
}

/// The kind of machine Noyce runs on, which decides how a file is handed to the desktop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenHost {
    /// Windows.
    Windows,
    /// macOS.
    Mac,
    /// Linux running under WSL, where the desktop is Windows.
    Wsl,
    /// Any other Linux or Unix desktop.
    Linux,
}

/// A program and its arguments: never a shell string, so a file name cannot inject a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    /// Program to start.
    pub program: String,
    /// Arguments, passed one by one without a shell.
    pub args: Vec<std::ffi::OsString>,
}

/// File types that run code when "opened": they are shown in the folder instead of launched.
const RUNNABLE: &[&str] = &[
    "exe", "bat", "cmd", "com", "msi", "msp", "scr", "ps1", "psm1", "vbs", "vbe", "js", "jse",
    "wsf", "wsh", "hta", "lnk", "reg", "jar", "sh", "bash", "zsh", "command", "app", "pkg", "dmg",
    "desktop", "appimage", "run", "cpl", "gadget", "scpt", "workflow",
];

/// Whether opening `file` with its default app could run it as a program.
#[must_use]
pub fn is_runnable(file: &Path) -> bool {
    file.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| RUNNABLE.contains(&e.to_ascii_lowercase().as_str()))
}

/// The machine this process runs on.
#[must_use]
pub fn open_host() -> OpenHost {
    if cfg!(windows) {
        OpenHost::Windows
    } else if cfg!(target_os = "macos") {
        OpenHost::Mac
    } else if std::env::var_os("WSL_DISTRO_NAME").is_some()
        || std::fs::read_to_string("/proc/version")
            .is_ok_and(|v| v.to_ascii_lowercase().contains("microsoft"))
    {
        OpenHost::Wsl
    } else {
        OpenHost::Linux
    }
}

/// The command that opens or reveals `file` on `host`. `windows_path` is the file's Windows form,
/// needed only under WSL. `wslview` says whether that helper is installed.
#[must_use]
pub fn launch_for(
    host: OpenHost,
    kind: OpenKind,
    file: &Path,
    windows_path: Option<&str>,
    wslview: bool,
) -> Launch {
    let one = |program: &str, arg: std::ffi::OsString| Launch {
        program: program.to_owned(),
        args: vec![arg],
    };
    let select = |p: &std::ffi::OsStr| {
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(p);
        arg
    };
    let parent = file.parent().unwrap_or(file).as_os_str().to_owned();
    match (host, kind) {
        (OpenHost::Windows, OpenKind::Open) => one("explorer.exe", file.into()),
        (OpenHost::Windows, OpenKind::Reveal) => one("explorer.exe", select(file.as_os_str())),
        (OpenHost::Mac, OpenKind::Open) => one("open", file.into()),
        (OpenHost::Mac, OpenKind::Reveal) => Launch {
            program: "open".into(),
            args: vec!["-R".into(), file.into()],
        },
        (OpenHost::Wsl, OpenKind::Open) if wslview => one("wslview", file.into()),
        (OpenHost::Wsl, OpenKind::Open) => {
            one("explorer.exe", windows_path.unwrap_or_default().into())
        }
        (OpenHost::Wsl, OpenKind::Reveal) => one(
            "explorer.exe",
            select(windows_path.unwrap_or_default().as_ref()),
        ),
        (OpenHost::Linux, OpenKind::Open) => one("xdg-open", file.into()),
        (OpenHost::Linux, OpenKind::Reveal) => one("xdg-open", parent),
    }
}

/// Opens or reveals `file` through `launcher`, which starts the command (tests pass a recorder).
///
/// # Errors
/// Returns an error when the file would run as a program, or when the launcher fails.
pub fn open_path_with(
    host: OpenHost,
    kind: OpenKind,
    file: &Path,
    launcher: &mut dyn FnMut(&Launch) -> std::io::Result<()>,
) -> std::io::Result<()> {
    if kind == OpenKind::Open && is_runnable(file) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "runnable file",
        ));
    }
    let windows_path = (host == OpenHost::Wsl)
        .then(|| wsl_windows_path(file))
        .flatten();
    if host == OpenHost::Wsl && windows_path.is_none() {
        return Err(std::io::Error::other("no Windows path for this file"));
    }
    let wslview = host == OpenHost::Wsl && crate::executables::executable_available("wslview");
    launcher(&launch_for(
        host,
        kind,
        file,
        windows_path.as_deref(),
        wslview,
    ))
}

/// Opens or reveals `file` on this computer's desktop.
///
/// # Errors
/// Returns an error when the file would run as a program or no app could be started.
pub fn open_path(kind: OpenKind, file: &Path) -> std::io::Result<()> {
    open_path_with(open_host(), kind, file, &mut |launch| {
        let mut command = Command::new(&launch.program);
        command
            .args(&launch.args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000);
        }
        command.spawn().map(crate::reap_in_background)
    })
}

fn wsl_windows_path(file: &Path) -> Option<String> {
    let out = Command::new("wslpath").arg("-w").arg(file).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let text = text.trim();
    (out.status.success() && !text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod open_tests {
    use super::*;

    #[test]
    fn commands_are_built_per_host_without_a_shell() {
        let f = Path::new("/p/a b;rm -rf.pdf");
        let l = launch_for(OpenHost::Linux, OpenKind::Open, f, None, false);
        assert_eq!((l.program.as_str(), l.args.len()), ("xdg-open", 1));
        assert_eq!(l.args[0], f.as_os_str());
        let l = launch_for(OpenHost::Linux, OpenKind::Reveal, f, None, false);
        assert_eq!(l.args[0], Path::new("/p").as_os_str());
        let l = launch_for(OpenHost::Mac, OpenKind::Reveal, f, None, false);
        assert_eq!(
            (l.program.as_str(), l.args[0].to_str()),
            ("open", Some("-R"))
        );
        let l = launch_for(
            OpenHost::Windows,
            OpenKind::Reveal,
            Path::new("C:\\a b\\c.pdf"),
            None,
            false,
        );
        assert_eq!(l.program, "explorer.exe");
        assert!(l.args[0].to_string_lossy().starts_with("/select,"));
        let l = launch_for(
            OpenHost::Wsl,
            OpenKind::Open,
            f,
            Some("\\\\wsl$\\x\\a.pdf"),
            true,
        );
        assert_eq!(l.program, "wslview");
        let l = launch_for(OpenHost::Wsl, OpenKind::Open, f, Some("C:\\a.pdf"), false);
        assert_eq!(
            (l.program.as_str(), l.args[0].to_str()),
            ("explorer.exe", Some("C:\\a.pdf"))
        );
    }

    #[test]
    fn runnable_files_are_never_launched_but_can_be_revealed() {
        let mut calls = 0;
        let exe = Path::new("/p/setup.EXE");
        assert!(
            open_path_with(OpenHost::Linux, OpenKind::Open, exe, &mut |_| {
                calls += 1;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(calls, 0);
        assert!(
            open_path_with(OpenHost::Linux, OpenKind::Reveal, exe, &mut |_| {
                calls += 1;
                Ok(())
            })
            .is_ok()
        );
        assert_eq!(calls, 1);
    }
}
