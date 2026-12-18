//! Launch preflight for workspaces inside a WSL distro (ADR 0060): the agent must be
//! installed there, and an explicit launch may start a stopped distro.

use serde_json::Value;
use std::path::Path;

/// Why a launch is refused before anything starts.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The folder does not exist (Windows) or is not a usable WSL folder.
    BadFolder,
    /// The agent is not installed in the distro; carries the install hint.
    Missing(String),
    /// A worktree was asked for in a folder that cannot have one; carries why.
    Worktree(String),
}

/// Returns `Some("Starting <distro>...")` when this launch boots a stopped distro. Refuses a
/// folder that is not there, a `worktree` launch outside a git repository, and an agent whose
/// CLI is not installed where it would run (this computer or the folder's distro), with the
/// install command for that place. The request's own folder is checked before the agent.
pub(crate) async fn preflight(
    agent: &str,
    repo: &Path,
    worktree: bool,
) -> Result<Option<String>, Refusal> {
    let distro = noyce_pty::wsl::target(repo).map(|(distro, _)| distro);
    if distro.is_none() && !repo.is_dir() {
        return Err(Refusal::BadFolder);
    }
    if distro.is_some() && noyce_pty::launch_command(agent, repo, None).is_err() {
        return Err(Refusal::BadFolder);
    }
    let booting = distro.clone();
    let running = tokio::task::spawn_blocking(move || {
        booting.as_ref().is_none_or(|distro| {
            let up = |list: Vec<String>| list.iter().any(|d| d.eq_ignore_ascii_case(distro));
            // Read now (and remembered), so an older answer cannot refuse the folder below.
            let running = up(noyce_platform::wsl::refresh_running_distros());
            // Explicit launch: a worktree is checked with git inside the distro, so a stopped
            // one is started first (allowed by ADR 0060).
            if !running && worktree {
                noyce_platform::wsl::start_distro(distro);
            }
            running
        })
    })
    .await
    .map_err(|_| Refusal::BadFolder)?;
    if worktree && let Err(error) = crate::worktree_session::repo_top(repo).await {
        return Err(Refusal::Worktree(error.to_string()));
    }
    let (agent, folder) = (agent.to_owned(), repo.to_owned());
    // Explicit launch: checking may start the distro (allowed by ADR 0060).
    if let Some(message) =
        tokio::task::spawn_blocking(move || noyce_pty::missing_cli(&agent, &folder))
            .await
            .map_err(|_| Refusal::BadFolder)?
    {
        return Err(Refusal::Missing(message));
    }
    Ok(distro
        .filter(|_| !running)
        .map(|distro| noyce_pty::wsl::starting_message(&distro)))
}

/// Adds `wsl_distro` (and `starting` while a distro boots) to a launch reply.
pub(crate) fn annotate(body: &mut Value, repo: &Path, starting: Option<String>) {
    let Some(fields) = body.as_object_mut() else {
        return;
    };
    if let Some((distro, _)) = noyce_pty::wsl::target(repo) {
        fields.insert(
            "wsl_distro".into(),
            noyce_core::wsl::distro_label(&distro).into(),
        );
    }
    if let Some(message) = starting {
        fields.insert("starting".into(), message.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn annotates_wsl_replies_only() {
        let mut body = json!({"session_id":"s"});
        annotate(
            &mut body,
            Path::new(r"\\wsl.localhost\Ubuntu\home\a"),
            Some("Starting Ubuntu...".into()),
        );
        assert_eq!(body["wsl_distro"], "WSL: Ubuntu");
        assert_eq!(body["starting"], "Starting Ubuntu...");
        let mut plain = json!({"session_id":"s"});
        annotate(&mut plain, Path::new("relative"), None);
        assert!(plain.get("wsl_distro").is_none());
    }

    /// Only git's own answer makes a worktree launch "not a git repository": a folder git could
    /// not even start in says why instead.
    #[tokio::test]
    async fn a_folder_git_cannot_run_in_is_not_called_not_a_repository() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("file");
        std::fs::write(&file, "x").expect("file");
        let error = crate::worktree_session::repo_top(&file)
            .await
            .expect_err("not a folder");
        assert!(
            !matches!(error, crate::worktree_session::WorktreeError::NotGit),
            "{error}"
        );
    }

    /// A worktree launch in a distro that cannot run git (stopped, or not there at all) says
    /// so, instead of calling the folder "not a git repository".
    #[cfg(windows)]
    #[tokio::test]
    async fn a_distro_that_cannot_run_git_is_not_called_not_a_repository() {
        let folder = Path::new(r"\\wsl.localhost\NoyceNoSuchDistro\tmp");
        let refusal = preflight("terminal", folder, true).await;
        let message = match &refusal {
            Err(Refusal::Worktree(message)) => message.as_str(),
            _ => "",
        };
        assert!(
            matches!(refusal, Err(Refusal::Worktree(_))),
            "refused as a worktree folder"
        );
        assert!(message.contains("NoyceNoSuchDistro"), "{message}");
        assert!(
            !message.contains("not inside a git repository"),
            "{message}"
        );
    }

    /// Live: an explicit worktree launch starts a stopped distro before it checks the folder
    /// with git there. Run by hand on Windows with `NOYCE_LIVE_DISTRO` naming a distro that has
    /// git: `cargo test -p noyce-daemon live_worktree_launch -- --ignored`.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "starts and stops a real WSL distro"]
    async fn live_worktree_launch_starts_a_stopped_distro_first() {
        let distro = std::env::var("NOYCE_LIVE_DISTRO").expect("NOYCE_LIVE_DISTRO");
        let wsl = |args: &[&str]| {
            std::process::Command::new("wsl.exe")
                .args(args)
                .status()
                .expect("wsl.exe")
        };
        wsl(&[
            "-d",
            &distro,
            "--exec",
            "sh",
            "-c",
            "mkdir -p /tmp/noyce-live-a1 && git -C /tmp/noyce-live-a1 init -q",
        ]);
        wsl(&["-t", &distro]);
        let folder = format!(r"\\wsl.localhost\{distro}\tmp\noyce-live-a1");
        assert_eq!(
            preflight("terminal", Path::new(&folder), true).await,
            Ok(Some(noyce_pty::wsl::starting_message(&distro)))
        );
    }

    #[tokio::test]
    async fn windows_folder_must_exist() {
        let dir = tempfile::tempdir().expect("dir");
        assert_eq!(preflight("terminal", dir.path(), false).await, Ok(None));
        assert_eq!(
            preflight("codex", &dir.path().join("missing"), true).await,
            Err(Refusal::BadFolder)
        );
    }
}

#[cfg(test)]
mod repro_707 {
    /// #707: a launch of an agent whose CLI is missing is refused with its install command
    /// before any session host starts, for every agent; once the CLI is in an install folder
    /// (not on PATH) the same launch goes ahead.
    #[tokio::test]
    async fn a_missing_local_cli_is_refused_before_launch_for_every_agent() {
        const CHILD: &str = "NOYCE_TEST_REPRO_707";
        let Some(installed) = std::env::var_os(CHILD) else {
            for installed in ["", "1"] {
                let root = tempfile::tempdir().expect("root");
                let empty = tempfile::tempdir().expect("empty path");
                if installed == "1" {
                    let bin = root.path().join(".local").join("bin");
                    std::fs::create_dir_all(&bin).expect("bin");
                    for cli in &noyce_core::agent_cli::AGENT_CLIS {
                        let file = bin.join(if cfg!(windows) {
                            format!("{}.exe", cli.binary)
                        } else {
                            cli.binary.to_owned()
                        });
                        std::fs::write(&file, "fixture").expect("cli");
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                                .expect("mode");
                        }
                    }
                }
                let out = std::process::Command::new(std::env::current_exe().expect("exe"))
                    .args([
                        "--exact",
                        "wsl_launch::repro_707::a_missing_local_cli_is_refused_before_launch_for_every_agent",
                        "--nocapture",
                    ])
                    .env(CHILD, installed)
                    .env("HOME", root.path())
                    .env("USERPROFILE", root.path())
                    .env("APPDATA", root.path())
                    .env("LOCALAPPDATA", root.path())
                    .env_remove("NVM_DIR")
                    .env("PATH", empty.path())
                    .output()
                    .expect("child");
                let text = String::from_utf8_lossy(&out.stdout).into_owned()
                    + &String::from_utf8_lossy(&out.stderr);
                assert!(out.status.success() && text.contains("1 passed"), "{text}");
            }
            return;
        };
        let repo = tempfile::tempdir().expect("repo");
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            let result = super::preflight(cli.agent, repo.path(), false).await;
            if installed.is_empty() {
                // A worktree launch outside a git repository is refused for that first, whatever
                // is installed (git is off this PATH too, which refuses it the same way).
                assert!(
                    matches!(
                        super::preflight(cli.agent, repo.path(), true).await,
                        Err(super::Refusal::Worktree(_))
                    ),
                    "{}",
                    cli.agent
                );
                let command = cli.install_command(noyce_platform::executables::current_os());
                assert!(
                    matches!(&result, Err(super::Refusal::Missing(message))
                        if message.contains(cli.name) && message.contains(command)),
                    "{}: {result:?}",
                    cli.agent
                );
            } else {
                assert_eq!(result, Ok(None), "{}", cli.agent);
            }
        }
    }
}
