//! Installing and updating an agent's command line tool from the app: the console shows the
//! official command, the person agrees, and it is typed into a terminal they watch, on this
//! computer or in a WSL distro. Machines over SSH have their own terminal
//! (`ssh_remote::machine_terminal`). Nothing here runs by itself or asks for administrator rights.

use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// A shell takes a moment to draw its prompt; the command is typed after it.
const PROMPT_WAIT: Duration = Duration::from_millis(700);

const PREFIX: &str = "workspace-terminal-agents-";

/// Commands this module answers.
pub(crate) fn handles(kind: &str) -> bool {
    matches!(kind, "agent_terminal" | "agent_terminal_close")
}

pub(crate) async fn command(request: &Value) -> Value {
    let done = if request["type"] == "agent_terminal_close" {
        close(request).await
    } else {
        open(request).await
    };
    done.unwrap_or_else(|message| json!({"type": "error", "message": message}))
}

/// The command to type, when it is one of Noyce's own for this agent and system. The console
/// sends back exactly what the person read, so nothing else can run.
fn checked(agent: &str, distro: Option<&str>, shown: &str) -> Result<&'static str, String> {
    let os = if distro.is_some() {
        noyce_core::agent_cli::TargetOs::Linux
    } else {
        noyce_platform::executables::current_os()
    };
    let cli = noyce_core::agent_cli::find(agent)
        .ok_or("Noyce has no install command for this agent. Follow the agent's own guide.")?;
    [cli.install_command(os), cli.repair_command(os)]
        .into_iter()
        .find(|known| *known == shown)
        .ok_or_else(|| {
            "This command has changed since it was shown. Refresh, then try again.".to_owned()
        })
}

/// One terminal per agent and place, so a second press shows the running install.
fn terminal_id(agent: &str, distro: Option<&str>) -> String {
    use sha2::Digest as _;
    let digest = sha2::Sha256::digest(format!("{agent}@{}", distro.unwrap_or_default()));
    let hash: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    format!("{PREFIX}{hash}")
}

/// The Windows shell that reads `command`: the `irm` installers are PowerShell, and npm's own
/// PowerShell script is blocked by the default Windows policy, which `cmd` does not have.
fn windows_shell(command: &str) -> &'static str {
    if command.starts_with("npm ") {
        "cmd"
    } else {
        "powershell"
    }
}

async fn open(request: &Value) -> Result<Value, String> {
    let agent = request["agent"].as_str().unwrap_or_default().to_owned();
    let distro = request["distro"].as_str().map(str::to_owned);
    if distro
        .as_deref()
        .is_some_and(|name| !crate::onboarding::valid_distro(name))
    {
        return Err("Noyce does not know this WSL distro. Refresh, then try again.".to_owned());
    }
    let line = checked(
        &agent,
        distro.as_deref(),
        request["command"].as_str().unwrap_or_default(),
    )?;
    let id = terminal_id(&agent, distro.as_deref());
    if noyce_pty::list_active_sessions()
        .iter()
        .any(|record| record.session_id == id)
    {
        return Ok(json!({"type": "agent_terminal", "terminal_id": id, "typed": false}));
    }
    let place = distro.clone();
    let folder: PathBuf = tokio::task::spawn_blocking(move || {
        if place.is_none() && noyce_platform::runs_as_administrator() {
            return Err("Noyce runs with administrator rights here, so it installs nothing itself. Copy the command and run it in your own terminal.".to_owned());
        }
        match place {
            None => Ok(noyce_platform::user_home_dir()),
            Some(distro) => crate::onboarding::wsl_home(&distro).ok_or_else(|| {
                format!("Noyce could not open {distro}. Start it, then try again.")
            }),
        }
    })
    .await
    .map_err(|_| "Noyce could not open a terminal. Try again.".to_owned())??;
    let env: Vec<(String, String)> = (cfg!(windows) && distro.is_none())
        .then(|| {
            (
                noyce_pty::TERMINAL_SHELL_ENV.to_owned(),
                windows_shell(line).to_owned(),
            )
        })
        .into_iter()
        .collect();
    let record = noyce_pty::launch_session_with_env(&id, "terminal", &folder, None, None, &env)
        .await
        .map_err(|error| format!("Noyce could not open a terminal: {error}"))?;
    tokio::time::sleep(PROMPT_WAIT).await;
    noyce_pty::send_input(&record, format!("{line}\r").as_bytes())
        .await
        .map_err(|_| {
            "The terminal is open, but the command could not be typed. Copy it into the terminal."
                .to_owned()
        })?;
    Ok(json!({"type": "agent_terminal", "terminal_id": id, "typed": true}))
}

async fn close(request: &Value) -> Result<Value, String> {
    let id = request["terminal_id"].as_str().unwrap_or_default();
    if !id.starts_with(PREFIX) {
        return Err("That is not a terminal Noyce opened to install an agent.".to_owned());
    }
    let open = noyce_pty::list_active_sessions()
        .iter()
        .any(|record| record.session_id == id);
    if open && noyce_pty::stop_session(id).await.is_err() {
        return Err("The terminal could not be closed. Type exit in it, or close it again.".into());
    }
    Ok(json!({"type": "agent_terminal_closed", "terminal_id": id}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_official_command_of_the_agent_is_ever_typed() {
        for cli in &noyce_core::agent_cli::AGENT_CLIS {
            let os = noyce_core::agent_cli::TargetOs::Linux;
            for known in [cli.install_command(os), cli.repair_command(os)] {
                assert_eq!(checked(cli.provider, Some("Ubuntu"), known), Ok(known));
                assert!(!known.contains("sudo"), "{known}");
            }
        }
        for (agent, command) in [
            ("codex", "npm install -g something-else"),
            ("codex", "npm install -g @openai/codex; rm -rf ~"),
            ("claude", "npm install -g @openai/codex"),
            ("codex", ""),
            ("aider", "npm install -g aider"),
        ] {
            assert!(
                checked(agent, Some("Ubuntu"), command).is_err(),
                "{command}"
            );
            let reply = super::command(&json!({
                "type": "agent_terminal", "agent": agent, "distro": "Ubuntu", "command": command
            }))
            .await;
            assert_eq!(reply["type"], "error");
        }
        let reply = super::command(&json!({
            "type": "agent_terminal", "agent": "codex", "distro": "-x; y",
            "command": "npm install -g @openai/codex"
        }))
        .await;
        assert_eq!(reply["type"], "error");
        // Only the terminals opened here are closed here.
        let reply =
            super::command(&json!({"type": "agent_terminal_close", "terminal_id": "codex-1"}))
                .await;
        assert_eq!(reply["type"], "error");
    }

    #[test]
    fn each_place_has_its_own_terminal_and_windows_its_right_shell() {
        assert_ne!(terminal_id("codex", None), terminal_id("codex", Some("U")));
        assert_eq!(windows_shell("npm install -g @openai/codex"), "cmd");
        assert_eq!(
            windows_shell("irm https://claude.ai/install.ps1 | iex"),
            "powershell"
        );
    }
}
