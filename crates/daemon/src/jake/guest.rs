//! A step for Jake on another computer: what this one does when the one he is on asks for it. The
//! run is filed under the step's id, so asking twice starts nothing twice.

use super::engine::{CLAUDE, Computer, budget, is_there, new_worktree, stand};
use super::limits;
use super::work::{self, Pack};
use crate::automation::store;
use crate::automation_runs::{self as runs, AutomationRun, RunRequest, RunStatus};
use crate::ssh::SshTarget;
use crate::ssh_host::{HostRunner, in_scope};
use crate::worktree_session::{self as worktrees, WorktreeRecord};
use crate::wsl_launch::Refusal;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::{LoadSnapshot, PickPolicy, WaitReason, may_start_step};
use noyce_core::quota::workspace_origin;
use noyce_core::redact::strip_bypass_flags;
use noyce_pty::mcp_servers::main_checkout;
use noyce_store::{Database, StepUse};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Until then the rows of a new step may still be on their way.
const ARRIVES: chrono::Duration = chrono::Duration::minutes(10);

/// How long an SSH machine that could not remove a folder is left alone.
const LEFT_ALONE: Duration = Duration::from_secs(600);
static LEFT: StdMutex<Option<Instant>> = StdMutex::new(None);

/// Who could do a step, and where.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Who {
    pub(super) project: String,
    pub(super) project_name: String,
    pub(super) agents: Vec<String>,
    pub(super) model: Option<String>,
    /// Somebody else is better, when there is one: whoever made what this one checks.
    pub(super) prefer_not: Option<String>,
}

/// A step, as it is sent. There is no field for what its agent may do: this computer says that.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Order {
    pub(super) id: String,
    pub(super) task: String,
    pub(super) name: String,
    pub(super) project: String,
    pub(super) project_name: String,
    pub(super) agent: String,
    pub(super) model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) prompt: String,
    /// Whether it may edit, or only reads.
    pub(super) changes: bool,
    pub(super) branch: String,
    /// The step whose chat goes on.
    pub(super) continues: Option<String>,
    pub(super) pack: Option<Pack>,
}

/// What the computer Jake is on asks of the one a step runs on.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Ask {
    Check(Who),
    Start(Box<Order>),
    Look {
        id: String,
    },
    Take {
        id: String,
    },
    Stop {
        id: String,
    },
    /// What the app's chat screen asks about its chat.
    Chat {
        id: String,
        request: Value,
    },
}

/// How a step stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "how", rename_all = "snake_case")]
pub(super) enum Stand {
    Going,
    Done {
        report: Option<String>,
    },
    /// Another agent may try.
    Failed {
        why: String,
    },
    /// The person decides.
    Stuck {
        why: String,
    },
}

/// The answer.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub(super) enum Said {
    Ready {
        agent: String,
        model: Option<String>,
    },
    Wait {
        reason: WaitReason,
    },
    /// Something is missing, in words for the person.
    No {
        why: String,
    },
    /// It has no such step.
    Unknown,
    Stands {
        run: String,
        #[serde(flatten)]
        stand: Stand,
        used: StepUse,
    },
    Work {
        pack: Box<Pack>,
    },
    Chat {
        reply: Value,
    },
}

/// Whether an agent is installed and signed in for a folder.
type Able = Arc<dyn Fn(String, PathBuf) -> BoxFuture<'static, Result<(), String>> + Send + Sync>;

/// The computer a step is asked of.
#[derive(Clone)]
pub(super) struct Host {
    /// As the person knows it.
    pub(super) name: String,
    pub(super) look: Arc<dyn Fn() -> Computer + Send + Sync>,
    pub(super) ready: Able,
}

/// The run of a step that came from another computer.
fn is_guest(run: &AutomationRun) -> bool {
    run.request.source == runs::GUEST
}

/// Steps whose folder is being made. After a restart nobody makes it any more.
static PREPARING: LazyLock<StdMutex<HashSet<String>>> = LazyLock::new(StdMutex::default);

fn preparing() -> MutexGuard<'static, HashSet<String>> {
    PREPARING.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Host {
    pub(super) fn live(look: impl Fn() -> Computer + Send + Sync + 'static) -> Self {
        Self {
            name: crate::bot_lease::machine_name(),
            look: Arc::new(look),
            ready: Arc::new(|agent, repo| Box::pin(async move { ready(&agent, &repo).await })),
        }
    }
}

/// Whether `agent` is installed and signed in where `repo` is.
async fn ready(agent: &str, repo: &Path) -> Result<(), String> {
    match crate::wsl_launch::preflight(agent, repo, true).await {
        Ok(_) => {}
        Err(Refusal::Missing(why) | Refusal::Worktree(why)) => return Err(why),
        Err(Refusal::BadFolder) => {
            return Err(format!("The folder {} is not there.", repo.display()));
        }
    }
    let default = noyce_core::profiles::DEFAULT_PROFILE_ID;
    crate::agent_ready::check_unattended_with_profile(agent, repo, default, &[]).await
}

/// Answers a request as it came over the link.
pub(super) async fn asked(db: &Arc<Mutex<Database>>, host: &Host, request: &Value) -> Said {
    let me = crate::bot_lease::machine_name();
    if request["version"] != env!("CARGO_PKG_VERSION") {
        let why = format!("{me} has another version of Noyce. Update both.");
        return Said::No { why };
    }
    match serde_json::from_value(request["step"].clone()) {
        Ok(ask) => answer(db, host, None, ask)
            .await
            .unwrap_or_else(|why| Said::No { why }),
        Err(_) => Said::No {
            why: format!("{me} does not take that step."),
        },
    }
}

/// Answers for this computer, or for the SSH machine `on`: then Git runs there already.
pub(super) async fn answer(
    db: &Arc<Mutex<Database>>,
    host: &Host,
    on: Option<&SshTarget>,
    ask: Ask,
) -> Result<Said, String> {
    match ask {
        Ask::Check(who) => {
            let repo = repo(db, &who.project, &who.project_name).await?;
            check(db, host, None, &who, &repo).await
        }
        Ask::Start(order) => start(db, on, *order).await,
        Ask::Look { id } => match find(db, &id).await? {
            Some(run) => look(db, run).await,
            None => Ok(Said::Unknown),
        },
        Ask::Take { id } => {
            let run = find(db, &id).await?.ok_or("That step is not here.")?;
            let tree = tree_of(&run).await;
            let tree = tree.ok_or("The folder with the work of that step is gone.")?;
            let pack = work::pack_tree(&run.request.event_key, tree, "", |_| false).await?;
            let pack = Box::new(pack.ok_or("There is no work to take.")?);
            Ok(Said::Work { pack })
        }
        Ask::Chat { id, request } => {
            let run = find(db, &id).await?.ok_or("That step is not here.")?;
            super::chats::shared(db, &run.session_id).await?;
            let reply = super::chats::over(db, &run.session_id, request).await?;
            Ok(Said::Chat { reply })
        }
        Ask::Stop { id } => match find(db, &id).await? {
            Some(run) => {
                stop(db, &run).await;
                Ok(Said::Unknown)
            }
            None => Ok(Said::Unknown),
        },
    }
}

pub(super) async fn find(
    db: &Arc<Mutex<Database>>,
    id: &str,
) -> Result<Option<AutomationRun>, String> {
    let all = runs::load(&*db.lock().await)?;
    let is = |it: &AutomationRun| is_guest(it) && it.request.source_id == id;
    Ok(all.into_iter().find(is))
}

/// The folder a run works in. One on an SSH machine is looked for there.
async fn tree_of(run: &AutomationRun) -> Option<WorktreeRecord> {
    if let Some(tree) = &run.request.machine_tree {
        let there = crate::ssh_host::is_dir(Path::new(&tree.path)).await;
        return there.then(|| tree.clone());
    }
    let of = run.request.worktree_of.as_ref().unwrap_or(&run.session_id);
    worktrees::load_record(&worktrees::managed_root(), of).filter(is_there)
}

/// The project on this computer.
async fn repo(db: &Arc<Mutex<Database>>, id: &str, name: &str) -> Result<PathBuf, String> {
    let id = id.to_owned();
    let found = store(db, move |db| {
        let mut all = crate::folders::projects(db)?.into_iter();
        Ok(all.find(|it| it.id == id))
    });
    let folder = found.await?.map(|it| PathBuf::from(it.repo_root));
    let folder = folder.map(|it| main_checkout(&it).unwrap_or(it));
    folder.filter(|it| it.is_dir()).ok_or_else(|| {
        format!(
            "{} has no folder of {name}. Clone it there and open a chat in it once, or name another computer.",
            crate::bot_lease::machine_name()
        )
    })
}

/// A reason from the computer `name`, for somebody at another one.
pub(super) fn told_of(name: &str, why: &str) -> String {
    if why.contains("this computer") {
        why.replace("this computer", name)
    } else {
        format!("On {name}: {why}")
    }
}

/// Who of `who` can do it now on this computer, or on the SSH machine `on`.
pub(super) async fn check(
    db: &Arc<Mutex<Database>>,
    host: &Host,
    on: Option<&str>,
    who: &Who,
    repo: &Path,
) -> Result<Said, String> {
    let machine = on.map(str::to_owned);
    let (settings, quotas, running) = store(db, move |db| {
        let all = runs::load(db).unwrap_or_default();
        // Every machine has its own room.
        let there = |it: &&AutomationRun| it.request.machine_id == machine;
        let guests = all.iter().filter(|it| is_guest(it) && it.status.active());
        let running = guests.filter(there);
        Ok((
            db.jake_settings()?,
            db.get_latest_quota_snapshots()?,
            u8::try_from(running.count()).unwrap_or(u8::MAX),
        ))
    })
    .await?;
    let (mut able, mut missing) = (Vec::new(), None);
    for agent in &who.agents {
        match (host.ready)(agent.clone(), repo.to_owned()).await {
            Ok(()) => able.push(agent.as_str()),
            Err(why) => missing = missing.or(Some(why)),
        }
    }
    if able.is_empty() {
        let why = missing.unwrap_or_else(|| "No agent for that step was named.".to_owned());
        return Err(told_of(&host.name, &why));
    }
    let look = Arc::clone(&host.look);
    let load = tokio::task::spawn_blocking(move || look().load);
    let load = LoadSnapshot {
        running_steps: running,
        ..load.await.map_err(|error| error.to_string())?
    };
    // Somebody asked for it, so the person at this computer is the one who waits for it.
    if let Err(reason) = may_start_step(&load, &settings, true) {
        return Ok(Said::Wait { reason });
    }
    let quotas = limits::of(quotas, &workspace_origin(&repo.to_string_lossy()));
    let policy = PickPolicy {
        order: settings.agent_order,
        min_left_pct: settings.min_left_pct,
        claude_chosen: able.contains(&CLAUDE),
        prefer_not: who.prefer_not.clone(),
    };
    let model = who.model.as_deref();
    let now = Utc::now();
    // Only one is asked for when the person named it.
    let choice = if who.agents.len() == 1 {
        limits::choose_to_the_end(db, &able, model, &quotas, &policy, now).await
    } else {
        limits::choose(db, &able, model, &quotas, &policy, now).await
    };
    Ok(match choice {
        Ok(it) => Said::Ready {
            agent: it.agent,
            model: it.model,
        },
        Err(resumes_at) => Said::Wait {
            reason: WaitReason::Quota { resumes_at },
        },
    })
}

/// Files the step and makes its folder. One that is here already is only looked at.
async fn start(
    db: &Arc<Mutex<Database>>,
    on: Option<&SshTarget>,
    order: Order,
) -> Result<Said, String> {
    let repo = match on {
        Some(target) => super::spot::folder_on(db, &order.project, target)
            .await?
            .into(),
        None => repo(db, &order.project, &order.project_name).await?,
    };
    let earlier = match &order.continues {
        Some(id) => find(db, id).await?.map(|it| it.id),
        None => None,
    };
    let run = {
        let db = db.lock().await;
        runs::enqueue(
            &db,
            RunRequest {
                source: runs::GUEST.into(),
                source_id: order.id.clone(),
                event_key: order.task.clone(),
                name: order.name,
                repo: repo.to_string_lossy().into_owned(),
                agent: order.agent,
                model: order.model,
                effort: order.effort,
                prompt: strip_bypass_flags(&order.prompt),
                branch: Some(order.branch),
                // What a step of Jake's may do on this computer, whoever sent it.
                access: Some(if order.changes { "commands" } else { "read" }.into()),
                continues: earlier,
                machine_id: on.map(|it| it.id.clone()),
                ..RunRequest::default()
            },
            None,
        )?
    };
    if run.status == RunStatus::AwaitingApproval && preparing().insert(run.id.clone()) {
        let (db, run, pack) = (Arc::clone(db), run.clone(), order.pack);
        let there = on.map(HostRunner::on);
        tokio::spawn(async move {
            let id = run.id.clone();
            let ready = prepare(&db, run, pack, &repo);
            let ready = match there {
                Some(there) => in_scope(there, ready).await,
                None => ready.await,
            };
            if let Err(error) = ready {
                tracing::warn!("a step for Jake could not be prepared: {error}");
            }
            preparing().remove(&id);
        });
    }
    look(db, run).await
}

/// Puts the work in a folder of its own, then lets the agent begin.
async fn prepare(
    db: &Arc<Mutex<Database>>,
    mut run: AutomationRun,
    pack: Option<Pack>,
    repo: &Path,
) -> Result<(), String> {
    // An earlier step of the task left a folder here, and what it made has been taken.
    let all = runs::load(&*db.lock().await)?;
    let same = |it: &&AutomationRun| {
        is_guest(it)
            && it.request.event_key == run.request.event_key
            && it.status == RunStatus::Completed
            && it.request.machine_id == run.request.machine_id
            && Path::new(&it.request.repo) == repo
    };
    let mut mine = None;
    for it in all.iter().rev().filter(same) {
        mine = tree_of(it).await;
        if mine.is_some() {
            break;
        }
    }
    let tree = match pack {
        Some(pack) => work::unpack(&pack.filed_under(&run.session_id), repo, mine).await,
        None => match mine {
            Some(mine) => Ok(mine),
            None => {
                let branch = run.request.branch.as_deref().unwrap_or("jake/step");
                new_worktree(repo, &run.session_id, branch).await
            }
        },
    };
    if tree.is_err() && crate::ssh_host::scoped_gone().await {
        // The machine is away: the step is sent again once it is back.
        return Ok(());
    }
    let db = db.lock().await;
    match tree {
        Ok(tree) if run.request.machine_id.is_some() => run.request.machine_tree = Some(tree),
        Ok(tree) => run.request.worktree_of = Some(tree.session_id),
        // The person decides: another agent would not get further.
        Err(why) => {
            run.status = RunStatus::Stopped;
            run.error = Some(why);
        }
    }
    let now = runs::load(&db)?.into_iter().find(|it| it.id == run.id);
    if now.is_none_or(|it| it.status != RunStatus::AwaitingApproval) {
        // Taken back meanwhile.
        return Ok(());
    }
    runs::save_one(&db, &run)?;
    runs::start_without_approval(&db, &run.id).map(|_| ())
}

/// How a step stands. One that cannot go on is stopped here.
async fn look(db: &Arc<Mutex<Database>>, run: AutomationRun) -> Result<Said, String> {
    if run.status == RunStatus::AwaitingApproval && !preparing().contains(&run.id) {
        // Noyce was started again before the folder was there: it can be sent again.
        return Ok(Said::Unknown);
    }
    let since = at(&run.created_at).unwrap_or_default();
    let (chat, task, agent) = (
        run.session_id.clone(),
        run.request.event_key.clone(),
        run.request.agent.clone(),
    );
    // On an SSH machine the chat gets its name when it starts.
    store(db, move |db| {
        db.jake_add_session(&chat, Some(&task), "step", &agent)
    })
    .await?;
    let settings = store(db, Database::jake_settings).await?;
    let budget = budget(db, &run.request.event_key, since, &settings).await?;
    let stand = stand(db, &run, since, true, budget, &settings).await?;
    if matches!(stand, Stand::Failed { .. } | Stand::Stuck { .. }) && run.status.active() {
        stop(db, &run).await;
    }
    let task = run.request.event_key.clone();
    let used = store(db, move |db| db.jake_usage(Some(&task), since)).await?;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Money of one step.
    let micros = used.cost_usd.map(|it| (it * 1_000_000.0) as u64);
    Ok(Said::Stands {
        run: run.session_id,
        stand,
        used: StepUse {
            input: used.input_tokens,
            output: used.output_tokens,
            micros,
        },
    })
}

async fn stop(db: &Arc<Mutex<Database>>, run: &AutomationRun) {
    if !run.status.active() {
        return;
    }
    let request = json!({"type": "automation_run_action", "id": run.id, "action": "stop"});
    let reply = runs::command(db, &request).await;
    if reply["type"] == "error" {
        tracing::warn!("could not stop a step for Jake: {}", reply["message"]);
    }
}

/// Whether a step for another computer runs here, so this one must not sleep.
pub(super) fn working(db: &Database) -> bool {
    let all = runs::load(db).unwrap_or_default();
    all.iter().any(|it| is_guest(it) && it.status.active())
}

/// Ends what is no longer wanted here, by what the computer Jake is on last sent of his tasks.
pub(super) async fn tidy(db: &Arc<Mutex<Database>>) {
    let known = store(db, |db| {
        let mut all = Vec::new();
        for run in runs::load(db).unwrap_or_default() {
            if is_guest(&run) {
                let task = &run.request.event_key;
                let step = db.jake_steps(task)?.into_iter();
                let step = step.into_iter().find(|it| it.id == run.request.source_id);
                all.push((db.jake_task(task)?, step, run));
            }
        }
        Ok(all)
    });
    for (task, step, run) in known.await.unwrap_or_default() {
        // His tasks arrive a moment after the step.
        let new = at(&run.created_at).is_some_and(|it| Utc::now() - it < ARRIVES);
        let over = task.map_or(!new, |it| !it.status.is_active());
        if run.status.active() {
            if over || step.is_some_and(|it| it.finished_at.is_some()) {
                stop(db, &run).await;
            }
            continue;
        }
        // What was not finished stays for the person to look at.
        if !over || run.status != RunStatus::Completed {
            continue;
        }
        if run.request.machine_id.is_some() {
            put_away_there(db, run).await;
        } else if let Some(tree) = tree_of(&run).await {
            match worktrees::put_away(&worktrees::managed_root(), &tree).await {
                // Looked at again on the next round.
                Ok(()) | Err(worktrees::WorktreeError::InUse) => {}
                Err(error) => tracing::warn!("the folder of a step could not be removed: {error}"),
            }
        }
    }
}

/// Removes the folder of a step on its SSH machine. One that is away is asked again later.
async fn put_away_there(db: &Arc<Mutex<Database>>, mut run: AutomationRun) {
    let Some(tree) = run.request.machine_tree.take() else {
        return;
    };
    let id = run.request.machine_id.clone().unwrap_or_default();
    if let Some(target) = super::shell::target(db, &id).await {
        let left = *LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        if left.is_some_and(|it| it.elapsed() < LEFT_ALONE) {
            return;
        }
        let gone = crate::ssh_host::scoped_remove_worktree(&tree, false);
        if let Some(Err(error)) = in_scope(HostRunner::on(&target), gone).await {
            tracing::warn!("the folder of a step could not be removed: {error}");
            *LEFT.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
            return;
        }
    }
    if let Err(error) = runs::save_one(&*db.lock().await, &run) {
        tracing::warn!("a step for Jake could not be saved: {error}");
    }
}

fn at(when: &str) -> Option<DateTime<Utc>> {
    let when = DateTime::parse_from_rfc3339(when).ok()?;
    Some(when.to_utc())
}
