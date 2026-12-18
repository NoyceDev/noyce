//! Platform-specific shell selection and PATH discovery without starting processes.

use std::path::Path;

/// Settings for every git Noyce runs in a project: no file-system monitor daemon and no
/// background gc or maintenance, which would outlive the command and keep the folder in use (a
/// worktree could then not be removed on Windows).
pub const GIT_NO_BACKGROUND: [&str; 6] = [
    "-c",
    "core.fsmonitor=false",
    "-c",
    "gc.autoDetach=false",
    "-c",
    "maintenance.autoDetach=false",
];

/// Builds a shell-free command line for the distro that owns a WSL repository.
///
/// # Errors
/// Rejects unsafe distro names and paths crossing into another distro.
pub fn wsl_workspace_argv(
    program: &str,
    dir: &Path,
    args: &[&str],
) -> std::io::Result<Option<(String, Vec<String>)>> {
    let Some((distro, linux)) = noyce_core::wsl::unc_to_linux(&dir.to_string_lossy()) else {
        return Ok(None);
    };
    if distro.starts_with('-')
        || !distro
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
    {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Invalid WSL distribution name",
        ));
    }
    let mut argv = vec![
        "-d".into(),
        distro.clone(),
        "--cd".into(),
        linux,
        "--exec".into(),
        "env".into(),
        "LC_ALL=C".into(),
        "GIT_TERMINAL_PROMPT=0".into(),
        "GIT_MERGE_AUTOEDIT=no".into(),
    ];
    if program == "git" && args.first() == Some(&"--no-pager") {
        argv.extend([
            "GIT_OPTIONAL_LOCKS=0".into(),
            "GIT_LITERAL_PATHSPECS=1".into(),
        ]);
    }
    argv.push(program.into());
    if program == "git" {
        argv.extend(GIT_NO_BACKGROUND.map(String::from));
    }
    for arg in args {
        let translated = if program == "git" && args.contains(&"worktree") {
            if let Some((target, path)) = noyce_core::wsl::unc_to_linux(arg) {
                if !target.eq_ignore_ascii_case(&distro) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "A worktree must stay in its repository's WSL distribution",
                    ));
                }
                path
            } else if arg.as_bytes().get(1) == Some(&b':')
                && matches!(arg.as_bytes().get(2), Some(b'/' | b'\\'))
            {
                crate::wsl::windows_to_wsl_path(arg).unwrap_or_else(|| (*arg).into())
            } else {
                (*arg).into()
            }
        } else {
            (*arg).into()
        };
        argv.push(translated);
    }
    Ok(Some(("wsl.exe".into(), argv)))
}

/// Uses Linux tools for WSL checkouts and native tools for native checkouts.
/// Does not start a stopped distro while inspecting a repository.
///
/// # Errors
/// Reports invalid targets and stopped or unavailable WSL distributions.
pub fn workspace_command(
    program: &str,
    dir: &Path,
    args: &[&str],
) -> std::io::Result<std::process::Command> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        if let Some((executable, argv)) = wsl_workspace_argv(program, dir, args)? {
            let distro = noyce_core::wsl::distro_of(&dir.to_string_lossy())
                .unwrap_or_default()
                .to_owned();
            if !crate::wsl::running_distros_recent()
                .iter()
                .any(|running| running.eq_ignore_ascii_case(&distro))
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::NotConnected,
                    format!(
                        "WSL distribution {distro} is stopped or unavailable. Start it, then retry."
                    ),
                ));
            }
            let mut command = std::process::Command::new(executable);
            command.args(argv).creation_flags(0x0800_0000);
            return Ok(command);
        }
    }
    let mut command = std::process::Command::new(program);
    if program == "git" {
        command.args(GIT_NO_BACKGROUND);
    }
    command.args(args).current_dir(dir);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

/// Spells a command output or managed checkout path in its repository's environment.
#[must_use]
pub fn path_in_workspace(workspace: &Path, path: &str) -> std::path::PathBuf {
    if let Some(distro) = noyce_core::wsl::distro_of(&workspace.to_string_lossy()) {
        let linux = crate::wsl::windows_to_wsl_path(path).unwrap_or_else(|| path.to_owned());
        if let Some(unc) = noyce_core::wsl::linux_to_unc(distro, &linux) {
            return unc.into();
        }
    }
    path.into()
}

/// Resolves the Windows spelling of a WSL-mounted Windows path for ownership checks.
#[must_use]
pub fn physical_workspace_path(path: &Path) -> std::path::PathBuf {
    if let Some((_, linux)) = noyce_core::wsl::unc_to_linux(&path.to_string_lossy())
        && let Some(rest) = linux.strip_prefix("/mnt/")
        && rest.as_bytes().get(1) == Some(&b'/')
        && rest.as_bytes()[0].is_ascii_alphabetic()
    {
        return format!(
            "{}:\\{}",
            rest[..1].to_ascii_uppercase(),
            rest[2..].replace('/', "\\")
        )
        .into();
    }
    path.into()
}

/// Resolves an installed official CLI executable path and leading arguments, if available.
#[must_use]
pub fn resolve_agent_executable(name: &str) -> Option<(String, Vec<String>)> {
    if !executable_available(name) {
        return None;
    }
    let (program, args) = agent_command(name);
    let candidate = Path::new(&program);
    if candidate.is_file() {
        return Some((program, args));
    }
    if let Some(paths) = std::env::var_os("PATH") {
        for directory in std::env::split_paths(&paths) {
            if let Some(found) = find_executable_in(&directory, name) {
                return Some((found.to_string_lossy().into_owned(), args));
            }
        }
    }
    Some((program, args))
}

/// Parent-session environment variables removed when launching Claude Code.
///
/// `CLAUDE_CODE_ENTRYPOINT` leaks in when Noyce is started from an editor terminal
/// (`claude-vscode`); the child then tags its transcript as an IDE chat and Noyce cannot link it.
pub const CLAUDE_PARENT_ENV_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SESSION_ID",
];

/// Builds a hidden, shell-free command for a known official coding-agent CLI.
#[must_use]
pub fn background_agent_command(name: &str) -> std::process::Command {
    let (program, args) = agent_command(name);
    let mut command = background_command(program);
    command.args(args);
    if matches!(name, "claude" | "claude-code") {
        for key in CLAUDE_PARENT_ENV_VARS {
            command.env_remove(key);
        }
    }
    command
}

/// Builds a shell-free background helper that cannot open a Windows console window.
#[must_use]
pub fn background_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let mut command = std::process::Command::new(program);
        command.creation_flags(0x0800_0000);
        command
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new(program)
    }
}

/// On Windows, hooks, the status line and the MCP server run through the windowless
/// `noyce-hook.exe` beside the engine when it is installed, so GUI agents never flash a console
/// window; elsewhere the engine runs them itself.
#[must_use]
pub fn hook_launcher(exe: &Path) -> std::path::PathBuf {
    let shim = exe.with_file_name("noyce-hook.exe");
    if cfg!(windows) && shim.is_file() {
        shim
    } else {
        exe.to_path_buf()
    }
}

/// Resolves official CLI executables, including Windows npm packages, without a shell.
#[must_use]
pub fn agent_command(name: &str) -> (String, Vec<String>) {
    if !on_path(name) {
        let installed = match name {
            "agy" => antigravity_cli(),
            "claude" => claude_cli(),
            "codex" => standard_cli(name),
            _ => None,
        };
        if let Some(binary) = installed {
            #[cfg(windows)]
            if let (Some(dir), Some(package)) = (binary.parent(), npm_package_name(name))
                && let Some(resolved) = resolve_windows_npm_or_binary(dir, package, name)
            {
                return resolved;
            }
            return (binary.to_string_lossy().into_owned(), Vec::new());
        }
    }
    #[cfg(windows)]
    if let (Some(paths), Some(package)) = (std::env::var_os("PATH"), npm_package_name(name)) {
        for prefix in std::env::split_paths(&paths) {
            if let Some(resolved) = resolve_windows_npm_or_binary(&prefix, package, name) {
                return resolved;
            }
        }
    }
    (name.to_owned(), Vec::new())
}

#[cfg(windows)]
fn npm_package_name(name: &str) -> Option<&'static str> {
    match name {
        "claude" => Some("@anthropic-ai/claude-code"),
        "codex" => Some("@openai/codex"),
        _ => None,
    }
}

#[cfg(windows)]
fn resolve_windows_npm_or_binary(
    prefix: &Path,
    package: &str,
    name: &str,
) -> Option<(String, Vec<String>)> {
    let native = prefix.join(format!("{name}.exe"));
    if native.is_file() {
        return Some((native.to_string_lossy().into_owned(), Vec::new()));
    }
    if prefix.join(format!("{name}.cmd")).is_file()
        && let Some(entry) = npm_entry_point(prefix, package, name)
    {
        let node = prefix.join("node.exe");
        return Some((
            if node.is_file() {
                node.to_string_lossy().into_owned()
            } else {
                "node.exe".into()
            },
            vec![entry.to_string_lossy().into_owned()],
        ));
    }
    None
}

#[cfg(any(windows, test))]
fn npm_entry_point(prefix: &Path, package: &str, name: &str) -> Option<std::path::PathBuf> {
    let package = package
        .split('/')
        .fold(prefix.join("node_modules"), |path, component| {
            path.join(component)
        });
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(package.join("package.json")).ok()?).ok()?;
    let bin = manifest.get("bin")?;
    let relative = bin.as_str().or_else(|| bin.get(name)?.as_str())?;
    let entry = std::path::absolute(package.join(relative)).ok()?;
    let resolved = entry.canonicalize().ok()?;
    (resolved.is_file() && resolved.starts_with(package.canonicalize().ok()?)).then_some(entry)
}

/// Checks PATH, official CLI installation directories, and Antigravity IDE.
#[must_use]
pub fn executable_available(name: &str) -> bool {
    on_path(name)
        || (name == "agy" && antigravity_cli().is_some())
        || (name == "claude" && claude_cli().is_some())
        || (name == "codex" && standard_cli(name).is_some())
        || (name == "antigravity" && (antigravity_cli().is_some() || antigravity_ide_available()))
}

/// Checks whether the Google Antigravity IDE or 2.0 app is installed on this system.
#[must_use]
pub fn antigravity_ide_available() -> bool {
    #[cfg(windows)]
    {
        if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
            let programs = std::path::PathBuf::from(local_appdata).join("Programs");
            // The 2.0 app installs as `Antigravity`, the IDE 1.x as `Antigravity IDE`.
            if ["Antigravity", "Antigravity IDE"]
                .iter()
                .any(|name| programs.join(name).join(format!("{name}.exe")).is_file())
            {
                return true;
            }
        }
        if let Some(prog_files) = std::env::var_os("ProgramFiles") {
            let path = std::path::PathBuf::from(prog_files)
                .join("Antigravity")
                .join("Antigravity.exe");
            if path.is_file() {
                return true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        for bundle in ["Antigravity.app", "Antigravity IDE.app"] {
            if std::path::Path::new("/Applications").join(bundle).exists() {
                return true;
            }
            if let Some(home) = std::env::var_os("HOME")
                && std::path::PathBuf::from(home)
                    .join("Applications")
                    .join(bundle)
                    .exists()
            {
                return true;
            }
        }
    }
    #[cfg(target_os = "linux")]
    {
        if std::path::Path::new("/usr/bin/antigravity").exists()
            || std::path::Path::new("/opt/Antigravity/antigravity").exists()
        {
            return true;
        }
    }
    let home = crate::user_home_dir();
    home.join(".gemini")
        .join("antigravity")
        .join("brain")
        .is_dir()
}

/// Resolves `adb`: PATH first, then `platform-tools` in `ANDROID_HOME`, `ANDROID_SDK_ROOT` or
/// the Android Studio default SDK folder, which Android Studio does not add to PATH.
#[must_use]
pub fn adb_executable() -> std::path::PathBuf {
    if on_path("adb") {
        return "adb".into();
    }
    let mut sdks: Vec<std::path::PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(std::env::var_os)
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .collect();
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        sdks.push(std::path::PathBuf::from(local).join("Android").join("Sdk"));
    }
    #[cfg(target_os = "macos")]
    sdks.push(
        crate::user_home_dir()
            .join("Library")
            .join("Android")
            .join("sdk"),
    );
    #[cfg(target_os = "linux")]
    sdks.push(crate::user_home_dir().join("Android").join("Sdk"));
    sdks.iter()
        .find_map(|sdk| find_executable_in(&sdk.join("platform-tools"), "adb"))
        .unwrap_or_else(|| "adb".into())
}

fn on_path(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|directory| executable_in(&directory, name))
    })
}

fn standard_cli(name: &str) -> Option<std::path::PathBuf> {
    let home = crate::user_home_dir();
    let mut dirs = vec![
        home.join(".local").join("bin"),
        home.join(".npm-global").join("bin"),
    ];
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            dirs.push(std::path::PathBuf::from(appdata).join("npm"));
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let local = std::path::PathBuf::from(local);
            dirs.push(local.join("Microsoft").join("WinGet").join("Links"));
            dirs.push(local.join("Programs").join(name));
        }
        dirs.push(home.join("scoop").join("shims"));
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(std::path::PathBuf::from("/opt/homebrew/bin"));
        dirs.push(std::path::PathBuf::from("/usr/local/bin"));
    }
    #[cfg(target_os = "linux")]
    {
        dirs.push(std::path::PathBuf::from("/usr/local/bin"));
    }
    dirs.into_iter()
        .find_map(|directory| find_executable_in(&directory, name))
}

fn antigravity_cli() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        let binary = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("agy")
            .join("bin")
            .join("agy.exe");
        let directory = binary.parent()?;
        (binary.is_file() && executable_in(directory, "agy")).then_some(binary)
    }
    #[cfg(not(windows))]
    {
        let home = std::path::PathBuf::from(std::env::var_os("HOME")?);
        for candidate in [
            home.join(".local").join("bin").join("agy"),
            home.join(".gemini").join("bin").join("agy"),
        ] {
            if candidate.is_file()
                && candidate
                    .parent()
                    .is_some_and(|dir| executable_in(dir, "agy"))
            {
                return Some(candidate);
            }
        }
        standard_cli("agy")
    }
}

/// Finds Claude Code outside PATH: the native installer, then the copy bundled with the Claude desktop app or standard CLI prefixes.
fn claude_cli() -> Option<std::path::PathBuf> {
    let file = if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    };
    let native = crate::user_home_dir().join(".local").join("bin").join(file);
    if native
        .parent()
        .is_some_and(|dir| executable_in(dir, "claude"))
    {
        return Some(native);
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) {
        // Windows desktop app layout: Claude-Data/<install>/claude-code/<version>/<build>/claude.exe.
        // The packaged (MSIX) app keeps it under Packages/Claude_*/LocalCache/Local when seen from outside.
        let children = |dir: &Path| {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
                .collect::<Vec<_>>()
        };
        let packaged = children(&local.join("Packages"))
            .into_iter()
            .filter(|package| {
                package
                    .file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("Claude_"))
            })
            .map(|package| package.join("LocalCache").join("Local").join("Claude-Data"));
        if let Some(found) = std::iter::once(local.join("Claude-Data"))
            .chain(packaged)
            .flat_map(|root| children(&root))
            .flat_map(|install| children(&install.join("claude-code")))
            .flat_map(|version| children(&version))
            .map(|build| build.join(file))
            .filter(|binary| binary.is_file())
            .max_by_key(|binary| binary.metadata().and_then(|m| m.modified()).ok())
        {
            return Some(found);
        }
    }
    standard_cli("claude")
}

/// Working folder for a helper that may leave a long-lived process behind, such as `adb` and its
/// server: the folder of the program itself, which that process keeps in use anyway, else the
/// system temp folder. Never the folder Noyce was started from, which it would keep from being
/// deleted on Windows.
#[must_use]
pub fn program_dir(program: &Path) -> std::path::PathBuf {
    let found = if program
        .parent()
        .is_some_and(|dir| !dir.as_os_str().is_empty())
    {
        Some(program.to_path_buf())
    } else {
        std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .find_map(|dir| find_executable_in(&dir, &program.to_string_lossy()))
        })
    };
    found
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
}

/// Finds `name` as an executable in `directory` (with Windows launcher extensions).
pub(crate) fn find_executable(directory: &Path, name: &str) -> Option<std::path::PathBuf> {
    find_executable_in(directory, name)
}

fn find_executable_in(directory: &Path, name: &str) -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        ["exe", "cmd", "bat", ""].iter().find_map(|extension| {
            let candidate = directory.join(if extension.is_empty() {
                name.to_owned()
            } else {
                format!("{name}.{extension}")
            });
            candidate.is_file().then_some(candidate)
        })
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::fs::PermissionsExt;
        let candidate = directory.join(name);
        candidate
            .metadata()
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
            .then_some(candidate)
    }
}

fn executable_in(directory: &Path, name: &str) -> bool {
    find_executable_in(directory, name).is_some()
}

/// Returns the interactive local shell and its startup arguments.
#[must_use]
pub fn terminal_shell() -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        ("powershell.exe".to_owned(), vec!["-NoLogo".to_owned()])
    }
    #[cfg(not(windows))]
    {
        (
            std::env::var("SHELL")
                .ok()
                .filter(|shell| !shell.is_empty())
                .unwrap_or_else(|| "/bin/sh".to_owned()),
            Vec::new(),
        )
    }
}

/// Resolves a native terminal executable on PATH or by an absolute path.
///
/// Windows script shims require their native interpreter to be selected explicitly.
#[must_use]
pub fn resolve_terminal_executable(name: &str) -> Option<std::path::PathBuf> {
    let path = Path::new(name);
    if path.is_absolute() {
        return terminal_executable(path).then(|| path.to_path_buf());
    }
    if !matches!(
        path.components().next(),
        Some(std::path::Component::Normal(_))
    ) || path.components().count() != 1
    {
        return None;
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|dir| dir.is_absolute())
        .find_map(|dir| {
            let candidate = dir.join(path);
            #[cfg(windows)]
            let candidate = if candidate.extension().is_none() {
                candidate.with_extension("exe")
            } else {
                candidate
            };
            terminal_executable(&candidate).then_some(candidate)
        })
}

fn terminal_executable(path: &Path) -> bool {
    #[cfg(windows)]
    {
        path.extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("com"))
            && path.is_file()
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn helpers_run_from_their_own_folder_never_the_callers() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(super::program_dir(&dir.path().join("adb")), dir.path());
        assert_eq!(
            super::program_dir(std::path::Path::new("noyce-missing-helper")),
            std::env::temp_dir()
        );
    }

    #[cfg(windows)]
    #[test]
    fn background_helpers_have_no_console_window() {
        let script = r#"
Add-Type -Name NoyceConsoleProbe -Namespace Tests -MemberDefinition '[System.Runtime.InteropServices.DllImport("kernel32.dll")] public static extern System.IntPtr GetConsoleWindow();'
[Tests.NoyceConsoleProbe]::GetConsoleWindow().ToInt64()
"#;
        let output = background_command("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .output()
            .expect("background helper");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "0");
    }

    #[test]
    fn wsl_repository_commands_use_the_owning_distro_and_keep_arguments_separate() {
        let repo = Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\dev\project space");
        let (program, args) =
            wsl_workspace_argv("gh", repo, &["issue", "list", "--search", "a; echo unsafe"])
                .expect("valid target")
                .expect("WSL");
        assert_eq!(program, "wsl.exe");
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--cd", "/home/dev/project space"])
        );
        assert_eq!(args.last().map(String::as_str), Some("a; echo unsafe"));
        assert!(
            !args
                .iter()
                .any(|arg| arg == "sh" || arg.contains("safe.directory"))
        );
    }

    /// No git Noyce runs in a project starts a daemon that would keep the folder in use.
    #[test]
    fn git_in_a_project_never_starts_background_daemons() {
        let dir = tempfile::tempdir().expect("dir");
        let command = workspace_command("git", dir.path(), &["status"]).expect("git");
        let args: Vec<_> = command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[..6], GIT_NO_BACKGROUND);
        assert_eq!(args[6..], ["status"]);
        let (_, argv) = wsl_workspace_argv(
            "git",
            Path::new(r"\\wsl$\Ubuntu\repo"),
            &["--no-pager", "status"],
        )
        .expect("valid")
        .expect("WSL");
        let git = argv.iter().position(|arg| arg == "git").expect("git");
        assert_eq!(argv[git + 1..git + 7], GIT_NO_BACKGROUND);
        assert!(argv.iter().any(|arg| arg == "GIT_OPTIONAL_LOCKS=0"));
    }

    #[test]
    fn native_commands_stay_native_and_cross_distro_worktree_paths_are_rejected() {
        assert!(
            wsl_workspace_argv("git", Path::new("native-project"), &["status"])
                .expect("native")
                .is_none()
        );
        assert!(
            wsl_workspace_argv(
                "git",
                Path::new(r"\\wsl$\Ubuntu\repo"),
                &["worktree", "add", r"\\wsl$\Debian\other"]
            )
            .is_err()
        );
    }
    #[test]
    fn background_metadata_commands_remove_only_proven_parent_context() {
        let command = super::background_agent_command("claude");
        let removed: Vec<_> = command
            .get_envs()
            .filter_map(|(key, value)| {
                value
                    .is_none()
                    .then_some(key.to_string_lossy().into_owned())
            })
            .collect();
        assert_eq!(
            removed,
            [
                "CLAUDECODE",
                "CLAUDE_CODE_CHILD_SESSION",
                "CLAUDE_CODE_ENTRYPOINT",
                "CLAUDE_CODE_SESSION_ID"
            ]
        );
    }
    use super::*;

    #[test]
    fn agy_standard_install_works_without_path_entry() {
        const CHILD: &str = "NOYCE_TEST_AGY_INSTALL";
        if let Some(root) = std::env::var_os(CHILD) {
            let root = std::path::PathBuf::from(root);
            let expected = if cfg!(windows) {
                root.join("agy").join("bin").join("agy.exe")
            } else {
                root.join(".local").join("bin").join("agy")
            };
            assert!(executable_available("agy"));
            assert_eq!(
                agent_command("agy"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            assert!(!executable_available("missing-noyce-test-executable"));
            return;
        }
        let root = tempfile::tempdir().expect("install root");
        let directory = if cfg!(windows) {
            root.path().join("agy").join("bin")
        } else {
            root.path().join(".local").join("bin")
        };
        std::fs::create_dir_all(&directory).expect("bin directory");
        let binary = directory.join(if cfg!(windows) { "agy.exe" } else { "agy" });
        std::fs::write(&binary, "fixture").expect("binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
                .expect("executable");
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::agy_standard_install_works_without_path_entry",
            ])
            .env(CHILD, root.path())
            .env("LOCALAPPDATA", root.path())
            .env("HOME", root.path())
            .env("PATH", root.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn claude_bundled_with_desktop_app_is_found_without_path_entry() {
        const CHILD: &str = "NOYCE_TEST_CLAUDE_BUNDLE";
        if let Some(root) = std::env::var_os(CHILD) {
            let expected = std::path::PathBuf::from(root)
                .join("Claude-Data")
                .join("claude_x")
                .join("claude-code")
                .join("2.1.321")
                .join("build")
                .join("claude.exe");
            assert!(executable_available("claude"));
            assert_eq!(
                agent_command("claude"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            return;
        }
        if !cfg!(windows) {
            return;
        }
        let root = tempfile::tempdir().expect("root");
        let build = root
            .path()
            .join("Claude-Data")
            .join("claude_x")
            .join("claude-code")
            .join("2.1.321")
            .join("build");
        std::fs::create_dir_all(&build).expect("build dir");
        std::fs::write(build.join("claude.exe"), "fixture").expect("binary");
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::claude_bundled_with_desktop_app_is_found_without_path_entry",
            ])
            .env(CHILD, root.path())
            .env("LOCALAPPDATA", root.path())
            .env("USERPROFILE", root.path())
            .env("HOME", root.path())
            .env("PATH", root.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn claude_bundled_with_packaged_desktop_app_is_found() {
        const CHILD: &str = "NOYCE_TEST_CLAUDE_PACKAGE";
        let build = |root: &Path| {
            root.join("Packages")
                .join("Claude_pzs8sxrjxfjjc")
                .join("LocalCache")
                .join("Local")
                .join("Claude-Data")
                .join("claude_x")
                .join("claude-code")
                .join("2.1.321")
                .join("build")
        };
        if let Some(root) = std::env::var_os(CHILD) {
            let expected = build(Path::new(&root)).join("claude.exe");
            assert_eq!(
                agent_command("claude"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            return;
        }
        if !cfg!(windows) {
            return;
        }
        let root = tempfile::tempdir().expect("root");
        std::fs::create_dir_all(build(root.path())).expect("build dir");
        std::fs::write(build(root.path()).join("claude.exe"), "fixture").expect("binary");
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::claude_bundled_with_packaged_desktop_app_is_found",
            ])
            .env(CHILD, root.path())
            .env("LOCALAPPDATA", root.path())
            .env("USERPROFILE", root.path())
            .env("HOME", root.path())
            .env("PATH", root.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn path_discovery_requires_an_existing_executable() {
        let current = std::env::current_exe().expect("test executable");
        assert!(executable_in(
            current.parent().expect("parent"),
            current.file_name().expect("name").to_str().expect("utf8")
        ));
        assert!(!executable_in(
            current.parent().expect("parent"),
            "missing-noyce-test-executable"
        ));
    }

    #[test]
    fn npm_entry_point_uses_node_without_a_command_shell() {
        let prefix = tempfile::tempdir().expect("prefix");
        let package = prefix
            .path()
            .join("node_modules")
            .join("@example")
            .join("agent");
        std::fs::create_dir_all(package.join("bin")).expect("package");
        std::fs::write(
            package.join("package.json"),
            r#"{"bin":{"agent":"bin/agent.js"}}"#,
        )
        .expect("manifest");
        std::fs::write(package.join("bin").join("agent.js"), "// fixture").expect("entry");
        let entry = npm_entry_point(prefix.path(), "@example/agent", "agent").expect("entry point");
        assert_eq!(entry, package.join("bin").join("agent.js"));
        std::fs::write(package.join("package.json"), "broken JSON").expect("manifest");
        assert!(npm_entry_point(prefix.path(), "@example/agent", "agent").is_none());
    }

    #[test]
    fn resolve_agent_executable_returns_none_when_missing_and_path_when_present() {
        assert!(resolve_agent_executable("missing-noyce-test-executable").is_none());
        let current = std::env::current_exe().expect("test executable");
        let dir = current.parent().expect("parent");
        let stem = current.file_stem().expect("stem").to_string_lossy();
        const CHILD: &str = "NOYCE_TEST_RESOLVE_EXE";
        if let Some(target) = std::env::var_os(CHILD) {
            let target = target.to_string_lossy();
            let resolved = resolve_agent_executable(&target).expect("resolved");
            assert!(
                resolved.0.contains(target.as_ref()),
                "expected {} to contain {}",
                resolved.0,
                target
            );
            return;
        }
        let status = std::process::Command::new(&current)
            .args([
                "--exact",
                "executables::tests::resolve_agent_executable_returns_none_when_missing_and_path_when_present",
            ])
            .env(CHILD, stem.as_ref())
            .env("PATH", dir)
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn codex_standard_install_works_without_path_entry() {
        const CHILD: &str = "NOYCE_TEST_CODEX_INSTALL";
        if let Some(root) = std::env::var_os(CHILD) {
            let root = std::path::PathBuf::from(root);
            let expected = root.join(".local").join("bin").join(if cfg!(windows) {
                "codex.exe"
            } else {
                "codex"
            });
            assert!(executable_available("codex"));
            assert_eq!(
                agent_command("codex"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            assert_eq!(
                resolve_agent_executable("codex"),
                Some((expected.to_string_lossy().into_owned(), vec![]))
            );
            return;
        }
        let root = tempfile::tempdir().expect("install root");
        let empty_path = tempfile::tempdir().expect("empty path");
        let directory = root.path().join(".local").join("bin");
        std::fs::create_dir_all(&directory).expect("bin directory");
        let binary = directory.join(if cfg!(windows) { "codex.exe" } else { "codex" });
        std::fs::write(&binary, "fixture").expect("binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
                .expect("executable");
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::codex_standard_install_works_without_path_entry",
            ])
            .env(CHILD, root.path())
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("LOCALAPPDATA", root.path())
            .env("APPDATA", root.path())
            .env("PATH", empty_path.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn claude_standard_install_works_without_path_entry() {
        const CHILD: &str = "NOYCE_TEST_CLAUDE_STD_INSTALL";
        if let Some(root) = std::env::var_os(CHILD) {
            let root = std::path::PathBuf::from(root);
            let expected = root.join(".npm-global").join("bin").join(if cfg!(windows) {
                "claude.exe"
            } else {
                "claude"
            });
            assert!(executable_available("claude"));
            assert_eq!(
                agent_command("claude"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            return;
        }
        let root = tempfile::tempdir().expect("install root");
        let empty_path = tempfile::tempdir().expect("empty path");
        let directory = root.path().join(".npm-global").join("bin");
        std::fs::create_dir_all(&directory).expect("bin directory");
        let binary = directory.join(if cfg!(windows) {
            "claude.exe"
        } else {
            "claude"
        });
        std::fs::write(&binary, "fixture").expect("binary");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
                .expect("executable");
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::claude_standard_install_works_without_path_entry",
            ])
            .env(CHILD, root.path())
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("LOCALAPPDATA", root.path())
            .env("APPDATA", root.path())
            .env("PATH", empty_path.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn adb_is_found_in_android_home_when_not_on_path() {
        const CHILD: &str = "NOYCE_TEST_ADB_SDK";
        let adb = |sdk: &Path| {
            sdk.join("platform-tools")
                .join(if cfg!(windows) { "adb.exe" } else { "adb" })
        };
        if let Some(sdk) = std::env::var_os(CHILD) {
            assert_eq!(adb_executable(), adb(Path::new(&sdk)));
            return;
        }
        let sdk = tempfile::tempdir().expect("sdk");
        let empty = tempfile::tempdir().expect("empty");
        std::fs::create_dir_all(sdk.path().join("platform-tools")).expect("platform-tools");
        std::fs::write(adb(sdk.path()), "fixture").expect("adb");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(adb(sdk.path()), std::fs::Permissions::from_mode(0o700))
                .expect("executable");
        }
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::adb_is_found_in_android_home_when_not_on_path",
            ])
            .env(CHILD, sdk.path())
            .env("ANDROID_HOME", sdk.path())
            .env_remove("ANDROID_SDK_ROOT")
            .env("PATH", empty.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
        // Nothing anywhere: fall back to the bare name so the caller reports it missing.
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", "executables::tests::adb_falls_back_to_bare_name"])
            .env("NOYCE_TEST_ADB_NONE", "1")
            .env("ANDROID_HOME", empty.path())
            .env_remove("ANDROID_SDK_ROOT")
            .env("LOCALAPPDATA", empty.path())
            .env("HOME", empty.path())
            .env("USERPROFILE", empty.path())
            .env("PATH", empty.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }

    #[test]
    fn adb_falls_back_to_bare_name() {
        if std::env::var_os("NOYCE_TEST_ADB_NONE").is_some() {
            assert_eq!(adb_executable(), Path::new("adb"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn agy_gemini_bin_install_works_without_path_entry() {
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "NOYCE_TEST_AGY_GEMINI_BIN";
        if let Some(root) = std::env::var_os(CHILD) {
            let expected = std::path::PathBuf::from(root)
                .join(".gemini")
                .join("bin")
                .join("agy");
            assert!(executable_available("agy"));
            assert_eq!(
                agent_command("agy"),
                (expected.to_string_lossy().into_owned(), vec![])
            );
            return;
        }
        let root = tempfile::tempdir().expect("install root");
        let empty_path = tempfile::tempdir().expect("empty path");
        let directory = root.path().join(".gemini").join("bin");
        std::fs::create_dir_all(&directory).expect("bin directory");
        let binary = directory.join("agy");
        std::fs::write(&binary, "fixture").expect("binary");
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
            .expect("executable");
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "executables::tests::agy_gemini_bin_install_works_without_path_entry",
            ])
            .env(CHILD, root.path())
            .env("HOME", root.path())
            .env("PATH", empty_path.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
    }
}
