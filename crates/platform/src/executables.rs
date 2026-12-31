//! Platform-specific shell selection and PATH discovery without starting processes.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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

/// The program this process runs, where it was when the process first asked. `main` asks at once.
///
/// An update puts a new program in that place while this one runs. Linux then answers
/// `current_exe` with where the old file went, which is soon gone: a daemon that asked again could
/// start nothing of its own until somebody restarted it.
///
/// # Errors
/// Returns an error in words for the person when no program is there any more.
pub fn own_program() -> std::io::Result<PathBuf> {
    static AT_START: OnceLock<PathBuf> = OnceLock::new();
    let program = match AT_START.get() {
        Some(program) => program,
        None => {
            let now = std::env::current_exe()?;
            AT_START.get_or_init(|| now)
        }
    };
    still_there(program)
}

fn still_there(program: &Path) -> std::io::Result<PathBuf> {
    if program.is_file() {
        return Ok(program.to_path_buf());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        "Noyce was updated or moved while it was running. Restart Noyce, then try again.",
    ))
}

/// Runs the program that is now in this one's place, with the same arguments. On Linux and macOS
/// it takes over this process, so a service manager sees no stop and the agents that Noyce
/// started run on. Windows cannot do that: there it starts on its own, and the caller ends.
///
/// # Errors
/// Returns an error when there is no program or it could not be started.
pub fn start_again() -> std::io::Result<()> {
    let mut command = background_command(own_program()?);
    command.args(std::env::args_os().skip(1));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        Err(command.exec())
    }
    #[cfg(not(unix))]
    {
        command
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(drop)
    }
}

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
    locate_agent(name)?;
    Some(agent_command(name))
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
    // A test binary that found no fake agent starts one that cannot exist, so the bare name
    // never reaches the agent installed on this computer through PATH.
    let program = if noyce_core::env::in_test_binary() && locate_agent(name).is_none() {
        noyce_core::env::home_dir()
            .join("no-agents-in-tests")
            .join(&program)
            .to_string_lossy()
            .into_owned()
    } else {
        program
    };
    let mut command = background_command(program);
    command.args(args);
    if let Some(path) = agent_child_path(name) {
        command.env("PATH", path);
    }
    if let Some((key, value)) = agent_sign_in_env(name) {
        command.env(key, value);
    }
    if matches!(name, "claude" | "claude-code") {
        for key in CLAUDE_PARENT_ENV_VARS {
            command.env_remove(key);
        }
    }
    command
}

/// The variable an agent needs to find a sign-in made over SSH, when Noyce itself does not run
/// over SSH (a systemd service on a server). `None` where it is not needed: on Windows and macOS,
/// over SSH, with a screen (the agent's sign-in is in the desktop's keyring), without such a
/// sign-in, and for agents that find it anyway ([`noyce_core::agent_cli::SshSignIn`]).
#[must_use]
pub fn agent_sign_in_env(name: &str) -> Option<(&'static str, &'static str)> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    sign_in_env_in(name, &crate::user_home_dir(), |key| {
        std::env::var_os(key).is_some_and(|value| !value.is_empty())
    })
}

fn sign_in_env_in(
    name: &str,
    home: &Path,
    set: impl Fn(&str) -> bool,
) -> Option<(&'static str, &'static str)> {
    use noyce_core::agent_cli::SshSignIn;
    let SshSignIn::OnlyOverSsh(folder, file) = noyce_core::agent_cli::find(name)?.ssh_sign_in
    else {
        return None;
    };
    if [
        "SSH_TTY",
        "SSH_CONNECTION",
        "SSH_CLIENT",
        "DISPLAY",
        "WAYLAND_DISPLAY",
    ]
    .into_iter()
    .any(set)
    {
        return None;
    }
    let folder = folder
        .iter()
        .fold(home.to_path_buf(), |path, part| path.join(part));
    let signed_in = std::fs::read_dir(folder).ok()?.flatten().any(|entry| {
        entry.file_name().to_string_lossy().starts_with(file)
            && entry.metadata().is_ok_and(|meta| meta.len() > 0)
    });
    // Any value does; this one names no terminal that something could write to.
    signed_in.then_some(("SSH_TTY", "/dev/null"))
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

/// The OS family of this computer, for install commands and install folders.
#[must_use]
pub const fn current_os() -> noyce_core::agent_cli::TargetOs {
    if cfg!(windows) {
        noyce_core::agent_cli::TargetOs::Windows
    } else if cfg!(target_os = "macos") {
        noyce_core::agent_cli::TargetOs::MacOs
    } else {
        noyce_core::agent_cli::TargetOs::Linux
    }
}

/// The program an agent name stands for: `antigravity` is the `agy` CLI (never the IDE),
/// `claude-code` is `claude`. Other names are kept.
fn program_name(name: &str) -> &str {
    noyce_core::agent_cli::find(name).map_or(name, |cli| cli.binary)
}

/// Where an agent CLI is on this computer: PATH first, then every folder its installers use
/// (`noyce_core::agent_cli::install_dirs`), then nvm's default Node folder, then (Windows) the
/// copy bundled with the Claude desktop app. Other programs are looked up on PATH only.
#[must_use]
pub fn locate_agent(name: &str) -> Option<std::path::PathBuf> {
    let program = program_name(name);
    if noyce_core::agent_cli::find(program).is_none() {
        return on_path_at(program);
    }
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain(install_dirs_for(program))
        .chain(std::iter::once_with(nvm_default_bin).flatten())
        // A test binary finds only fake agents in folders it made, never the agents installed on
        // this computer, which would read and write the person's own agent folders.
        .filter_map(noyce_core::env::user_path)
        .find_map(|directory| find_executable_in(&directory, program))
        .or_else(|| claude_desktop_bundle(program))
}

/// The folders, in search order, that installers put `program` in on this computer.
fn install_dirs_for(program: &str) -> Vec<std::path::PathBuf> {
    use noyce_core::agent_cli::Base;
    let home = crate::user_home_dir();
    let env_dir = noyce_core::env::user_dir;
    noyce_core::agent_cli::install_dirs(current_os())
        .iter()
        .filter_map(|entry| {
            let base = match entry.base {
                Base::Home => home.clone(),
                Base::AppData => env_dir("APPDATA")?,
                Base::LocalAppData => env_dir("LOCALAPPDATA")?,
                Base::Root => std::path::PathBuf::new(),
            };
            let relative = entry.path.replace("{binary}", program);
            Some(relative.split('/').fold(base, |path, part| {
                if part.is_empty() {
                    if path.as_os_str().is_empty() {
                        std::path::PathBuf::from("/")
                    } else {
                        path
                    }
                } else {
                    path.join(part)
                }
            }))
        })
        .collect()
}

/// `bin` of nvm's default Node (`$NVM_DIR` or `~/.nvm`), where `npm install -g` puts CLIs.
fn nvm_default_bin() -> Option<std::path::PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let root =
        noyce_core::env::user_dir("NVM_DIR").unwrap_or_else(|| crate::user_home_dir().join(".nvm"));
    let versions = root.join("versions").join("node");
    let installed: Vec<String> = std::fs::read_dir(&versions)
        .ok()?
        .flatten()
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .collect();
    let alias = std::fs::read_to_string(root.join("alias").join("default")).ok();
    let version = noyce_core::agent_cli::nvm_default_version(&installed, alias.as_deref())?;
    Some(versions.join(version).join("bin"))
}

/// PATH for an agent's child process: `None` (this process's PATH as it is) when it already has
/// the CLI's folder anywhere, so the person's own order (pyenv, nvm or asdf shims first) still
/// wins; otherwise that folder first, so an npm CLI's `#!/usr/bin/env node` finds the Node
/// installed beside it rather than an older one elsewhere on PATH. `None` too when the CLI is not
/// found.
#[must_use]
pub fn agent_child_path(name: &str) -> Option<std::ffi::OsString> {
    let folder = locate_agent(name)?.parent()?.to_path_buf();
    let current: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    if current.contains(&folder) {
        return None;
    }
    std::env::join_paths(std::iter::once(folder).chain(current)).ok()
}

/// Resolves official CLI executables, including npm packages, without a shell: the absolute
/// path when the CLI is found, the bare name otherwise (the caller reports it missing).
#[must_use]
pub fn agent_command(name: &str) -> (String, Vec<String>) {
    let program = program_name(name);
    let Some(binary) = locate_agent(program) else {
        return (program.to_owned(), Vec::new());
    };
    #[cfg(windows)]
    if let (Some(dir), Some(package)) = (
        binary.parent(),
        noyce_core::agent_cli::find(program).and_then(|cli| cli.npm_package),
    ) && let Some(resolved) = resolve_windows_npm_or_binary(dir, package, program)
    {
        return resolved;
    }
    (binary.to_string_lossy().into_owned(), Vec::new())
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

/// Whether a program is installed: PATH for any program, plus the install folders for an agent
/// CLI. `antigravity` means the `agy` CLI; the IDE is [`antigravity_ide_available`].
#[must_use]
pub fn executable_available(name: &str) -> bool {
    locate_agent(name).is_some()
}

/// Checks whether the Google Antigravity IDE or 2.0 app is installed on this system.
#[must_use]
pub fn antigravity_ide_available() -> bool {
    #[cfg(windows)]
    {
        if let Some(local_appdata) = noyce_core::env::user_dir("LOCALAPPDATA") {
            let programs = local_appdata.join("Programs");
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
            if crate::user_home_dir()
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
    if let Some(local) = noyce_core::env::user_dir("LOCALAPPDATA") {
        sdks.push(local.join("Android").join("Sdk"));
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

/// A program that is no agent: PATH first, then the install folders Homebrew, winget and Scoop
/// use, then `more`. A desktop app often gets a PATH without those.
pub(crate) fn locate_program(
    name: &str,
    more: Vec<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    on_path_at(name).or_else(|| {
        install_dirs_for(name)
            .into_iter()
            .chain(more)
            .filter_map(noyce_core::env::user_path)
            .find_map(|directory| find_executable_in(&directory, name))
    })
}

fn on_path_at(name: &str) -> Option<std::path::PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|directory| !directory.as_os_str().is_empty())
        .find_map(|directory| find_executable_in(&directory, name))
}

pub(crate) fn on_path(name: &str) -> bool {
    on_path_at(name).is_some()
}

/// Claude Code bundled with the Windows Claude desktop app (`Claude-Data/<install>/claude-code/
/// <version>/<build>/claude.exe`, or under `Packages/Claude_*/LocalCache/Local` for the
/// packaged app), newest first.
fn claude_desktop_bundle(program: &str) -> Option<std::path::PathBuf> {
    if program != "claude" || !cfg!(windows) {
        return None;
    }
    let local = noyce_core::env::user_dir("LOCALAPPDATA")?;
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
    std::iter::once(local.join("Claude-Data"))
        .chain(packaged)
        .flat_map(|root| children(&root))
        .flat_map(|install| children(&install.join("claude-code")))
        .flat_map(|version| children(&version))
        .map(|build| build.join("claude.exe"))
        .filter(|binary| binary.is_file())
        .max_by_key(|binary| binary.metadata().and_then(|m| m.modified()).ok())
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

#[cfg(test)]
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

/// The program to start for a command as it is typed in a shell. Windows starts `npm` only by
/// its full name, `npm.cmd`; other names, and all of them elsewhere, are found on their own.
#[must_use]
pub fn resolve_command(name: &str) -> std::path::PathBuf {
    let path = Path::new(name);
    if !cfg!(windows) || path.extension().is_some() || path.components().count() != 1 {
        return path.to_path_buf();
    }
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|dirs| std::env::split_paths(&dirs).collect::<Vec<_>>())
        .flat_map(|dir| ["exe", "com", "cmd", "bat"].map(|ext| dir.join(path).with_extension(ext)))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| path.to_path_buf())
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

/// Whether the agent `program` at `path` lacks the helper it runs commands with
/// ([`noyce_core::agent_cli::AgentCli::helper`]). An older version that never names the helper
/// does not need it.
#[must_use]
pub fn helper_missing(program: &str, path: &Path) -> bool {
    use std::io::Read as _;
    let Some(helper) = noyce_core::agent_cli::find(program).and_then(|cli| cli.helper) else {
        return false;
    };
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let file = format!("{helper}{}", std::env::consts::EXE_SUFFIX);
    if [path, &real]
        .iter()
        .any(|p| p.with_file_name(&file).exists())
    {
        return false;
    }
    let Ok(mut program) = std::fs::File::open(&real) else {
        return false;
    };
    let (mut seen, mut chunk) = (Vec::new(), vec![0_u8; 65_536]);
    let mut first = true;
    loop {
        let read = match program.read(&mut chunk) {
            Ok(0) | Err(_) => return false,
            Ok(read) => read,
        };
        seen.extend_from_slice(&chunk[..read]);
        if std::mem::take(&mut first) && seen.starts_with(b"#!") {
            return false;
        }
        if seen.windows(helper.len()).any(|w| w == helper.as_bytes()) {
            return true;
        }
        // Keep the end: the name can straddle two reads.
        seen.drain(..seen.len().saturating_sub(helper.len()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_program_that_is_gone_says_that_noyce_needs_a_restart() {
        let dir = tempfile::tempdir().expect("tempdir");
        let program = dir.path().join("noyce");
        std::fs::write(&program, "old").expect("program");
        assert_eq!(super::still_there(&program).expect("there"), program);
        std::fs::remove_file(&program).expect("removed");
        let why = super::still_there(&program).expect_err("gone").to_string();
        assert!(why.contains("Restart Noyce"), "{why}");
        std::fs::write(&program, "new").expect("replaced");
        assert_eq!(super::still_there(&program).expect("there again"), program);
    }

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

    /// A test binary never finds or starts an agent installed on this computer: one on PATH
    /// outside the temp folder is ignored, and one in a temp folder (a test's fake) is found.
    #[test]
    fn a_test_binary_sees_only_fake_agents_in_temp_folders() {
        const CHILD: &str = "NOYCE_TEST_ONLY_FAKE_AGENTS";
        let file = if cfg!(windows) {
            "claude.cmd"
        } else {
            "claude"
        };
        if let Some(fake) = std::env::var_os(CHILD) {
            let fake = std::path::PathBuf::from(fake);
            assert_eq!(locate_agent("claude"), Some(fake.join(file)));
            assert!(locate_agent("codex").is_none());
            let codex = background_agent_command("codex");
            let program = std::path::Path::new(codex.get_program());
            assert!(
                program.is_absolute() && !program.exists(),
                "{}",
                program.display()
            );
            return;
        }
        let write = |dir: &Path| {
            std::fs::create_dir_all(dir).expect("dir");
            for name in [file, if cfg!(windows) { "codex.cmd" } else { "codex" }] {
                let path = dir.join(name);
                std::fs::write(&path, "fixture").expect("cli");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt as _;
                    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
                        .expect("mode");
                }
            }
        };
        // "Installed": outside the temp folder (beside the build), first on PATH, with both agents.
        let installed = std::env::current_exe()
            .expect("exe")
            .parent()
            .and_then(Path::parent)
            .expect("build folder")
            .join(format!("installed-agents-{}", std::process::id()));
        write(&installed);
        let fake = tempfile::tempdir().expect("fake");
        write(fake.path());
        std::fs::remove_file(
            fake.path()
                .join(if cfg!(windows) { "codex.cmd" } else { "codex" }),
        )
        .expect("only claude is faked");
        let path = std::env::join_paths([installed.as_path(), fake.path()]).expect("path");
        let status = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "executables::tests::a_test_binary_sees_only_fake_agents_in_temp_folders",
            ])
            .env(CHILD, fake.path())
            .env("PATH", path)
            .status()
            .expect("isolated test");
        let _ = std::fs::remove_dir_all(&installed);
        assert!(status.success());
    }

    /// Every agent CLI, in every per-user folder its installers use on this OS (nvm's default
    /// Node folder included), is found with a PATH that holds nothing, and resolves to its
    /// absolute path with its folder put first on the child's PATH. An empty home finds none.
    #[test]
    fn every_agent_is_found_in_every_install_folder_with_an_empty_path() {
        const CHILD: &str = "NOYCE_TEST_AGENT_ROW";
        if let Some(row) = std::env::var_os(CHILD) {
            let row = row.to_string_lossy().into_owned();
            let (name, expected) = row.split_once('|').expect("row");
            let cli = noyce_core::agent_cli::find(name).expect("agent");
            for id in [cli.provider, cli.agent, cli.binary] {
                if expected.is_empty() {
                    assert!(!executable_available(id), "{id} found in an empty home");
                    assert_eq!(agent_command(id).0, cli.binary);
                } else {
                    assert!(executable_available(id), "{id} not found at {expected}");
                    assert_eq!(agent_command(id), (expected.to_owned(), vec![]), "{id}");
                    let path = agent_child_path(id).expect("child PATH");
                    let first = std::env::split_paths(&path).next().expect("first");
                    assert_eq!(first, Path::new(expected).parent().expect("folder"));
                }
            }
            return;
        }
        let file = |binary: &str| {
            if cfg!(windows) {
                format!("{binary}.exe")
            } else {
                binary.to_owned()
            }
        };
        let mut folders: Vec<(&str, Vec<&str>)> = vec![
            ("home", vec![".local", "bin"]),
            ("home", vec![".bun", "bin"]),
            ("home", vec![".npm-global", "bin"]),
            ("home", vec![".gemini", "bin"]),
            ("home", vec![".opencode", "bin"]),
        ];
        if cfg!(windows) {
            folders.extend([
                ("appdata", vec!["npm"]),
                ("local", vec!["agy", "bin"]),
                ("home", vec!["scoop", "shims"]),
            ]);
        } else {
            folders.extend([
                ("home", vec![".claude", "local"]),
                ("home", vec![".nvm", "versions", "node", "v22.4.1", "bin"]),
            ]);
        }
        let run = |root: &Path, row: String| {
            let empty = tempfile::tempdir().expect("empty path");
            std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "executables::tests::every_agent_is_found_in_every_install_folder_with_an_empty_path",
                ])
                .env(CHILD, row)
                .env("HOME", root)
                .env("USERPROFILE", root)
                .env("APPDATA", root.join("appdata"))
                .env("LOCALAPPDATA", root.join("local"))
                .env_remove("NVM_DIR")
                .env("PATH", empty.path())
                .status()
                .expect("isolated test")
                .success()
        };
        let mut failed = Vec::new();
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            let root = tempfile::tempdir().expect("root");
            if !run(root.path(), format!("{}|", cli.binary)) {
                failed.push(format!("{} in an empty home", cli.binary));
            }
            for (base, parts) in &folders {
                let root = tempfile::tempdir().expect("root");
                let start = match *base {
                    "appdata" => root.path().join("appdata"),
                    "local" => root.path().join("local"),
                    _ => root.path().to_path_buf(),
                };
                let folder = parts.iter().fold(start, |path, part| path.join(part));
                std::fs::create_dir_all(&folder).expect("folder");
                if parts.contains(&".nvm") {
                    let alias = root.path().join(".nvm").join("alias");
                    std::fs::create_dir_all(&alias).expect("alias");
                    std::fs::write(alias.join("default"), "22\n").expect("default");
                }
                let binary = folder.join(file(cli.binary));
                std::fs::write(&binary, "fixture").expect("binary");
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700))
                        .expect("executable");
                }
                let row = format!("{}|{}", cli.binary, binary.to_string_lossy());
                if !run(root.path(), row) {
                    failed.push(format!("{} in {}", cli.binary, parts.join("/")));
                }
            }
        }
        assert!(failed.is_empty(), "not resolved: {failed:?}");
    }

    /// Inside an agent session the person's PATH order wins (their pyenv, nvm or asdf shims
    /// before a python or node installed elsewhere): a CLI whose folder is on PATH, even after
    /// the shims, leaves PATH as it is; only an install folder off PATH is added.
    #[test]
    fn an_agent_keeps_the_persons_path_order() {
        const CHILD: &str = "NOYCE_TEST_PATH_ORDER";
        if let Some(expected) = std::env::var_os(CHILD) {
            let got = agent_child_path("claude");
            assert_eq!(got, (!expected.is_empty()).then_some(expected));
            return;
        }
        let run = |root: &Path, path: &std::ffi::OsStr, expected: &std::ffi::OsStr| {
            std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "executables::tests::an_agent_keeps_the_persons_path_order",
                ])
                .env(CHILD, expected)
                .env("HOME", root)
                .env("USERPROFILE", root)
                .env("APPDATA", root.join("appdata"))
                .env("LOCALAPPDATA", root.join("local"))
                .env_remove("NVM_DIR")
                .env("PATH", path)
                .status()
                .expect("isolated test")
                .success()
        };
        let install = |folder: &Path| {
            std::fs::create_dir_all(folder).expect("folder");
            let binary = folder.join(if cfg!(windows) {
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
        };
        let root = tempfile::tempdir().expect("root");
        let shims = root.path().join("shims");
        let opt = root.path().join("opt").join("bin");
        std::fs::create_dir_all(&shims).expect("shims");
        install(&opt);
        let on_path = std::env::join_paths([&shims, &opt]).expect("PATH");
        assert!(
            run(root.path(), &on_path, "".as_ref()),
            "on PATH after shims"
        );

        let root = tempfile::tempdir().expect("root");
        let shims = root.path().join("shims");
        let local = root.path().join(".local").join("bin");
        std::fs::create_dir_all(&shims).expect("shims");
        install(&local);
        let expected = std::env::join_paths([&local, &shims]).expect("PATH");
        assert!(
            run(root.path(), shims.as_os_str(), &expected),
            "install folder off PATH"
        );
    }

    /// An npm CLI is a `#!/usr/bin/env node` script beside its Node: started with only the
    /// CLI's absolute path and an empty PATH, it runs because its folder leads the child's PATH.
    #[cfg(unix)]
    #[test]
    fn an_npm_cli_in_an_nvm_folder_starts_with_its_own_node() {
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "NOYCE_TEST_NPM_SHIM";
        if let Some(name) = std::env::var_os(CHILD) {
            let name = name.to_string_lossy().into_owned();
            let out = background_agent_command(&name)
                .arg("--version")
                .output()
                .expect("started");
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                "node ran the cli"
            );
            return;
        }
        for name in ["codex", "opencode", "claude", "agy"] {
            let root = tempfile::tempdir().expect("root");
            let empty = tempfile::tempdir().expect("empty");
            let bin = root
                .path()
                .join(".nvm")
                .join("versions")
                .join("node")
                .join("v22.4.1")
                .join("bin");
            std::fs::create_dir_all(&bin).expect("bin");
            for (file, body) in [
                ("node", "#!/bin/sh\necho node ran the cli\n"),
                (name, "#!/usr/bin/env node\n"),
            ] {
                std::fs::write(bin.join(file), body).expect("write");
                std::fs::set_permissions(bin.join(file), std::fs::Permissions::from_mode(0o755))
                    .expect("mode");
            }
            let status = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "--exact",
                    "executables::tests::an_npm_cli_in_an_nvm_folder_starts_with_its_own_node",
                ])
                .env(CHILD, name)
                .env("HOME", root.path())
                .env_remove("NVM_DIR")
                .env("PATH", empty.path())
                .status()
                .expect("child");
            assert!(status.success(), "{name}");
        }
    }

    /// Windows npm installs are `<name>.cmd` shims; every npm-installed agent runs through
    /// `node.exe` and its package entry point, never `cmd.exe`.
    #[cfg(windows)]
    #[test]
    fn windows_npm_shims_resolve_to_node_for_every_npm_agent() {
        const CHILD: &str = "NOYCE_TEST_WIN_NPM";
        if let Some(name) = std::env::var_os(CHILD) {
            let name = name.to_string_lossy().into_owned();
            let (program, args) = agent_command(&name);
            assert!(program.ends_with("node.exe"), "{program}");
            assert!(
                args.first().is_some_and(|a| a.ends_with("cli.js")),
                "{args:?}"
            );
            return;
        }
        for cli in noyce_core::agent_cli::AGENT_CLIS
            .iter()
            .filter(|cli| cli.npm_package.is_some())
        {
            let root = tempfile::tempdir().expect("root");
            let npm = root.path().join("appdata").join("npm");
            let package = cli
                .npm_package
                .expect("package")
                .split('/')
                .fold(npm.join("node_modules"), |path, part| path.join(part));
            std::fs::create_dir_all(&package).expect("package");
            std::fs::write(
                package.join("package.json"),
                format!(r#"{{"bin":{{"{}":"cli.js"}}}}"#, cli.binary),
            )
            .expect("manifest");
            std::fs::write(package.join("cli.js"), "// fixture").expect("entry");
            std::fs::write(npm.join(format!("{}.cmd", cli.binary)), "@echo off").expect("shim");
            let empty = tempfile::tempdir().expect("empty");
            let status = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "--exact",
                    "executables::tests::windows_npm_shims_resolve_to_node_for_every_npm_agent",
                ])
                .env(CHILD, cli.binary)
                .env("HOME", root.path())
                .env("USERPROFILE", root.path())
                .env("APPDATA", root.path().join("appdata"))
                .env("LOCALAPPDATA", root.path().join("local"))
                .env("PATH", empty.path())
                .status()
                .expect("child");
            assert!(status.success(), "{}", cli.binary);
        }
    }

    /// The Antigravity IDE or app being present is not the `agy` CLI a chat runs.
    #[test]
    fn the_antigravity_ide_alone_is_not_the_cli() {
        const CHILD: &str = "NOYCE_TEST_IDE_ONLY";
        if std::env::var_os(CHILD).is_some() {
            assert!(!executable_available("antigravity"));
            assert!(!executable_available("agy"));
            return;
        }
        let root = tempfile::tempdir().expect("root");
        std::fs::create_dir_all(
            root.path()
                .join(".gemini")
                .join("antigravity")
                .join("brain"),
        )
        .expect("brain");
        let app = root
            .path()
            .join("local")
            .join("Programs")
            .join("Antigravity");
        std::fs::create_dir_all(&app).expect("app");
        std::fs::write(app.join("Antigravity.exe"), "fixture").expect("exe");
        let empty = tempfile::tempdir().expect("empty");
        let status = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args([
                "--exact",
                "executables::tests::the_antigravity_ide_alone_is_not_the_cli",
            ])
            .env(CHILD, "1")
            .env("HOME", root.path())
            .env("USERPROFILE", root.path())
            .env("LOCALAPPDATA", root.path().join("local"))
            .env("APPDATA", root.path().join("appdata"))
            .env("PATH", empty.path())
            .status()
            .expect("child");
        assert!(status.success());
    }

    #[test]
    fn an_agent_is_told_of_ssh_only_when_its_sign_in_needs_that() {
        let home = tempfile::tempdir().expect("home");
        let told = |name: &str, set: &[&str]| {
            super::sign_in_env_in(name, home.path(), |key| set.contains(&key)).is_some()
        };
        assert!(!told("agy", &[]), "never signed in");
        let folder = home.path().join(".gemini").join("antigravity-cli");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(folder.join("antigravity-oauth-token-unified-session"), "").expect("file");
        assert!(!told("agy", &[]), "an empty file is no sign-in");
        std::fs::write(folder.join("antigravity-oauth-token-unified"), "x").expect("file");
        assert!(told("agy", &[]) && told("antigravity", &[]));
        for name in [
            "SSH_TTY",
            "SSH_CONNECTION",
            "SSH_CLIENT",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ] {
            assert!(!told("agy", &[name]), "{name}");
        }
        for name in ["claude", "claude-code", "codex", "opencode", "aider"] {
            assert!(!told(name, &[]), "{name}");
        }
    }

    #[test]
    fn an_agent_without_its_helper_is_found_out() {
        let dir = tempfile::tempdir().expect("dir");
        let codex = dir.path().join("codex");
        let helper = "codex-code-mode-host";
        // The name straddles a read boundary.
        let mut body = vec![0_u8; 65_536 - 5];
        body.extend_from_slice(helper.as_bytes());
        std::fs::write(&codex, &body).expect("codex");
        assert!(super::helper_missing("codex", &codex));
        assert!(!super::helper_missing("claude", &codex), "needs no helper");
        let beside = dir
            .path()
            .join(format!("{helper}{}", std::env::consts::EXE_SUFFIX));
        std::fs::write(&beside, "x").expect("helper");
        assert!(!super::helper_missing("codex", &codex));
        std::fs::remove_file(&beside).expect("remove");
        std::fs::write(&codex, format!("#!/usr/bin/env node\n{helper}")).expect("npm");
        assert!(!super::helper_missing("codex", &codex), "an npm launcher");
        std::fs::write(&codex, "older").expect("old");
        assert!(
            !super::helper_missing("codex", &codex),
            "an older single file"
        );
        assert!(!super::helper_missing("codex", &dir.path().join("absent")));
    }
}
