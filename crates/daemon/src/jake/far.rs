//! Steps on another computer, seen from the one Jake is on: it sends them, asks how they stand
//! and takes back what they made. What a computer said last is in the step's row, so a restart
//! goes on from there.

use super::engine::{Engine, LOST, budget, tell, worktree};
use super::guest::{Ask, Order, Said, Stand, told_of};
use super::work::{self, Pack};
use crate::automation::store;
use crate::automation_runs::RunRequest;
use crate::worktree_session::{self as worktrees, WorktreeRecord};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::{
    BriefKind, BudgetVerdict, JakeMachine, JakeSettings, StepState, TaskStatus,
};
use noyce_store::{Database, JakeStepRow, JakeTask};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use tokio::sync::Mutex;

/// How long a computer may be away before the person hears of it.
const AWAY: chrono::Duration = chrono::Duration::minutes(10);

/// Asks a computer something about a step. An error means that it did not answer.
pub(super) type Reach =
    Arc<dyn Fn(JakeMachine, Ask) -> BoxFuture<'static, Result<Said, String>> + Send + Sync>;

/// Steps whose computer does not answer: since when, and whether the person knows.
type Lost = HashMap<String, (DateTime<Utc>, bool)>;

/// What is going on with other computers.
#[derive(Clone)]
pub(super) struct Far {
    pub(super) reach: Reach,
    /// Tasks something is asked for now.
    busy: Arc<StdMutex<HashSet<String>>>,
    lost: Arc<StdMutex<Lost>>,
}

fn open<T>(lock: &StdMutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A task that is looked after, for as long as this lives.
struct Busy(Arc<StdMutex<HashSet<String>>>, String);

impl Drop for Busy {
    fn drop(&mut self) {
        open(&self.0).remove(&self.1);
    }
}

impl Far {
    pub(super) fn new(reach: Reach) -> Self {
        Self {
            reach,
            busy: Arc::default(),
            lost: Arc::default(),
        }
    }

    /// Does `what` for a task while everything else goes on: another computer can take minutes to
    /// answer. Not while something is going on for that task already.
    pub(super) fn apart(
        &self,
        task: &str,
        what: impl Future<Output = Result<(), String>> + Send + 'static,
    ) {
        if !open(&self.busy).insert(task.to_owned()) {
            return;
        }
        let busy = Busy(Arc::clone(&self.busy), task.to_owned());
        tokio::spawn(async move {
            if let Err(error) = what.await {
                tracing::warn!("Jake could not go on with a step on another computer: {error}");
            }
            drop(busy);
        });
    }

    pub(super) fn is_busy(&self, task: &str) -> bool {
        open(&self.busy).contains(task)
    }
}

/// The computer with this id, by the name the person knows.
async fn machine(db: &Arc<Mutex<Database>>, id: &str, settings: &JakeSettings) -> JakeMachine {
    if let Some(known) = settings.machines.iter().find(|it| it.id == id) {
        return known.clone();
    }
    let target = super::shell::target(db, id).await;
    JakeMachine {
        id: id.to_owned(),
        name: target.map_or("That computer".to_owned(), |it| {
            crate::ssh::machine_name(&it)
        }),
    }
}

impl Engine {
    #[cfg(test)]
    pub(super) fn reaching(mut self, reach: Reach) -> Self {
        self.far = Far::new(reach);
        self
    }

    #[cfg(test)]
    pub(super) fn reach(&self) -> Reach {
        Arc::clone(&self.far.reach)
    }

    /// Waits until nothing is asked of another computer.
    #[cfg(test)]
    #[allow(clippy::panic)]
    pub(super) async fn settled(&self) {
        for _ in 0..4_000 {
            if open(&self.far.busy).is_empty() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        panic!("another computer is still being asked");
    }

    #[cfg(test)]
    pub(super) fn lost_since(&self, step: &str, at: DateTime<Utc>) {
        open(&self.far.lost).insert(step.to_owned(), (at, false));
    }

    /// Asks the computer of an open step how it stands, and goes on from the answer.
    pub(super) async fn follow(
        &self,
        task: &JakeTask,
        mut step: JakeStepRow,
        settings: &JakeSettings,
    ) -> Result<(), String> {
        let id = step.machine_id.clone().unwrap_or_default();
        let machine = machine(&self.db, &id, settings).await;
        let look = Ask::Look {
            id: step.id.clone(),
        };
        let (run, stand, used) = match (self.far.reach)(machine.clone(), look).await {
            Err(_) => return self.away(task, &step, &machine).await,
            Ok(Said::Stands { run, stand, used }) => (run, stand, used),
            Ok(Said::No { why }) => return self.stuck(task, &step, &why).await,
            // It never arrived, or that Noyce lost it: it is sent anew.
            Ok(_) => {
                self.end(&step, LOST).await?;
                return self.again(task).await;
            }
        };
        open(&self.far.lost).remove(&step.id);
        step.run_id = Some(run.clone());
        step.chat = Some(run);
        step.used = Some(used);
        step.state = StepState::Running;
        let report = match stand {
            Stand::Going => {
                self.keep(&step).await?;
                let from = task.started_at.unwrap_or(task.created_at);
                if budget(&self.db, &task.id, from, settings).await? == BudgetVerdict::Ok {
                    return Ok(());
                }
                let stop = Ask::Stop {
                    id: step.id.clone(),
                };
                let _ = (self.far.reach)(machine, stop).await;
                return self.stuck(task, &step, super::engine::CAP).await;
            }
            Stand::Failed { why } => {
                self.keep(&step).await?;
                self.end(&step, &told_of(&machine.name, &why)).await?;
                return self.again(task).await;
            }
            Stand::Stuck { why } => {
                self.keep(&step).await?;
                let why = told_of(&machine.name, &why);
                return self.stuck(task, &step, &why).await;
            }
            Stand::Done { report } => report,
        };
        if !step.kind.only_reads() {
            step.state = StepState::Back;
            self.keep(&step).await?;
            let take = Ask::Take {
                id: step.id.clone(),
            };
            let pack = match (self.far.reach)(machine.clone(), take).await {
                Err(_) => return self.away(task, &step, &machine).await,
                Ok(Said::Work { pack }) => *pack,
                Ok(Said::No { why }) => return self.stuck(task, &step, &why).await,
                Ok(_) => return Err("the work of a step was not given".to_owned()),
            };
            match self.bring(task, &step, pack).await {
                Ok(tree) => step.tree = Some(tree.session_id),
                Err(why) => {
                    let why = format!(
                        "I could not bring the work back from {}: {why}",
                        machine.name
                    );
                    return self.stuck(task, &step, &why).await;
                }
            }
        }
        // Somebody else may have it by now.
        if self.keep(&step).await? {
            self.finish(task, &step, report).await?;
        }
        Ok(())
    }

    async fn again(&self, task: &JakeTask) -> Result<(), String> {
        self.set(task, TaskStatus::Queued, None).await.map(|_| ())
    }

    async fn stuck(&self, task: &JakeTask, step: &JakeStepRow, why: &str) -> Result<(), String> {
        self.end(step, why).await?;
        self.ask(task, why).await
    }

    /// Puts what a step made into this computer's folder of the task.
    async fn bring(
        &self,
        task: &JakeTask,
        step: &JakeStepRow,
        pack: Pack,
    ) -> Result<WorktreeRecord, String> {
        let (id, project) = (task.id.clone(), task.project_id.clone());
        let (steps, repo) = store(&self.db, move |db| {
            let mut all = crate::folders::projects(db)?.into_iter();
            Ok((db.jake_steps(&id)?, all.find(|it| it.id == project)))
        })
        .await?;
        let run = step.run_id.clone().unwrap_or_default();
        // Jake can have moved to the computer the step ran on.
        let same = || worktrees::load_record(&worktrees::managed_root(), &run);
        let mine = worktree(&steps).or_else(|| same().filter(super::engine::is_there));
        let repo = match &mine {
            Some(mine) => PathBuf::from(&mine.repo),
            None => PathBuf::from(repo.ok_or("the project is not on this computer")?.repo_root),
        };
        let repo = noyce_pty::mcp_servers::main_checkout(&repo).unwrap_or(repo);
        work::unpack(&pack.filed_under(&run), &repo, mine).await
    }

    /// Notes that a computer does not answer. The step goes on there, so it is asked again.
    async fn away(
        &self,
        task: &JakeTask,
        step: &JakeStepRow,
        machine: &JakeMachine,
    ) -> Result<(), String> {
        let now = Utc::now();
        {
            let mut lost = open(&self.far.lost);
            let (since, told) = lost.entry(step.id.clone()).or_insert((now, false));
            if *told || now - *since < AWAY {
                return Ok(());
            }
            *told = true;
        }
        let who = step
            .agent
            .as_deref()
            .map_or("The agent", noyce_core::effort::agent_name);
        let name = &machine.name;
        let why = format!(
            "{name} has not answered for ten minutes. {who} goes on there if it is on, and I keep asking. Wait, or tell me which computer does it instead."
        );
        tell(&self.db, task, BriefKind::ApprovalWaiting, &why).await
    }

    /// Sends a step that is saved as being sent. If the answer is lost, the next look asks for it.
    pub(super) async fn send(
        &self,
        task: &JakeTask,
        machine: &JakeMachine,
        request: RunRequest,
        continues: Option<String>,
        pack: Option<Pack>,
        project_name: String,
    ) -> Result<(), String> {
        let id = request.event_key;
        let order = Order {
            id: id.clone(),
            task: task.id.clone(),
            name: request.name,
            project: task.project_id.clone(),
            project_name,
            agent: request.agent,
            model: request.model,
            effort: request.effort,
            prompt: request.prompt,
            changes: request.access.as_deref() != Some("read"),
            branch: request.branch.unwrap_or_default(),
            continues,
            pack,
        };
        let said = (self.far.reach)(machine.clone(), Ask::Start(Box::new(order))).await;
        let of = task.id.clone();
        let steps = store(&self.db, move |db| db.jake_steps(&of)).await?;
        let Some(mut step) = steps.into_iter().find(|it| it.id == id) else {
            return Ok(());
        };
        match said {
            Ok(Said::Stands { run, .. }) => {
                step.run_id = Some(run.clone());
                step.chat = Some(run);
                step.state = StepState::Running;
                self.keep(&step).await.map(|_| ())
            }
            Ok(Said::No { why }) => self.stuck(task, &step, &why).await,
            Ok(_) => Ok(()),
            Err(_) => self.away(task, &step, machine).await,
        }
    }

    /// Saves an open step. `false` when it was ended meanwhile, and stays so.
    async fn keep(&self, step: &JakeStepRow) -> Result<bool, String> {
        let step = step.clone();
        let kept = store(&self.db, move |db| {
            let now = db.jake_steps(&step.task_id)?.into_iter();
            let open = |it: &JakeStepRow| it.id == step.id && it.finished_at.is_none();
            if !now.into_iter().any(|it| open(&it)) {
                return Ok(false);
            }
            db.jake_save_step(&step)?;
            Ok(true)
        });
        let kept = kept.await?;
        crate::changes::notify(&["jake"], Vec::new());
        Ok(kept)
    }
}
