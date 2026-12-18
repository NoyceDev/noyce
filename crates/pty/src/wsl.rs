//! WSL launch and resume commands (ADR 0060). A workspace spelled
//! `\\wsl.localhost\<distro>\...` runs as `wsl.exe -d <distro> --cd <linux path> --exec <agent>`.
//! Skip-permission flags are never added.

use crate::{Error, LaunchCommand};
use std::path::Path;

/// `(distro, linux folder)` when the workspace lives in a WSL distro.
#[must_use]
pub fn target(repo: &Path) -> Option<(String, String)> {
    noyce_core::wsl::unc_to_linux(&repo.to_string_lossy())
}

/// Whether `distro` is safe to pass to `wsl.exe -d`: letters, digits, `-`, `_` and `.`, not
/// starting with `-`.
#[must_use]
pub fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !distro.starts_with('-')
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Environment key of the session host holding what the launch found in the distro (a
/// [`noyce_core::agent_cli::CliScan`] as text), so the host does not scan again.
pub(crate) const HOST_SCAN_ENV: &str = "NOYCE_INTERNAL_WSL_SCAN";

/// Wraps an agent command so it runs inside `distro` at `linux_cwd`.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name or folder.
pub fn wrap(distro: &str, linux_cwd: &str, inner: &LaunchCommand) -> Result<LaunchCommand, Error> {
    wrap_with_env(distro, linux_cwd, inner, &[])
}

/// Wraps an agent command with explicit environment overrides inside `distro` at `linux_cwd`.
/// An agent CLI or terminal agent starts by the absolute path a scan found, with its folder on
/// PATH: in a session host, the scan its launch handed over ([`HOST_SCAN_ENV`]); elsewhere the
/// shared scan (`noyce_platform::wsl::agent_clis`). When no scan answers, it starts by name as
/// before. Never starts a stopped distro, but may scan a running one: call it off the async
/// workers.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name or folder.
pub fn wrap_with_env(
    distro: &str,
    linux_cwd: &str,
    inner: &LaunchCommand,
    env: &[(String, String)],
) -> Result<LaunchCommand, Error> {
    let handed = std::env::var(HOST_SCAN_ENV)
        .ok()
        .and_then(|text| noyce_core::agent_cli::parse_scan(&text))
        .map(std::sync::Arc::new);
    let scan = handed.or_else(|| {
        (valid_distro(distro)
            && linux_cwd.starts_with('/')
            && noyce_core::agent_cli::scan_programs().any(|program| program == inner.executable))
        .then(|| noyce_platform::wsl::agent_clis(distro, false))
        .flatten()
    });
    wrap_resolved(distro, linux_cwd, inner, env, scan.as_deref())
}

/// [`wrap_with_env`] with the scan given, so it stays pure for tests.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name or folder.
pub fn wrap_resolved(
    distro: &str,
    linux_cwd: &str,
    inner: &LaunchCommand,
    env: &[(String, String)],
    scan: Option<&noyce_core::agent_cli::CliScan>,
) -> Result<LaunchCommand, Error> {
    if !valid_distro(distro) || !linux_cwd.starts_with('/') {
        return Err(Error::WorkspaceNotFound(format!("{distro}:{linux_cwd}")));
    }
    let mut arguments = vec![
        "-d".to_owned(),
        distro.to_owned(),
        "--cd".to_owned(),
        linux_cwd.to_owned(),
        "--exec".to_owned(),
    ];
    let found = scan.and_then(|scan| {
        Some((
            scan.get(&inner.executable)?.to_owned(),
            scan.path_for(&inner.executable)?,
        ))
    });
    let mut env = env.to_vec();
    if let Some((_, path)) = &found
        && !env.iter().any(|(key, _)| key == "PATH")
    {
        env.push(("PATH".to_owned(), path.clone()));
    }
    if !env.is_empty() {
        arguments.push("env".to_owned());
        for (key, value) in linux_env(&env) {
            if !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !value.contains('\0')
            {
                arguments.push(format!("{key}={value}"));
            }
        }
    }
    arguments.push(found.map_or_else(|| inner.executable.clone(), |(path, _)| path));
    arguments.extend(inner.arguments.iter().cloned());
    Ok(LaunchCommand {
        executable: "wsl.exe".to_owned(),
        arguments,
    })
}

/// Variables whose value is one folder or file. When Windows forwards them through `WSLENV`
/// they need the `/p` flag, or the agent inside WSL gets a `C:\...` path it cannot use.
pub const PATH_VARIABLES: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "NOYCE_HOME",
    "OPENCODE_CONFIG",
    "OPENCODE_CONFIG_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
];

/// A `WSLENV` list with `/p` added to every entry in `path_keys` that has no flags yet, so
/// Windows translates those paths at the WSL boundary. Entries with flags are left as set.
#[must_use]
pub fn wslenv_with_paths(list: &str, path_keys: &[&str]) -> String {
    list.split(':')
        .filter(|item| !item.is_empty())
        .map(|item| {
            if !item.contains('/') && (PATH_VARIABLES.contains(&item) || path_keys.contains(&item))
            {
                format!("{item}/p")
            } else {
                item.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(":")
}

/// This process's `WSLENV` with `/p` on every known path variable, for the `wsl.exe` it starts;
/// `None` when it has none.
#[must_use]
pub fn inherited_wslenv() -> Option<String> {
    std::env::var("WSLENV")
        .ok()
        .filter(|list| !list.is_empty())
        .map(|list| wslenv_with_paths(&list, &[]))
}

/// `list` (a `WSLENV` value) with the long-lived Claude token's variable added when `token` is
/// set, so `wsl.exe` hands the distro's own token to the Claude inside it. Only the variable's
/// name goes in the list; the value stays in the environment.
#[must_use]
pub fn forward_token(list: Option<String>, token: bool) -> Option<String> {
    let name = crate::claude_token::ENV;
    if !token {
        return list;
    }
    match list {
        Some(list)
            if list
                .split(':')
                .any(|entry| entry.split('/').next() == Some(name)) =>
        {
            Some(list)
        }
        Some(list) if !list.is_empty() => Some(format!("{list}:{name}")),
        _ => Some(name.to_owned()),
    }
}

/// The environment as an agent inside WSL needs it: a value that is one Windows drive path
/// (`D:\work\.claude`) becomes its `/mnt/d/...` form, and `WSLENV` marks those variables, and
/// every known path variable, with `/p` so they turn back into Windows paths for a Windows
/// program the agent runs through interop. Other values pass unchanged.
#[must_use]
pub fn linux_env(env: &[(String, String)]) -> Vec<(String, String)> {
    let windows_path = |value: &str| {
        let bytes = value.as_bytes();
        bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'\\' || bytes[2] == b'/')
            && !value.contains(';')
    };
    let mut converted: Vec<&str> = Vec::new();
    let mut out: Vec<(String, String)> = env
        .iter()
        .map(|(key, value)| {
            if windows_path(value)
                && let Some(linux) = noyce_platform::wsl::windows_to_wsl_path(value)
            {
                converted.push(key.as_str());
                (key.clone(), linux)
            } else {
                (key.clone(), value.clone())
            }
        })
        .collect();
    for (key, value) in &mut out {
        if key == "WSLENV" {
            *value = wslenv_with_paths(value, &converted);
        }
    }
    out
}

/// Plain install hint for an agent missing from a distro, with the install command from the
/// shared table (`noyce_core::agent_cli`).
#[must_use]
pub fn install_hint(executable: &str, distro: &str) -> String {
    match noyce_core::agent_cli::find(executable) {
        Some(cli) => format!(
            "{} ({}) is not installed in {distro}. In a {distro} terminal, run `{}`, then try again.",
            cli.name,
            cli.binary,
            cli.install_command(noyce_core::agent_cli::TargetOs::Linux)
        ),
        None => format!(
            "{executable} is not installed in {distro}. Install it in a {distro} terminal, then try again."
        ),
    }
}

/// Status line shown while an explicit launch boots a stopped distro.
#[must_use]
pub fn starting_message(distro: &str) -> String {
    format!("Starting {distro}...")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Building a WSL command is a passive step (model lists, sign-in checks, the launch after its
    /// own check): it never scans a distro that is not running, because the scan through
    /// `wsl.exe` would start it. A stand-in `wsl.exe` on PATH notes any call.
    #[cfg(unix)]
    #[test]
    fn building_a_wsl_command_never_starts_a_distro() {
        use std::os::unix::fs::PermissionsExt;
        const CHILD: &str = "NOYCE_WRAP_NO_BOOT_TEST";
        if let Some(marker) = std::env::var_os(CHILD) {
            let cmd = wrap_with_env("Ubuntu", "/home/a/p", &agent("claude", &["--x"]), &[])
                .expect("wrapped");
            assert_eq!(cmd.executable, "wsl.exe");
            assert_eq!(cmd.arguments.last().map(String::as_str), Some("--x"));
            assert!(
                !Path::new(&marker).exists(),
                "a passive command build ran wsl.exe"
            );
            return;
        }
        let bin = tempfile::tempdir().expect("bin");
        let marker = bin.path().join("ran");
        let fake = bin.path().join("wsl.exe");
        std::fs::write(&fake, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).expect("fake");
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).expect("mode");
        let path = format!("{}:/usr/bin:/bin", bin.path().display());
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "wsl::tests::building_a_wsl_command_never_starts_a_distro",
                "--nocapture",
            ])
            .env(CHILD, &marker)
            .env("PATH", path)
            .status()
            .expect("child");
        assert!(status.success());
    }

    /// The session host starts the agent from what the launch already found in the distro
    /// (handed over in its environment), so a WSL launch scans once, before the host starts.
    #[test]
    fn a_session_host_starts_what_the_launch_found() {
        const CHILD: &str = "NOYCE_TEST_HOST_SCAN";
        if std::env::var_os(CHILD).is_some() {
            let cmd =
                wrap_with_env("Ubuntu", "/w", &agent("mytool", &["--x"]), &[]).expect("wrapped");
            assert_eq!(
                cmd.arguments[5..],
                [
                    "env".to_owned(),
                    "PATH=/opt/t/bin:/usr/bin:/bin".to_owned(),
                    "/opt/t/bin/mytool".to_owned(),
                    "--x".to_owned(),
                ]
            );
            return;
        }
        let scan = noyce_core::agent_cli::CliScan {
            found: vec![("mytool".into(), "/opt/t/bin/mytool".into())],
            path: Some("/usr/bin:/bin".into()),
            userns: None,
        };
        let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "wsl::tests::a_session_host_starts_what_the_launch_found",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .env(HOST_SCAN_ENV, scan.to_string())
            .status()
            .expect("child");
        assert!(status.success());
    }

    #[test]
    fn the_claude_token_is_named_for_wsl_only_when_it_is_set() {
        let name = crate::claude_token::ENV;
        assert_eq!(forward_token(None, false), None);
        assert_eq!(
            forward_token(Some("A/p".into()), false).as_deref(),
            Some("A/p")
        );
        assert_eq!(forward_token(None, true).as_deref(), Some(name));
        assert_eq!(
            forward_token(Some("A/p".into()), true),
            Some(format!("A/p:{name}"))
        );
        let already = format!("A/p:{name}");
        assert_eq!(forward_token(Some(already.clone()), true), Some(already));
    }
    use std::path::PathBuf;

    fn agent(exe: &str, args: &[&str]) -> LaunchCommand {
        LaunchCommand {
            executable: exe.to_owned(),
            arguments: args.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    #[test]
    fn wraps_launch_and_resume() {
        let repo = PathBuf::from(r"\\wsl.localhost\Ubuntu-22.04\home\a\proj");
        let (distro, cwd) = target(&repo).expect("wsl");
        let cmd = wrap_resolved(
            &distro,
            &cwd,
            &agent("claude", &["--resume", "abc"]),
            &[],
            None,
        )
        .expect("ok");
        assert_eq!(cmd.executable, "wsl.exe");
        assert_eq!(
            cmd.arguments,
            [
                "-d",
                "Ubuntu-22.04",
                "--cd",
                "/home/a/proj",
                "--exec",
                "claude",
                "--resume",
                "abc"
            ]
        );
        let all = cmd.arguments.join(" ");
        assert!(!all.contains("dangerously") && !all.contains("yolo"));
        assert!(target(Path::new("relative")).is_none());
    }

    #[test]
    fn rejects_unsafe_distro_names() {
        let a = agent("codex", &[]);
        assert!(wrap("-d", "/x", &a).is_err());
        assert!(wrap("Ub untu", "/x", &a).is_err());
        assert!(wrap("Ubuntu", "relative", &a).is_err());
    }

    #[test]
    fn install_hint_names_the_agent_and_its_linux_install() {
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            let hint = install_hint(cli.binary, "Ubuntu");
            assert!(hint.contains("not installed in Ubuntu"), "{hint}");
            assert!(
                hint.contains(cli.install_command(noyce_core::agent_cli::TargetOs::Linux)),
                "{hint}"
            );
        }
        assert_eq!(starting_message("Ubuntu"), "Starting Ubuntu...");
    }

    /// Every agent found by the scan starts by its absolute path with its folder on PATH (first
    /// when the login PATH lacks it, so an nvm or `~/.local/bin` install runs), and profile env
    /// still reaches it.
    #[test]
    fn found_agents_start_by_absolute_path_with_their_folder_on_path() {
        let mut scan = noyce_core::agent_cli::CliScan {
            found: Vec::new(),
            path: Some("/usr/bin:/bin".into()),
            userns: None,
        };
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            scan.found.push((
                cli.binary.into(),
                format!("/home/a/.nvm/versions/node/v22.4.1/bin/{}", cli.binary),
            ));
        }
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            let cmd = wrap_resolved(
                "Ubuntu",
                "/w",
                &agent(cli.binary, &["--x"]),
                &[("CODEX_HOME".into(), "/h".into())],
                Some(&scan),
            )
            .expect("ok");
            assert_eq!(
                cmd.arguments[5..],
                [
                    "env".to_owned(),
                    "CODEX_HOME=/h".to_owned(),
                    "PATH=/home/a/.nvm/versions/node/v22.4.1/bin:/usr/bin:/bin".to_owned(),
                    format!("/home/a/.nvm/versions/node/v22.4.1/bin/{}", cli.binary),
                    "--x".to_owned(),
                ]
            );
        }
        // Not found, or no scan: by name, as before.
        let none = noyce_core::agent_cli::CliScan::default();
        let cmd =
            wrap_resolved("Ubuntu", "/w", &agent("claude", &[]), &[], Some(&none)).expect("ok");
        assert_eq!(cmd.arguments.last().map(String::as_str), Some("claude"));
    }

    /// Terminal agents in a WSL folder: the distro scan (run here in a real login `sh` with a
    /// temporary home) finds them in `~/.local/bin` and the default nvm folder, and the command
    /// `wsl.exe` would run after `--exec` starts each one in the folder with its Node on PATH.
    #[cfg(unix)]
    #[test]
    fn a_terminal_agent_in_a_distro_starts_from_its_install_folder() {
        use std::os::unix::fs::PermissionsExt;
        let home = tempfile::tempdir().expect("home");
        let put = |rel: &str, body: &str| {
            let file = home.path().join(rel);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
            std::fs::write(&file, body).expect("write");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
        };
        let report = "#!/bin/sh\necho \"$PWD|$(command -v node)|$*\"\n";
        put(".local/bin/aider", report);
        put(".nvm/versions/node/v22.4.1/bin/goose", report);
        put(".nvm/versions/node/v22.4.1/bin/node", "#!/bin/sh\n");
        put(".nvm/alias/default", "22");
        let args = noyce_platform::wsl::agent_scan_args("Ubuntu").expect("args");
        let out = std::process::Command::new(&args[3])
            .args(&args[4..])
            .env("HOME", home.path())
            .env_remove("NVM_DIR")
            .env("PATH", "/usr/bin:/bin")
            .output()
            .expect("sh");
        let scan =
            noyce_core::agent_cli::parse_scan(&String::from_utf8_lossy(&out.stdout)).expect("scan");
        let folder = tempfile::tempdir().expect("folder");
        let folder = folder.path().canonicalize().expect("real path");
        let nvm = home.path().join(".nvm/versions/node/v22.4.1/bin");
        // goose sits in the nvm folder, so the Node there comes first.
        for (program, node) in [
            ("aider", None),
            ("goose", Some(format!("{}/node", nvm.display()))),
        ] {
            // Not installed on this computer: the program is looked for in the distro.
            let launch = crate::launch_command(
                &format!("generic-cli:{program}"),
                Path::new(r"\\wsl.localhost\Ubuntu\home\a\p"),
                None,
            )
            .expect("launch");
            assert_eq!(launch.executable, program);
            let cmd = wrap_resolved(
                "Ubuntu",
                &folder.to_string_lossy(),
                &launch,
                &[],
                Some(&scan),
            )
            .expect("wrap");
            let exec = &cmd.arguments[5..];
            assert!(exec[2].ends_with(&format!("/{program}")), "{exec:?}");
            let ran = std::process::Command::new(&exec[0])
                .args(&exec[1..])
                .current_dir(&folder)
                .env_clear()
                .env("PATH", "/usr/bin:/bin")
                .output()
                .expect("run");
            let said = String::from_utf8_lossy(&ran.stdout).into_owned();
            let parts: Vec<&str> = said.trim().split('|').collect();
            assert_eq!(parts[0], folder.to_string_lossy(), "{said}");
            if let Some(node) = &node {
                assert_eq!(parts[1], node, "{said}");
            }
        }
    }

    #[test]
    fn wraps_with_profile_env_inside_wsl() {
        let cmd = wrap_resolved(
            "Ubuntu-22.04",
            "/home/a/proj",
            &agent("claude", &[]),
            &[(
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/home/a/.claude-work".to_owned(),
            )],
            None,
        )
        .expect("ok");
        assert_eq!(
            cmd.arguments,
            [
                "-d",
                "Ubuntu-22.04",
                "--cd",
                "/home/a/proj",
                "--exec",
                "env",
                "CLAUDE_CONFIG_DIR=/home/a/.claude-work",
                "claude"
            ]
        );
    }

    #[test]
    fn windows_paths_reach_wsl_in_their_linux_form() {
        let env = linux_env(&[
            ("CLAUDE_CONFIG_DIR".into(), r"D:\work\.claude".into()),
            ("CODEX_HOME".into(), "C:/Users/a/.codex".into()),
            ("NOYCE_HOST_SESSION_ID".into(), "host-1".into()),
            ("SOME_LIST".into(), r"C:\a;C:\b".into()),
            (
                "WSLENV".into(),
                "NOYCE_HOST_SESSION_ID:CLAUDE_CONFIG_DIR:GEMINI_HOME:FOO/u".into(),
            ),
        ]);
        let get = |k: &str| {
            env.iter()
                .find(|(key, _)| key == k)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("CLAUDE_CONFIG_DIR"), Some("/mnt/d/work/.claude"));
        assert_eq!(get("CODEX_HOME"), Some("/mnt/c/Users/a/.codex"));
        assert_eq!(get("NOYCE_HOST_SESSION_ID"), Some("host-1"));
        assert_eq!(get("SOME_LIST"), Some(r"C:\a;C:\b"));
        assert_eq!(
            get("WSLENV"),
            Some("NOYCE_HOST_SESSION_ID:CLAUDE_CONFIG_DIR/p:GEMINI_HOME/p:FOO/u")
        );
        let cmd = wrap_resolved("Ubuntu", "/w", &agent("claude", &[]), &env, None).expect("ok");
        assert!(
            cmd.arguments
                .contains(&"CLAUDE_CONFIG_DIR=/mnt/d/work/.claude".to_owned())
        );
    }

    #[test]
    fn wslenv_marks_only_unflagged_path_variables() {
        assert_eq!(
            wslenv_with_paths("A:CODEX_HOME:NOYCE_HOME/up::X", &["X"]),
            "A:CODEX_HOME/p:NOYCE_HOME/up:X/p"
        );
    }
}
