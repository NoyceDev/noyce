//! Shells a workspace terminal can open: what is installed on this computer, how each starts,
//! and which one is the default for a folder.
//!
//! - Windows: PowerShell (`pwsh`), Windows PowerShell, Command Prompt, Git Bash and every
//!   registered WSL distro. A folder inside a distro (`\\wsl.localhost\<distro>\...`) offers only
//!   that distro, opened in the folder.
//! - macOS and Linux: the shells listed in `/etc/shells` that exist, plus `$SHELL`.
//!
//! Every shell starts interactive, so the user's own profile (nvm, pyenv, PATH changes) loads:
//! WSL runs the distro's default login shell, Git Bash gets `--login -i`, and macOS shells get
//! `-l` like Terminal.app. On Linux a terminal shell is interactive already and reads its rc file.

use std::path::{Path, PathBuf};

/// One shell a workspace terminal can start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalShell {
    /// Stable id the app stores as a project's default (`pwsh`, `cmd`, `wsl:Ubuntu`, `zsh`).
    pub id: String,
    /// Name shown in the new-terminal menu.
    pub label: String,
    /// Executable to start.
    pub program: String,
    /// Startup arguments.
    pub args: Vec<String>,
}

fn shell(id: &str, label: &str, program: &Path, args: &[&str]) -> TerminalShell {
    TerminalShell {
        id: id.to_owned(),
        label: label.to_owned(),
        program: program.display().to_string(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
    }
}

/// A distro name that is safe to pass to `wsl.exe -d`.
fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !distro.starts_with('-')
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The shell of a folder inside a WSL distro: that distro's login shell, in the folder.
fn wsl_folder_shell(distro: &str, linux_cwd: &str) -> Option<TerminalShell> {
    (valid_distro(distro) && linux_cwd.starts_with('/')).then(|| TerminalShell {
        id: format!("wsl:{distro}"),
        label: format!("{distro} (WSL)"),
        program: "wsl.exe".to_owned(),
        args: ["-d", distro, "--cd", linux_cwd]
            .map(str::to_owned)
            .to_vec(),
    })
}

/// Shells installed on this computer that can open in `folder`, the default first.
#[must_use]
pub fn terminal_shells(folder: &Path) -> Vec<TerminalShell> {
    if let Some((distro, cwd)) = noyce_core::wsl::unc_to_linux(&folder.to_string_lossy()) {
        return wsl_folder_shell(&distro, &cwd).into_iter().collect();
    }
    #[cfg(windows)]
    {
        windows_shells()
    }
    #[cfg(not(windows))]
    {
        let listed = std::fs::read_to_string("/etc/shells").unwrap_or_default();
        let login = std::env::var("SHELL").ok();
        let mut shells: Vec<TerminalShell> = unix_candidates(&listed, login.as_deref())
            .into_iter()
            .filter(|path| {
                crate::executables::resolve_terminal_executable(&path.to_string_lossy()).is_some()
            })
            .filter_map(|path| unix_shell(&path, cfg!(target_os = "macos")))
            .collect();
        let mut seen = std::collections::HashSet::new();
        shells.retain(|shell| seen.insert(shell.id.clone()));
        if shells.is_empty() {
            shells.push(shell("sh", "sh", Path::new("/bin/sh"), &[]));
        }
        shells
    }
}

/// The shell to start in `folder`: `requested` when installed, else the folder's default.
///
/// # Errors
/// Returns a message for the user when `requested` is not installed here.
pub fn pick_terminal_shell(
    folder: &Path,
    requested: Option<&str>,
) -> Result<TerminalShell, String> {
    let shells = terminal_shells(folder);
    match requested.filter(|id| !id.is_empty()) {
        Some(id) => shells
            .into_iter()
            .find(|shell| shell.id == id)
            .ok_or_else(|| missing_message(id)),
        None => shells
            .into_iter()
            .next()
            .ok_or_else(|| "No shell was found on this computer. Install PowerShell, bash or zsh, then open the terminal again.".to_owned()),
    }
}

/// What the user sees when a chosen shell is not installed (or cannot open this folder).
#[must_use]
pub fn missing_message(id: &str) -> String {
    let name = id
        .strip_prefix("wsl:")
        .map_or_else(|| id.to_owned(), |d| format!("{d} (WSL)"));
    format!(
        "{name} is not available for this folder. It may have been uninstalled, or a WSL folder can only open its own distro. Choose another shell from the new terminal menu."
    )
}

/// Candidate shell paths on macOS and Linux: `$SHELL` first, then `/etc/shells` in order.
/// Skips comments and accounts that are not shells (`nologin`, `false`, `git-shell`).
#[cfg_attr(windows, allow(dead_code))]
fn unix_candidates(etc_shells: &str, login: Option<&str>) -> Vec<PathBuf> {
    login
        .into_iter()
        .chain(etc_shells.lines())
        .map(str::trim)
        .filter(|line| line.starts_with('/'))
        .map(PathBuf::from)
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    !matches!(
                        name,
                        "nologin" | "false" | "true" | "git-shell" | "rbash" | "screen" | "tmux"
                    )
                })
        })
        .collect()
}

/// A macOS or Linux shell entry; on macOS known shells start as login shells.
#[cfg_attr(windows, allow(dead_code))]
fn unix_shell(path: &Path, macos: bool) -> Option<TerminalShell> {
    let name = path.file_name()?.to_str()?;
    let label = match name {
        "bash" => "Bash",
        "zsh" => "Zsh",
        "fish" => "Fish",
        "nu" => "Nushell",
        other => other,
    };
    let login = macos
        && matches!(
            name,
            "bash" | "zsh" | "fish" | "sh" | "ksh" | "mksh" | "dash" | "tcsh" | "nu"
        );
    Some(shell(name, label, path, if login { &["-l"] } else { &[] }))
}

#[cfg(windows)]
fn windows_shells() -> Vec<TerminalShell> {
    use crate::executables::resolve_terminal_executable as find;
    let mut shells = Vec::new();
    if let Some(pwsh) = find("pwsh") {
        shells.push(shell("pwsh", "PowerShell", &pwsh, &["-NoLogo"]));
    }
    if let Some(powershell) = find("powershell") {
        shells.push(shell(
            "powershell",
            "Windows PowerShell",
            &powershell,
            &["-NoLogo"],
        ));
    }
    if let Some(cmd) = find("cmd") {
        shells.push(shell("cmd", "Command Prompt", &cmd, &[]));
    }
    if let Some(bash) = git_bash() {
        shells.push(shell("git-bash", "Git Bash", &bash, &["--login", "-i"]));
    }
    if let Some(wsl) = find("wsl") {
        // The terminal starts in the Windows folder; wsl.exe opens the same folder in the distro.
        for distro in crate::wsl::registered_distros() {
            if valid_distro(&distro) {
                shells.push(TerminalShell {
                    id: format!("wsl:{distro}"),
                    label: format!("{distro} (WSL)"),
                    program: wsl.display().to_string(),
                    args: vec!["-d".to_owned(), distro],
                });
            }
        }
    }
    shells
}

/// Git for Windows' `bin\bash.exe`, found next to `git.exe` on PATH or in Program Files. Never
/// `System32\bash.exe`, which is the WSL launcher.
#[cfg(windows)]
fn git_bash() -> Option<PathBuf> {
    let beside_git = crate::executables::resolve_terminal_executable("git").and_then(|git| {
        // `<root>\cmd\git.exe` or `<root>\bin\git.exe`, or `<root>\mingw64\bin\git.exe`.
        git.ancestors()
            .skip(1)
            .take(3)
            .map(|root| root.join("bin").join("bash.exe"))
            .find(|bash| bash.is_file())
    });
    beside_git.or_else(|| {
        ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .flat_map(|root| {
                let root = PathBuf::from(root);
                [
                    root.join("Git").join("bin").join("bash.exe"),
                    root.join("Programs")
                        .join("Git")
                        .join("bin")
                        .join("bash.exe"),
                ]
            })
            .find(|bash| bash.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_candidates_put_login_shell_first_and_skip_non_shells() {
        let listed =
            "# comment\n/bin/sh\n/bin/bash\n/usr/sbin/nologin\n/usr/bin/git-shell\n\n/bin/zsh\n";
        let got = unix_candidates(listed, Some("/usr/bin/fish"));
        assert_eq!(
            got,
            ["/usr/bin/fish", "/bin/sh", "/bin/bash", "/bin/zsh"]
                .map(PathBuf::from)
                .to_vec()
        );
    }

    #[test]
    fn macos_shells_start_as_login_shells_and_linux_shells_do_not() {
        let mac = unix_shell(Path::new("/bin/zsh"), true).unwrap();
        assert_eq!((mac.id.as_str(), mac.label.as_str()), ("zsh", "Zsh"));
        assert_eq!(mac.args, ["-l"]);
        assert!(
            unix_shell(Path::new("/bin/bash"), false)
                .unwrap()
                .args
                .is_empty()
        );
        assert!(
            unix_shell(Path::new("/bin/csh"), true)
                .unwrap()
                .args
                .is_empty()
        );
    }

    #[test]
    fn a_wsl_folder_offers_only_its_distro_in_that_folder() {
        let shells = terminal_shells(Path::new(r"\\wsl.localhost\Ubuntu\home\me\app"));
        assert_eq!(shells.len(), 1);
        assert_eq!(shells[0].id, "wsl:Ubuntu");
        assert_eq!(shells[0].program, "wsl.exe");
        assert_eq!(shells[0].args, ["-d", "Ubuntu", "--cd", "/home/me/app"]);
        assert!(
            pick_terminal_shell(Path::new(r"\\wsl.localhost\Ubuntu\home"), Some("cmd")).is_err()
        );
    }

    #[test]
    fn unsafe_distro_names_are_refused() {
        assert!(wsl_folder_shell("-x", "/home").is_none());
        assert!(wsl_folder_shell("Ubu ntu", "/home").is_none());
        assert!(wsl_folder_shell("Ubuntu", "home").is_none());
    }

    #[test]
    fn this_computer_has_a_default_shell_and_a_missing_one_is_explained() {
        let dir = tempfile::tempdir().unwrap();
        let default = pick_terminal_shell(dir.path(), None).unwrap();
        assert!(!default.program.is_empty());
        let err = pick_terminal_shell(dir.path(), Some("no-such-shell")).unwrap_err();
        assert!(err.contains("Choose another shell"));
        assert_eq!(
            missing_message("wsl:Debian").split(" is").next(),
            Some("Debian (WSL)")
        );
    }
}
