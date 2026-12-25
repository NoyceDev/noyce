//! Per-provider setup status for onboarding, Settings > Agents and the doctor (ADR 0061).
//!
//! Detection only: files are checked for existence or non-secret fields (the Claude account
//! email), never token values. Login commands are shown, never run.

use crate::doctor::AgentCliStatus;
use serde::Serialize;
use std::path::PathBuf;

/// Providers onboarding can set up, in display order.
pub const PROVIDERS: [&str; 4] = ["claude", "codex", "antigravity", "opencode"];

/// How far one step has got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// Verified complete.
    Done,
    /// Needs the user to run `command`.
    Todo,
    /// Configured; waiting for evidence (a first reading or session).
    Waiting,
    /// Cannot be checked right now (for example a stopped WSL distro).
    Unknown,
}

/// Certainty of a step's verdict (SPEC invariant 6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// Read directly (process exit, config entry, stored row).
    Exact,
    /// Inferred from indirect evidence such as a file's presence.
    Estimated,
    /// Not determined.
    Unknown,
}

/// One checklist step.
#[derive(Debug, Clone, Serialize)]
pub struct Step {
    /// `installed`, `signed_in`, `integrated`, `protocol_approvals`, `limits`, `first_data`.
    pub id: &'static str,
    /// Short title.
    pub label: &'static str,
    /// Current state.
    pub state: StepState,
    /// Optional steps never count against completeness.
    pub optional: bool,
    /// Certainty of `state`.
    pub trust: Trust,
    /// One-line observation or explanation.
    pub note: String,
    /// Command the user runs in their own terminal to finish the step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Command that brings an installed agent up to date, when Noyce knows the one that fits how
    /// it was installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
    /// Short words for the Home checklist when the step needs doing for a reason other than
    /// never having been done (Noyce moved since setup); the console's usual words otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub missing: Option<String>,
}

/// Status for one provider, optionally inside a WSL distro.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderStatus {
    /// `claude`, `codex`, `antigravity` or `opencode`.
    pub provider: &'static str,
    /// Display name.
    pub name: &'static str,
    /// WSL distro the checks target, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distro: Option<String>,
    /// CLI version line when installed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Signed-in account label (email) when the CLI records one; never a credential.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// `true` when every required step is done.
    pub ready: bool,
    /// Whether a chat can start: installed and not known to be signed out. `None` when Noyce
    /// cannot tell (a distro it could not check, or a sign-in it cannot read).
    pub can_start: Option<bool>,
    /// Ordered checklist.
    pub steps: Vec<Step>,
}

/// Everything the evaluation reads, so tests can use temp homes.
pub struct Inputs<'a> {
    /// Provider id.
    pub provider: &'a str,
    /// WSL distro, if the checks target one.
    pub distro: Option<&'a str>,
    /// `false` when the distro is stopped: its files are not read (discovery never boots one).
    pub reachable: bool,
    /// Linux or user home holding `.claude`, `.codex`, `.gemini`.
    pub home: PathBuf,
    /// Claude config dir (`CLAUDE_CONFIG_DIR` or `<home>/.claude`).
    pub claude_dir: PathBuf,
    /// Codex home (`CODEX_HOME` or `<home>/.codex`).
    pub codex_dir: PathBuf,
    /// Gemini home (`GEMINI_HOME` or `<home>/.gemini`).
    pub gemini_dir: PathBuf,
    /// Noyce home (opt-in files).
    pub noyce_home: PathBuf,
    /// CLI probe result; `None` when not probed.
    pub cli: Option<AgentCliStatus>,
    /// Protocol approvals opted in for this agent.
    pub protocol_approvals: bool,
    /// Latest recorded session for this agent, as a short label.
    pub first_session: Option<String>,
    /// A Claude limits reading exists.
    pub claude_reading: bool,
    /// Target OS family for install commands: `windows`, `macos`, `linux`.
    pub os: &'a str,
}

fn name(provider: &str) -> &'static str {
    match provider {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        _ => "Antigravity",
    }
}

/// Official install command for `provider` on `os` (a distro always uses Linux), from the one
/// table every surface reads (`noyce_core::agent_cli`).
#[must_use]
pub fn install_command(provider: &str, os: &str) -> Option<String> {
    noyce_core::agent_cli::find(provider).map(|cli| {
        cli.install_command(noyce_core::agent_cli::TargetOs::parse(os))
            .to_owned()
    })
}

fn login_command(provider: &str) -> &'static str {
    match provider {
        "claude" => "claude  (then type /login)",
        "codex" => "codex login",
        "opencode" => "opencode auth login",
        // Run with no arguments, agy opens a browser sign-in the first time.
        _ => "agy  (then finish sign-in in the browser)",
    }
}

fn step(id: &'static str, label: &'static str, state: StepState, trust: Trust) -> Step {
    Step {
        id,
        label,
        state,
        optional: false,
        trust,
        note: String::new(),
        command: None,
        update: None,
        missing: None,
    }
}

fn unreachable_step(id: &'static str, label: &'static str, distro: &str) -> Step {
    Step {
        note: format!("{distro} is not running; start it to check"),
        ..step(id, label, StepState::Unknown, Trust::Unknown)
    }
}

fn installed_step(inputs: &Inputs<'_>, os: &str) -> Step {
    let base = step("installed", "Installed", StepState::Unknown, Trust::Unknown);
    let missing = inputs.distro.map_or_else(
        || "Not found on PATH".to_owned(),
        |distro| format!("Not installed in WSL: {distro}"),
    );
    match &inputs.cli {
        Some(cli) if cli.detected && cli.problem.is_some() => Step {
            state: StepState::Todo,
            trust: Trust::Exact,
            note: cli.problem.clone().unwrap_or_default(),
            command: noyce_core::agent_cli::find(inputs.provider).map(|agent| {
                agent
                    .repair_command(noyce_core::agent_cli::TargetOs::parse(os))
                    .to_owned()
            }),
            missing: Some("Needs reinstalling.".into()),
            ..base
        },
        Some(cli) if cli.detected => Step {
            state: StepState::Done,
            trust: Trust::Exact,
            update: noyce_core::agent_cli::find(inputs.provider).and_then(|agent| {
                let os = noyce_core::agent_cli::TargetOs::parse(os);
                agent
                    .update_command(os, cli.binary.as_deref()?)
                    .map(str::to_owned)
            }),
            note: cli.version.clone().unwrap_or_else(|| {
                match (
                    inputs.distro,
                    cli.binary.as_deref().and_then(|b| b.rsplit_once('/')),
                ) {
                    (Some(_), Some((folder, _))) => format!("Found in {folder}"),
                    _ => "Found; version not reported".into(),
                }
            }),
            ..base
        },
        Some(_) => Step {
            state: StepState::Todo,
            trust: Trust::Exact,
            note: missing,
            command: install_command(inputs.provider, os),
            ..base
        },
        None => Step {
            note: "Not checked".into(),
            command: install_command(inputs.provider, os),
            ..base
        },
    }
}

/// Claude account email from `.claude.json` (a non-secret field), if recorded.
fn claude_account(inputs: &Inputs<'_>) -> Option<String> {
    // A distro's own `CLAUDE_CONFIG_DIR` is not this process's.
    let config_dir = inputs
        .distro
        .is_none()
        .then(|| noyce_core::env::user_dir("CLAUDE_CONFIG_DIR"))
        .flatten();
    claude_account_at(config_dir.as_deref(), &inputs.home)
}

/// Claude account email recorded in the `.claude.json` Claude Code uses: in `config_dir`
/// (`CLAUDE_CONFIG_DIR`) when set, else in `home`. Never reads a credential.
pub(crate) fn claude_account_at(
    config_dir: Option<&std::path::Path>,
    home: &std::path::Path,
) -> Option<String> {
    let path = noyce_core::integration::claude_user_config_path(config_dir, home);
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    value
        .pointer("/oauthAccount/emailAddress")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn signed_in_step(inputs: &Inputs<'_>, account: Option<&str>) -> Step {
    let base = step("signed_in", "Signed in", StepState::Todo, Trust::Estimated);
    let todo = |note: &str| Step {
        note: note.into(),
        command: Some(login_command(inputs.provider).into()),
        ..base.clone()
    };
    match inputs.provider {
        "claude" => {
            let creds = inputs.claude_dir.join(".credentials.json");
            if creds.is_file() || account.is_some() {
                Step {
                    state: StepState::Done,
                    note: account.map_or_else(
                        || "Sign-in recorded".into(),
                        |email| format!("Signed in as {email}"),
                    ),
                    ..base
                }
            } else {
                todo("No sign-in recorded")
            }
        }
        // OpenCode can sign in to many providers or read API keys from the environment, and
        // Noyce has not verified where it records a sign-in: say so rather than guess.
        "opencode" => Step {
            state: StepState::Unknown,
            trust: Trust::Unknown,
            note: "Noyce cannot check OpenCode sign-in. If OpenCode asks you to connect a provider, run this command.".into(),
            command: Some(login_command(inputs.provider).into()),
            ..base
        },
        "codex" => {
            if inputs.codex_dir.join("auth.json").is_file() {
                Step {
                    state: StepState::Done,
                    note: "Sign-in recorded".into(),
                    ..base
                }
            } else {
                todo("No sign-in recorded")
            }
        }
        _ => {
            let ran = ["antigravity", "antigravity-cli", "antigravity-ide"]
                .iter()
                .any(|dir| inputs.gemini_dir.join(dir).is_dir());
            if ran {
                Step {
                    state: StepState::Done,
                    note: "Antigravity has run here; sign-in assumed".into(),
                    ..base
                }
            } else {
                todo("Antigravity has not run here yet")
            }
        }
    }
}

fn integrated_step(inputs: &Inputs<'_>) -> Step {
    let check = crate::doctor::check_claude_integration(&inputs.claude_dir, inputs.distro);
    let hook = check
        .details
        .as_ref()
        .and_then(|d| d.get("hook_installed"))
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    let base = step("integrated", "Noyce hook", StepState::Todo, Trust::Exact);
    if crate::doctor::check_moved(&check) {
        Step {
            note: check.summary,
            command: Some("noyce integrate claude".into()),
            missing: Some("Noyce moved since its hook was added. Set it up again.".into()),
            ..base
        }
    } else if hook {
        Step {
            state: StepState::Done,
            note: check.summary,
            ..base
        }
    } else {
        Step {
            note: "Lets Noyce show Claude Code limits and send its approval requests to your phone. Your settings file is backed up first.".into(),
            command: Some("noyce integrate claude".into()),
            ..base
        }
    }
}

fn protocol_step(inputs: &Inputs<'_>) -> Step {
    let base = Step {
        optional: true,
        ..step(
            "protocol_approvals",
            "Phone and console approvals",
            StepState::Todo,
            Trust::Exact,
        )
    };
    if inputs.protocol_approvals {
        Step {
            state: StepState::Done,
            note: "New launches run in protocol mode".into(),
            ..base
        }
    } else {
        Step {
            note: "Optional: answer approval prompts from your phone or the console".into(),
            command: Some(format!(
                "noyce protocol-approvals enable {}",
                inputs.provider
            )),
            ..base
        }
    }
}

/// A stale reading (an old status line, say) must not mark limits as set up: the person would
/// never be offered the API source that keeps Claude limits fresh from the desktop app.
const CLAUDE_READING_FRESH: chrono::Duration = chrono::Duration::hours(6);

fn fresh_claude_reading(
    rows: &[noyce_core::QuotaSnapshot],
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    rows.iter()
        .any(|r| r.provider == "claude-code" && now - r.observed_at <= CLAUDE_READING_FRESH)
}

fn limits_step(inputs: &Inputs<'_>) -> Step {
    let consent = inputs.noyce_home.join("vendor-limits.json");
    let enabled = crate::vendor_limits::enabled_in(&consent, "claude")
        || inputs
            .noyce_home
            .join(noyce_ingest::CLAUDE_LIMITS_FILE)
            .is_file();
    let base = Step {
        optional: true,
        ..step("limits", "Exact limits", StepState::Todo, Trust::Exact)
    };
    match (enabled, inputs.claude_reading) {
        (_, true) => Step {
            state: StepState::Done,
            note: "Limits reading received".into(),
            ..base
        },
        (true, false) => Step {
            state: StepState::Waiting,
            note: "Enabled; waiting for the first reading (polled every minute)".into(),
            ..base
        },
        (false, false) => Step {
            note: "Optional: read plan limits from Anthropic with your existing sign-in".into(),
            command: Some("noyce limits enable claude".into()),
            ..base
        },
    }
}

fn first_data_step(inputs: &Inputs<'_>) -> Step {
    let base = step(
        "first_data",
        "First session seen",
        StepState::Waiting,
        Trust::Exact,
    );
    match &inputs.first_session {
        Some(label) => Step {
            state: StepState::Done,
            note: label.clone(),
            ..base
        },
        None => Step {
            note: "Start a session; it appears here once ingested".into(),
            command: Some(
                match inputs.provider {
                    "claude" => "claude",
                    "codex" => "codex",
                    "opencode" => "opencode",
                    _ => "agy",
                }
                .into(),
            ),
            ..base
        },
    }
}

/// Builds the checklist for one provider. Pure apart from reading small local files.
#[must_use]
pub fn evaluate(inputs: &Inputs<'_>) -> ProviderStatus {
    let provider = PROVIDERS
        .iter()
        .copied()
        .find(|p| *p == inputs.provider)
        .unwrap_or("antigravity");
    let os = if inputs.distro.is_some() {
        "linux"
    } else {
        inputs.os
    };
    let account = if provider == "claude" && inputs.reachable {
        claude_account(inputs)
    } else {
        None
    };
    let mut steps = vec![installed_step(inputs, os)];
    let distro = inputs.distro.unwrap_or("");
    let file_step = |id, label, build: &dyn Fn() -> Step| {
        if inputs.reachable {
            build()
        } else {
            unreachable_step(id, label, distro)
        }
    };
    steps.push(file_step("signed_in", "Signed in", &|| {
        signed_in_step(inputs, account.as_deref())
    }));
    if provider == "claude" {
        steps.push(file_step("integrated", "Noyce hook", &|| {
            integrated_step(inputs)
        }));
        steps.push(limits_step(inputs));
    } else if provider != "opencode" {
        // OpenCode has no protocol mode: it keeps its own approval settings.
        steps.push(protocol_step(inputs));
    }
    steps.push(first_data_step(inputs));
    let ready = steps
        .iter()
        .all(|s| s.optional || s.state == StepState::Done);
    let state_of = |id: &str| steps.iter().find(|s| s.id == id).map(|s| s.state);
    let can_start = match (state_of("installed"), state_of("signed_in")) {
        (Some(StepState::Todo), _)
        | (Some(StepState::Done), Some(StepState::Todo | StepState::Waiting)) => Some(false),
        (Some(StepState::Done), Some(StepState::Done)) => Some(true),
        _ => None,
    };
    ProviderStatus {
        provider,
        name: name(provider),
        distro: inputs.distro.map(str::to_owned),
        version: inputs.cli.as_ref().and_then(|c| c.version.clone()),
        account,
        ready,
        can_start,
        steps,
    }
}

fn env_dir(var: &str, fallback: PathBuf) -> PathBuf {
    noyce_core::env::user_dir(var).unwrap_or(fallback)
}

fn current_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

fn agent_id(provider: &str) -> (&'static str, &'static str) {
    match provider {
        "claude" => ("claude", "claude-code"),
        "codex" => ("codex", "codex"),
        "opencode" => ("opencode", "opencode"),
        _ => ("agy", "antigravity"),
    }
}

/// Short CLI probe cache so 2-second polling does not spawn `--version` every time.
static CLI_CACHE: std::sync::Mutex<Vec<(String, std::time::Instant, AgentCliStatus)>> =
    std::sync::Mutex::new(Vec::new());
const CLI_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(6);

pub(crate) async fn probe_cli(
    exe: &'static str,
    distro: Option<&str>,
    reachable: bool,
) -> Option<AgentCliStatus> {
    let key = format!("{exe}@{}", distro.unwrap_or(""));
    if let Ok(cache) = CLI_CACHE.lock()
        && let Some((_, at, hit)) = cache.iter().find(|(k, _, _)| *k == key)
        && at.elapsed() < CLI_CACHE_TTL
    {
        return Some(hit.clone());
    }
    let status = match distro {
        None => crate::doctor::probe_one_cli(exe).await,
        Some(_) if !reachable => return None,
        Some(distro) => {
            // The shared scan: the login shell's PATH, then the install folders and nvm.
            let owned = distro.to_owned();
            let scan =
                tokio::task::spawn_blocking(move || noyce_platform::wsl::agent_clis(&owned, false))
                    .await
                    .ok()
                    .flatten()?;
            let found = scan.get(exe).map(str::to_owned);
            let problem = match found.clone() {
                Some(path) => {
                    let owned = distro.to_owned();
                    tokio::task::spawn_blocking(move || {
                        let broken = noyce_platform::wsl::agent_broken(&owned, exe, &path)?;
                        Some(crate::doctor::problem_text(broken, exe, &path))
                    })
                    .await
                    .ok()
                    .flatten()
                }
                None => None,
            };
            AgentCliStatus {
                agent: exe.to_owned(),
                detected: found.is_some(),
                binary: found,
                version: None,
                error: None,
                problem,
            }
        }
    };
    if let Ok(mut cache) = CLI_CACHE.lock() {
        cache.retain(|(k, _, _)| *k != key);
        cache.push((key, std::time::Instant::now(), status.clone()));
    }
    Some(status)
}

pub(crate) fn wsl_home(distro: &str) -> Option<PathBuf> {
    let share = noyce_platform::wsl::distro_share(distro);
    let homes = noyce_platform::wsl::distro_homes(&share);
    homes
        .iter()
        .find(|h| {
            h.join(".claude").is_dir() || h.join(".codex").is_dir() || h.join(".gemini").is_dir()
        })
        .or_else(|| homes.iter().rev().find(|h| h.is_dir()))
        .cloned()
}

pub(crate) fn valid_distro(distro: &str) -> bool {
    !distro.is_empty()
        && !distro.starts_with('-')
        && distro
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// True when this computer has data from before Noyce: a `~/.gnomcode` (or older `~/.spawnt`)
/// folder, which stays behind holding worktrees or a moved note after the carry-over, or
/// worktrees Noyce made in its own data folder. Only folder names are looked at.
#[must_use]
pub fn carried_over(user_home: &std::path::Path, noyce_home: &std::path::Path) -> bool {
    let legacy = [noyce_platform::home_migration::LEGACY_DIR_NAME, ".spawnt"]
        .iter()
        .any(|name| user_home.join(name).is_dir());
    let worktrees = std::fs::read_dir(noyce_home.join(noyce_platform::home_migration::WORKTREES))
        .is_ok_and(|mut entries| entries.next().is_some());
    legacy || worktrees
}

/// Whether any agent can start a chat anywhere chats run: this computer, every WSL distro that
/// holds a project, and every saved SSH machine as its last Test found it. Terminal agents on
/// this computer or in a running distro count. `Some(false)` only when every place was read and
/// nothing can; `None` (unknown) when nothing surely can but a place could not be read: a distro
/// that is stopped or whose scan failed, a machine never tested or not reached at its last Test,
/// or an installed agent whose sign-in cannot be read.
pub async fn agent_usable(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
) -> Option<bool> {
    let terminal = tokio::task::spawn_blocking(|| {
        noyce_pty::discover_generic_clis()
            .iter()
            .any(|cli| cli.installed)
    })
    .await
    .unwrap_or(false);
    if terminal {
        return Some(true);
    }
    let (distros, machines) = {
        let guard = db.lock().await;
        let mut distros: Vec<String> = Vec::new();
        for project in guard.list_projects().unwrap_or_default() {
            if let Some(distro) = noyce_core::wsl::distro_of(&project.repo_root)
                && !distros.iter().any(|d| d.eq_ignore_ascii_case(distro))
            {
                distros.push(distro.to_owned());
            }
        }
        let machines = machines_answer(
            &crate::ssh::load_targets(&guard),
            &crate::ssh_remote::load_checks(&guard),
        );
        (distros, machines)
    };
    if machines == Some(true) {
        return Some(true);
    }
    let in_distros = distros.clone();
    let answers = tokio::task::spawn_blocking(move || {
        let registered = noyce_platform::wsl::registered_distros();
        let running = noyce_platform::wsl::running_distros_recent();
        let has =
            |list: &[String], distro: &str| list.iter().any(|d| d.eq_ignore_ascii_case(distro));
        in_distros
            .iter()
            .map(|distro| {
                distro_terminal(has(&registered, distro), has(&running, distro), || {
                    noyce_platform::wsl::agent_clis(distro, false)
                })
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_else(|_| vec![None]);
    if answers.contains(&Some(true)) {
        return Some(true);
    }
    let mut unknown = machines.is_none() || answers.contains(&None);
    for place in std::iter::once(None).chain(distros.iter().map(|d| Some(d.as_str()))) {
        for provider in PROVIDERS {
            let Some(status) = status(db, provider, place).await else {
                continue;
            };
            match status.can_start {
                Some(true) => return Some(true),
                // Installed, but the sign-in cannot be read (OpenCode): cannot say no.
                None if status
                    .steps
                    .first()
                    .is_some_and(|s| s.state == StepState::Done) =>
                {
                    unknown = true;
                }
                _ => {}
            }
        }
    }
    (!unknown).then_some(false)
}

/// What a WSL distro holding a project says about terminal agents: `Some(true)` when one is
/// installed, `Some(false)` when its scan found none or the distro is no longer registered, and
/// `None` when it cannot be read now (stopped, which is never started for this, or its scan
/// failed), so "no agent" cannot be said.
fn distro_terminal(
    registered: bool,
    running: bool,
    scan: impl FnOnce() -> Option<std::sync::Arc<noyce_core::agent_cli::CliScan>>,
) -> Option<bool> {
    if !registered {
        return Some(false);
    }
    if !running {
        return None;
    }
    let scan = scan()?;
    Some(
        noyce_pty::discover_generic_clis_in(&scan)
            .iter()
            .any(|cli| cli.installed),
    )
}

/// What the saved SSH machines say, from each one's last Test: `Some(true)` when an agent there
/// is signed in, `None` when a machine was never tested, was not reached at its last Test, or an
/// agent's sign-in could not be read, else `Some(false)`.
fn machines_answer(
    targets: &[crate::ssh::SshTarget],
    checks: &std::collections::BTreeMap<String, crate::ssh_remote::TargetCheck>,
) -> Option<bool> {
    let mut unknown = false;
    for target in targets {
        let Some(check) = checks.get(&target.id).filter(|check| check.reachable) else {
            unknown = true;
            continue;
        };
        for agent in &check.agents {
            match agent.signed_in.as_deref() {
                Some("yes") => return Some(true),
                None | Some("timeout") => unknown = true,
                _ => {}
            }
        }
    }
    (!unknown).then_some(false)
}

/// Live status for `provider`, optionally inside a running WSL distro.
pub async fn status(
    db: &std::sync::Arc<tokio::sync::Mutex<noyce_store::Database>>,
    provider: &str,
    distro: Option<&str>,
) -> Option<ProviderStatus> {
    if !PROVIDERS.contains(&provider) || distro.is_some_and(|d| !valid_distro(d)) {
        return None;
    }
    let (exe, agent) = agent_id(provider);
    let (reachable, home) = match distro {
        None => (true, Some(noyce_platform::user_home_dir())),
        Some(d) => {
            let owned = d.to_owned();
            tokio::task::spawn_blocking(move || {
                let running = noyce_platform::wsl::running_distros()
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(&owned));
                (running, running.then(|| wsl_home(&owned)).flatten())
            })
            .await
            .unwrap_or((false, None))
        }
    };
    let reachable = reachable && home.is_some();
    let home = home.unwrap_or_default();
    let (claude_dir, codex_dir, gemini_dir) = if distro.is_some() {
        (
            home.join(".claude"),
            home.join(".codex"),
            home.join(".gemini"),
        )
    } else {
        (
            crate::vendor_limits::claude_config_dir(),
            env_dir("CODEX_HOME", home.join(".codex")),
            env_dir("GEMINI_HOME", home.join(".gemini")),
        )
    };
    let cli = probe_cli(exe, distro, reachable).await;
    let (first_session, claude_reading) = {
        let guard = db.lock().await;
        let first = guard
            .list_sessions_paginated(Some(agent), None, 0, 1)
            .ok()
            .and_then(|(rows, _)| rows.into_iter().next())
            .map(|row| format!("{} in {}", row.model, row.project_name));
        let reading = guard
            .get_latest_quota_snapshots()
            .ok()
            .is_some_and(|rows| fresh_claude_reading(&rows, chrono::Utc::now()));
        (first, reading)
    };
    Some(evaluate(&Inputs {
        provider,
        distro,
        reachable,
        home,
        claude_dir,
        codex_dir,
        gemini_dir,
        noyce_home: noyce_platform::noyce_home(),
        cli,
        protocol_approvals: noyce_pty::protocol_host::protocol_approvals_enabled(provider),
        first_session,
        claude_reading,
        os: current_os(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn inputs<'a>(provider: &'a str, home: &Path) -> Inputs<'a> {
        Inputs {
            provider,
            distro: None,
            reachable: true,
            home: home.to_path_buf(),
            claude_dir: home.join(".claude"),
            codex_dir: home.join(".codex"),
            gemini_dir: home.join(".gemini"),
            noyce_home: home.join(".noyce"),
            cli: Some(AgentCliStatus {
                agent: provider.into(),
                detected: false,
                binary: None,
                version: None,
                error: None,
                problem: None,
            }),
            protocol_approvals: false,
            first_session: None,
            claude_reading: false,
            os: "windows",
        }
    }

    fn state(status: &ProviderStatus, id: &str) -> StepState {
        status
            .steps
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.state)
            .unwrap_or(StepState::Unknown)
    }

    #[test]
    fn empty_home_needs_install_and_sign_in_with_commands() {
        let dir = tempfile::tempdir().unwrap();
        let s = evaluate(&inputs("claude", dir.path()));
        assert!(!s.ready);
        assert_eq!(state(&s, "installed"), StepState::Todo);
        assert_eq!(
            s.steps[0].command.as_deref(),
            Some("irm https://claude.ai/install.ps1 | iex")
        );
        assert_eq!(state(&s, "signed_in"), StepState::Todo);
        assert_eq!(state(&s, "integrated"), StepState::Todo);
        assert_eq!(state(&s, "limits"), StepState::Todo);
        assert_eq!(state(&s, "first_data"), StepState::Waiting);
    }

    #[test]
    fn an_installed_agent_offers_the_update_that_fits_how_it_was_installed() {
        let dir = tempfile::tempdir().unwrap();
        for (binary, update) in [
            (
                r"C:\Users\u\AppData\Roaming\npm\codex.cmd",
                Some("npm install -g @openai/codex"),
            ),
            (r"C:\Tools\codex.exe", None),
        ] {
            let mut inputs = inputs("codex", dir.path());
            if let Some(cli) = &mut inputs.cli {
                cli.detected = true;
                cli.binary = Some(binary.to_owned());
            }
            let step = &evaluate(&inputs).steps[0];
            assert_eq!(step.state, StepState::Done);
            assert_eq!(step.update.as_deref(), update, "{binary}");
        }
    }

    /// Claude Code keeps `.claude.json` in `CLAUDE_CONFIG_DIR` when set, else in the home folder.
    #[test]
    fn claude_account_is_read_from_the_claude_json_claude_code_uses() {
        let dir = tempfile::tempdir().unwrap();
        let email = |path: PathBuf, email: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(
                path,
                format!(r#"{{"oauthAccount":{{"emailAddress":"{email}"}}}}"#),
            )
            .unwrap();
        };
        email(dir.path().join(".claude.json"), "home@example.com");
        email(
            dir.path().join(".claude").join(".claude.json"),
            "stray@example.com",
        );
        let work = dir.path().join(".claude-work");
        assert_eq!(
            claude_account_at(None, dir.path()).as_deref(),
            Some("home@example.com")
        );
        assert_eq!(claude_account_at(Some(&work), dir.path()), None);
        email(work.join(".claude.json"), "work@example.com");
        assert_eq!(
            claude_account_at(Some(&work), dir.path()).as_deref(),
            Some("work@example.com")
        );
    }

    #[test]
    fn claude_fully_set_up_is_ready_and_shows_account_not_token() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::write(
            claude.join(".credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"SECRET","expiresAt":1}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".claude.json"),
            r#"{"oauthAccount":{"emailAddress":"dev@example.com"}}"#,
        )
        .unwrap();
        std::fs::write(
            claude.join("settings.json"),
            r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"noyce","args":["hook"]}]}]}}"#,
        )
        .unwrap();
        let mut i = inputs("claude", dir.path());
        i.cli.as_mut().unwrap().detected = true;
        i.cli.as_mut().unwrap().version = Some("2.0.0 (Claude Code)".into());
        i.first_session = Some("opus in demo".into());
        i.claude_reading = true;
        let s = evaluate(&i);
        assert!(s.ready, "{s:?}");
        assert_eq!(s.account.as_deref(), Some("dev@example.com"));
        let json = serde_json::to_string(&s).unwrap();
        assert!(!json.contains("SECRET"));
        assert_eq!(state(&s, "limits"), StepState::Done);
    }

    #[test]
    fn a_hook_whose_noyce_moved_needs_setting_up_again() {
        let dir = tempfile::tempdir().unwrap();
        let claude = dir.path().join(".claude");
        std::fs::create_dir_all(&claude).unwrap();
        let gone = dir.path().join("old-install").join("noyce");
        std::fs::write(
            claude.join("settings.json"),
            serde_json::json!({"hooks": {"PreToolUse": [{"hooks": [
                {"command": gone.to_string_lossy(), "args": ["hook"]}
            ]}]}})
            .to_string(),
        )
        .unwrap();
        let s = evaluate(&inputs("claude", dir.path()));
        let step = s.steps.iter().find(|s| s.id == "integrated").unwrap();
        assert_eq!(step.state, StepState::Todo);
        assert!(step.note.starts_with("Noyce moved"), "{}", step.note);
        assert_eq!(step.command.as_deref(), Some("noyce integrate claude"));
        assert!(
            step.missing
                .as_deref()
                .is_some_and(|m| m.starts_with("Noyce moved"))
        );
        let fresh = evaluate(&inputs("claude", tempfile::tempdir().unwrap().path()));
        let todo = fresh.steps.iter().find(|s| s.id == "integrated").unwrap();
        assert!(
            todo.missing.is_none(),
            "a never-set-up hook keeps the usual words"
        );
    }

    #[test]
    fn stale_claude_reading_does_not_count_as_limits_set_up() {
        let now = chrono::Utc::now();
        let snap = |age_hours| noyce_core::QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "five_hour".into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: 0.0,
            resets_at: None,
            plan: None,
            basis: noyce_core::TrustLevel::Exact,
            observed_at: now - chrono::Duration::hours(age_hours),
            origin: String::new(),
        };
        assert!(!fresh_claude_reading(&[snap(16)], now));
        assert!(fresh_claude_reading(&[snap(1)], now));
    }

    #[test]
    fn claude_limits_enabled_waits_for_first_reading() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join(".noyce");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("vendor-limits.json"), r#"{"claude":true}"#).unwrap();
        let s = evaluate(&inputs("claude", dir.path()));
        assert_eq!(state(&s, "limits"), StepState::Waiting);
    }

    #[test]
    fn codex_sign_in_and_protocol_approvals_are_detected() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = inputs("codex", dir.path());
        let s = evaluate(&i);
        assert_eq!(state(&s, "signed_in"), StepState::Todo);
        let proto = s
            .steps
            .iter()
            .find(|x| x.id == "protocol_approvals")
            .unwrap();
        assert!(proto.optional);
        assert_eq!(
            proto.command.as_deref(),
            Some("noyce protocol-approvals enable codex")
        );
        std::fs::create_dir_all(dir.path().join(".codex")).unwrap();
        std::fs::write(dir.path().join(".codex").join("auth.json"), "{}").unwrap();
        i.protocol_approvals = true;
        let s = evaluate(&i);
        assert_eq!(state(&s, "signed_in"), StepState::Done);
        assert_eq!(state(&s, "protocol_approvals"), StepState::Done);
    }

    /// An agent that is there but cannot work is not a finished install.
    #[test]
    fn a_broken_agent_asks_for_a_reinstall() {
        let dir = tempfile::tempdir().unwrap();
        for provider in PROVIDERS {
            let mut i = inputs(provider, dir.path());
            i.cli = Some(AgentCliStatus {
                agent: provider.into(),
                detected: true,
                binary: Some("/b/x".into()),
                version: None,
                error: None,
                problem: Some("It is broken.".into()),
            });
            let s = evaluate(&i);
            let step = s.steps.iter().find(|x| x.id == "installed").unwrap();
            assert_eq!(step.state, StepState::Todo, "{provider}");
            assert_eq!(step.note, "It is broken.");
            assert_eq!(step.missing.as_deref(), Some("Needs reinstalling."));
            assert!(step.command.is_some());
        }
    }

    #[test]
    fn antigravity_sign_in_is_estimated_from_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".gemini").join("antigravity-cli")).unwrap();
        let s = evaluate(&inputs("antigravity", dir.path()));
        let step = s.steps.iter().find(|x| x.id == "signed_in").unwrap();
        assert_eq!(step.state, StepState::Done);
        assert_eq!(step.trust, Trust::Estimated);
        assert!(s.steps.iter().all(|x| x.id != "limits"));
    }

    /// A place Noyce cannot read right now (a stopped distro, a failed scan) never counts as
    /// "no agent", so setup is not pushed at WSL users after every reboot.
    #[test]
    fn a_distro_that_cannot_be_read_is_unknown_not_no() {
        let scan = |found: &[(&str, &str)]| {
            Some(std::sync::Arc::new(noyce_core::agent_cli::CliScan {
                found: found
                    .iter()
                    .map(|(n, p)| ((*n).to_owned(), (*p).to_owned()))
                    .collect(),
                path: None,
                userns: None,
            }))
        };
        assert_eq!(distro_terminal(true, false, || unreachable!()), None);
        assert_eq!(distro_terminal(true, true, || None), None);
        assert_eq!(
            distro_terminal(false, false, || unreachable!()),
            Some(false)
        );
        assert_eq!(distro_terminal(true, true, || scan(&[])), Some(false));
        assert_eq!(
            distro_terminal(true, true, || scan(&[(
                "aider",
                "/home/a/.local/bin/aider"
            )])),
            Some(true)
        );
    }

    /// A saved SSH machine that was never tested, or was not reached at its last Test, is
    /// unknown; one tested with no signed-in agent is no.
    #[test]
    fn an_untested_or_unreached_machine_is_unknown_not_no() {
        let target = |id: &str| crate::ssh::SshTarget {
            id: id.into(),
            host: "dev.example".into(),
            user: None,
            port: None,
            cwd: "~".into(),
            name: None,
        };
        let check = |reachable: bool, signed_in: Option<&str>| crate::ssh_remote::TargetCheck {
            reachable,
            agents: vec![crate::ssh_remote::FoundAgent {
                id: "claude".into(),
                path: "/usr/local/bin/claude".into(),
                signed_in: signed_in.map(str::to_owned),
                broken: None,
            }],
            ..Default::default()
        };
        let checks = |list: &[(&str, crate::ssh_remote::TargetCheck)]| {
            list.iter()
                .map(|(id, c)| ((*id).to_owned(), c.clone()))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        assert_eq!(machines_answer(&[], &checks(&[])), Some(false));
        assert_eq!(machines_answer(&[target("a")], &checks(&[])), None);
        assert_eq!(
            machines_answer(&[target("a")], &checks(&[("a", check(false, None))])),
            None
        );
        assert_eq!(
            machines_answer(&[target("a")], &checks(&[("a", check(true, Some("no")))])),
            Some(false)
        );
        assert_eq!(
            machines_answer(
                &[target("a"), target("b")],
                &checks(&[
                    ("a", check(true, Some("no"))),
                    ("b", check(true, Some("yes")))
                ])
            ),
            Some(true)
        );
    }

    /// End to end with nothing installed on this computer: a saved machine never tested makes the
    /// answer unknown, so `decideGate` does not force setup open.
    #[tokio::test]
    async fn agent_usable_is_unknown_while_a_saved_machine_is_untested() {
        const CHILD: &str = "NOYCE_AGENT_USABLE_SSH_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "onboarding::tests::agent_usable_is_unknown_while_a_saved_machine_is_untested",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("PATH", home.path())
                .env("HOME", home.path())
                .env("USERPROFILE", home.path())
                .env("NOYCE_HOME", home.path().join(".noyce"))
                .env("CLAUDE_CONFIG_DIR", home.path().join(".claude"))
                .env("CODEX_HOME", home.path().join(".codex"))
                .env("GEMINI_HOME", home.path().join(".gemini"))
                .env("NOYCE_DISABLE_WSL", "1")
                .status()
                .unwrap();
            assert!(status.success());
            return;
        }
        let db = std::sync::Arc::new(tokio::sync::Mutex::new(
            noyce_store::Database::open_in_memory().unwrap(),
        ));
        assert_eq!(agent_usable(&db).await, Some(false));
        db.lock()
            .await
            .conn_execute_pref(
                "ssh_targets",
                r#"[{"id":"vm","host":"127.0.0.1","port":1,"cwd":"/srv/app"}]"#,
            )
            .unwrap();
        assert_eq!(agent_usable(&db).await, None);
    }

    #[test]
    fn stopped_distro_reports_unknown_and_linux_install_command() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = inputs("claude", dir.path());
        i.distro = Some("Ubuntu");
        i.reachable = false;
        i.cli = None;
        let s = evaluate(&i);
        assert_eq!(s.distro.as_deref(), Some("Ubuntu"));
        assert_eq!(state(&s, "signed_in"), StepState::Unknown);
        assert_eq!(state(&s, "integrated"), StepState::Unknown);
        assert_eq!(
            s.steps[0].command.as_deref(),
            Some("curl -fsSL https://claude.ai/install.sh | bash")
        );
    }

    #[test]
    fn an_agent_missing_from_a_distro_names_the_distro_and_its_linux_install() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = inputs("codex", dir.path());
        i.distro = Some("Ubuntu-22.04");
        let s = evaluate(&i);
        assert_eq!(s.steps[0].label, "Installed");
        assert_eq!(s.steps[0].state, StepState::Todo);
        assert_eq!(s.steps[0].note, "Not installed in WSL: Ubuntu-22.04");
        assert_eq!(
            s.steps[0].command.as_deref(),
            Some("npm install -g @openai/codex")
        );
        assert!(!s.ready);
    }

    #[test]
    fn carried_over_data_is_seen_from_folder_names_only() {
        let home = tempfile::tempdir().unwrap();
        let noyce = home.path().join(".noyce");
        std::fs::create_dir_all(&noyce).unwrap();
        assert!(!carried_over(home.path(), &noyce));
        std::fs::create_dir_all(noyce.join("worktrees")).unwrap();
        assert!(
            !carried_over(home.path(), &noyce),
            "an empty worktrees folder is not use"
        );
        std::fs::create_dir_all(noyce.join("worktrees").join("repo-1")).unwrap();
        assert!(carried_over(home.path(), &noyce));
        std::fs::remove_dir_all(noyce.join("worktrees")).unwrap();
        std::fs::create_dir_all(home.path().join(".gnomcode")).unwrap();
        assert!(carried_over(home.path(), &noyce));
    }

    #[test]
    fn rejects_unsafe_distro_names() {
        assert!(valid_distro("Ubuntu-22.04"));
        assert!(!valid_distro("-x"));
        assert!(!valid_distro("a b"));
    }

    #[test]
    fn opencode_is_checked_for_install_but_never_claims_a_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let mut i = inputs("opencode", dir.path());
        let s = evaluate(&i);
        assert_eq!(s.provider, "opencode");
        assert_eq!(s.name, "OpenCode");
        assert_eq!(state(&s, "installed"), StepState::Todo);
        assert_eq!(
            s.steps[0].command.as_deref(),
            Some("npm install -g opencode-ai")
        );
        // Even with the CLI installed and a session seen, the sign-in stays unchecked.
        i.cli.as_mut().unwrap().detected = true;
        i.first_session = Some("model in demo".into());
        let s = evaluate(&i);
        let signed_in = s.steps.iter().find(|x| x.id == "signed_in").unwrap();
        assert_eq!(signed_in.state, StepState::Unknown);
        assert_eq!(signed_in.trust, Trust::Unknown);
        assert!(signed_in.note.starts_with("Noyce cannot check"));
        assert_eq!(signed_in.command.as_deref(), Some("opencode auth login"));
        assert!(!s.ready, "an unchecked sign-in never counts as ready");
        assert!(
            s.steps.iter().all(|x| x.id != "protocol_approvals"),
            "OpenCode has no protocol mode"
        );
    }

    #[test]
    fn antigravity_sign_in_command_says_it_opens_a_browser() {
        let dir = tempfile::tempdir().unwrap();
        let s = evaluate(&inputs("antigravity", dir.path()));
        let step = s.steps.iter().find(|x| x.id == "signed_in").unwrap();
        assert_eq!(step.state, StepState::Todo);
        assert_eq!(
            step.command.as_deref(),
            Some("agy  (then finish sign-in in the browser)")
        );
    }

    #[test]
    fn every_provider_has_its_own_name_and_cli() {
        for provider in PROVIDERS {
            let (exe, agent) = agent_id(provider);
            assert!(!exe.is_empty() && !agent.is_empty());
            assert_ne!(name(provider), "", "{provider}");
        }
        assert_eq!(agent_id("opencode"), ("opencode", "opencode"));
    }
}
