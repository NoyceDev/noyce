//! Whether an agent is ready to run unattended (bots, scheduled tasks, automations).
//!
//! One model for every agent: each provider names its own sign-in check, and a run whose agent
//! is signed out is not started. It fails with the shared signed-out reason
//! ([`crate::vendor_limits::signed_out_to_run`]) instead of reaching a login prompt nobody
//! will answer. A check that cannot run (missing CLI, timeout) counts as ready, so Noyce never
//! blocks a run on its own failure (fail open).

use noyce_store::Database;
use std::path::Path;
use std::time::Duration;

/// How long a sign-in check may take before the run starts anyway.
///
/// A stand-in agent of a test can take longer to start on a busy machine, and a check that ran out
/// of time lets the run start.
const CHECK_TIMEOUT: Duration = Duration::from_secs(if cfg!(test) { 120 } else { 20 });

/// What a sign-in check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Probe {
    /// The check said the agent is signed in.
    SignedIn,
    /// The check said the agent is signed out.
    SignedOut,
    /// The check could not run, did not finish, or said something else.
    Unknown,
}

/// Whether a check result lets the run start: only a clear "signed out" stops it.
#[must_use]
pub(crate) fn ready(probe: Probe) -> bool {
    probe != Probe::SignedOut
}

/// The provider id (`claude`, `codex`, `antigravity`) for a run's agent, if it has one.
fn provider_id(agent: &str) -> Option<&'static str> {
    match crate::automation::provider(agent) {
        "claude-code" => Some("claude"),
        "codex" => Some("codex"),
        "antigravity" | "agy" => Some("antigravity"),
        _ => None,
    }
}

/// Arguments of each provider's own sign-in check, run with its CLI. Antigravity has no
/// command-line check, so its runs start and its own messages report a sign-out.
#[must_use]
pub(crate) fn status_args(provider: &str) -> Option<(&'static str, &'static [&'static str])> {
    match provider {
        "claude" => Some(("claude", &["auth", "status"])),
        "codex" => Some(("codex", &["login", "status"])),
        _ => None,
    }
}

/// Reads a check's outcome from its exit and output: Claude prints JSON with `loggedIn`,
/// Codex prints "Not logged in". Any other failure (a broken install, a fake CLI) is unknown.
#[must_use]
pub(crate) fn judge(success: bool, output: &str) -> Probe {
    let logged_in = serde_json::from_str::<serde_json::Value>(output.trim())
        .ok()
        .and_then(|value| value.get("loggedIn").and_then(serde_json::Value::as_bool));
    let lower = output.to_ascii_lowercase();
    match logged_in {
        Some(false) => Probe::SignedOut,
        Some(true) => Probe::SignedIn,
        None if lower.contains("not logged in") || lower.contains("not signed in") => {
            Probe::SignedOut
        }
        None if success => Probe::SignedIn,
        None => Probe::Unknown,
    }
}

/// Profile credential directory environment variables honored by readiness probes.
const PROFILE_CREDENTIAL_ENVS: &[&str] = &[
    "CLAUDE_CONFIG_DIR",
    "CODEX_HOME",
    "GEMINI_HOME",
    "OPENCODE_HOME",
];

/// Probes `provider`'s sign-in status in `repo` without sending a model request.
///
/// Antigravity returns [`Probe::Unknown`] without running anything: it has no status command that
/// answers signed in or out without a model request. A throwaway HOME/GEMINI_HOME still reads
/// the active session/server, and the local language server hub only exists while an
/// Antigravity process is running.
pub(crate) async fn probe_unattended_with_env(
    provider: &str,
    repo: &Path,
    env_overrides: &[(String, String)],
) -> Probe {
    let Some((program, args)) = status_args(provider) else {
        return Probe::Unknown;
    };
    // Building a WSL check may scan the distro (`wsl.exe`), so it is built off the async workers.
    let (repo, env_overrides) = (repo.to_owned(), env_overrides.to_vec());
    tokio::task::spawn_blocking(move || {
        run_check(check_command_with_env(program, args, &repo, &env_overrides))
    })
    .await
    .unwrap_or(Probe::Unknown)
}

/// Probes `provider`'s sign-in status in `repo` under the default environment without sending a
/// model request.
#[cfg(test)]
pub(crate) async fn probe_unattended(provider: &str, repo: &Path) -> Probe {
    probe_unattended_with_env(provider, repo, &[]).await
}

/// Checks that `agent` can run unattended in `repo` under `profile_id` and `env_overrides`
/// before Noyce starts it.
///
/// # Errors
/// Returns the shared signed-out reason, with its recovery step, when the agent is signed out.
pub(crate) async fn check_unattended_with_profile(
    agent: &str,
    repo: &Path,
    profile_id: &str,
    env_overrides: &[(String, String)],
) -> Result<(), String> {
    let Some(provider) = provider_id(agent) else {
        return Ok(());
    };
    let distro = noyce_pty::wsl::target(repo).map(|(distro, _)| distro);
    // A saved long-lived token for this (profile, environment) signs the run in by itself.
    // Neither profiles nor environments ever share or fall back across boundaries.
    let long_lived = noyce_pty::claude_token::profile_token(profile_id, distro.as_deref())
        .is_some()
        || (profile_id == noyce_core::profiles::DEFAULT_PROFILE_ID
            && distro.is_none()
            && noyce_pty::claude_token::for_headless(agent).is_some());
    if provider == "claude" && long_lived {
        return Ok(());
    }
    let probe = probe_unattended_with_env(provider, repo, env_overrides).await;
    if ready(probe) {
        Ok(())
    } else {
        tracing::warn!("{provider} is signed out; an unattended run was not started");
        Err(crate::vendor_limits::signed_out_to_run_in(
            provider,
            distro.as_deref(),
        ))
    }
}

/// Checks that `agent` can run unattended in `repo` under the default profile before Noyce starts it.
///
/// # Errors
/// Returns the shared signed-out reason, with its recovery step, when the agent is signed out.
#[cfg(test)]
pub(crate) async fn check_unattended(agent: &str, repo: &Path) -> Result<(), String> {
    check_unattended_with_profile(agent, repo, noyce_core::profiles::DEFAULT_PROFILE_ID, &[]).await
}

/// The check for this computer's agent, or the one installed in the WSL distro that owns
/// `repo` (a WSL folder runs the distro's agent), scoped by `env_overrides`.
fn check_command_with_env(
    program: &str,
    args: &[&str],
    repo: &Path,
    env_overrides: &[(String, String)],
) -> std::process::Command {
    let mut command = match noyce_pty::wsl::target(repo) {
        Some((distro, cwd)) => {
            // The distro's CLI by the path the shared scan found (`~/.local/bin`, nvm, ...).
            let inner = noyce_pty::LaunchCommand {
                executable: program.to_owned(),
                arguments: args.iter().map(|arg| (*arg).to_owned()).collect(),
            };
            let mut command = std::process::Command::new("wsl.exe");
            match noyce_pty::wsl::wrap_with_env(&distro, &cwd, &inner, &[]) {
                Ok(wrapped) => command.args(wrapped.arguments),
                // An unusable distro name: wsl.exe refuses it, so the check reads as unknown.
                Err(_) => command.args(["-d", &distro, "--exec", program]).args(args),
            };
            let mut wslenv_keys: Vec<String> = Vec::new();
            for (key, value) in env_overrides {
                if PROFILE_CREDENTIAL_ENVS.contains(&key.as_str())
                    && value.starts_with('/')
                    && !value.chars().any(char::is_control)
                {
                    command.env(key, value);
                    wslenv_keys.push(format!("{key}/u"));
                }
            }
            if !wslenv_keys.is_empty() {
                command.env("WSLENV", wslenv_keys.join(":"));
            }
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt as _;
                command.creation_flags(0x0800_0000);
            }
            command
        }
        None => {
            let mut command = noyce_platform::executables::background_agent_command(program);
            command.args(args);
            for (key, value) in env_overrides {
                if PROFILE_CREDENTIAL_ENVS.contains(&key.as_str()) {
                    command.env(key, value);
                }
            }
            command
        }
    };
    command.env_remove(noyce_pty::claude_token::ENV);
    command
}

#[cfg(test)]
fn check_command(program: &str, args: &[&str], repo: &Path) -> std::process::Command {
    check_command_with_env(program, args, repo, &[])
}

/// Runs a check with no input, killing it at the timeout. Output is read only for the
/// `loggedIn` field and never logged.
fn run_check(mut command: std::process::Command) -> Probe {
    use std::io::Read as _;
    use std::process::Stdio;
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        return Probe::Unknown;
    };
    let deadline = std::time::Instant::now() + CHECK_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Probe::Unknown;
            }
        }
    };
    // The check prints a few lines; it has exited, so reading cannot block on a full pipe
    // for long. Codex writes its status to standard error.
    let mut output = String::new();
    if let Some(out) = child.stdout.take() {
        let _ = out.take(64 * 1024).read_to_string(&mut output);
    }
    let mut err = String::new();
    if let Some(out) = child.stderr.take() {
        let _ = out.take(64 * 1024).read_to_string(&mut err);
    }
    if !err.trim().is_empty() && output.trim().is_empty() {
        output = err;
    }
    judge(status.success(), &output)
}

/// Whether any enabled bot (primary or fallback agent) across any profile, or active scheduled
/// task, runs Claude, so Noyce should keep the Claude sign-in fresh.
#[must_use]
pub(crate) fn uses_claude_unattended(db: &Database) -> bool {
    let claude = |agent: &str| provider_id(agent) == Some("claude");
    let jobs = crate::repo_triggers::load_jobs(db).unwrap_or_default();
    let mut bots: Vec<crate::bots::BotConnector> =
        crate::bots::load_json(db, crate::bots::CONNECTORS_KEY).unwrap_or_default();
    if let Ok(profiles) = db.list_profiles() {
        for profile in profiles {
            if let Ok(Some(raw)) = db.get_profile_pref(&profile.id, crate::bots::CONNECTORS_KEY)
                && let Ok(scoped) = serde_json::from_str::<Vec<crate::bots::BotConnector>>(&raw)
            {
                bots.extend(scoped);
            }
        }
    }
    any_claude(
        jobs.iter()
            .filter(|job| !job.paused && !job.cancelled)
            .map(|job| job.agent.as_str()),
        bots.iter().filter(|bot| bot.enabled).flat_map(|bot| {
            std::iter::once(bot.agent.as_str())
                .chain(bot.fallbacks.iter().map(|choice| choice.agent.as_str()))
        }),
        claude,
    )
}

fn any_claude<'a>(
    jobs: impl Iterator<Item = &'a str>,
    bots: impl Iterator<Item = &'a str>,
    claude: impl Fn(&str) -> bool,
) -> bool {
    jobs.chain(bots).any(claude)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_out_check_blocks_and_anything_unclear_lets_the_run_start() {
        // `claude auth status` in an empty home: exit 1 and this JSON.
        let claude_out = "{\n  \"loggedIn\": false,\n  \"authMethod\": \"none\"\n}";
        assert_eq!(judge(false, claude_out), Probe::SignedOut);
        assert_eq!(judge(true, r#"{"loggedIn": true}"#), Probe::SignedIn);
        assert_eq!(judge(false, "Not logged in"), Probe::SignedOut, "codex");
        assert_eq!(judge(true, "Logged in using ChatGPT"), Probe::SignedIn);
        assert_eq!(
            judge(false, "Error: Missing optional dependency"),
            Probe::Unknown
        );
        assert!(!ready(Probe::SignedOut));
        assert!(ready(Probe::Unknown), "a check that cannot run fails open");
    }

    #[test]
    fn every_provider_maps_to_its_own_check() {
        assert_eq!(provider_id("claude-code"), Some("claude"));
        assert_eq!(provider_id("codex"), Some("codex"));
        assert_eq!(provider_id("antigravity"), Some("antigravity"));
        assert_eq!(provider_id("cli:deploy"), None);
        assert_eq!(
            status_args("claude"),
            Some(("claude", &["auth", "status"][..]))
        );
        assert_eq!(
            status_args("codex"),
            Some(("codex", &["login", "status"][..]))
        );
        assert_eq!(status_args("antigravity"), None);
    }

    #[tokio::test]
    async fn agents_without_a_check_start_without_one() {
        let dir = tempfile::tempdir().expect("dir");
        assert_eq!(check_unattended("cli:deploy", dir.path()).await, Ok(()));
        assert_eq!(check_unattended("antigravity", dir.path()).await, Ok(()));
        assert_eq!(
            probe_unattended("antigravity", dir.path()).await,
            Probe::Unknown
        );
        assert!(ready(Probe::Unknown));
    }

    #[test]
    fn the_signed_out_reason_names_the_recovery_and_the_lasting_fix() {
        let claude = crate::vendor_limits::signed_out_to_run("claude");
        assert!(claude.contains("did not start"));
        assert!(claude.contains("claude auth login"));
        assert!(claude.contains("Settings, Agents, Claude Code"));
        let codex = crate::vendor_limits::signed_out_to_run("codex");
        assert!(codex.contains("codex login"));
        assert!(!codex.contains("long-lived"));
        // Bots hand a signed-out run to their next agent: the reason must read as a sign-in
        // problem to `bot_inbound::fallback_reason`.
        assert!(claude.to_lowercase().contains("login"));
    }

    #[test]
    fn a_wsl_run_is_told_to_sign_in_inside_its_own_distro() {
        let wsl = crate::vendor_limits::signed_out_to_run_in("claude", Some("Ubuntu-22.04"));
        assert!(
            wsl.contains("Claude in WSL (Ubuntu-22.04) is signed out"),
            "{wsl}"
        );
        assert!(
            wsl.contains("Run `claude auth login` in WSL (Ubuntu-22.04), or save a long-lived token for it in Settings, Agents, Claude Code"),
            "{wsl}"
        );
        let codex = crate::vendor_limits::signed_out_to_run_in("codex", Some("Debian"));
        assert!(
            codex.contains("Run `codex login` in WSL (Debian), then ask again"),
            "{codex}"
        );
        assert!(!codex.contains("long-lived"));
    }

    #[test]
    fn only_active_claude_tasks_and_bots_need_the_sign_in_kept_fresh() {
        let claude = |agent: &str| provider_id(agent) == Some("claude");
        assert!(!any_claude(["codex"].into_iter(), [].into_iter(), claude));
        assert!(any_claude(
            ["codex"].into_iter(),
            ["claude-code"].into_iter(),
            claude
        ));
        assert!(any_claude(["claude"].into_iter(), [].into_iter(), claude));
        assert!(!any_claude([].into_iter(), [].into_iter(), claude));
    }

    #[test]
    fn an_enabled_claude_bot_needs_the_sign_in_kept_fresh() {
        let db = Database::open_in_memory().expect("database");
        assert!(!uses_claude_unattended(&db), "nothing set up");
        let mut bot = crate::bots::BotConnector {
            agent: "claude-code".into(),
            enabled: false,
            ..Default::default()
        };
        crate::bots::save_json(&db, crate::bots::CONNECTORS_KEY, &[bot.clone()]).expect("save");
        assert!(!uses_claude_unattended(&db), "disabled bot");
        bot.enabled = true;
        crate::bots::save_json(&db, crate::bots::CONNECTORS_KEY, &[bot.clone()]).expect("save");
        assert!(uses_claude_unattended(&db));
        bot.agent = "codex".into();
        bot.fallbacks = vec![crate::bots::AgentChoice {
            agent: "claude".into(),
            ..Default::default()
        }];
        crate::bots::save_json(&db, crate::bots::CONNECTORS_KEY, &[bot]).expect("save");
        assert!(uses_claude_unattended(&db), "Claude as a fallback counts");
    }

    #[test]
    fn checks_never_carry_the_long_lived_token() {
        let dir = tempfile::tempdir().expect("dir");
        let command = check_command("claude", &["auth", "status"], dir.path());
        assert!(command.get_envs().any(|(key, value)| {
            key == std::ffi::OsStr::new(noyce_pty::claude_token::ENV) && value.is_none()
        }));
        let args: Vec<_> = command.get_args().collect();
        assert!(
            args.iter()
                .all(|arg| !arg.to_string_lossy().contains("token"))
        );
    }

    #[test]
    fn keepalive_runs_for_limits_or_for_unattended_claude() {
        use crate::vendor_limits::keepalive_due;
        assert!(!keepalive_due(false, false));
        assert!(keepalive_due(true, false));
        assert!(
            keepalive_due(false, true),
            "independent of the exact-limits switch"
        );
    }

    #[test]
    fn check_command_honors_profile_credential_envs_and_rejects_windows_paths_on_wsl() {
        let env = vec![
            (
                "CLAUDE_CONFIG_DIR".to_owned(),
                "/home/dev/.claude-work".to_owned(),
            ),
            ("CODEX_HOME".to_owned(), r"D:\windows\codex".to_owned()),
            ("UNRELATED_SECRET".to_owned(), "should-not-pass".to_owned()),
        ];

        let host_cmd = check_command_with_env(
            "claude",
            &["auth", "status"],
            Path::new("D:\\work\\repo"),
            &env,
        );
        assert!(host_cmd.get_envs().any(|(k, v)| {
            k == "CLAUDE_CONFIG_DIR" && v == Some(std::ffi::OsStr::new("/home/dev/.claude-work"))
        }));
        assert!(host_cmd.get_envs().any(|(k, v)| {
            k == "CODEX_HOME" && v == Some(std::ffi::OsStr::new(r"D:\windows\codex"))
        }));
        assert!(!host_cmd.get_envs().any(|(k, _)| k == "UNRELATED_SECRET"));

        let wsl_cmd = check_command_with_env(
            "claude",
            &["auth", "status"],
            Path::new(r"\\wsl.localhost\Ubuntu-22.04\home\dev\repo"),
            &env,
        );
        assert!(wsl_cmd.get_envs().any(|(k, v)| {
            k == "CLAUDE_CONFIG_DIR" && v == Some(std::ffi::OsStr::new("/home/dev/.claude-work"))
        }));
        assert!(
            !wsl_cmd
                .get_envs()
                .any(|(k, v)| k == "CODEX_HOME" && v.is_some()),
            "Windows path must never be forwarded into WSL probes"
        );
        let wslenv = wsl_cmd
            .get_envs()
            .find(|(k, _)| *k == "WSLENV")
            .and_then(|(_, v)| v)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        assert_eq!(wslenv, "CLAUDE_CONFIG_DIR/u");
    }

    #[test]
    fn uses_claude_unattended_scans_profile_scoped_bots() {
        let db = Database::open_in_memory().expect("database");
        db.save_profile(&noyce_core::profiles::Profile {
            id: "work".into(),
            name: "Work".into(),
            color: "#3b82f6".into(),
            is_default: false,
            repo_rules: Vec::new(),
            folder_rules: Vec::new(),
            agents: Default::default(),
            browser_partition: noyce_core::profiles::browser_partition_for("work"),
            primary_bot_host_id: None,
            bot_lease_epoch: 0,
            created_at: String::new(),
            updated_at: String::new(),
        })
        .expect("save work profile");
        let bot = crate::bots::BotConnector {
            agent: "claude-code".into(),
            enabled: true,
            ..Default::default()
        };
        let encoded = serde_json::to_string(&[bot]).expect("encode");
        db.set_profile_pref("work", crate::bots::CONNECTORS_KEY, &encoded)
            .expect("set pref");
        assert!(uses_claude_unattended(&db));
    }
}
