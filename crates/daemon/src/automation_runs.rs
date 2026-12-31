//! Durable execution of approved recurring jobs and bot tasks.

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};
use tokio::sync::Mutex;

const KEY: &str = "automation_runs";
static CONTROL: Mutex<()> = Mutex::const_new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct RunRequest {
    pub source: String,
    pub source_id: String,
    pub event_key: String,
    pub name: String,
    pub repo: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// How hard the agent thinks, when Jake was told.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// The SSH machine a scheduled task's run starts on; `None` is this computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_id: Option<String>,
    pub prompt: String,
    pub budget_usd: Option<f64>,
    /// A bot follow-up: the earlier run whose chat and worktree this run continues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<String>,
    /// A bot request let in only because its Slack channel is open, not because the person is
    /// on the bot's list: its agent gets no web access.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub channel_only: bool,
    /// The branch of its new worktree; `None` names one after the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// What Jake lets this step do without asking (see `noyce_pty::unattended_args`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access: Option<String>,
    /// The earlier run whose worktree this one works in, with an agent of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree_of: Option<String>,
    /// The folder of a step on an SSH machine, made before its agent starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine_tree: Option<crate::worktree_session::WorktreeRecord>,
    /// The pull request Jake reads in this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<crate::jake::Review>,
}

/// The source of a step that Jake sent from another computer.
pub(crate) const GUEST: &str = "jake-guest";

impl RunRequest {
    /// Nobody watches it: a scheduled task, a bot's or Jake's.
    fn unattended(&self) -> bool {
        matches!(self.source.as_str(), "job" | "bot") || self.jakes()
    }

    /// A step of Jake's, also one he sent from another computer.
    pub(crate) fn jakes(&self) -> bool {
        matches!(self.source.as_str(), "jake" | GUEST)
    }

    /// Asked for from a phone or a messenger, so its chat can be opened there too.
    fn opens_on_phone(&self) -> bool {
        self.source == "bot" || self.jakes()
    }

    /// Its agent ends with it. A bot's stays for the next request in the thread.
    fn ends_agent(&self) -> bool {
        self.source == "job" || self.jakes()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RunStatus {
    AwaitingApproval,
    Queued,
    Launching,
    WaitingForAgent,
    Delivering,
    Running,
    Completed,
    Failed,
    Stopping,
    Stopped,
}

impl RunStatus {
    fn can_start(self) -> bool {
        self == Self::AwaitingApproval
    }
    pub(crate) fn active(self) -> bool {
        !matches!(self, Self::Completed | Self::Failed | Self::Stopped)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct AutomationRun {
    pub id: String,
    #[serde(flatten)]
    pub request: RunRequest,
    pub session_id: String,
    pub approval_id: Option<String>,
    pub status: RunStatus,
    pub created_at: String,
    pub updated_at: String,
    pub error: Option<String>,
    pub saw_busy: bool,
    #[serde(default)]
    pub launched: bool,
    #[serde(default)]
    pub submitted_at: Option<String>,
    /// Redacted output of a one-shot CLI profile run (bots only).
    #[serde(default)]
    pub output: Option<String>,
    /// When the agent was started, for a task's time limit.
    #[serde(default)]
    pub started_at: Option<String>,
    /// When the run reached Completed, Failed or Stopped.
    #[serde(default)]
    pub finished_at: Option<String>,
    /// Set while the agent waits for an answer from the owner, in plain words.
    #[serde(default)]
    pub needs_you: Option<String>,
    /// The agent's own session for this run, once found.
    #[serde(default)]
    pub native_id: Option<String>,
    /// The agent stopped at its usage limit; Resume when it resets continues the run.
    #[serde(default)]
    pub limit_hit: bool,
    /// The prompt was pasted a second time after the first never reached the agent.
    #[serde(default)]
    pub resent: bool,
    /// The agent quit by itself before working and was started once more.
    #[serde(default)]
    pub relaunched: bool,
    /// Claude refused the long-lived token at start and the run was started once more with
    /// the normal sign-in.
    #[serde(default)]
    pub token_fallback: bool,
    /// What the agent's session had already spent when this run's prompt was sent. A follow-up
    /// continues the earlier session, so only spending above this counts toward its budget.
    #[serde(default)]
    pub spend_before: Option<f64>,
    /// A task's folder is in no git repository, so its agent works in the folder itself: there
    /// is no worktree to merge or discard.
    #[serde(default)]
    pub in_folder: bool,
}

pub(crate) fn load(db: &Database) -> Result<Vec<AutomationRun>, String> {
    db.conn_query_pref(KEY)
        .map_err(|e| e.to_string())?
        .map(|raw| serde_json::from_str(&raw).map_err(|e| e.to_string()))
        .unwrap_or_else(|| Ok(Vec::new()))
}

pub(crate) fn save(db: &Database, runs: &[AutomationRun]) -> Result<(), String> {
    let encoded = serde_json::to_string(runs).map_err(|e| e.to_string())?;
    db.conn_execute_pref(KEY, &encoded)
        .map_err(|e| e.to_string())
}

/// Whether a request from `session_id` (Noyce's host id or the agent's own, with or without the
/// agent prefix), working in `workspace` (its real path), belongs to an active scheduled-task or
/// bot run, which nobody watches. A run counts from launch: until its agent's own session id is
/// known, a request from the folder the run works in (its own worktree) or a folder inside it
/// is that run's, so a Skip all project never answers for it. A run in the project folder itself, with no worktree,
/// makes every request from that folder count as unattended while it runs.
pub(crate) fn unattended_session(
    db: &Database,
    agent: &str,
    session_id: &str,
    workspace: Option<&str>,
) -> bool {
    let prefix = format!("{}:", noyce_core::canonical_agent(agent));
    let id = session_id.strip_prefix(&prefix).unwrap_or(session_id);
    let Ok(runs) = load(db) else {
        return false;
    };
    let mut runs = runs
        .into_iter()
        .filter(|run| run.status.active() && run.request.unattended());
    let Some(workspace) = workspace else {
        return runs.any(|run| run.session_id == id || run.native_id.as_deref() == Some(id));
    };
    let worktrees = crate::worktree_api::index();
    runs.any(|run| {
        let launched = !matches!(run.status, RunStatus::AwaitingApproval | RunStatus::Queued);
        let tree = run.request.worktree_of.as_ref().unwrap_or(&run.session_id);
        let folder = worktrees.get(tree).map_or_else(
            || std::path::PathBuf::from(&run.request.repo),
            |tree| std::path::PathBuf::from(&tree.cwd),
        );
        run.session_id == id
            || run.native_id.as_deref() == Some(id)
            || (launched
                && folder
                    .canonicalize()
                    .is_ok_and(|real| std::path::Path::new(workspace).starts_with(real)))
    })
}

/// A run started again without the long-lived Claude token says so in its error if it fails.
pub(crate) fn with_token_note(mut run: AutomationRun) -> AutomationRun {
    if run.token_fallback
        && run.status == RunStatus::Failed
        && let Some(error) = &run.error
        && !error.starts_with(crate::claude_token::RUN_FALLBACK)
    {
        run.error = Some(format!("{} {error}", crate::claude_token::RUN_FALLBACK));
    }
    run
}

pub(crate) fn save_one(db: &Database, run: &AutomationRun) -> Result<(), String> {
    let run = &with_token_note(run.clone());
    let mut runs = load(db)?;
    let slot = runs
        .iter_mut()
        .find(|item| item.id == run.id)
        .ok_or("Run not found")?;
    *slot = run.clone();
    save(db, &runs)?;
    crate::bots::sync_run(db, run)
}

pub(crate) fn enqueue(
    db: &Database,
    request: RunRequest,
    approval_id: Option<String>,
) -> Result<AutomationRun, String> {
    if !crate::bots::supported_agent(&request.agent)
        || request.prompt.trim().is_empty()
        || request.prompt.encode_utf16().count() > 16000
    {
        return Err("Choose a supported agent and a task of 1–16000 characters.".into());
    }
    let mut runs = load(db)?;
    if let Some(existing) = runs.iter().find(|run| {
        run.request.source == request.source
            && run.request.source_id == request.source_id
            && run.request.event_key == request.event_key
    }) {
        return Ok(existing.clone());
    }
    if runs.iter().any(|run| {
        run.request.source == request.source
            && run.request.source_id == request.source_id
            && run.status.active()
    }) {
        return Err("This task already has a pending or active run.".into());
    }
    let mut bytes = [0_u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    let id = format!("run-{}", crate::remote_trust::hex(&bytes));
    let now = chrono::Utc::now().to_rfc3339();
    let run = AutomationRun {
        session_id: id.clone(),
        id,
        request,
        approval_id,
        status: RunStatus::AwaitingApproval,
        created_at: now.clone(),
        updated_at: now,
        error: None,
        saw_busy: false,
        launched: false,
        submitted_at: None,
        output: None,
        started_at: None,
        finished_at: None,
        needs_you: None,
        native_id: None,
        limit_hit: false,
        resent: false,
        relaunched: false,
        token_fallback: false,
        spend_before: None,
        in_folder: false,
    };
    runs.push(run.clone());
    save(db, &runs)?;
    Ok(run)
}

/// Queues a run the owner wrote (a scheduled task) so it starts at once, with no approval.
pub(crate) fn start_without_approval(db: &Database, id: &str) -> Result<AutomationRun, String> {
    let mut run = load(db)?
        .into_iter()
        .find(|run| run.id == id)
        .ok_or("Run not found")?;
    if run.status == RunStatus::AwaitingApproval {
        run.status = RunStatus::Queued;
        run.updated_at = chrono::Utc::now().to_rfc3339();
        save_one(db, &run)?;
    }
    Ok(run)
}

/// Records when a run ended, once.
fn settle(run: &mut AutomationRun) {
    if !run.status.active() && run.finished_at.is_none() {
        run.finished_at = Some(chrono::Utc::now().to_rfc3339());
        run.needs_you = None;
    }
}

/// The unattended environment of the scheduled task or bot run whose chat `host` (a host, or
/// the chat itself) belongs to, so an agent Noyce starts again there gets the same access and
/// no more.
pub(crate) fn env_for_host(db: &Database, host: &str) -> Option<Vec<(String, String)>> {
    let chat = db.conversation_id(host).ok();
    load(db)
        .ok()?
        .into_iter()
        .rev()
        .find(|run| {
            run.request.unattended()
                && (run.session_id == host
                    || chat.is_some() && db.conversation_id(&run.session_id).ok() == chat)
        })
        .map(|run| unattended_env(&run))
}

/// What the agent of a run nobody watches may do without asking (`ask`, `read`, `edits` or
/// `commands`), for the chat `host`. `None` for a chat a person started.
pub(crate) fn run_access(db: &Database, host: &str) -> Option<String> {
    env_for_host(db, host)?
        .into_iter()
        .find_map(|(key, access)| (key == noyce_pty::UNATTENDED_ENV).then_some(access))
}

/// Environment for an agent started by a scheduled task or a bot: what it may do without
/// asking (see `noyce_pty::unattended_args`).
/// Whatever works for Jake uses Noyce's tools, which ask the person, and no others.
pub(crate) fn only_noyce_tools() -> (String, String) {
    (
        noyce_pty::agent_tools::ONLY_NOYCE_TOOLS_ENV.to_owned(),
        "1".to_owned(),
    )
}

fn unattended_env(run: &AutomationRun) -> Vec<(String, String)> {
    if run.request.source == "bot" {
        // A bot run works unattended in its own worktree: it may always edit files there, and
        // run commands only where the project is fully trusted.
        let access = match crate::project_trust::unattended_access(Path::new(&run.request.repo)) {
            Some("commands") => "commands",
            _ => "edits",
        };
        let mut env = vec![(noyce_pty::UNATTENDED_ENV.to_owned(), access.to_owned())];
        env.extend(noyce_pty::web_access_env(!run.request.channel_only));
        return env;
    }
    if let Some(access) = run.request.access.as_ref().filter(|_| run.request.jakes()) {
        return vec![
            (noyce_pty::UNATTENDED_ENV.to_owned(), access.clone()),
            only_noyce_tools(),
        ];
    }
    if run.request.source != "job" {
        return Vec::new();
    }
    // The project's trust setting decides. Tasks saved with their own choice before trust
    // existed follow the project too. In an Ask project the agent asks in its terminal and the
    // run shows Needs you: a card would run out, and the agent would stop with nothing done.
    let access =
        crate::project_trust::unattended_access(Path::new(&run.request.repo)).unwrap_or("ask");
    vec![(noyce_pty::UNATTENDED_ENV.to_owned(), access.to_owned())]
}

/// Tells the owner about a scheduled task's run once per `key`, as a desktop notification.
async fn tell(db: &Arc<Mutex<Database>>, run: &AutomationRun, key: &str, message: String) {
    // Jake tells about his tasks himself; one of their steps ending is no news.
    if !run.request.unattended() || run.request.jakes() && key == "ended" {
        return;
    }
    let conversation = if run.launched {
        run.session_id.as_str()
    } else {
        ""
    };
    crate::automation::notice(db, &format!("run-{key}:{}", run.id), conversation, &message).await;
}

pub(crate) async fn command(db: &Mutex<Database>, request: &Value) -> Value {
    let _control = CONTROL.lock().await;
    let result = async {
        let guard = db.lock().await;
        let mut runs = load(&guard)?;
        if request["type"] == "automation_runs_list" {
            return Ok(json!({"type":"automation_runs_list", "runs":runs}));
        }
        let run = runs
            .iter_mut()
            .find(|run| Some(run.id.as_str()) == request["id"].as_str())
            .ok_or("Run not found")?;
        if request["action"] == "start" && !source_enabled(&guard, run) {
            return Err("The source task is paused, cancelled, or disabled.".into());
        }
        match request["action"].as_str() {
            Some("start") if run.status.can_start() => {
                if let Some(id) = &run.approval_id {
                    crate::approvals::global().cancel(id);
                }
                run.status = RunStatus::Queued;
            }
            Some("stop") if run.status.active() => {
                if let Some(id) = &run.approval_id {
                    crate::approvals::global().cancel(id);
                }
                // Persist the stop intent before touching the process.
                run.status = RunStatus::Stopping;
                run.updated_at = chrono::Utc::now().to_rfc3339();
                let mut stopped = run.clone();
                save(&guard, &runs)?;
                crate::bots::sync_run(&guard, &stopped)?;
                drop(guard);
                stop_owned(db, &mut stopped).await;
                settle(&mut stopped);
                save_one(&*db.lock().await, &stopped)?;
                return Ok(json!({"type":"automation_run_updated", "run":stopped}));
            }
            _ => return Err("That action is not available for this run.".to_owned()),
        }
        run.updated_at = chrono::Utc::now().to_rfc3339();
        let updated = run.clone();
        save(&guard, &runs)?;
        Ok(json!({"type":"automation_run_updated", "run":updated}))
    }
    .await;
    result.unwrap_or_else(|message: String| json!({"type":"error", "message":message}))
}

async fn launch(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) -> Result<(), String> {
    if let Some(machine) = run.request.machine_id.clone() {
        return launch_on_machine(db, run, &machine).await;
    }
    let repo = Path::new(&run.request.repo);
    if !repo.is_dir() {
        return Err(format!(
            "The project folder {} does not exist on this computer. Edit the task and choose an existing folder.",
            run.request.repo
        ));
    }
    run.in_folder = works_in_folder(&run.request).await;
    // A folder inside WSL runs the agent installed in that distro, as a chat would. A run gets
    // its own worktree unless its folder is in no git repository.
    if let Err(
        crate::wsl_launch::Refusal::Missing(hint) | crate::wsl_launch::Refusal::Worktree(hint),
    ) = crate::wsl_launch::preflight(&run.request.agent, repo, !run.in_folder).await
    {
        return Err(hint);
    }
    // Nobody is there to answer a login prompt: a signed-out or disabled-profile agent fails
    // here, with the recovery step, and the owner and the bot's thread hear why.
    let (resolved_profile_id, profile_env) = {
        let guard = db.lock().await;
        crate::profiles::resolve_profile_env(
            &guard,
            &run.request.agent,
            repo,
            run.request.profile_id.as_deref(),
        )?
    };
    let effective_profile_id = resolved_profile_id
        .as_deref()
        .unwrap_or(noyce_core::profiles::DEFAULT_PROFILE_ID);
    crate::agent_ready::check_unattended_with_profile(
        &run.request.agent,
        repo,
        effective_profile_id,
        &profile_env,
    )
    .await?;
    if let Some(earlier) = &run.request.worktree_of {
        let root = crate::worktree_session::managed_root();
        let tree = crate::worktree_session::load_record(&root, earlier)
            .ok_or("The folder with the earlier work is gone.")?;
        return start_agent(db, run, Path::new(&tree.cwd)).await;
    }
    let isolated = if let Some(branch) = &run.request.branch {
        let session = &run.session_id;
        Some(match &run.request.review {
            Some(review) => crate::jake::review_worktree(repo, session, branch, review).await?,
            None => crate::jake::new_worktree(repo, session, branch).await?,
        })
    } else {
        let branch = format!("automation/{}", run.id);
        crate::worktree_api::prepare_launch(repo, &run.session_id, !run.in_folder, Some(&branch))
            .await
            .map_err(|e| e.to_string())?
    };
    let cwd = isolated
        .as_ref()
        .map_or_else(|| repo.to_path_buf(), |record| record.cwd.clone().into());
    if let Err(error) = start_agent(db, run, &cwd).await {
        if let Some(isolated) = &isolated {
            crate::worktree_api::abort_launch(isolated).await;
        }
        return Err(error);
    }
    Ok(())
}

/// Whether a run works in its folder itself: a scheduled task's whose folder is in no git
/// repository. Bots and Jake always get a worktree.
pub(crate) async fn works_in_folder(request: &RunRequest) -> bool {
    if request.source != "job" {
        return false;
    }
    let folder = std::path::PathBuf::from(&request.repo);
    tokio::task::spawn_blocking(move || crate::worktree_session::is_plain_folder(&folder))
        .await
        .unwrap_or(false)
}

/// Where an agent on an SSH machine writes what it did; its run is finished once it has.
pub(crate) const MACHINE_REPORT: &str = ".noyce/automation/REPORT.md";

/// What a run's start on an SSH machine asks for. Its prompt goes along, as in a chat started
/// there: the terminal here only shows the machine's, so nothing can be handed to it later.
fn machine_start(request: &RunRequest, machine: &str, worktree: bool) -> Value {
    json!({
        "type": "ssh_launch",
        "target_id": machine,
        "folder": request.repo,
        "agent": request.agent,
        "model": request.model,
        "effort": request.effort,
        "worktree": worktree,
        "persistent": true,
        "unattended": true,
        "or_in_folder": request.source == "job",
        "prompt": request.prompt,
    })
}

/// The run once its agent started: under way when the start took the prompt along.
fn after_start(request: &RunRequest) -> RunStatus {
    if request.agent.starts_with("cli:") || request.machine_id.is_some() {
        RunStatus::Running
    } else {
        RunStatus::WaitingForAgent
    }
}

/// Starts a run on its SSH machine with the checks a chat started there gets (machine
/// reachable, folder there, agent installed) plus a signed-in agent, inside tmux and in its own
/// worktree, or in the folder itself when it is in no git repository.
async fn launch_on_machine(
    db: &Arc<Mutex<Database>>,
    run: &mut AutomationRun,
    machine: &str,
) -> Result<(), String> {
    let tree = run.request.machine_tree.as_ref();
    let given = tree.map(|tree| crate::ssh_remote::Given {
        tree,
        access: run.request.access.as_deref().unwrap_or("read"),
        again: run.request.continues.is_some(),
    });
    let isolate = given.is_none();
    let reply =
        crate::ssh_remote::launch_in(db, &machine_start(&run.request, machine, isolate), given)
            .await;
    let Some(id) = reply["session_id"].as_str() else {
        return Err(reply["message"]
            .as_str()
            .unwrap_or("The agent did not start on that machine.")
            .to_owned());
    };
    run.session_id = id.to_owned();
    run.in_folder = isolate && reply["worktree"] == false;
    // The remote launch prepares the report before starting the agent; writing here could
    // erase a fast agent's finished report.
    let renamed = {
        let guard = db.lock().await;
        if run.request.opens_on_phone() {
            crate::remote::share_ssh_launch(&guard, &reply);
        }
        guard.rename_chat(id, &run.request.name)
    };
    renamed.map_err(|error| error.to_string())
}

/// Starts the run's agent in `cwd` and records the chat.
async fn start_agent(
    db: &Arc<Mutex<Database>>,
    run: &AutomationRun,
    cwd: &Path,
) -> Result<(), String> {
    if run.in_folder {
        clear_report(cwd).await?;
    } else {
        prepare_report(cwd).await?;
    }
    let plugin_profile = run
        .request
        .agent
        .strip_prefix("generic-cli:")
        .filter(|id| id.starts_with("plugin:"));
    let (record, saved_agent, bound_profile_id) = if let Some(plugin_id) = plugin_profile {
        let profile = {
            let guard = db.lock().await;
            crate::api::generic_cli::load(&guard, Some(plugin_id)).map_err(str::to_owned)?
        };
        let folder = cwd.to_path_buf();
        let launch = tokio::task::spawn_blocking(move || {
            crate::api::generic_cli::prepare(profile, &folder, false)
        })
        .await
        .map_err(|_| "Could not prepare the plugin agent.".to_owned())??;
        if launch.acp.is_some() {
            return Err(crate::api::generic_cli::ACP_NEEDS_A_CHAT.to_owned());
        }
        let record = noyce_pty::launch_generic_session(&run.session_id, cwd, &launch, None)
            .await
            .map_err(|error| error.to_string())?;
        (record, "generic-cli".to_owned(), None)
    } else {
        let (bound_profile_id, env) = {
            let guard = db.lock().await;
            let (bound, profile_env) = crate::profiles::resolve_profile_env(
                &guard,
                &run.request.agent,
                Path::new(&run.request.repo),
                run.request.profile_id.as_deref(),
            )?;
            let mut combined = unattended_env(run);
            combined.extend(profile_env);
            (bound, combined)
        };
        let (model, effort) = if run.request.source == "bot" {
            crate::bots::run_model_checked(db, run).await
        } else {
            (run.request.model.clone(), run.request.effort.clone())
        };
        let model = crate::model_catalog::launch_model(
            &run.request.agent,
            model.as_deref(),
            &cwd.to_string_lossy(),
        )
        .await?;
        crate::project_trust::note_unattended(&run.session_id, &run.request.agent, &env);
        let record = noyce_pty::launch_session_with_env(
            &run.session_id,
            &run.request.agent,
            cwd,
            model.as_deref(),
            effort.as_deref(),
            &env,
        )
        .await
        .map_err(|error| error.to_string())?;
        if run.request.jakes()
            && let Err(error) = noyce_platform::priority::lower_priority(record.child_pid)
        {
            tracing::debug!(%error, "could not lower the priority of Jake's agent");
        }
        let agent = record.agent.clone();
        (record, agent, bound_profile_id)
    };
    let saved = {
        let guard = db.lock().await;
        guard
            .save_conversation_launch(
                &record.session_id,
                &saved_agent,
                &record.repo_path,
                record.model.as_deref(),
            )
            .and_then(|()| guard.rename_chat(&record.session_id, &run.request.name))
            .and_then(|()| {
                if let Some(pid) = bound_profile_id.as_deref() {
                    guard.save_conversation_profile(&record.session_id, pid)?;
                }
                if run.request.opens_on_phone() {
                    guard.set_conversation_remote_exposed(&record.session_id, true)?;
                }
                Ok(())
            })
    };
    if let Err(error) = saved {
        let _ = noyce_pty::stop_session(&record.session_id).await;
        return Err(error.to_string());
    }
    Ok(())
}

/// Claude refused the long-lived token as the run started: the token is marked failing and
/// the run starts once more, in the same folder, with the normal sign-in.
async fn restart_without_token(
    db: &Arc<Mutex<Database>>,
    run: &mut AutomationRun,
    record: &noyce_pty::SessionRecord,
) {
    run.token_fallback = true;
    crate::claude_token::mark_failing_for_launch(
        db,
        noyce_pty::claude_token::launched_profile(&run.session_id).as_deref(),
        noyce_pty::claude_token::launched_distro(&run.session_id).as_deref(),
        Path::new(&record.repo_path),
    )
    .await;
    noyce_pty::claude_token::forget(&run.session_id);
    let _ = noyce_pty::stop_session(&run.session_id).await;
    noyce_pty::claude_token::skip_next_launch(&run.session_id);
    match start_agent(db, run, Path::new(&record.repo_path)).await {
        Ok(()) => {
            run.status = RunStatus::WaitingForAgent;
            run.submitted_at = None;
            run.saw_busy = false;
            run.resent = false;
            run.needs_you = None;
            let key = format!("token-fallback-{}", run.id);
            tell(
                db,
                run,
                &key,
                format!(
                    "\u{201c}{}\u{201d}: {}",
                    run.request.name,
                    crate::claude_token::RUN_FALLBACK
                ),
            )
            .await;
        }
        Err(error) => {
            run.status = RunStatus::Failed;
            run.error = Some(format!(
                "{} It could not be started again: {error}",
                crate::claude_token::RUN_FALLBACK
            ));
        }
    }
}

/// What to do about a run whose agent is gone.
enum Quit {
    /// It quit by itself moments ago: wait before starting it again.
    Wait,
    /// Start it again in this folder.
    Restart(std::path::PathBuf),
    /// The run has ended.
    Final,
}

/// Whether an agent that is gone gets one more start: only when it quit by itself within a
/// minute of taking the prompt, never worked and left its worktree untouched, and only once
/// per run. A Stop or Ctrl+C never counts. It waits 15 seconds first, since a start that
/// failed a moment ago tends to fail again at once.
async fn quit_before_working(run: &AutomationRun) -> Quit {
    if run.relaunched || run.saw_busy {
        return Quit::Final;
    }
    let Some(exit) = noyce_pty::read_exit_info(&run.session_id) else {
        return Quit::Final;
    };
    let parse = |at: &str| chrono::DateTime::parse_from_rfc3339(at).ok();
    let (Some(submitted), Some(quit)) =
        (run.submitted_at.as_deref().and_then(parse), parse(&exit.at))
    else {
        return Quit::Final;
    };
    if exit.reason != noyce_pty::ExitReason::Exited
        || quit.signed_duration_since(submitted) > chrono::Duration::seconds(60)
    {
        return Quit::Final;
    }
    if chrono::Utc::now().signed_duration_since(quit) < chrono::Duration::seconds(15) {
        return Quit::Wait;
    }
    let Some(worktree) = crate::worktree_api::index().remove(&run.session_id) else {
        return Quit::Final;
    };
    let clean =
        crate::worktree_session::run("git", Path::new(&worktree.path), &["status", "--porcelain"])
            .await
            .is_ok_and(|status| status.ok && status.stdout.trim().is_empty());
    if clean {
        Quit::Restart(worktree.cwd.into())
    } else {
        Quit::Final
    }
}

/// The worktree a run works in: its own, or for a follow-up the first run's in the chain.
pub(crate) fn worktree_key(runs: &[AutomationRun], run: &AutomationRun) -> String {
    let mut root = run;
    for _ in 0..runs.len() {
        let Some(earlier) = root
            .request
            .continues
            .as_deref()
            .and_then(|id| runs.iter().find(|item| item.id == id))
        else {
            break;
        };
        root = earlier;
    }
    let tree = root.request.worktree_of.as_ref();
    tree.unwrap_or(&root.id).clone()
}

/// Points a follow-up of a bot or of Jake's at the chat of the run it continues, in that run's worktree. When
/// that agent has ended, its own session is resumed there with the same unattended access.
async fn continue_chat(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) -> Result<(), String> {
    let gone = "The earlier work in this thread was merged or discarded, so this follow-up could not continue it. Ask again and the bot starts fresh.";
    let runs = load(&*db.lock().await)?;
    let previous = run
        .request
        .continues
        .as_deref()
        .and_then(|id| runs.iter().find(|item| item.id == id))
        .ok_or(gone)?;
    let worktree = crate::worktree_session::load_record(
        &crate::worktree_session::managed_root(),
        &worktree_key(&runs, previous),
    )
    .filter(|record| !record.archived)
    .ok_or(gone)?;
    // What it reported the last time is no answer to this.
    prepare_report(Path::new(&worktree.cwd)).await?;
    run.native_id.clone_from(&previous.native_id);
    if noyce_pty::host_is_running(&previous.session_id).unwrap_or(false) {
        run.session_id.clone_from(&previous.session_id);
        return Ok(());
    }
    // The owner may have opened the chat again in another terminal since.
    let awake = {
        let guard = db.lock().await;
        let sessions = guard.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        crate::remote::conversation_host(&guard, &previous.session_id, &sessions, &hosted)
            .ok()
            .flatten()
            .map(|record| record.session_id.clone())
    };
    if let Some(host) = awake.filter(|host| noyce_pty::host_is_running(host).unwrap_or(false)) {
        run.session_id = host;
        return Ok(());
    }
    let ended = "The agent from the earlier request in this thread has ended and its session could not be resumed. Ask again and the bot starts fresh.";
    let native = previous.native_id.as_deref().ok_or(ended)?;
    let raw = native
        .strip_prefix(&format!("{}:", run.request.agent))
        .ok_or(ended)?;
    let cwd = Path::new(&worktree.cwd);
    if let Err(crate::wsl_launch::Refusal::Missing(hint)) =
        crate::wsl_launch::preflight(&run.request.agent, cwd, false).await
    {
        return Err(hint);
    }
    let (resolved_profile_id, profile_env) = {
        let guard = db.lock().await;
        let profile_repo = if run.request.repo.trim().is_empty() {
            cwd
        } else {
            Path::new(&run.request.repo)
        };
        crate::profiles::resolve_profile_env(
            &guard,
            &run.request.agent,
            profile_repo,
            run.request.profile_id.as_deref(),
        )?
    };
    let effective_profile_id = resolved_profile_id
        .as_deref()
        .unwrap_or(noyce_core::profiles::DEFAULT_PROFILE_ID);
    crate::agent_ready::check_unattended_with_profile(
        &run.request.agent,
        cwd,
        effective_profile_id,
        &profile_env,
    )
    .await?;
    let mut env = unattended_env(run);
    env.extend(profile_env);
    let (model, effort) = if run.request.source == "bot" {
        crate::bots::run_model_checked(db, run).await
    } else {
        (run.request.model.clone(), run.request.effort.clone())
    };
    crate::project_trust::note_unattended(&run.id, &run.request.agent, &env);
    let record = noyce_pty::resume_session_with_env(
        &run.id,
        &run.request.agent,
        cwd,
        raw,
        effort.as_deref(),
        &env,
    )
    .await
    .map_err(|error| format!("{ended} ({error})"))?;
    // The same chat continues in the new terminal, and a hibernated mark from when the idle
    // agent was put to sleep is dropped so nothing wakes a second agent on it.
    let guard = db.lock().await;
    let joined = guard
        .conversation_id(&previous.session_id)
        .and_then(|conversation| {
            guard.reattach_conversation(&conversation, &record.session_id, Some(native))?;
            guard.save_conversation_launch(
                &record.session_id,
                &record.agent,
                &record.repo_path,
                model.as_deref(),
            )?;
            Ok(conversation)
        });
    let conversation = match joined {
        Ok(conversation) => conversation,
        Err(error) => {
            drop(guard);
            // Do not leave a resumed agent running that no chat or run points at.
            let _ = noyce_pty::stop_session(&record.session_id).await;
            return Err(format!("{ended} ({error})"));
        }
    };
    crate::hibernation::forget_hibernated(&guard, &[conversation.as_str()]);
    run.session_id = record.session_id;
    Ok(())
}

/// Advances durable run state; launch and prompt delivery are claimed before side effects.
pub(crate) async fn tick(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let Ok(_control) = CONTROL.try_lock() else {
        return Ok(());
    };
    let runs = load(&*db.lock().await)?;
    for mut run in runs.into_iter().filter(|run| run.status.active()) {
        if matches!(run.status, RunStatus::AwaitingApproval | RunStatus::Queued)
            && !source_enabled(&*db.lock().await, &run)
        {
            run.status = RunStatus::Stopped;
            run.error =
                Some("The source task was paused, cancelled, or disabled before launch.".into());
            save_one(&*db.lock().await, &run)?;
            continue;
        }
        if run.status == RunStatus::AwaitingApproval && run.request.source == "bot" {
            // Bot requests come from other people: they wait for an explicit answer.
            if !crate::bot_inbound::approval_step(&*db.lock().await, &mut run)? {
                continue;
            }
        } else if run.status == RunStatus::AwaitingApproval {
            if let Some(id) = &run.approval_id {
                match crate::approvals::global().state(id) {
                    Some(noyce_core::approval::State::Allowed) => run.status = RunStatus::Queued,
                    Some(noyce_core::approval::State::Pending) => continue,
                    _ => {
                        run.status = RunStatus::Failed;
                        run.error = Some("Approval expired, was denied, or was lost after restart. Create a new run to try again.".into());
                    }
                }
            } else {
                continue;
            }
        }
        if run.status == RunStatus::Running
            && run.request.machine_id.is_none()
            && !run.request.agent.starts_with("cli:")
            && let Some(report) = run_folder(&run).and_then(|folder| local_report(&folder))
        {
            run.status = RunStatus::Completed;
            run.output = Some(report);
            if run.request.ends_agent()
                && let Err(error) = end_agent(db, &run).await
            {
                tracing::warn!(%error, run = %run.id, "could not end a finished run's agent");
            }
        }
        let status = run.status;
        match status {
            RunStatus::Queued
                if run.request.agent.starts_with("cli:") && run.request.machine_id.is_none() =>
            {
                run.status = RunStatus::Launching;
                save_one(&*db.lock().await, &run)?;
                crate::bot_inbound::start_command(db, &mut run).await;
            }
            RunStatus::Running
                if run.request.agent.starts_with("cli:") && run.request.machine_id.is_none() =>
            {
                if over_time_limit(db, &mut run).await {
                    // Stopped at the task's time limit.
                } else if let Some(report) =
                    run_folder(&run).and_then(|folder| local_report(&folder))
                {
                    crate::bot_inbound::cancel_command(&run.id);
                    run.status = RunStatus::Completed;
                    run.output = Some(report);
                } else if !crate::bot_inbound::finish_command(&mut run) {
                    continue;
                }
            }
            RunStatus::Queued
                if run.request.continues.is_some() && run.request.machine_id.is_none() =>
            {
                run.status = RunStatus::Launching;
                save_one(&*db.lock().await, &run)?;
                match continue_chat(db, &mut run).await {
                    Ok(()) => {
                        run.status = RunStatus::WaitingForAgent;
                        run.launched = true;
                        run.started_at = Some(chrono::Utc::now().to_rfc3339());
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error);
                    }
                }
            }
            RunStatus::Queued => {
                run.status = RunStatus::Launching;
                save_one(&*db.lock().await, &run)?;
                match launch(db, &mut run).await {
                    Ok(()) => {
                        run.status = after_start(&run.request);
                        if run.status == RunStatus::Running {
                            run.submitted_at = Some(chrono::Utc::now().to_rfc3339());
                        }
                        run.launched = true;
                        run.started_at = Some(chrono::Utc::now().to_rfc3339());
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error);
                    }
                }
            }
            RunStatus::WaitingForAgent if over_time_limit(db, &mut run).await => {}
            RunStatus::WaitingForAgent if hold_for_screen(db, &mut run).await => {
                continue_if_fresh(&mut run);
            }
            RunStatus::WaitingForAgent => {
                run.status = RunStatus::Delivering;
                {
                    let guard = db.lock().await;
                    run.spend_before = run
                        .native_id
                        .as_deref()
                        .and_then(|id| guard.observed_session_spend(id).ok().flatten());
                    save_one(&guard, &run)?;
                }
                match crate::project_trust::unwatched_run(
                    unattended_env(&run),
                    crate::deliver_conversation_prompt(db, &run.session_id, &run.request.prompt),
                )
                .await
                {
                    Ok(()) => {
                        run.status = RunStatus::Running;
                        run.needs_you = None;
                        run.submitted_at = Some(chrono::Utc::now().to_rfc3339());
                    }
                    Err(
                        crate::HandoffError::NotReady
                        | crate::HandoffError::Busy
                        | crate::HandoffError::OrphanBusy,
                    ) => {
                        run.status = RunStatus::WaitingForAgent;
                        continue_if_fresh(&mut run);
                    }
                    Err(error) => {
                        run.status = RunStatus::Failed;
                        run.error = Some(error.to_string());
                    }
                }
            }
            // Noyce was closed in between. The agent runs on by itself, and a running one is
            // looked at: a task it did not get is given to it again.
            RunStatus::Launching | RunStatus::Delivering
                if noyce_pty::host_is_running(&run.session_id).unwrap_or(false) =>
            {
                let now = Some(chrono::Utc::now().to_rfc3339());
                run.launched = true;
                run.started_at = run.started_at.take().or_else(|| now.clone());
                run.status = if status == RunStatus::Delivering {
                    run.submitted_at = now;
                    RunStatus::Running
                } else {
                    after_start(&run.request)
                };
            }
            RunStatus::Launching | RunStatus::Delivering => {
                run.status = RunStatus::Failed;
                run.error = Some(
                    "Noyce was closed while the agent started. Try again; what is in its folder stays."
                        .into(),
                );
            }
            RunStatus::Stopping => stop_owned(db, &mut run).await,
            RunStatus::Running if over_time_limit(db, &mut run).await => {}
            RunStatus::Running
                if run.request.machine_id.is_some() && on_machine(db, &mut run).await => {}
            RunStatus::Running => match noyce_pty::load_session_record(&run.session_id) {
                Ok(record) if noyce_pty::host_is_running(&run.session_id).unwrap_or(false) => {
                    let busy = noyce_pty::turn_busy(&record).await;
                    let screen = noyce_pty::setup_blocker(&record).await;
                    // Some agents ask about the folder or its hooks only once they have the prompt.
                    let answered = match screen {
                        Some(noyce_pty::SetupBlocker::TrustFolder) => {
                            hold_for_screen(db, &mut run).await
                        }
                        Some(noyce_pty::SetupBlocker::Setup) => {
                            run.request.unattended()
                                && noyce_pty::skip_hooks(&record).await.unwrap_or(false)
                        }
                        _ => false,
                    };
                    // On an SSH machine the prompt may still wait behind that question: it is not
                    // lost, so the time to send it again starts after.
                    if screen.is_some() && !run.saw_busy && run.request.machine_id.is_some() {
                        run.submitted_at = Some(chrono::Utc::now().to_rfc3339());
                    }
                    if answered {
                        run.needs_you = None;
                        save_one(&*db.lock().await, &run)?;
                        continue;
                    }
                    run.limit_hit = noyce_pty::limit_message(&record).await.is_some();
                    let used_token = noyce_pty::claude_token::launched_with(&run.session_id);
                    let auth_failed = noyce_pty::auth_failed(&record).await;
                    if used_token
                        && !run.token_fallback
                        && crate::claude_token::retry_due(
                            &run.request.agent,
                            used_token,
                            run.token_fallback,
                            auth_failed,
                        )
                    {
                        restart_without_token(db, &mut run, &record).await;
                        save_one(&*db.lock().await, &run)?;
                        continue;
                    }
                    // The agent said its sign-in was refused and is no longer working: the run
                    // cannot finish, so it fails now with the sign-in step instead of waiting.
                    if auth_failed && busy != Some(true) {
                        run.status = RunStatus::Failed;
                        run.error = Some(crate::vendor_limits::signed_out_run(&run.request.agent));
                    } else {
                        // An unreadable screen cannot establish a turn ending. Wait for the
                        // report, process exit, or the task's time limit instead.
                        if !reads_screen(&run.request.agent) {
                            save_one(&*db.lock().await, &run)?;
                            continue;
                        }
                        let seen = observe(&*db.lock().await, &mut run, &record);
                        if run
                            .request
                            .budget_usd
                            .zip(seen.spent)
                            .is_some_and(|(budget, spent)| spent >= budget)
                        {
                            run.status = RunStatus::Stopping;
                            run.error = Some(budget_message(run.request.budget_usd));
                            save_one(&*db.lock().await, &run)?;
                            stop_owned(db, &mut run).await;
                            settle(&mut run);
                            save_one(&*db.lock().await, &run)?;
                            continue;
                        }
                        let working = busy == Some(true)
                            || matches!(
                                seen.state,
                                Some(
                                    noyce_core::SessionState::Thinking
                                        | noyce_core::SessionState::Tool
                                )
                            );
                        if working {
                            run.saw_busy = true;
                        }
                        // An agent can swallow the Enter that follows a long paste. The host presses
                        // it again only while its screen still shows the prompt unsent.
                        let unsent_for = run
                            .submitted_at
                            .as_deref()
                            .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                            .map(|at| chrono::Utc::now().signed_duration_since(at));
                        if !run.saw_busy
                            && !seen.fresh_idle
                            && screen.is_none()
                            && unsent_for.is_some_and(|wait| wait.num_seconds() >= 3)
                        {
                            let _ = noyce_pty::retry_enter(&record, &run.request.prompt).await;
                        }
                        // A paste sent while the agent was still drawing its start-up can vanish.
                        // Once, and only when the screen shows the agent ready with no trace of the
                        // prompt, it is pasted again.
                        if !run.saw_busy
                            && !run.resent
                            && !seen.fresh_idle
                            && screen.is_none()
                            && unsent_for.is_some_and(|wait| wait.num_seconds() >= 15)
                            && noyce_pty::resend_lost_prompt(&record, &run.request.prompt)
                                .await
                                .unwrap_or(false)
                        {
                            run.resent = true;
                            run.submitted_at = Some(chrono::Utc::now().to_rfc3339());
                        }
                        let waiting = screen.is_some()
                            || run.limit_hit
                            || seen.approval_pending
                            // An agent that works on was answered, whatever its log still says.
                            || busy != Some(true)
                                && seen.state == Some(noyce_core::SessionState::AwaitingApproval);
                        if waiting {
                            if run.needs_you.is_none() {
                                let message = if run.limit_hit && screen.is_none() {
                                    if matches!(run.request.agent.as_str(), "antigravity" | "agy") {
                                        "The agent reached its usage limit. Noyce cannot resume Antigravity on its own: open the chat and send a message after the limit resets.".to_owned()
                                    } else {
                                        "The agent reached its usage limit. Choose Resume when it resets and the run continues after the reset (the task\u{2019}s time limit still applies).".to_owned()
                                    }
                                } else {
                                    waiting_message(screen)
                                };
                                run.needs_you = Some(message.clone());
                                let key = format!("needs-you-{}", chrono::Utc::now().timestamp());
                                tell(
                                    db,
                                    &run,
                                    &key,
                                    format!(
                                        "\u{201c}{}\u{201d} is waiting for you. {message}",
                                        run.request.name
                                    ),
                                )
                                .await;
                            }
                        } else {
                            if working {
                                run.needs_you = None;
                            }
                            // A turn Noyce stopped for a spending limit that has logged nothing
                            // since has ended, even where the agent records no end for it.
                            let stalled = crate::spend_watch::stalled_after_stop(
                                &*db.lock().await,
                                &run.session_id,
                                chrono::Utc::now(),
                            )
                            .is_some();
                            // What it shows on its screen goes before what its log seems to say.
                            let quiet = busy != Some(true)
                                && (seen.fresh_idle
                                    || run.saw_busy
                                        && (busy == Some(false)
                                            || seen.state == Some(noyce_core::SessionState::Idle)));
                            if quiet && !stalled && waits_for_jobs(db, &run).await {
                                save_one(&*db.lock().await, &run)?;
                                continue;
                            }
                            if quiet || stalled {
                                let held = crate::spend_watch::held_limit(
                                    &*db.lock().await,
                                    &run.session_id,
                                );
                                run.status = RunStatus::Completed;
                                // The screen can show the end before the timed report read comes
                                // round; the summary is what Runs shows for a machine run.
                                if run.request.machine_id.is_some() && run.output.is_none() {
                                    run.output = machine_output(db, &run.session_id).await;
                                    if run.output.is_none() && run.request.jakes() {
                                        run.output =
                                            machine_answer(db, &run).await.map(|it| it.text);
                                    }
                                }
                                // Without a report, what the agent said last tells whether it did
                                // the task or why it could not.
                                if run.request.source == "job" && run.output.is_none() {
                                    run.output = last_reply(&*db.lock().await, &run);
                                }
                                if let Some(limit) = held {
                                    run.status = RunStatus::Stopped;
                                    run.error = Some(format!(
                                        "Stopped: reached your ${limit:.2} spending limit. Open the chat and choose Resume, or raise the limit in Insights."
                                    ));
                                }
                                // A finished scheduled run ends its agent, so its worktree can be
                                // merged or discarded. The chat stays readable and can be resumed.
                                // A bot's agent stays open for follow-ups in the same thread until
                                // its worktree is merged or discarded.
                                if run.request.ends_agent()
                                    && let Err(error) = end_agent(db, &run).await
                                {
                                    tracing::warn!(%error, run = %run.id, "could not end a finished run's agent");
                                }
                            }
                        }
                    }
                }

                _ => {
                    let report = run_folder(&run).and_then(|folder| local_report(&folder));
                    if let Some(report) = report {
                        run.status = RunStatus::Completed;
                        run.output = Some(report);
                    } else if !reads_screen(&run.request.agent) {
                        finish_unreadable_exit(&mut run);
                    } else {
                        match quit_before_working(&run).await {
                            // An agent that quit by itself seconds after taking the prompt, before
                            // doing anything (Codex on Windows has failed its account check at start),
                            // is started once more after a short wait.
                            Quit::Wait => {}
                            Quit::Restart(cwd) => match start_agent(db, &run, &cwd).await {
                                Ok(()) => {
                                    if let Some(mut exit) =
                                        noyce_pty::read_exit_info(&run.session_id)
                                    {
                                        exit.resumed = true;
                                        noyce_pty::write_exit_info(&run.session_id, &exit);
                                    }
                                    run.relaunched = true;
                                    run.status = RunStatus::WaitingForAgent;
                                    run.submitted_at = None;
                                }
                                Err(error) => {
                                    run.status = RunStatus::Failed;
                                    run.error = Some(format!(
                                        "The agent quit before starting the task, and could not be started again: {error}"
                                    ));
                                }
                            },
                            Quit::Final => {
                                let words = noyce_pty::read_last_words(&run.session_id);
                                run.status = RunStatus::Failed;
                                run.error = Some(
                                    if words
                                        .as_deref()
                                        .is_some_and(noyce_pty::claude_token::is_auth_failure)
                                    {
                                        crate::vendor_limits::signed_out_run(&run.request.agent)
                                    } else {
                                        words.map_or_else(
                                            || {
                                                "Agent process stopped before completion was confirmed."
                                                    .to_owned()
                                            },
                                            |words| {
                                                format!(
                                                    "The agent quit before finishing. It said: {}",
                                                    words.trim()
                                                )
                                            },
                                        )
                                    },
                                );
                            }
                        }
                    }
                }
            },
            _ => {}
        }
        if run.status != RunStatus::WaitingForAgent {
            run.updated_at = chrono::Utc::now().to_rfc3339();
        }
        if run.status.active() {
            save_one(&*db.lock().await, &run)?;
            continue;
        }
        let first_end = run.finished_at.is_none();
        settle(&mut run);
        save_one(&*db.lock().await, &run)?;
        if first_end && run.in_folder && run.request.machine_id.is_none() {
            remove_report(Path::new(&run.request.repo));
        }
        if first_end {
            let name = run.request.name.clone();
            let message = match (run.status, run.error.as_deref()) {
                (RunStatus::Completed, _) => format!(
                    "\u{201c}{name}\u{201d} finished. Open Automations, then Runs, to review its changes."
                ),
                (_, Some(error)) => format!("\u{201c}{name}\u{201d} did not finish. {error}"),
                _ => format!("\u{201c}{name}\u{201d} was stopped."),
            };
            tell(db, &run, "ended", message).await;
        }
    }
    Ok(())
}

/// A run on an SSH machine is finished once its agent wrote its report there, and over when its
/// agent there ended. While the connection is down the agent keeps working in tmux and Noyce
/// reconnects, so the run waits (its time limit still applies). `false` when the agent's screen
/// is to be read as for a run on this computer.
async fn on_machine(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) -> bool {
    let Some((session, _)) = crate::ssh_remote::find_session(db, &run.session_id).await else {
        run.status = RunStatus::Failed;
        run.error = Some("Noyce lost the record of this run's agent on its machine.".into());
        return true;
    };
    // An agent that ended may have written its report just before, so that one is always read.
    if report_due(&run.id) || session.state == "ended" {
        let mut report = machine_report(db, &run.session_id, &session.folder).await;
        // In tmux a screen does not always show that the agent is done. Its own record does.
        if report.is_none() && run.request.jakes() && !shows_work(&run.session_id).await {
            let last = machine_answer(db, run).await;
            report = last.filter(|it| it.over).map(|it| it.text);
        }
        if let Some(report) = report {
            run.status = RunStatus::Completed;
            run.output = Some(report);
            if let Err(error) = end_agent(db, run).await {
                tracing::warn!(%error, run = %run.id, "could not end a finished run's agent");
            }
            return true;
        }
        if !reads_screen(&run.request.agent) {
            let path = Path::new(&session.folder).join(".noyce/automation/EXIT");
            if let Ok(bytes) = crate::ssh_host::scoped_session(
                db,
                &run.session_id,
                crate::ssh_host::read_file(&path),
            )
            .await
                && let Ok(code) = String::from_utf8_lossy(&bytes).trim().parse::<u32>()
            {
                finish_exit(run, Some(code), noyce_pty::read_last_words(&run.session_id));
                return true;
            }
        }
    }
    match session.state.as_str() {
        "ended" => {
            let note = noyce_pty::read_last_words(&run.session_id)
                .or(session.note)
                .unwrap_or_default();
            run.status = RunStatus::Failed;
            run.error = Some(if noyce_pty::claude_token::is_auth_failure(&note) {
                crate::vendor_limits::signed_out_run(&run.request.agent)
            } else {
                format!("The agent ended before it wrote its report. {note}")
                    .trim_end()
                    .to_owned()
            });
            run.error = run
                .error
                .take()
                .map(|text| noyce_core::redact::redact_chat_content(&text));
            true
        }
        "connected" => !noyce_pty::host_is_running(&run.session_id).unwrap_or(false),
        _ => true,
    }
}

/// Whether the screen of `session` shows an agent at work.
async fn shows_work(session: &str) -> bool {
    match noyce_pty::load_session_record(session) {
        Ok(record) => noyce_pty::turn_busy(&record).await == Some(true),
        Err(_) => false,
    }
}

/// Each report read is an ssh command, so a run's is read at most every 15 seconds.
fn report_due(id: &str) -> bool {
    static LAST: std::sync::LazyLock<
        std::sync::Mutex<std::collections::HashMap<String, std::time::Instant>>,
    > = std::sync::LazyLock::new(Default::default);
    let now = std::time::Instant::now();
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    last.retain(|_, at| now.duration_since(*at) < std::time::Duration::from_secs(60));
    if last.contains_key(id) && now.duration_since(last[id]) < std::time::Duration::from_secs(15) {
        return false;
    }
    last.insert(id.to_owned(), now);
    true
}

/// Whether Noyce can read turn/prompt state directly from this agent's terminal screen.
pub(crate) fn reads_screen(agent: &str) -> bool {
    matches!(
        noyce_core::canonical_agent(agent),
        "claude-code" | "codex" | "antigravity"
    )
}

/// Redacts a report file's contents; `None` until it has at least a few letters (an empty
/// placeholder starts the run on SSH machines).
fn report_text(bytes: &[u8]) -> Option<String> {
    let text = noyce_core::redact::redact_chat_content(String::from_utf8_lossy(bytes).trim());
    (text.chars().filter(|c| c.is_alphabetic()).count() >= 3).then_some(text)
}

/// Reads `.noyce/automation/REPORT.md` from a local or WSL worktree folder.
fn local_report(folder: &Path) -> Option<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(folder.join(MACHINE_REPORT))
        .ok()?
        .take(4 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    report_text(&bytes)
}

/// What the agent of a run on this computer said last, redacted.
fn last_reply(db: &Database, run: &AutomationRun) -> Option<String> {
    let chat = run.native_id.as_ref().unwrap_or(&run.session_id);
    let events = db.conversation_chat(chat, Some(100), None).ok()?;
    let last = events.iter().rev().find(|event| {
        event.role == noyce_core::ChatRole::Assistant && !event.content.trim().is_empty()
    })?;
    report_text(last.content.as_bytes())
}

/// Whether a step of Jake's ended its turn only to wait for its own background jobs. It owes a
/// report file and has written none; the time limit still ends a run whose job never does.
async fn waits_for_jobs(db: &Arc<Mutex<Database>>, run: &AutomationRun) -> bool {
    if !run.request.jakes()
        || run.request.access.as_deref() == Some("read")
        || run_folder(run).and_then(|it| local_report(&it)).is_some()
    {
        return false;
    }
    let chats = vec![run.session_id.clone()];
    !crate::running::jobs_running(db, chats).await.is_empty()
}

/// Clears a previous run's report before starting its agent, outside the async workers.
pub(crate) async fn prepare_report(folder: &Path) -> Result<(), String> {
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || {
        crate::git_exclude::ensure_noyce_excluded(&folder)?;
        let report = folder.join(MACHINE_REPORT);
        if let Some(parent) = report.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(report, "")
    })
    .await
    .map_err(|e| format!("Could not prepare the automation report: {e}"))?
    .map_err(|e| format!("Could not prepare the automation report: {e}"))
}

/// The same in a person's own folder: an earlier report is emptied, and nothing is made there.
pub(crate) async fn clear_report(folder: &Path) -> Result<(), String> {
    match tokio::fs::metadata(folder.join(MACHINE_REPORT)).await {
        Ok(_) => prepare_report(folder).await,
        Err(_) => Ok(()),
    }
}

/// Takes away the report an agent left in a person's own folder, and the folders made for it when
/// nothing else is in them. The run keeps the text.
fn remove_report(folder: &Path) {
    let report = folder.join(MACHINE_REPORT);
    if std::fs::remove_file(&report).is_ok() {
        // `remove_dir` leaves a folder that still holds something.
        for made in report.ancestors().skip(1).take(2) {
            if std::fs::remove_dir(made).is_err() {
                break;
            }
        }
    }
}

/// Best-known working folder for a run, used to check for its report after its host exits.
fn run_folder(run: &AutomationRun) -> Option<std::path::PathBuf> {
    if let Ok(record) = noyce_pty::load_session_record(&run.session_id) {
        return Some(std::path::PathBuf::from(record.repo_path));
    }
    crate::worktree_api::index()
        .get(&run.session_id)
        .map(|tree| std::path::PathBuf::from(&tree.cwd))
        // A saved command in a person's own folder has neither.
        .or_else(|| run.in_folder.then(|| run.request.repo.clone().into()))
}

/// Settles an exited run for an agent whose screen Noyce cannot read (OpenCode, terminal agents,
/// custom CLIs): a sign-in refusal fails with recovery guidance, exit code 0 completes, and any
/// other exit fails with the agent's last words.
fn finish_unreadable_exit(run: &mut AutomationRun) {
    let exit = noyce_pty::read_exit_info(&run.session_id);
    let code = exit
        .filter(|info| info.reason == noyce_pty::ExitReason::Exited)
        .and_then(|info| info.exit_code);
    finish_exit(run, code, noyce_pty::read_last_words(&run.session_id));
}

fn finish_exit(run: &mut AutomationRun, code: Option<u32>, words: Option<String>) {
    if words
        .as_deref()
        .is_some_and(noyce_pty::claude_token::is_auth_failure)
    {
        run.status = RunStatus::Failed;
        run.error = Some(crate::vendor_limits::signed_out_run(&run.request.agent));
        return;
    }
    if code == Some(0) {
        run.status = RunStatus::Completed;
        return;
    }
    run.status = RunStatus::Failed;
    run.error = Some(words.map_or_else(
        || match code {
            Some(code) => format!("The agent exited with code {code} before writing its report."),
            None => "Agent process stopped before completion was confirmed.".to_owned(),
        },
        |words| {
            format!(
                "The agent quit before finishing. It said: {}",
                noyce_core::redact::redact_chat_content(words.trim())
            )
        },
    ));
}

/// What the agent of a machine run wrote in its report, redacted; `None` until it has written
/// a few words (the file starts empty).
async fn machine_report(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
    folder: &str,
) -> Option<String> {
    let path = Path::new(folder).join(MACHINE_REPORT);
    let bytes = crate::ssh_host::scoped_session(db, session_id, crate::ssh_host::read_file(&path))
        .await
        .ok()?;
    report_text(&bytes)
}

/// What the agent of a machine run said last, for one that may not write a report.
async fn machine_answer(
    db: &Arc<Mutex<Database>>,
    run: &AutomationRun,
) -> Option<crate::jake::Last> {
    let (session, target) = crate::ssh_remote::find_session(db, &run.session_id).await?;
    crate::jake::last_answer(&target?, &run.request.agent, &session.folder).await
}

/// The report of a machine run's agent, read when its screen shows it finished.
async fn machine_output(db: &Arc<Mutex<Database>>, session_id: &str) -> Option<String> {
    let (session, _) = crate::ssh_remote::find_session(db, session_id).await?;
    machine_report(db, session_id, &session.folder).await
}

/// What the run tick learns about the agent's own session.
/// What this run itself spent: the session's total less what it had spent before the prompt
/// was sent (a follow-up continues an earlier session).
pub(crate) fn spent_by_run(total: Option<f64>, before: Option<f64>) -> Option<f64> {
    total.map(|total| (total - before.unwrap_or(0.0)).max(0.0))
}

/// Why a run stopped at its budget, and how to go on.
pub(crate) fn budget_message(budget: Option<f64>) -> String {
    format!(
        "Noyce stopped it at its spending limit of ${:.2} (API-equivalent cost). Raise the budget for this bot in Automations, Bots, then ask again",
        budget.unwrap_or_default()
    )
}

struct Observed {
    state: Option<noyce_core::SessionState>,
    fresh_idle: bool,
    spent: Option<f64>,
    approval_pending: bool,
}

/// Reads the agent's native session for `run`. A newly started terminal host does not know
/// its native session, so the daemon's binding (the one chat prompts use) finds it, once.
fn observe(db: &Database, run: &mut AutomationRun, record: &noyce_pty::SessionRecord) -> Observed {
    let sessions = db.list_active_sessions(1000).unwrap_or_default();
    if run.native_id.is_none() {
        run.native_id = record.native_id.clone().or_else(|| {
            let hosted = noyce_pty::list_active_sessions();
            crate::remote::active_conversation_id(db, &run.session_id, &sessions, &hosted)
                .ok()
                .filter(|native| native != &run.session_id)
        });
    }
    if run.native_id.is_none() {
        run.native_id = bind_by_folder(db, run, record);
    }
    let native = run.native_id.as_deref();
    let session = native.and_then(|id| sessions.iter().find(|session| session.id == id));
    let submitted = run
        .submitted_at
        .as_deref()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    Observed {
        state: session.map(|session| session.state),
        fresh_idle: session.is_some_and(|session| {
            session.state == noyce_core::SessionState::Idle
                && submitted.is_some_and(|at| session.last_event_at > at)
        }),
        spent: spent_by_run(
            native.and_then(|id| db.observed_session_spend(id).ok().flatten()),
            run.spend_before,
        ),
        approval_pending: native.is_some_and(|id| {
            crate::approvals::global().pending().iter().any(|approval| {
                approval.session_id == id
                    || id
                        .split_once(':')
                        .is_some_and(|(_, raw)| approval.session_id == raw)
            })
        }),
    }
}

/// A run's agent works in the run's own worktree, so a session that started there after the
/// run did is the run's, even when another chat in the same project makes the usual
/// time-based match ambiguous. The link is saved so every view agrees on it.
fn bind_by_folder(
    db: &Database,
    run: &AutomationRun,
    record: &noyce_pty::SessionRecord,
) -> Option<String> {
    let started = chrono::DateTime::parse_from_rfc3339(&record.started_at).ok()?;
    let since = (started.with_timezone(&chrono::Utc) - chrono::Duration::seconds(5))
        .format("%Y-%m-%dT%H:%M:%S")
        .to_string();
    let agent = match run.request.agent.as_str() {
        "claude" => "claude-code",
        "agy" => "antigravity",
        other => other,
    };
    let prefix = format!("{agent}:");
    let found = db
        .sessions_started_in_folder(&record.repo_path, &since)
        .ok()?
        .into_iter()
        .filter(|id| id.starts_with(&prefix))
        .collect::<Vec<_>>();
    let [native] = found.as_slice() else {
        return None;
    };
    db.bind_conversation_host(&run.session_id, native).ok()?;
    Some(native.clone())
}

/// The plain sentence a run shows while the agent waits for the owner.
fn waiting_message(screen: Option<noyce_pty::SetupBlocker>) -> String {
    match screen {
        Some(noyce_pty::SetupBlocker::Setup | noyce_pty::SetupBlocker::TrustFolder) => {
            "The agent is showing a question in its terminal, such as a sign-in. Open the chat to answer it."
        }
        _ => {
            "The agent is asking permission for something this task does not allow on its own. Open the chat to answer, or stop the run."
        }
    }
    .to_owned()
}

/// A scheduled task's agent asking a start-up question nobody is there to answer. The folder
/// trust question is answered here: the owner chose this project for the task, and the run
/// works in a copy of it. Hooks the owner has not looked at stay off: Codex goes on without
/// them. Anything else (a sign-in, a choice) waits for the owner, who is told.
async fn hold_for_screen(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) -> bool {
    if !run.request.unattended() {
        return false;
    }
    let Ok(record) = noyce_pty::load_session_record(&run.session_id) else {
        return false;
    };
    match noyce_pty::setup_blocker(&record).await {
        None => false,
        Some(noyce_pty::SetupBlocker::TrustFolder) => {
            let _ = noyce_pty::confirm_trust(&record).await;
            true
        }
        Some(noyce_pty::SetupBlocker::Setup)
            if noyce_pty::skip_hooks(&record).await.unwrap_or(false) =>
        {
            true
        }
        Some(screen) => {
            if run.needs_you.is_none() {
                let message = waiting_message(Some(screen));
                run.needs_you = Some(message.clone());
                let key = format!("needs-you-{}", chrono::Utc::now().timestamp());
                tell(
                    db,
                    run,
                    &key,
                    format!(
                        "\u{201c}{}\u{201d} is waiting for you. {message}",
                        run.request.name
                    ),
                )
                .await;
            }
            true
        }
    }
}

/// Stops a scheduled task's run that has gone on longer than the task's time limit, counted
/// from when its agent started (time spent waiting for the owner counts too).
async fn over_time_limit(db: &Arc<Mutex<Database>>, run: &mut AutomationRun) -> bool {
    if run.request.source != "job" {
        return false;
    }
    let limit = crate::repo_triggers::job(&*db.lock().await, &run.request.source_id)
        .map_or(60, |job| job.timeout_minutes);
    let started = run
        .started_at
        .as_deref()
        .or(run.submitted_at.as_deref())
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
    if !started.is_some_and(|at| {
        chrono::Utc::now().signed_duration_since(at) >= chrono::Duration::minutes(i64::from(limit))
    }) {
        return false;
    }
    run.error = Some(format!(
        "Stopped after {limit} minutes, the time limit for this task. Open the chat to see how far it got, or give it more time in the task\u{2019}s settings."
    ));
    stop_owned(db, run).await;
    true
}

fn continue_if_fresh(run: &mut AutomationRun) {
    let expired = chrono::DateTime::parse_from_rfc3339(&run.updated_at).map_or(true, |started| {
        chrono::Utc::now()
            .signed_duration_since(started)
            .num_minutes()
            >= 10
    });
    if expired {
        run.status = RunStatus::Failed;
        run.error = Some("Agent setup did not become ready within ten minutes. Open its terminal to finish setup.".into());
    }
}

fn source_enabled(db: &Database, run: &AutomationRun) -> bool {
    match run.request.source.as_str() {
        "job" => crate::repo_triggers::run_enabled(db, &run.request.source_id),
        "jake" => db.jake_task(&run.request.source_id).is_ok_and(|task| {
            task.is_some_and(|it| it.status == noyce_core::jake::TaskStatus::Running)
        }),
        // Jake's other computer stops it by name.
        GUEST => true,
        "bot" => crate::bots::run_enabled_for_profile(
            db,
            run.request
                .profile_id
                .as_deref()
                .unwrap_or(noyce_core::profiles::DEFAULT_PROFILE_ID),
            &run.request.source_id,
        ),
        _ => false,
    }
}

/// Run slow agent launch separately from existing chat scheduling and quota recovery.
pub(crate) async fn serve(db: Arc<Mutex<Database>>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut beat = 0_u64;
    loop {
        ticker.tick().await;
        beat += 1;
        if beat.is_multiple_of(3) {
            crate::spend_watch::enforce(&db).await;
        }
        if let Err(error) = crate::repo_triggers::tick(&db).await {
            tracing::warn!("recurring task scheduling failed: {error}");
        }
        if let Err(error) = tick(&db).await {
            tracing::warn!("automation execution failed: {error}");
        }
    }
}

async fn stop_owned(db: &Mutex<Database>, run: &mut AutomationRun) {
    crate::bot_inbound::cancel_command(&run.id);
    match end_agent(db, run).await {
        Ok(()) => run.status = RunStatus::Stopped,
        Err(error) => {
            run.status = RunStatus::Stopping;
            run.error = Some(format!("Stop has not been acknowledged: {error}"));
        }
    }
}

/// Ends a run's agent: on its SSH machine, the agent and its tmux session there too.
async fn end_agent(db: &Mutex<Database>, run: &AutomationRun) -> Result<(), String> {
    if let Some(ended) = crate::ssh_host::end_remote(db, &run.session_id).await {
        return ended;
    }
    match noyce_pty::host_is_running(&run.session_id) {
        Ok(false) => Ok(()),
        Ok(true) => noyce_pty::stop_session(&run.session_id).await,
        Err(error) => Err(error),
    }
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A machine run's agent writes its summary there; when its screen shows the end, the
    /// summary is read then, so Runs shows it even before the timed read comes round.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_machine_runs_summary_is_read_when_it_finishes() {
        const CHILD: &str = "NOYCE_MACHINE_OUTPUT_TEST";
        let Some(folder) = std::env::var_os(CHILD) else {
            let home = tempfile::tempdir().expect("home");
            let folder = tempfile::tempdir().expect("folder");
            let report = folder.path().join(MACHINE_REPORT);
            std::fs::create_dir_all(report.parent().expect("dir")).expect("dir");
            std::fs::write(&report, "Fixed the flaky login test.\n").expect("report");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "automation_runs::tests::a_machine_runs_summary_is_read_when_it_finishes",
                    "--nocapture",
                ])
                .env(CHILD, folder.path())
                .env("NOYCE_HOME", home.path())
                .env(
                    "PATH",
                    crate::ssh::test_ssh::local_ssh_path(home.path()).expect("ssh"),
                )
                .status()
                .expect("isolated process");
            assert!(status.success());
            return;
        };
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let guard = db.lock().await;
        guard
            .conn_execute_pref(
                "ssh_targets",
                r#"[{"id":"vm","host":"lab","cwd":"/srv/app","name":"Lab VM"}]"#,
            )
            .expect("machine");
        guard
            .conn_execute_pref(
                "ssh_sessions",
                &json!([{"session_id":"ssh-1","target_id":"vm","agent":"codex",
                    "folder": folder.to_string_lossy(),"tmux":"noyce-ssh-1","title":"t",
                    "started_at":"2026-12-18T00:00:00Z","attached_at":"2026-12-18T00:00:00Z",
                    "state":"connected"}])
                .to_string(),
            )
            .expect("session");
        drop(guard);
        assert_eq!(
            machine_output(&db, "ssh-1").await.as_deref(),
            Some("Fixed the flaky login test.")
        );
        assert_eq!(machine_output(&db, "ssh-unknown").await, None);
    }

    fn request() -> RunRequest {
        RunRequest {
            source: "job".into(),
            source_id: "one".into(),
            event_key: "due-one".into(),
            name: "Check project".into(),
            repo: "/fixture".into(),
            agent: "codex".into(),
            model: None,
            profile_id: None,
            host_id: None,
            machine_id: None,
            prompt: "Run project checks".into(),
            budget_usd: None,
            continues: None,
            channel_only: false,
            ..RunRequest::default()
        }
    }

    #[test]
    fn what_a_bot_or_jake_starts_opens_on_the_phone_wherever_it_runs() {
        for (source, opens) in [("bot", true), ("jake", true), (GUEST, true), ("job", false)] {
            let mut run = request();
            run.source = source.into();
            assert_eq!(run.opens_on_phone(), opens, "{source}");
        }
    }

    #[test]
    fn an_agent_on_an_ssh_machine_starts_with_its_prompt() {
        for agent in ["claude-code", "codex", "antigravity", "cli:mine"] {
            let mut run = request();
            run.agent = agent.into();
            if !agent.starts_with("cli:") {
                assert_eq!(after_start(&run), RunStatus::WaitingForAgent, "{agent}");
            }
            run.machine_id = Some("vm".into());
            assert_eq!(machine_start(&run, "vm", true)["prompt"], run.prompt);
            assert_eq!(after_start(&run), RunStatus::Running, "{agent}");
        }
    }

    #[test]
    fn bot_runs_from_open_channels_get_no_web_access() {
        let db = Database::open_in_memory().expect("db");
        let mut listed = request();
        listed.source = "bot".into();
        listed.agent = "claude-code".into();
        let listed = enqueue(&db, listed, None).expect("listed");
        let env = unattended_env(&listed);
        assert!(env.iter().any(|(key, _)| key == noyce_pty::UNATTENDED_ENV));
        // A restart of the run's agent after a crash gets the same access.
        assert_eq!(env_for_host(&db, &listed.session_id), Some(env.clone()));
        assert_eq!(env_for_host(&db, "someone-else"), None);
        // So does an agent Noyce starts again in that chat under another host.
        db.save_conversation_launch(&listed.session_id, "claude-code", "/fixture", None)
            .expect("launch");
        let chat = db.conversation_id(&listed.session_id).expect("chat");
        db.reattach_conversation(&chat, "resume-run-chat", None)
            .expect("reattach");
        assert_eq!(env_for_host(&db, "resume-run-chat"), Some(env.clone()));
        assert_eq!(env_for_host(&db, &chat), Some(env.clone()));
        // The app shows it for that chat, whatever the project's own level is.
        assert_eq!(run_access(&db, &chat).as_deref(), Some("edits"));
        assert_eq!(run_access(&db, "someone-else"), None);
        assert!(
            !env.iter().any(|(key, _)| key == "NOYCE_WEB_ACCESS"),
            "a listed person's request keeps web access"
        );
        let mut open = request();
        open.source = "bot".into();
        open.source_id = "two".into();
        open.event_key = "due-two".into();
        open.agent = "claude-code".into();
        open.channel_only = true;
        let open = enqueue(&db, open, None).expect("open channel");
        assert!(
            unattended_env(&open).contains(&("NOYCE_WEB_ACCESS".to_owned(), "off".to_owned())),
            "a request let in only by an open channel has no web access"
        );
        // The flag survives saving and loading the run.
        let saved = load(&db).expect("runs");
        assert!(
            saved
                .iter()
                .any(|run| run.id == open.id && run.request.channel_only)
        );
    }

    #[test]
    fn a_step_of_jakes_gets_the_access_he_gave_it_and_never_the_projects() {
        let db = Database::open_in_memory().expect("db");
        let step = |id: &str, access: &str| RunRequest {
            source: "jake".into(),
            source_id: id.into(),
            access: Some(access.into()),
            ..request()
        };
        for access in ["read", "commands"] {
            let mut run = enqueue(&db, step(access, access), None).expect("enqueue");
            let env = vec![
                (noyce_pty::UNATTENDED_ENV.to_owned(), access.to_owned()),
                only_noyce_tools(),
            ];
            assert_eq!(unattended_env(&run), env);
            assert_eq!(env_for_host(&db, &run.session_id), Some(env));
            run.status = RunStatus::Running;
            save_one(&db, &run).expect("save");
            assert!(unattended_session(&db, "codex", &run.session_id, None));
        }
        // A bot or a scheduled task cannot choose its own.
        let mut job = step("job", "commands");
        job.source = "job".into();
        let job = enqueue(&db, job, None).expect("enqueue");
        // At Ask it may do nothing more on its own, but the start is still one nobody watches: its
        // agent asks in its terminal, where the question waits, not in a card that runs out.
        assert_eq!(
            unattended_env(&job),
            [(noyce_pty::UNATTENDED_ENV.to_owned(), "ask".to_owned())]
        );
        for agent in ["claude-code", "antigravity"] {
            assert!(noyce_pty::unattended_args(agent, "ask").is_empty());
        }
    }

    #[test]
    fn held_approvals_from_a_running_task_are_known_as_unattended() {
        let db = Database::open_in_memory().expect("db");
        let mut run = enqueue(&db, request(), None).expect("enqueue");
        run.status = RunStatus::Delivering;
        run.native_id = Some("native-1".into());
        save_one(&db, &run).expect("save");
        assert!(unattended_session(&db, "codex", &run.session_id, None));
        assert!(unattended_session(&db, "codex", "codex:native-1", None));
        assert!(unattended_session(&db, "codex", "native-1", None));
        assert!(!unattended_session(
            &db,
            "codex",
            "someone-elses-chat",
            None
        ));
        run.status = RunStatus::Completed;
        save_one(&db, &run).expect("save");
        assert!(!unattended_session(&db, "codex", "native-1", None));
    }

    /// The agent asks before its own session id is known to the run: the request comes from the
    /// run's folder, so it is the run's, and a Skip all project does not answer it.
    #[test]
    fn a_run_is_unattended_from_launch_before_its_agent_session_is_known() {
        let db = Database::open_in_memory().expect("db");
        let dir = tempfile::tempdir().expect("dir");
        let (folder, other) = (dir.path().join("task"), dir.path().join("mine"));
        std::fs::create_dir_all(folder.join("src")).expect("folder");
        std::fs::create_dir_all(&other).expect("other");
        let real = |path: &Path| {
            path.canonicalize()
                .expect("real")
                .to_string_lossy()
                .into_owned()
        };
        let mut asked = request();
        asked.repo = folder.to_string_lossy().into_owned();
        let mut run = enqueue(&db, asked, None).expect("enqueue");
        let fresh = "claude-code:9f1c-not-bound-yet";
        // Waiting for approval or queued: not started, so the folder is still the person's.
        assert!(!unattended_session(
            &db,
            "claude-code",
            fresh,
            Some(&real(&folder))
        ));
        for status in [
            RunStatus::Launching,
            RunStatus::WaitingForAgent,
            RunStatus::Running,
        ] {
            run.status = status;
            save_one(&db, &run).expect("save");
            assert!(run.native_id.is_none());
            assert!(
                unattended_session(&db, "claude-code", fresh, Some(&real(&folder))),
                "{status:?}"
            );
            assert!(unattended_session(
                &db,
                "claude-code",
                fresh,
                Some(&real(&folder.join("src")))
            ));
            assert!(!unattended_session(
                &db,
                "claude-code",
                fresh,
                Some(&real(&other))
            ));
        }
        run.status = RunStatus::Completed;
        save_one(&db, &run).expect("save");
        assert!(!unattended_session(
            &db,
            "claude-code",
            fresh,
            Some(&real(&folder))
        ));
    }

    #[test]
    fn duplicate_events_do_not_create_another_worker() {
        let db = Database::open_in_memory().expect("db");
        let first = enqueue(&db, request(), None).expect("enqueue");
        let repeated = enqueue(&db, request(), None).expect("repeat");
        assert_eq!(first.id, repeated.id);
        assert_eq!(load(&db).expect("runs").len(), 1);
        assert_eq!(first.status, RunStatus::AwaitingApproval);
    }

    #[test]
    fn persisted_run_keeps_its_exact_session_and_never_replays_uncertain_delivery() {
        let db = Database::open_in_memory().expect("db");
        let mut run = enqueue(&db, request(), None).expect("enqueue");
        run.status = RunStatus::Delivering;
        save_one(&db, &run).expect("save");
        let restored = load(&db).expect("load").remove(0);
        assert_eq!(restored.session_id, run.session_id);
        assert!(!restored.status.can_start());
    }

    #[tokio::test]
    async fn hosted_worker_receives_prompt_once_and_reports_observed_completion() {
        const CHILD: &str = "NOYCE_AUTOMATION_WORKER_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::hosted_worker_receives_prompt_once_and_reports_observed_completion", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        let received = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let captured = received.clone();
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let health = busy.clone();
        let app = axum::Router::new()
            .route(
                "/input",
                axum::routing::post(
                    move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                        let captured = captured.clone();
                        async move {
                            assert_eq!(headers["authorization"], "Bearer fixture");
                            captured.lock().await.push(body.to_vec());
                            axum::http::StatusCode::OK
                        }
                    },
                ),
            )
            .route(
                "/health",
                axum::routing::get(move || {
                    let health = health.clone();
                    async move {
                        axum::Json(json!({"busy":health.load(std::sync::atomic::Ordering::SeqCst)}))
                    }
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        let repo = tempfile::tempdir().expect("repo");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let mut spec = request();
        spec.repo = repo.path().to_string_lossy().into_owned();
        let mut run = enqueue(&*db.lock().await, spec, None).expect("enqueue");
        // The preceding launch step owns this real authenticated loopback host.
        run.status = RunStatus::WaitingForAgent;
        save_one(&*db.lock().await, &run).expect("save");
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: run.session_id.clone(),
            agent: "codex".into(),
            repo_path: run.request.repo.clone(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        })
        .expect("host record");
        db.lock()
            .await
            .save_conversation_launch(&run.session_id, "codex", &run.request.repo, None)
            .expect("ownership");
        tick(&db).await.expect("deliver");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Running
        );
        let count = received.lock().await.len();
        assert!(count >= 2);
        assert!(
            received
                .lock()
                .await
                .iter()
                .any(|bytes| String::from_utf8_lossy(bytes).contains("Run project checks"))
        );
        busy.store(true, std::sync::atomic::Ordering::SeqCst);
        tick(&db).await.expect("working");
        busy.store(false, std::sync::atomic::Ordering::SeqCst);
        tick(&db).await.expect("completion");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Completed
        );
        tick(&db).await.expect("repeat");
        assert_eq!(received.lock().await.len(), count);
        let mut again = load(&*db.lock().await).expect("run").remove(0);
        again.status = RunStatus::Running;
        save_one(&*db.lock().await, &again).expect("running fixture");
        let stop = command(
            &db,
            &json!({"type":"automation_run_action", "id":again.id, "action":"stop"}),
        )
        .await;
        assert_eq!(
            stop["run"]["status"], "stopping",
            "failed stop must not claim the agent stopped"
        );
        assert!(noyce_pty::session_file_path(&again.session_id).exists());
        server.abort();
    }

    #[tokio::test]
    async fn unattended_run_reports_waiting_for_you_then_finishes_or_stops_at_its_time_limit() {
        const CHILD: &str = "NOYCE_AUTOMATION_WAITING_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::unattended_run_reports_waiting_for_you_then_finishes_or_stops_at_its_time_limit", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        // A real loopback agent host: /health reports the screen and turn state the way the
        // PTY host does, and /stop is how Noyce stops it.
        let health = Arc::new(std::sync::Mutex::new(json!({"busy": true, "setup": null})));
        let served = health.clone();
        let stops = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let stopped = stops.clone();
        let app = axum::Router::new()
            .route(
                "/health",
                axum::routing::get(move || {
                    let served = served.clone();
                    async move { axum::Json(served.lock().expect("health").clone()) }
                }),
            )
            .route(
                "/stop",
                axum::routing::post(move || {
                    let stopped = stopped.clone();
                    async move {
                        stopped.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        axum::http::StatusCode::OK
                    }
                }),
            );
        let asked = health.clone();
        let app = app.route(
            "/confirm-trust",
            axum::routing::post(move || async move {
                *asked.lock().expect("health") = json!({"busy": true, "setup": null});
                axum::http::StatusCode::OK
            }),
        );
        let asked = health.clone();
        let app = app.route(
            "/skip-hooks",
            axum::routing::post(move || async move {
                let mut health = asked.lock().expect("health");
                if health["hooks"] != true {
                    return axum::http::StatusCode::CONFLICT;
                }
                *health = json!({"busy": true, "setup": null});
                axum::http::StatusCode::OK
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("serve");
        });
        let repo = tempfile::tempdir().expect("repo");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let created = crate::repo_triggers::remote_command(&db, &json!({"type":"automation_job_create",
            "name":"Nightly checks", "repo": repo.path(), "prompt":"Run checks", "agent":"claude-code",
            "interval_minutes": 60, "timeout_minutes": 30})).await;
        let job_id = created["job"]["id"].as_str().expect("job").to_owned();
        let mut spec = request();
        spec.source_id = job_id;
        spec.agent = "claude-code".into();
        spec.repo = repo.path().to_string_lossy().into_owned();
        let mut run = enqueue(&*db.lock().await, spec, None).expect("enqueue");
        run.status = RunStatus::Running;
        run.launched = true;
        run.started_at = Some(chrono::Utc::now().to_rfc3339());
        run.submitted_at = run.started_at.clone();
        save_one(&*db.lock().await, &run).expect("running");
        let record = noyce_pty::SessionRecord {
            session_id: run.session_id.clone(),
            agent: "claude-code".into(),
            repo_path: run.request.repo.clone(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        noyce_pty::save_session_record(&record).expect("host record");
        let current = |db: Arc<Mutex<Database>>| async move {
            load(&*db.lock().await).expect("runs").pop().expect("run")
        };

        // Noyce was closed while it started the agent or gave it the task: the agent lives on.
        for (at, goes_on) in [
            (RunStatus::Launching, RunStatus::WaitingForAgent),
            (RunStatus::Delivering, RunStatus::Running),
        ] {
            let mut cut = run.clone();
            cut.status = at;
            cut.launched = false;
            cut.submitted_at = None;
            save_one(&*db.lock().await, &cut).expect("cut off");
            tick(&db).await.expect("restart");
            let now = current(db.clone()).await;
            assert_eq!((now.status, now.error), (goes_on, None));
            assert!(now.launched);
        }

        // Codex 0.179 asks about the folder only after it took the prompt.
        *health.lock().expect("health") = json!({"busy": null, "setup": "trust_folder"});
        tick(&db).await.expect("trust");
        assert!(current(db.clone()).await.needs_you.is_none());
        assert_eq!(health.lock().expect("health")["setup"], Value::Null);
        // Then about hooks nobody has looked at: it goes on without them.
        *health.lock().expect("health") = json!({"busy": null, "setup": "setup", "hooks": true});
        tick(&db).await.expect("hooks");
        assert!(current(db.clone()).await.needs_you.is_none());
        assert_eq!(health.lock().expect("health")["setup"], Value::Null);
        assert!(
            db.lock()
                .await
                .claim_automation_notices()
                .expect("notices")
                .is_empty()
        );

        // The agent shows a permission prompt nobody is there to answer.
        *health.lock().expect("health") = json!({"busy": null, "setup": "permission"});
        tick(&db).await.expect("waiting");
        let waiting = current(db.clone()).await;
        assert_eq!(
            waiting.status,
            RunStatus::Running,
            "never marked finished while waiting"
        );
        assert!(
            waiting
                .needs_you
                .as_deref()
                .is_some_and(|text| text.contains("Open the chat"))
        );
        // The owner is told once, as a desktop notification.
        let notices = db.lock().await.claim_automation_notices().expect("notices");
        assert_eq!(notices.len(), 1, "{notices:?}");
        assert!(notices[0].message.contains("is waiting for you"));
        tick(&db).await.expect("still waiting");
        assert!(
            db.lock()
                .await
                .claim_automation_notices()
                .expect("notices")
                .is_empty()
        );

        // Answered in the chat: the agent works, then goes quiet, and the run finishes.
        *health.lock().expect("health") = json!({"busy": true, "setup": null});
        tick(&db).await.expect("working");
        assert!(current(db.clone()).await.needs_you.is_none());
        // Its log can look finished before it is: what it shows on its screen goes first.
        let now = chrono::Utc::now();
        let mut run = current(db.clone()).await;
        run.native_id = Some("claude-code:mid-turn".into());
        let project = noyce_core::Project::from_origin(None, "/work/shop", None);
        let mut session = noyce_core::Session {
            id: "claude-code:mid-turn".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let read = noyce_store::SourceCheckpoint {
            file_path: "mid-turn".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: now,
        };
        {
            let mut db = db.lock().await;
            save_one(&db, &run).expect("bound");
            db.commit_batch(
                &[project],
                std::slice::from_ref(&session),
                &[],
                &[],
                &[],
                &read,
            )
            .expect("session");
        }
        tick(&db).await.expect("still working");
        assert_eq!(current(db.clone()).await.status, RunStatus::Running);
        // Nor does it wait for anybody while it works, whatever its log still says.
        for (state, busy, waits) in [
            (noyce_core::SessionState::AwaitingApproval, true, false),
            (noyce_core::SessionState::AwaitingApproval, false, true),
            (noyce_core::SessionState::Tool, true, false),
        ] {
            session.state = state;
            db.lock()
                .await
                .commit_batch(&[], std::slice::from_ref(&session), &[], &[], &[], &read)
                .expect("session");
            *health.lock().expect("health") = json!({"busy": busy, "setup": null});
            tick(&db).await.expect("approval");
            let run = current(db.clone()).await;
            assert_eq!(run.status, RunStatus::Running, "{state:?} {busy}");
            assert_eq!(run.needs_you.is_some(), waits, "{state:?} {busy}");
        }
        db.lock().await.claim_automation_notices().expect("notices");
        // It ends without a report: what it said last is what Runs shows.
        for (id, role, content) in [
            ("asked", noyce_core::ChatRole::User, "Run project checks"),
            (
                "said",
                noyce_core::ChatRole::Assistant,
                "I may not write there.",
            ),
        ] {
            db.lock()
                .await
                .insert_chat_event(&noyce_core::ChatEvent {
                    event_id: id.into(),
                    turn_index: 0,
                    session_id: "claude-code:mid-turn".into(),
                    role,
                    content: content.into(),
                    created_at: chrono::Utc::now(),
                    status: None,
                    tool_name: None,
                })
                .expect("chat");
        }
        session.state = noyce_core::SessionState::Idle;
        db.lock()
            .await
            .commit_batch(&[], &[session], &[], &[], &[], &read)
            .expect("session");
        *health.lock().expect("health") = json!({"busy": false, "setup": null});
        tick(&db).await.expect("done");
        let done = current(db.clone()).await;
        assert_eq!(done.status, RunStatus::Completed);
        assert_eq!(done.output.as_deref(), Some("I may not write there."));
        assert!(done.finished_at.is_some());
        let ended = db.lock().await.claim_automation_notices().expect("notices");
        assert!(
            ended.iter().any(|it| it.message.contains("finished")),
            "{ended:?}"
        );

        // A second run that goes past the task's 30 minute limit is stopped and says why.
        let mut late = done.clone();
        late.status = RunStatus::Running;
        late.finished_at = None;
        late.started_at = Some((chrono::Utc::now() - chrono::Duration::minutes(31)).to_rfc3339());
        save_one(&*db.lock().await, &late).expect("late");
        noyce_pty::save_session_record(&record).expect("host record again");
        *health.lock().expect("health") = json!({"busy": true, "setup": null});
        tick(&db).await.expect("limit");
        let limited = current(db.clone()).await;
        assert_eq!(limited.status, RunStatus::Stopped);
        assert!(
            limited
                .error
                .as_deref()
                .is_some_and(|text| text.contains("Stopped after 30 minutes"))
        );
        assert!(limited.finished_at.is_some());
        // One stop when the first run finished (its agent is ended so the worktree can be
        // merged), one at the time limit.
        assert_eq!(stops.load(std::sync::atomic::Ordering::SeqCst), 2);

        // OpenCode and terminal agents cannot establish completion from a quiet screen.
        for agent in ["opencode", "generic-cli:aider"] {
            let mut spec = done.request.clone();
            spec.event_key = format!("unreadable-{agent}");
            let mut unreadable = enqueue(&*db.lock().await, spec, None).expect("enqueue");
            unreadable.session_id = done.session_id.clone();
            unreadable.launched = true;
            unreadable.request.agent = agent.into();
            unreadable.status = RunStatus::Running;
            unreadable.finished_at = None;
            unreadable.started_at = Some(chrono::Utc::now().to_rfc3339());
            unreadable.saw_busy = true;
            noyce_pty::save_session_record(&record).expect("host record");
            *health.lock().expect("health") = json!({"busy": false, "setup": null});
            save_one(&*db.lock().await, &unreadable).expect("running");
            tick(&db).await.expect("quiet unreadable agent");
            assert_eq!(current(db.clone()).await.status, RunStatus::Running);

            let report = repo.path().join(MACHINE_REPORT);
            std::fs::create_dir_all(report.parent().expect("parent")).expect("dir");
            std::fs::write(&report, "Finished the checks.").expect("report");
            tick(&db).await.expect("report");
            let finished = current(db.clone()).await;
            assert_eq!(finished.status, RunStatus::Completed);
            assert!(finished.finished_at.is_some());
            assert_eq!(finished.output.as_deref(), Some("Finished the checks."));
            assert!(
                !db.lock()
                    .await
                    .claim_automation_notices()
                    .expect("notices")
                    .is_empty()
            );
            std::fs::remove_file(report).expect("remove report");

            unreadable.started_at =
                Some((chrono::Utc::now() - chrono::Duration::minutes(31)).to_rfc3339());
            save_one(&*db.lock().await, &unreadable).expect("late unreadable");
            tick(&db).await.expect("time limit");
            assert_eq!(current(db.clone()).await.status, RunStatus::Stopped);

            unreadable.status = RunStatus::Running;
            unreadable.started_at = Some(chrono::Utc::now().to_rfc3339());
            unreadable.finished_at = None;
            save_one(&*db.lock().await, &unreadable).expect("auth run");
            noyce_pty::save_session_record(&record).expect("host record");
            *health.lock().expect("health") = json!({"busy": false, "auth_failed": true});
            tick(&db).await.expect("sign-in failure");
            let failed = current(db.clone()).await;
            assert_eq!(failed.status, RunStatus::Failed);
            assert!(failed.finished_at.is_some());
        }
        server.abort();
    }

    #[tokio::test]
    async fn due_interval_queues_one_run_without_approval_and_pause_prevents_launch() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let created = crate::repo_triggers::remote_command(&db, &json!({"type":"automation_job_create", "name":"Checks", "repo":"missing-fixture", "prompt":"Run checks"})).await;
        let job_id = created["job"]["id"].as_str().expect("id");
        {
            let guard = db.lock().await;
            let raw = guard
                .conn_query_pref("automation_jobs")
                .expect("pref")
                .expect("jobs");
            let mut jobs: Value = serde_json::from_str(&raw).expect("json");
            jobs[0]["next_run_at"] =
                json!((chrono::Utc::now() - chrono::Duration::minutes(1)).to_rfc3339());
            guard
                .conn_execute_pref("automation_jobs", &jobs.to_string())
                .expect("due");
        }
        crate::repo_triggers::tick(&db).await.expect("stage");
        crate::repo_triggers::tick(&db).await.expect("repeat");
        let runs = load(&*db.lock().await).expect("runs");
        assert_eq!(runs.len(), 1);
        // The owner wrote the task: the due run is queued to start with no approval.
        assert_eq!(runs[0].status, RunStatus::Queued);
        crate::repo_triggers::remote_command(
            &db,
            &json!({"type":"automation_job_pause", "id":job_id, "paused":true}),
        )
        .await;
        let refused = command(
            &db,
            &json!({"type":"automation_run_action", "id":runs[0].id, "action":"start"}),
        )
        .await;
        assert_eq!(refused["type"], "error");
        tick(&db).await.expect("paused");
        assert_eq!(
            load(&*db.lock().await).expect("runs")[0].status,
            RunStatus::Stopped
        );
    }

    #[tokio::test]
    async fn continue_chat_refuses_signed_out_agent_before_resuming() {
        const CHILD: &str = "NOYCE_CONTINUE_SIGNED_OUT_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let bin = tempfile::tempdir().expect("bin");
            #[cfg(windows)]
            {
                std::fs::write(bin.path().join("codex.cmd"), "@echo off\r\n")
                    .expect("write fake codex shim");
                let pkg = bin
                    .path()
                    .join("node_modules")
                    .join("@openai")
                    .join("codex");
                std::fs::create_dir_all(&pkg).expect("pkg dir");
                std::fs::write(pkg.join("package.json"), r#"{"bin":{"codex":"cli.js"}}"#)
                    .expect("write package.json");
                std::fs::write(
                    pkg.join("cli.js"),
                    "console.error('Not logged in'); process.exit(1);\n",
                )
                .expect("write cli.js");
            }
            #[cfg(not(windows))]
            {
                use std::os::unix::fs::PermissionsExt as _;
                let script = bin.path().join("codex");
                std::fs::write(&script, "#!/bin/sh\necho 'Not logged in' >&2\nexit 1\n")
                    .expect("write fake codex");
                std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                    .expect("chmod");
            }
            let path_env = {
                let mut entries = vec![bin.path().to_path_buf()];
                if let Some(existing) = std::env::var_os("PATH") {
                    entries.extend(std::env::split_paths(&existing));
                }
                std::env::join_paths(entries).expect("join paths")
            };
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "automation_runs::tests::continue_chat_refuses_signed_out_agent_before_resuming",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("NOYCE_HOME", home.path())
                .env("PATH", path_env)
                .status()
                .expect("isolated process");
            assert!(result.success());
            return;
        }
        let work = tempfile::tempdir().expect("worktree");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let mut first_req = request();
        first_req.agent = "codex".into();
        first_req.repo = work.path().to_string_lossy().into_owned();
        let mut first = enqueue(&*db.lock().await, first_req, None).expect("enqueue first");
        first.status = RunStatus::Completed;
        first.native_id = Some("codex:orig-1".into());
        save_one(&*db.lock().await, &first).expect("save first");

        let wt_record = crate::worktree_session::WorktreeRecord {
            session_id: first.id.clone(),
            repo: work.path().to_string_lossy().into_owned(),
            path: work.path().to_string_lossy().into_owned(),
            cwd: work.path().to_string_lossy().into_owned(),
            branch: "automation/test".into(),
            base_branch: "main".into(),
            base_commit: "abc1234".into(),
            created_at: chrono::Utc::now().to_rfc3339(),
            owner_kind: Some("bot".into()),
            archived: false,
        };
        let records_dir = crate::worktree_session::managed_root().join("records");
        std::fs::create_dir_all(&records_dir).expect("records dir");
        std::fs::write(
            records_dir.join(format!("{}.json", first.id)),
            serde_json::to_vec(&wt_record).expect("wt json"),
        )
        .expect("write wt");

        let mut follow_req = request();
        follow_req.event_key = "follow-up".into();
        follow_req.agent = "codex".into();
        follow_req.repo = work.path().to_string_lossy().into_owned();
        follow_req.continues = Some(first.id.clone());
        let stale = work.path().join(MACHINE_REPORT);
        std::fs::create_dir_all(stale.parent().expect("folder")).expect("report folder");
        std::fs::write(&stale, "What the first request found").expect("old report");
        assert!(local_report(work.path()).is_some());
        let mut follow = enqueue(&*db.lock().await, follow_req, None).expect("enqueue follow");

        let err = continue_chat(&db, &mut follow)
            .await
            .expect_err("signed-out agent must be refused before resume");
        assert!(
            err.to_lowercase().contains("signed out") && err.contains("codex login"),
            "expected signed-out recovery error, got: {err}"
        );
        assert!(
            local_report(work.path()).is_none(),
            "an old report would end the follow-up at once"
        );
    }

    #[tokio::test]
    async fn a_run_on_a_machine_that_cannot_take_it_fails_and_says_why() {
        const CHILD: &str = "NOYCE_AUTOMATION_MACHINE_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::a_run_on_a_machine_that_cannot_take_it_fails_and_says_why", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        // Nothing listens on port 1, so the machine is unreachable (or ssh itself is missing).
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let machine =
            r#"[{"id":"vm","host":"127.0.0.1","port":1,"cwd":"/srv/app","name":"Lab VM"}]"#;
        db.lock()
            .await
            .conn_execute_pref("ssh_targets", machine)
            .expect("machine");
        let start = |db: Arc<Mutex<Database>>, agent: &'static str| async move {
            let created = crate::repo_triggers::remote_command(&db, &json!({"type":"automation_job_create",
                "name": format!("Nightly {agent}"), "prompt":"Run checks", "agent": agent, "machine_id": "vm"})).await;
            let id = created["job"]["id"].as_str().expect("job").to_owned();
            crate::repo_triggers::remote_command(
                &db,
                &json!({"type":"automation_job_run", "id": id}),
            )
            .await;
        };
        let last = |db: Arc<Mutex<Database>>| async move {
            load(&*db.lock().await).expect("runs").pop().expect("run")
        };
        for agent in [
            "claude-code",
            "codex",
            "antigravity",
            "opencode",
            "generic-cli:aider",
            "cli:nightly",
        ] {
            start(db.clone(), agent).await;
            tick(&db).await.expect("tick");
            let run = last(db.clone()).await;
            assert_eq!(run.status, RunStatus::Failed, "{agent}");
            let error = run.error.unwrap_or_default();
            assert!(
                !error.is_empty() && !error.contains("supported agent"),
                "{agent}: {error}"
            );
            // The owner hears it the way any failed automation is reported.
            let notices = db.lock().await.claim_automation_notices().expect("notices");
            assert!(
                notices
                    .iter()
                    .any(|it| it.message.contains("did not finish")),
                "{notices:?}"
            );
        }

        // A machine removed after the task was saved: the run fails and says so.
        start(db.clone(), "codex").await;
        db.lock()
            .await
            .conn_execute_pref("ssh_targets", "[]")
            .expect("removed");
        tick(&db).await.expect("tick");
        let run = last(db.clone()).await;
        assert_eq!(run.status, RunStatus::Failed);
        assert!(run.error.is_some_and(|e| e.contains("not found")));

        // A started run waits while the connection is down, and fails when its agent there ended
        // without writing its report.
        db.lock()
            .await
            .conn_execute_pref("ssh_targets", machine)
            .expect("machine back");
        start(db.clone(), "claude-code").await;
        let mut run = last(db.clone()).await;
        run.status = RunStatus::Running;
        run.launched = true;
        run.session_id = "ssh-1".into();
        run.started_at = Some(chrono::Utc::now().to_rfc3339());
        save_one(&*db.lock().await, &run).expect("running");
        let session = |state: &str| {
            json!([{"session_id":"ssh-1","target_id":"vm","agent":"claude-code",
            "folder":"/srv/app","tmux":"noyce-ssh-1","title":"t","started_at":"2026-12-18T00:00:00Z",
            "attached_at":"2026-12-18T00:00:00Z","state":state,"note":"The connection dropped."}]).to_string()
        };
        db.lock()
            .await
            .conn_execute_pref("ssh_sessions", &session("reconnecting"))
            .expect("session");
        tick(&db).await.expect("tick");
        assert_eq!(last(db.clone()).await.status, RunStatus::Running);
        db.lock()
            .await
            .conn_execute_pref("ssh_sessions", &session("ended"))
            .expect("session");
        tick(&db).await.expect("tick");
        let ended = last(db.clone()).await;
        assert_eq!(ended.status, RunStatus::Failed);
        assert!(
            ended
                .error
                .is_some_and(|e| e.contains("ended before it wrote its report"))
        );
    }

    #[test]
    fn enqueue_accepts_every_supported_agent_kind_and_rejects_unsafe_ids() {
        let db = Database::open_in_memory().expect("db");
        for (idx, agent) in [
            "claude-code",
            "codex",
            "antigravity",
            "opencode",
            "generic-cli:aider",
            "generic-cli:goose",
            "generic-cli:cline",
            "generic-cli:gemini",
            "generic-cli:plugin:review-kit:aider",
            "cli:nightly-script",
        ]
        .into_iter()
        .enumerate()
        {
            let mut req = request();
            req.source_id = format!("job-{idx}");
            req.event_key = format!("ev-{idx}");
            req.agent = agent.into();
            let run = enqueue(&db, req, None).expect("enqueue");
            assert_eq!(run.request.agent, agent);
            assert!(
                noyce_pty::unattended_args(agent, "commands").is_empty()
                    || matches!(agent, "claude-code" | "codex" | "antigravity")
            );
        }
        for bad in [
            "",
            "gemini",
            "generic-cli:../evil",
            "generic-cli:a;b",
            "cli:",
            "cli:a b",
        ] {
            let mut req = request();
            req.source_id = format!("bad-{bad}");
            req.agent = bad.into();
            assert!(enqueue(&db, req, None).is_err(), "{bad} must be rejected");
        }
    }

    #[test]
    fn unreadable_agent_finishes_from_report_or_exit_and_reports_auth_failure() {
        assert!(!reads_screen("opencode"));
        assert!(!reads_screen("generic-cli:aider"));
        assert!(!reads_screen("cli:deploy"));
        assert!(reads_screen("claude-code"));
        assert!(reads_screen("codex"));
        assert!(reads_screen("antigravity"));

        // Report file completion (redacted, empty placeholders ignored).
        let dir = tempfile::tempdir().expect("worktree");
        let report_path = dir.path().join(MACHINE_REPORT);
        std::fs::create_dir_all(report_path.parent().expect("parent")).expect("mkdir");
        std::fs::write(&report_path, "   \n").expect("empty");
        assert_eq!(local_report(dir.path()), None);
        std::fs::write(&report_path, "Updated tests and lint rules.\n").expect("report");
        assert_eq!(
            local_report(dir.path()).as_deref(),
            Some("Updated tests and lint rules.")
        );

        // Raw terminal output is not a completion summary.

        // Exit code 0 completes when no report file exists.
        let mut ok_req = request();
        ok_req.agent = "generic-cli:aider".into();
        ok_req.source_id = "exit-ok".into();
        let db = Database::open_in_memory().expect("db");
        let mut ok_run = enqueue(&db, ok_req, None).expect("enqueue");
        let ok_session = ok_run.session_id.clone();
        noyce_pty::write_exit_info(
            &ok_session,
            &noyce_pty::ExitInfo {
                reason: noyce_pty::ExitReason::Exited,
                exit_code: Some(0),
                at: chrono::Utc::now().to_rfc3339(),
                resumed: false,
                resume_error: None,
                at_start: false,
            },
        );
        finish_unreadable_exit(&mut ok_run);
        assert_eq!(ok_run.status, RunStatus::Completed);
        let _ = std::fs::remove_file(noyce_pty::sessions_dir().join(format!("{ok_session}.exit")));

        // Auth failure in last words fails with sign-in guidance.
        let mut auth_req = request();
        auth_req.agent = "opencode".into();
        auth_req.source_id = "exit-auth".into();
        let mut auth_run = enqueue(&db, auth_req, None).expect("enqueue");
        let auth_session = auth_run.session_id.clone();
        let last_words = noyce_pty::sessions_dir().join(format!("{auth_session}.lastwords"));
        std::fs::create_dir_all(last_words.parent().expect("dir")).expect("mkdir");
        std::fs::write(&last_words, "Error: 401 Unauthorized - invalid api key").expect("words");
        finish_unreadable_exit(&mut auth_run);
        assert_eq!(auth_run.status, RunStatus::Failed);
        assert!(
            auth_run
                .error
                .as_deref()
                .is_some_and(|e| e.to_lowercase().contains("signed out")),
            "{:?}",
            auth_run.error
        );
        let _ = std::fs::remove_file(&last_words);
    }

    #[tokio::test]
    async fn saved_profile_job_rejects_missing_repo_before_running_command() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        db.lock()
            .await
            .save_generic_cli_profiles(&[json!({
                "id":"check", "name":"Check", "command":"missing-fixture-command"
            })])
            .expect("profile");
        let mut req = request();
        req.agent = "cli:check".into();
        req.repo = tempfile::tempdir()
            .expect("temp")
            .path()
            .join("absent")
            .to_string_lossy()
            .into_owned();
        let mut run = enqueue(&*db.lock().await, req, None).expect("enqueue");
        crate::bot_inbound::start_command(&db, &mut run).await;
        assert_eq!(run.status, RunStatus::Failed);
        assert!(
            run.error
                .as_deref()
                .is_some_and(|e| e.contains("project folder")),
            "{:?}",
            run.error
        );
    }

    #[test]
    fn profile_command_fixture() {
        use std::io::Read;
        let Ok(mode) = std::env::var("AUTOMATION_FIXTURE") else {
            return;
        };
        let mut prompt = String::new();
        std::io::stdin().read_to_string(&mut prompt).expect("stdin");
        assert!(prompt.contains("Run project checks"));
        if mode == "auth" {
            eprintln!("Not logged in: invalid api key");
            std::process::exit(1);
        }
        std::fs::write("changed.txt", "CLI ran in its worktree").expect("change");
        if mode == "report" {
            // In a person's own folder the agent makes the folders itself.
            std::fs::create_dir_all(".noyce/automation").expect("report folder");
            std::fs::write(MACHINE_REPORT, "Finished profile checks.").expect("report");
        }
        println!("Profile checks finished");
    }

    #[tokio::test]
    async fn saved_profiles_run_in_worktrees_and_finish_from_report_exit_or_auth_failure() {
        const CHILD: &str = "NOYCE_AUTOMATION_PROFILE_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::saved_profiles_run_in_worktrees_and_finish_from_report_exit_or_auth_failure", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            let output = std::process::Command::new("git")
                .args(args)
                .current_dir(repo.path())
                .output()
                .expect("git");
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"]);
        git(&[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "init",
        ]);
        let bin = tempfile::tempdir().expect("bin");
        let fixture = bin
            .path()
            .join(format!("profile-fixture{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::env::current_exe().expect("exe"), &fixture)
            .expect("copy test-owned executable");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        for mode in ["report", "exit", "auth"] {
            db.lock().await.save_generic_cli_profiles(&[json!({"id":"check", "name":"Check", "command":fixture,
                "args":["--exact", "automation_runs::tests::profile_command_fixture", "--nocapture"],
                "env":{"AUTOMATION_FIXTURE":mode}})]).expect("profile");
            let mut req = request();
            req.agent = "cli:check".into();
            req.source_id = mode.into();
            req.repo = repo.path().to_string_lossy().into_owned();
            let mut run = enqueue(&*db.lock().await, req, None).expect("enqueue");
            crate::bot_inbound::start_command(&db, &mut run).await;
            assert_eq!(run.status, RunStatus::Running, "{:?}", run.error);
            assert!(run.launched);
            save_one(&*db.lock().await, &run).expect("save");
            let folder = run_folder(&run).expect("worktree");
            assert_ne!(folder, repo.path());
            // A fresh copy of the test program is slow to start while many other tests run.
            tokio::time::timeout(std::time::Duration::from_secs(120), async {
                loop {
                    tick(&db).await.expect("tick");
                    run = load(&*db.lock().await)
                        .expect("runs")
                        .into_iter()
                        .find(|r| r.id == run.id)
                        .expect("run");
                    if !run.status.active() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                }
            })
            .await
            .expect("completed in time");
            if mode == "auth" {
                assert_eq!(run.status, RunStatus::Failed);
                assert!(
                    run.error.as_deref().is_some_and(|e| e.contains("Sign in")),
                    "{:?}",
                    run.error
                );
            } else {
                assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
                assert!(folder.join("changed.txt").is_file());
                assert!(run.output.as_deref().is_some_and(|text| text.contains(
                    if mode == "report" {
                        "Finished profile checks."
                    } else {
                        "Profile checks finished"
                    }
                )));
            }
            assert!(run.finished_at.is_some());
            assert!(!repo.path().join("changed.txt").exists());
        }
    }

    /// A folder with no Git project has no copy to work in: the run works in the folder itself.
    #[tokio::test]
    async fn a_task_in_a_plain_folder_works_in_that_folder_and_leaves_nothing_of_noyces_there() {
        const CHILD: &str = "NOYCE_AUTOMATION_PLAIN_FOLDER_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation_runs::tests::a_task_in_a_plain_folder_works_in_that_folder_and_leaves_nothing_of_noyces_there", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(result.success());
            return;
        }
        let folder = tempfile::tempdir().expect("folder");
        let bin = tempfile::tempdir().expect("bin");
        let fixture = bin
            .path()
            .join(format!("profile-fixture{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(std::env::current_exe().expect("exe"), &fixture)
            .expect("copy test-owned executable");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        for mode in ["exit", "report"] {
            db.lock()
                .await
                .save_generic_cli_profiles(&[json!({"id":"check", "name":"Check", "command":fixture,
                "args":["--exact", "automation_runs::tests::profile_command_fixture", "--nocapture"],
                "env":{"AUTOMATION_FIXTURE":mode}})])
                .expect("profile");
            let mut req = request();
            req.agent = "cli:check".into();
            req.source_id = mode.into();
            req.repo = folder.path().to_string_lossy().into_owned();
            let mut run = enqueue(&*db.lock().await, req, None).expect("enqueue");
            crate::bot_inbound::start_command(&db, &mut run).await;
            assert_eq!(run.status, RunStatus::Running, "{:?}", run.error);
            save_one(&*db.lock().await, &run).expect("save");
            // A fresh copy of the test program is slow to start while many other tests run.
            tokio::time::timeout(std::time::Duration::from_secs(120), async {
                while run.status.active() {
                    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                    tick(&db).await.expect("tick");
                    run = load(&*db.lock().await)
                        .expect("runs")
                        .into_iter()
                        .find(|it| it.id == run.id)
                        .expect("run");
                }
            })
            .await
            .expect("completed in time");
            assert_eq!(run.status, RunStatus::Completed, "{:?}", run.error);
            if mode == "report" {
                let output = run.output.as_deref();
                assert!(output.is_some_and(|it| it.contains("Finished profile checks.")));
            }
            assert!(folder.path().join("changed.txt").is_file());
            assert!(!folder.path().join(".noyce").exists(), "{mode}");
            assert!(crate::worktree_api::index().is_empty());
            // The app reads this: there is nothing to merge or discard.
            assert_eq!(json!(run)["in_folder"], true);
        }
        // What a person keeps in a folder of that name stays.
        let own = folder.path().join(".noyce/worktree.toml");
        std::fs::create_dir_all(folder.path().join(".noyce/automation")).expect("folders");
        std::fs::write(&own, "mine").expect("own file");
        std::fs::write(folder.path().join(MACHINE_REPORT), "Done.").expect("report");
        remove_report(folder.path());
        assert!(own.is_file());
        assert!(!folder.path().join(".noyce/automation").exists());
    }

    #[tokio::test]
    async fn agents_without_cli_sign_in_check_are_not_refused_up_front() {
        let dir = tempfile::tempdir().expect("dir");
        for agent in [
            "opencode",
            "generic-cli:aider",
            "generic-cli:gemini",
            "cli:deploy",
        ] {
            assert_eq!(
                crate::agent_ready::check_unattended_with_profile(
                    agent,
                    dir.path(),
                    noyce_core::profiles::DEFAULT_PROFILE_ID,
                    &[],
                )
                .await,
                Ok(()),
                "{agent}"
            );
        }
    }
}
