//! WSL launch and resume commands (ADR 0060). A workspace spelled
//! `\\wsl.localhost\<distro>\...` runs as `wsl.exe -d <distro> --cd <linux path> --exec <agent>`.
//! Everything here is pure; skip-permission flags are never added.

use crate::{Error, LaunchCommand};
use std::path::Path;

/// `(distro, linux folder)` when the workspace lives in a WSL distro.
#[must_use]
pub fn target(repo: &Path) -> Option<(String, String)> {
    noyce_core::wsl::unc_to_linux(&repo.to_string_lossy())
}

fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !distro.starts_with('-')
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// Wraps an agent command so it runs inside `distro` at `linux_cwd`.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name or folder.
pub fn wrap(distro: &str, linux_cwd: &str, inner: &LaunchCommand) -> Result<LaunchCommand, Error> {
    wrap_with_env(distro, linux_cwd, inner, &[])
}

/// Wraps an agent command with explicit environment overrides inside `distro` at `linux_cwd`.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name or folder.
pub fn wrap_with_env(
    distro: &str,
    linux_cwd: &str,
    inner: &LaunchCommand,
    env: &[(String, String)],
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
    if !env.is_empty() {
        arguments.push("env".to_owned());
        for (key, value) in linux_env(env) {
            if !key.is_empty()
                && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !value.contains('\0')
            {
                arguments.push(format!("{key}={value}"));
            }
        }
    }
    arguments.push(inner.executable.clone());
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

/// `wsl.exe -d <distro> --exec sh -c 'command -v "$1"' sh <agent>`: the same non-login
/// environment the launch uses.
///
/// # Errors
/// Returns [`Error::WorkspaceNotFound`] for an unsafe distro name.
pub fn probe(distro: &str, executable: &str) -> Result<LaunchCommand, Error> {
    if !valid_distro(distro) {
        return Err(Error::WorkspaceNotFound(distro.to_owned()));
    }
    Ok(LaunchCommand {
        executable: "wsl.exe".to_owned(),
        arguments: [
            "-d",
            distro,
            "--exec",
            "sh",
            "-c",
            "command -v \"$1\"",
            "sh",
            executable,
        ]
        .map(str::to_owned)
        .to_vec(),
    })
}

/// Whether `command -v` output names a Linux install. A `/mnt/<drive>/` hit is the
/// Windows copy reached through interop, which is not an install in the distro.
#[must_use]
pub fn probe_found(stdout: &str) -> bool {
    stdout
        .lines()
        .next()
        .map(str::trim)
        .is_some_and(|p| p.starts_with('/') && !p.starts_with("/mnt/"))
}

/// Plain install hint for an agent missing from a distro, with the install command from the
/// shared table (`noyce_core::agent_cli`).
#[must_use]
pub fn install_hint(executable: &str, distro: &str) -> String {
    match noyce_core::agent_cli::find(executable) {
        Some(cli) => cli.missing_message(
            &format!("in {distro}. Run the install in a {distro} terminal"),
            noyce_core::agent_cli::TargetOs::Linux,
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
        let cmd = wrap(&distro, &cwd, &agent("claude", &["--resume", "abc"])).expect("ok");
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
        assert!(probe("--exec", "codex").is_err());
    }

    #[test]
    fn probe_and_hint() {
        let p = probe("Ubuntu", "agy").expect("ok");
        assert_eq!(p.arguments.last().map(String::as_str), Some("agy"));
        assert!(probe_found("/usr/bin/claude\n"));
        assert!(probe_found("/home/a/.local/bin/codex"));
        assert!(!probe_found(""));
        assert!(!probe_found("/mnt/c/Users/a/AppData/Roaming/npm/codex"));
        assert!(install_hint("codex", "Ubuntu").contains("not installed in Ubuntu"));
        assert_eq!(starting_message("Ubuntu"), "Starting Ubuntu...");
    }

    #[test]
    fn wraps_with_profile_env_inside_wsl() {
        let cmd = wrap_with_env(
            "Ubuntu-22.04",
            "/home/a/proj",
            &agent("claude", &[]),
            &[(
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/home/a/.claude-work".to_owned(),
            )],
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
        let cmd = wrap_with_env("Ubuntu", "/w", &agent("claude", &[]), &env).expect("ok");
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
