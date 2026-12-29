//! Works on tasks: one step after another, each a run of one of the person's own agents.

use super::far::Far;
use super::guest::{self, Ask, Host, Said, Stand, Who};
use super::intake::today;
use super::limits;
use super::memory;
use super::outbox::Outbox;
use super::spot::{self, Spot};
use super::work;
use crate::automation::store;
use crate::automation_runs::{self as runs, AutomationRun, RunRequest, RunStatus};
use crate::worktree_session::{self as worktrees, WorktreeError, WorktreeRecord};
use chrono::{DateTime, Datelike as _, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::{
    AlertScope, Answer, BriefKind, BudgetVerdict, Did, EventKind, EventSource, Handed,
    JakeSettings, LoadSnapshot, MemorySection, PickPolicy, StepKind, StepState, StepVerdict,
    TaskStatus, Ticket, Turn, WaitReason, Wanted, WantedStep, alerts_crossed, answer_of,
    branch_for, budget_verdict, listed_prompt, may_start_step, next_step, remember, step_prompt,
    step_verdict, turn,
};
use noyce_core::ledger::{Mark, MarkKind, Origin};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, Error, JakeStepRow, JakeTask, Zone};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

pub(super) const CLAUDE: &str = "claude-code";
/// Agents he may use, by Noyce's name and their program's.
pub(super) const AGENTS: [(&str, &str); 4] = [
    ("codex", "codex"),
    ("antigravity", "agy"),
    ("opencode", "opencode"),
    (CLAUDE, "claude"),
];

// How a step ended, as the person reads it.
const GIVEN: &str = "Given to somebody else.";
pub(super) const DONE: &str = "Finished.";
const LIMIT: &str = "The agent reached its usage limit.";
pub(super) const LOST: &str = "Noyce lost track of this step.";
pub(super) const CAP: &str = "Stopped at the token cap you set.";
const NOT_SET_UP: &str = "Before it can work alone, the agent has a question only you can answer, such as a sign-in or its first set-up. Open a terminal in Noyce, start it there once and answer. Then tell me to try again.";

const NO_ANSWER: &str =
    "The agent finished, but Noyce could not read its answer. Open its chat to see it.";

/// How long the last message of a finished agent is waited for.
const ANSWER_WAIT: chrono::Duration = chrono::Duration::minutes(10);

/// How long an agent that needs setting up is waited for before another one is asked.
const SETUP_WAIT: chrono::Duration = chrono::Duration::minutes(2);

/// Then it is passed over this long, so not every task waits for it again.
const SETUP_AGAIN: chrono::Duration = chrono::Duration::hours(6);

/// An agent that reached a limit nobody saw coming is left alone this long.
const AFTER_LIMIT: chrono::Duration = chrono::Duration::hours(1);

/// The computer before a step: its state, and the agents installed on it.
#[derive(Clone, Default)]
pub(super) struct Computer {
    pub(super) load: LoadSnapshot,
    pub(super) agents: Vec<&'static str>,
}

/// Agents on this computer that Jake can use.
pub(super) fn installed() -> Vec<&'static str> {
    let is = |it: &&(_, _)| noyce_platform::executables::resolve_agent_executable(it.1).is_some();
    AGENTS.iter().filter(is).map(|it| it.0).collect()
}

fn his_worktrees() -> u32 {
    let trees = worktrees::record_index(&worktrees::managed_root());
    let his = |it: &&WorktreeRecord| it.branch.starts_with("jake/") && is_there(it);
    u32::try_from(trees.values().filter(his).count()).unwrap_or(u32::MAX)
}

/// His folders that no `open` run needs and no chat works in.
pub(super) fn over(
    trees: Vec<WorktreeRecord>,
    open: &HashSet<String>,
    busy: &[String],
) -> Vec<WorktreeRecord> {
    let works = |it: &WorktreeRecord| busy.iter().any(|at| Path::new(at).starts_with(&it.path));
    let his = |it: &WorktreeRecord| it.branch.starts_with("jake/") && is_there(it);
    let trees = trees.into_iter();
    trees
        .filter(|it| his(it) && !open.contains(&it.session_id) && !works(it))
        .collect()
}

/// Removes the folder of an ended task. What nobody saved goes on its branch first.
pub(super) async fn make_room(tree: &WorktreeRecord) -> Result<(), String> {
    let path = Path::new(&tree.path);
    if !super::work::git(path, &["status", "--porcelain"])
        .await?
        .is_empty()
    {
        let (_, saved) = super::work::save(path, &tree.session_id).await?;
        super::work::git(path, &["update-ref", "HEAD", &saved]).await?;
    }
    let gone = worktrees::put_away(&worktrees::managed_root(), tree).await;
    gone.map_err(|error| error.to_string())
}

fn look() -> Computer {
    let power = noyce_platform::power::power();
    Computer {
        load: LoadSnapshot {
            available_memory: noyce_platform::power::available_memory_bytes(),
            free_disk: noyce_platform::disk_free_bytes(&worktrees::managed_root()),
            on_battery: power.on_battery,
            idle_secs: noyce_platform::power::idle_secs(),
            is_laptop: power.has_battery,
            running_steps: 0,
            jake_worktrees: his_worktrees(),
        },
        agents: installed(),
    }
}

/// This computer, for a step that another one asks for.
pub(super) fn host() -> Host {
    Host::live(look)
}

/// Whether one of his steps is running, so the computer must not sleep.
pub(crate) fn working(db: &Database) -> Result<bool, Error> {
    if super::guest::working(db) {
        return Ok(true);
    }
    if !super::hop::here() {
        return Ok(false);
    }
    let tasks = db.jake_tasks(true)?;
    Ok(tasks.iter().any(|task| task.status == TaskStatus::Running))
}

#[derive(Clone)]
pub(super) struct Engine {
    pub(super) db: Arc<Mutex<Database>>,
    look: Arc<dyn Fn() -> Computer + Send + Sync>,
    outbox: Outbox,
    host: Host,
    pub(super) far: Far,
}

impl Engine {
    pub(super) fn new(db: Arc<Mutex<Database>>) -> Self {
        let outbox = Outbox::shared(&db);
        let far = Far::new(super::hop::reach(&db));
        Self {
            host: host(),
            far,
            ..Self::on(db, look, outbox)
        }
    }

    pub(super) fn on(
        db: Arc<Mutex<Database>>,
        look: impl Fn() -> Computer + Send + Sync + 'static,
        outbox: Outbox,
    ) -> Self {
        let look: Arc<dyn Fn() -> Computer + Send + Sync> = Arc::new(look);
        let there = Arc::clone(&look);
        let ready = move |agent: String, _| -> BoxFuture<'static, Result<(), String>> {
            let known = there().agents.contains(&agent.as_str());
            let why = format!(
                "{} is not installed.",
                noyce_core::effort::agent_name(&agent)
            );
            Box::pin(async move { if known { Ok(()) } else { Err(why) } })
        };
        Self {
            db,
            host: Host {
                name: "this computer".into(),
                look: Arc::clone(&look),
                ready: Arc::new(ready),
            },
            look,
            outbox,
            far: Far::new(Arc::new(|machine, _| {
                Box::pin(async move { Err(format!("{} does not answer.", machine.name)) })
            })),
        }
    }

    /// Looks after the running steps, then starts what can start. Paused or off, a running step
    /// finishes and nothing new begins.
    pub(super) async fn tick(&self) -> Result<(), String> {
        let (settings, tasks) = store(&self.db, |db| {
            Ok((db.jake_settings()?, db.jake_tasks(true)?))
        })
        .await?;
        let all = runs::load(&*self.db.lock().await)?;
        let mut kept = Vec::new();
        for task in tasks.iter().filter(|it| it.status == TaskStatus::Running) {
            kept.extend(self.look_after(task, &all, &settings).await?);
        }
        // A step of a task that was cancelled, or whose start was cut short.
        for run in all.iter().filter(|run| run.request.source == "jake") {
            if run.status.active() && !kept.contains(&run.id) {
                self.stop(&run.id).await;
            }
        }
        self.alert(&tasks, &settings).await?;
        self.outbox.tick(&tasks);
        if settings.enabled && !settings.paused && super::hop::may_begin() {
            self.start_due(&settings).await?;
        }
        Ok(())
    }

    /// Stops what he runs here, because he is on another machine now. His tasks go on there.
    pub(super) async fn leave(&self) {
        self.outbox.tick(&[]);
        let Ok(all) = runs::load(&*self.db.lock().await) else {
            return;
        };
        for run in all.iter().filter(|run| run.request.source == "jake") {
            if run.status.active() {
                self.stop(&run.id).await;
            }
        }
    }

    /// Follows a task's running step. Gives the run when it goes on.
    async fn look_after(
        &self,
        task: &JakeTask,
        all: &[AutomationRun],
        settings: &JakeSettings,
    ) -> Result<Option<String>, String> {
        let id = task.id.clone();
        let steps = store(&self.db, move |db| db.jake_steps(&id)).await?;
        let Some(step) = steps.last().filter(|step| step.finished_at.is_none()) else {
            self.set(task, TaskStatus::Queued, None).await?;
            return Ok(None);
        };
        if step.machine_id.is_some() {
            let (it, task, step, settings) =
                (self.clone(), task.clone(), step.clone(), settings.clone());
            let id = task.id.clone();
            self.far
                .apart(&id, async move { it.follow(&task, step, &settings).await });
            return Ok(None);
        }
        let Some(run) = all.iter().find(|run| Some(&run.id) == step.run_id.as_ref()) else {
            self.end(step, LOST).await?;
            self.set(task, TaskStatus::Queued, None).await?;
            return Ok(None);
        };
        let listed = step.place.is_some();
        let waits = step.kind.only_reads() || listed;
        let from = task.started_at.unwrap_or(task.created_at);
        let budget = budget(&self.db, &task.id, from, settings).await?;
        match stand(&self.db, run, step.started_at, waits, budget, settings).await? {
            Stand::Going => Ok(Some(run.id.clone())),
            Stand::Done { report } => {
                self.finish(task, step, report).await?;
                Ok(None)
            }
            // The next agent tries; when none is left the person is asked.
            Stand::Failed { why } => {
                self.end(step, &why).await?;
                self.set(task, TaskStatus::Queued, None).await?;
                Ok(None)
            }
            Stand::Stuck { why } => {
                let stopped = run.status == RunStatus::Stopped;
                self.end(step, if stopped { "Stopped." } else { &why })
                    .await?;
                self.ask(task, &why).await?;
                Ok(None)
            }
        }
    }

    /// Takes what a step handed in, and goes on.
    pub(super) async fn finish(
        &self,
        task: &JakeTask,
        step: &JakeStepRow,
        report: Option<String>,
    ) -> Result<(), String> {
        let checks = list_step(task, step).is_some_and(|it| it.checks.is_some());
        // What it changed is there all the same.
        if report.is_none() && (step.kind.only_reads() || checks) {
            self.end(step, NO_ANSWER).await?;
            return self.ask(task, NO_ANSWER).await;
        }
        let mut step = step.clone();
        step.report = report
            .filter(|_| step.place.is_some())
            .map(|it| redact_chat_content(&it));
        self.end(&step, DONE).await?;
        self.learn(task, &step).await;
        self.move_on(task).await
    }

    /// Tells the person once about each figure they asked to hear about. Stops nothing.
    async fn alert(&self, tasks: &[JakeTask], settings: &JakeSettings) -> Result<(), String> {
        if settings.alerts.is_empty() {
            return Ok(());
        }
        let zone = store(&self.db, Database::zone).await?;
        let day = today(Utc::now(), zone);
        let weekday = day.with_timezone(&zone).weekday();
        let week = day - chrono::Duration::days(weekday.num_days_from_monday().into());
        let mut scopes = vec![
            (AlertScope::Day, None, day, "today".to_owned()),
            (AlertScope::Week, None, week, "this week".to_owned()),
        ];
        for task in tasks.iter().filter(|it| it.status == TaskStatus::Running) {
            let from = task.started_at.unwrap_or(task.created_at);
            let what = format!("on {}", task.ticket_key);
            scopes.push((AlertScope::Task, Some(task.id.clone()), from, what));
        }
        for (scope, id, from, what) in scopes {
            let of = id.clone();
            let used = store(&self.db, move |db| db.jake_usage(of.as_deref(), from)).await?;
            let now = (used.input_tokens, used.cost_usd);
            for alert in alerts_crossed((0, None), now, scope, settings) {
                let cost = used.cost_usd.map_or_else(String::new, |cost| {
                    format!(", about ${cost:.2} at API prices")
                });
                let tokens = used.input_tokens;
                let message = format!("I have used {tokens} input tokens {what}{cost}.");
                let key = format!(
                    "jake-usage:{}:{}:{}:{:?}:{:?}",
                    scope.as_str(),
                    id.as_deref().unwrap_or_default(),
                    from.timestamp(),
                    alert.input_tokens,
                    alert.cost_usd
                );
                crate::automation::notice(&self.db, &key, noyce_store::JAKE, &message).await;
            }
        }
        Ok(())
    }

    /// After a finished step: the next one, or the result waits for the person.
    async fn move_on(&self, task: &JakeTask) -> Result<(), String> {
        let id = task.id.clone();
        let steps = store(&self.db, move |db| db.jake_steps(&id)).await?;
        let next = next(task, &steps);
        let reads = match steps.last() {
            // The others in the list still need it.
            Some(it) if it.place.is_some() => {
                next == Next::Over && steps.iter().all(|it| it.kind.only_reads())
            }
            last => last.is_some_and(|it| it.kind.only_reads()),
        };
        if reads && let Some(tree) = worktree(&steps) {
            // An agent that saved something all the same keeps its branch.
            if let Err(error) = worktrees::put_away(&worktrees::managed_root(), &tree).await {
                tracing::warn!("could not remove the worktree of a finished task: {error}");
            }
        }
        match next {
            Next::Over => self.set(task, TaskStatus::Drafted, None).await.map(|_| ()),
            Next::Step { .. } => self.set(task, TaskStatus::Queued, None).await.map(|_| ()),
            Next::Ask { place } => self.ask_about(task, &steps, place).await,
        }
    }

    /// A check that does not say yes is the person's to decide.
    async fn ask_about(
        &self,
        task: &JakeTask,
        steps: &[JakeStepRow],
        place: u32,
    ) -> Result<(), String> {
        let check = steps.iter().rfind(|it| it.place == Some(place));
        let (round, report) = check.map_or((1, ""), |it| {
            (it.round, it.report.as_deref().unwrap_or_default())
        });
        let why = match answer_of(report) {
            Answer::Changes => format!(
                "The check still wants changes after {round} rounds. One more round, go on anyway, or stop?"
            ),
            _ => "The check did not say clearly whether it is fine. Check again, go on anyway, or stop?".to_owned(),
        };
        self.ask(task, format!("{why}\n\n{}", report.trim()).trim())
            .await
    }

    /// Removes the folders of tasks that ended.
    async fn clear_up(&self, tasks: &[JakeTask]) -> Result<(), String> {
        let ids: Vec<_> = tasks.iter().map(|it| it.id.clone()).collect();
        let open = store(&self.db, move |db| {
            let mut open = HashSet::new();
            for id in ids {
                for step in db.jake_steps(&id)? {
                    open.extend(step.tree.into_iter().chain(step.run_id));
                }
            }
            // A step for another computer is cleared up on its own.
            for run in crate::automation_runs::load(db).unwrap_or_default() {
                if run.status.active() || run.request.source == crate::automation_runs::GUEST {
                    open.extend(run.request.worktree_of);
                    open.insert(run.session_id);
                }
            }
            Ok(open)
        });
        let open = open.await?;
        let over = tokio::task::spawn_blocking(move || {
            let trees = worktrees::record_index(&worktrees::managed_root());
            let running = noyce_pty::list_active_sessions().into_iter();
            let busy: Vec<_> = running.map(|it| it.repo_path).collect();
            over(trees.into_values().collect(), &open, &busy)
        });
        for tree in over.await.map_err(|error| error.to_string())? {
            if let Err(error) = make_room(&tree).await {
                tracing::warn!("the folder of an ended task could not be removed: {error}");
            }
        }
        Ok(())
    }

    async fn start_due(&self, settings: &JakeSettings) -> Result<(), String> {
        let tasks = store(&self.db, |db| db.jake_tasks(true)).await?;
        let due = |task: &&JakeTask| {
            task.status == TaskStatus::Queued
                || task.status == TaskStatus::Waiting && task.wait != Some(WaitReason::Approval)
        };
        if !tasks.iter().any(|task| due(&task)) {
            return Ok(());
        }
        let look = async || {
            let look = Arc::clone(&self.look);
            let look = tokio::task::spawn_blocking(move || look()).await;
            look.map_err(|error| error.to_string())
        };
        let mut computer = look().await?;
        if computer.load.jake_worktrees >= settings.max_worktrees {
            self.clear_up(&tasks).await?;
            computer = look().await?;
        }
        computer.load.running_steps = self.running_here(&tasks).await?;
        // Oldest first.
        for task in tasks.iter().rev().filter(due) {
            // Another computer is asked first, which can take a while.
            if list(task).iter().any(|it| it.on.is_some()) {
                if !self.far.is_busy(&task.id) {
                    let here = self.goes_on_here(task).await?;
                    let (it, task, now, settings) = (
                        self.clone(),
                        task.clone(),
                        computer.clone(),
                        settings.clone(),
                    );
                    let id = task.id.clone();
                    self.far.apart(&id, async move {
                        it.start_next(&task, &now, &settings).await.map(|_| ())
                    });
                    if here {
                        computer.load.running_steps = computer.load.running_steps.saturating_add(1);
                    }
                }
                continue;
            }
            if self.start_next(task, &computer, settings).await? {
                computer.load.running_steps = computer.load.running_steps.saturating_add(1);
                computer.load.jake_worktrees = computer.load.jake_worktrees.saturating_add(1);
            }
        }
        Ok(())
    }

    /// How many of `tasks` an agent on this computer works on now. Another computer counts its own.
    async fn running_here(&self, tasks: &[JakeTask]) -> Result<u8, String> {
        let running = tasks.iter().filter(|it| it.status == TaskStatus::Running);
        let running: Vec<String> = running.map(|it| it.id.clone()).collect();
        let here = store(&self.db, move |db| {
            let mut here = 0_u8;
            for task in running {
                let steps = db.jake_steps(&task)?;
                let mut open = steps.iter().filter(|it| it.finished_at.is_none());
                if !open.any(|it| it.machine_id.is_some()) {
                    here = here.saturating_add(1);
                }
            }
            Ok(here)
        });
        here.await
    }

    /// Whether the next step of `task` runs on this computer, as far as that is known.
    async fn goes_on_here(&self, task: &JakeTask) -> Result<bool, String> {
        let (id, project) = (task.id.clone(), task.project_id.clone());
        let (steps, home) = store(&self.db, move |db| {
            let mut projects = crate::folders::projects(db)?.into_iter();
            Ok((db.jake_steps(&id)?, projects.find(|it| it.id == project)))
        })
        .await?;
        let Next::Step { place, .. } = next(task, &steps) else {
            return Ok(false);
        };
        let listed = place.and_then(|it| list(task).get(it as usize - 1));
        let (Some(on), Some(home)) = (listed.and_then(|it| it.on.as_deref()), home) else {
            return Ok(true);
        };
        let spot = spot::at(&self.db, home, on).await;
        Ok(spot.is_ok_and(|it| it.machine().is_none()))
    }

    /// Starts a task's next step, or notes what it waits for. True when it started.
    async fn start_next(
        &self,
        task: &JakeTask,
        computer: &Computer,
        settings: &JakeSettings,
    ) -> Result<bool, String> {
        let wait = |reason| self.set(task, TaskStatus::Waiting, Some(reason));
        let id = task.id.clone();
        let (steps, quotas, projects, all) = store(&self.db, move |db| {
            Ok((
                db.jake_steps(&id)?,
                db.get_latest_quota_snapshots()?,
                crate::folders::projects(db)?,
                runs::load(db).unwrap_or_default(),
            ))
        })
        .await?;
        // Two agents never work in one folder: the last one has to be gone first, whatever its
        // run says. It can outlive a restart of Noyce, or a stop that failed.
        let his =
            |run: &&AutomationRun| run.request.source == "jake" && run.request.source_id == task.id;
        for run in all.iter().filter(his) {
            if run.status.active() {
                return Ok(false);
            }
            if !matches!(noyce_pty::host_is_running(&run.session_id), Ok(false)) {
                if let Err(error) = noyce_pty::stop_session(&run.session_id).await {
                    tracing::warn!("an agent of Jake's could not be stopped: {error}");
                }
                return Ok(false);
            }
        }
        let (kind, nth, round) = match next(task, &steps) {
            Next::Over => {
                self.set(task, TaskStatus::Drafted, None).await?;
                return Ok(false);
            }
            Next::Ask { place } => {
                self.ask_about(task, &steps, place).await?;
                return Ok(false);
            }
            Next::Step { kind, place, round } => (kind, place, round),
        };
        let listed = nth.and_then(|it| list(task).get(it as usize - 1));
        let tree = worktree(&steps);
        let home = projects.iter().find(|it| it.id == task.project_id);
        if home.is_none()
            && tree.is_none()
            && let Some(copied) = super::projects_ready::want(&self.db, &task.project_id).await
        {
            match copied {
                Ok(said) => {
                    let new = task.wait != Some(WaitReason::Machine);
                    wait(WaitReason::Machine).await?;
                    if new {
                        tell(&self.db, task, BriefKind::Working, &said).await?;
                    }
                }
                Err(why) => self.ask(task, &why).await?,
            }
            return Ok(false);
        }
        // Before the first step every place is asked, so nothing is missing halfway.
        if listed.is_some()
            && !steps
                .iter()
                .any(|it| Some(it.started_at) >= task.started_at)
        {
            let missing = self.missing(task, home, computer, settings).await;
            if !missing.is_empty() {
                self.ask(task, &missing.join("\n")).await?;
                return Ok(false);
            }
        }
        let spot = match (listed.and_then(|it| it.on.as_deref()), home) {
            (Some(on), Some(home)) => match spot::at(&self.db, home.clone(), on).await {
                Ok(spot) => spot,
                Err(why) => {
                    self.ask(task, &why).await?;
                    return Ok(false);
                }
            },
            _ => Spot::Usual,
        };
        let far = spot.machine();
        let load = LoadSnapshot {
            // That computer looks at itself.
            ..if far.is_some() {
                LoadSnapshot::default()
            } else {
                computer.load
            }
        };
        let load = LoadSnapshot {
            // A step in a folder he already has needs no other.
            jake_worktrees: if tree.is_some() {
                0
            } else {
                load.jake_worktrees
            },
            ..load
        };
        // Its work is still on the way from another machine.
        let worked = |it: &JakeStepRow| {
            it.kind == StepKind::Implement && it.verdict.as_deref() == Some(DONE)
        };
        if settings.machines.len() > 1 && tree.is_none() && steps.iter().any(worked) {
            wait(WaitReason::Machine).await?;
            return Ok(false);
        }
        // Somebody pressed Start and waits for it.
        let asked_for = task.started_at != task.auto_started_at;
        if let Err(reason) = may_start_step(&load, settings, asked_for) {
            wait(reason).await?;
            return Ok(false);
        }
        let from = task.started_at.unwrap_or(task.created_at);
        match budget(&self.db, &task.id, from, settings).await? {
            BudgetVerdict::Ok => {}
            BudgetVerdict::TaskExceeded => {
                self.ask(task, CAP).await?;
                return Ok(false);
            }
            BudgetVerdict::DayExceeded => {
                wait(WaitReason::Budget).await?;
                return Ok(false);
            }
        }
        let now = Utc::now();
        let tried: Vec<&JakeStepRow> = steps
            .iter()
            .filter(|it| it.kind == kind && Some(it.started_at) >= task.started_at)
            .filter(|it| it.place == nth && (nth.is_none() || it.round == round))
            .filter(|it| !matches!(it.verdict.as_deref(), None | Some(DONE | LOST)))
            .collect();
        let limited = |agent: &str| {
            tried.iter().any(|it| {
                it.agent.as_deref() == Some(agent)
                    && it.verdict.as_deref() == Some(LIMIT)
                    && it.finished_at.is_some_and(|at| now - at < AFTER_LIMIT)
            })
        };
        // A chat that could not go on says nothing about its agent.
        let went_on = |it: &JakeStepRow| {
            let run = all.iter().find(|run| Some(&run.id) == it.run_id.as_ref());
            run.is_some_and(|run| run.request.continues.is_some() && !run.launched)
                || it.machine_id.is_some()
                    && it.round > 1
                    && tried.first().map(|it| &it.id) == Some(&it.id)
        };
        let failed = |agent: &str| {
            tried.iter().any(|it| {
                it.agent.as_deref() == Some(agent)
                    && it.verdict.as_deref() != Some(LIMIT)
                    && !went_on(it)
            })
        };
        // Sent back by a check, it goes to whoever made it, in the same chat while that works.
        let made = steps
            .iter()
            .rfind(|it| round > 1 && it.place == nth && it.round < round && is_done(it))
            .filter(|_| listed.is_some_and(|it| it.checks.is_none()));
        // Whoever the person named does it. A check they named nobody for is by another agent.
        let wanted = task.wanted.clone().and_then(|it| match kind {
            _ if listed.is_some() => listed.map(|it| Wanted {
                agent: it.agent.clone().or_else(|| made?.agent.clone()),
                model: it.model.clone(),
                effort: it.effort.clone(),
                ..Wanted::default()
            }),
            StepKind::Verify => it.check_by.map(|agent| Wanted {
                agent: Some(agent),
                ..Wanted::default()
            }),
            _ => Some(it),
        });
        let named = wanted.as_ref().and_then(|it| it.agent.as_deref());
        // Where the person wants it; on another of Jake's computers that folder is not there.
        let place = task.wanted.as_ref().and_then(|it| it.folder.clone());
        let place = place.filter(|it| Path::new(it).is_dir());
        let at = tree.as_ref().map(|it| it.repo.clone()).or(place);
        let at = match &spot {
            Spot::Folder(folder) => Some(folder.clone()),
            _ => at,
        };
        // Which agents a WSL distribution has is seen when one starts there.
        let in_wsl = at
            .as_ref()
            .is_some_and(|it| noyce_core::wsl::distro_of(it).is_some());
        // The limits are those of the account there.
        let place = at.as_deref().or(home.map(|it| it.repo_root.as_str()));
        let origin = place.map_or_else(String::new, noyce_core::quota::workspace_origin);
        let quotas = limits::of(quotas, &origin);
        let agents = if in_wsl || far.is_some() {
            AGENTS.map(|(slug, _)| slug).to_vec()
        } else {
            computer.agents.clone()
        };
        let claude = settings.claude_allowed(task.template, kind) || named == Some(CLAUDE);
        let usable: Vec<&str> = agents
            .into_iter()
            .filter(|agent| named.is_none_or(|it| it == *agent))
            .filter(|agent| *agent != CLAUDE || claude)
            .filter(|agent| !failed(agent))
            .collect();
        if usable.is_empty() {
            let missing = match named {
                Some(it) => format!(
                    "{} cannot do this on {}. Name another agent, or install it and sign in.",
                    noyce_core::effort::agent_name(it),
                    far.as_ref().map_or("this computer", |it| &it.name)
                ),
                None => "No agent Jake may use is installed on this computer. Install one, or let him use Claude Code in his settings.".to_owned(),
            };
            let why = tried.last().and_then(|it| it.verdict.clone());
            self.ask(task, &why.unwrap_or(missing)).await?;
            return Ok(false);
        }
        let held = store(&self.db, move |db| {
            db.jake_agents_ended_with(NOT_SET_UP, now - SETUP_AGAIN)
        })
        .await?;
        let ready = |agent: &&str| !held.iter().any(|it| it == agent);
        let usable: Vec<&str> = if named.is_none() && usable.iter().any(ready) {
            usable.into_iter().filter(ready).collect()
        } else {
            usable
        };
        let (model, effort) = wanted
            .as_ref()
            .map_or((None, None), |it| (it.model.clone(), it.effort.clone()));
        let usable: Vec<&str> = usable.into_iter().filter(|it| !limited(it)).collect();
        let wrote = steps
            .iter()
            .rfind(|it| it.kind == StepKind::Implement && it.verdict.as_deref() == Some(DONE));
        let policy = PickPolicy {
            order: settings.agent_order.clone(),
            min_left_pct: settings.min_left_pct,
            claude_chosen: claude,
            prefer_not: wrote.and_then(|it| it.agent.clone()),
        };
        let choice = match &far {
            None if named.is_some() => {
                let model = model.as_deref();
                limits::choose_to_the_end(&self.db, &usable, model, &quotas, &policy, now).await
            }
            None => {
                limits::choose(&self.db, &usable, model.as_deref(), &quotas, &policy, now).await
            }
            Some(machine) => {
                let who = Who {
                    project: task.project_id.clone(),
                    project_name: home.map(|it| it.name.clone()).unwrap_or_default(),
                    agents: usable.iter().map(|it| (*it).to_owned()).collect(),
                    model: model.clone(),
                    prefer_not: policy.prefer_not.clone(),
                };
                match (self.far.reach)(machine.clone(), Ask::Check(who)).await {
                    Ok(Said::Ready { agent, model }) => Ok(limits::Choice { agent, model }),
                    Ok(Said::Wait {
                        reason: WaitReason::Quota { resumes_at },
                    }) => Err(resumes_at),
                    Ok(Said::Wait { reason }) => {
                        wait(reason).await?;
                        return Ok(false);
                    }
                    Ok(Said::No { why }) => {
                        self.ask(task, &why).await?;
                        return Ok(false);
                    }
                    Ok(_) => return Ok(false),
                    Err(why) => {
                        let new = task.wait != Some(WaitReason::Machine);
                        wait(WaitReason::Machine).await?;
                        if new {
                            let why = format!(
                                "{why} I go on as soon as it does, or tell me which computer does it instead."
                            );
                            tell(&self.db, task, BriefKind::ApprovalWaiting, &why).await?;
                        }
                        return Ok(false);
                    }
                }
            }
        };
        let (agent, model) = match choice {
            Ok(choice) => (choice.agent, choice.model),
            Err(resumes_at) => {
                let new = !matches!(task.wait, Some(WaitReason::Quota { .. }));
                wait(WaitReason::Quota { resumes_at }).await?;
                if let Some(agent) = named.filter(|_| new && listed.is_some()) {
                    let why = used_up(agent, resumes_at, store(&self.db, Database::zone).await?);
                    tell(&self.db, task, BriefKind::ApprovalWaiting, &why).await?;
                }
                return Ok(false);
            }
        };
        // Once there is work, its folder says where it belongs, also when the project is gone.
        let Some(folder) = at.or_else(|| home.map(|it| it.repo_root.clone())) else {
            if settings.machines.len() > 1 {
                wait(WaitReason::Machine).await?;
                return Ok(false);
            }
            self.ask(task, "The project of this task is no longer in Noyce.")
                .await?;
            return Ok(false);
        };
        let folder = PathBuf::from(folder);
        // The folder last seen can be another chat's worktree.
        let folder = noyce_pty::mcp_servers::main_checkout(&folder).unwrap_or(folder);
        let brief = match wrote.and_then(|it| it.run_id.clone()) {
            Some(run) if kind == StepKind::Verify => self.brief(run, &agent).await,
            _ => None,
        };
        let said = task.wanted.as_ref().and_then(|it| it.said.clone());
        let refined = task.wanted.as_ref().and_then(|it| it.refined.clone());
        let mut ticket = Ticket {
            key: task.ticket_key.clone(),
            title: task.title.clone(),
            body: task.body.clone(),
            url: task.url.clone(),
            said: said.unwrap_or_default(),
            refined: refined.unwrap_or_default(),
        };
        // Asked for in the chat: there is no ticket, only their words.
        if ticket.said == ticket.body && !ticket.said.is_empty() {
            ticket.key.clear();
        }
        let mut review = None;
        if kind == StepKind::Review {
            let apis = self.outbox.apis();
            match super::review::look_up(&self.db, apis, task.source, &task.external_id).await {
                Ok((now, it)) => {
                    (ticket.title, ticket.body) = (now.title, now.payload_redacted);
                    review = Some(it);
                }
                Err(why) => {
                    self.ask(task, &why).await?;
                    return Ok(false);
                }
            }
        }
        let project = task.project_id.clone();
        let known = tokio::task::spawn_blocking(move || memory::digest(&project))
            .await
            .unwrap_or_default();
        let seq = steps.last().map_or(1, |step| step.seq + 1);
        // The work goes where the step is.
        let mut tree = tree;
        let mut pack = None;
        if let Some(now) = tree.clone() {
            let moves = far.is_some() || matches!(&spot, Spot::Folder(_)) && !same(&now, &folder);
            if moves {
                pack = match work::pack_tree(&task.id, now, "", |_| false).await {
                    Ok(pack) => pack,
                    Err(why) => {
                        self.ask(task, &why).await?;
                        return Ok(false);
                    }
                };
            }
        }
        if far.is_none()
            && let Some(pack) = pack.take()
        {
            match carry(pack, &steps, &folder).await {
                Ok(there) => tree = Some(there),
                Err(why) => {
                    self.ask(task, &why).await?;
                    return Ok(false);
                }
            }
        }
        let access = if kind.only_reads() {
            "read"
        } else {
            "commands"
        };
        let mut prompt = match listed {
            Some(step) => {
                let chat = match &step.from_chat {
                    Some(chat) => match super::across::last_words(&self.db, chat).await {
                        Ok(text) => Some(text),
                        Err(why) => {
                            self.ask(task, &why).await?;
                            return Ok(false);
                        }
                    },
                    None => None,
                };
                let handed = Handed {
                    report: steps
                        .iter()
                        .rfind(|it| is_done(it))
                        .and_then(|it| it.report.as_deref()),
                    chat: chat.as_deref(),
                    points: made.is_some(),
                    alone: list(task).len() == 1,
                };
                listed_prompt(step, &ticket, &known, &handed, runs::MACHINE_REPORT)
            }
            None => step_prompt(
                kind,
                &ticket,
                &known,
                brief.as_deref(),
                runs::MACHINE_REPORT,
            ),
        };
        // Its screen does not say when it is done, so it hands the report in as a file.
        if kind.only_reads() && !runs::reads_screen(&agent) {
            prompt.push_str(" Write the same to ");
            prompt.push_str(runs::MACHINE_REPORT);
            prompt.push_str(", the only file you may write.");
        }
        let goes_on = made
            .filter(|it| it.agent.as_ref() == Some(&agent))
            .filter(|it| it.machine_id.as_ref() == far.as_ref().map(|it| &it.id))
            .filter(|_| !tried.iter().any(|it| went_on(it)));
        let request = RunRequest {
            source: "jake".into(),
            source_id: task.id.clone(),
            // Started over, a task's steps count from one again.
            event_key: format!(
                "{}/{}/{seq}",
                task.id,
                task.started_at.map_or(0, |at| at.timestamp_millis())
            ),
            name: task.name(),
            repo: folder.to_string_lossy().into_owned(),
            agent: agent.clone(),
            model: model.clone(),
            effort,
            prompt,
            branch: Some(
                task.branch
                    .clone()
                    .unwrap_or_else(|| branch_for(&task.ticket_key)),
            ),
            access: Some(access.into()),
            worktree_of: tree.as_ref().map(|tree| tree.session_id.clone()),
            continues: goes_on
                .filter(|_| far.is_none())
                .and_then(|it| it.run_id.clone()),
            review,
            ..RunRequest::default()
        };
        let row = JakeStepRow {
            kind,
            seq,
            place: nth,
            round,
            machine_id: far.as_ref().map(|it| it.id.clone()),
            tree: tree.map(|tree| tree.session_id).filter(|_| far.is_none()),
            ..JakeStepRow::default()
        };
        let who = match &far {
            Some(machine) => format!("{} on {}", self.name_of(&agent).await?, machine.name),
            None => self.name_of(&agent).await?,
        };
        let begun = match &far {
            None => self.launch(task, row, Ok(request)).await?,
            Some(machine) => {
                let begun = self.launch(task, row, Err(&request)).await?;
                if begun {
                    let continues = goes_on.map(|it| it.id.clone());
                    let name = home.map(|it| it.name.clone()).unwrap_or_default();
                    self.send(task, machine, request, continues, pack, name)
                        .await?;
                }
                begun
            }
        };
        if begun
            && !steps
                .iter()
                .any(|it| Some(it.started_at) >= task.started_at)
        {
            self.on_it(task, &who).await?;
        }
        Ok(begun)
    }

    async fn name_of(&self, agent: &str) -> Result<String, String> {
        let agent = agent.to_owned();
        store(&self.db, move |db| {
            Ok(crate::commit_writer::agent_name(db, &agent))
        })
        .await
    }

    /// What is missing for the steps of a list, in words for the person.
    async fn missing(
        &self,
        task: &JakeTask,
        home: Option<&noyce_core::Project>,
        computer: &Computer,
        settings: &JakeSettings,
    ) -> Vec<String> {
        let Some(home) = home else {
            return Vec::new();
        };
        let (mut missing, mut seen) = (Vec::new(), Vec::new());
        for step in list(task) {
            let place = (step.on.as_ref(), step.agent.as_ref());
            if seen.contains(&place) {
                continue;
            }
            seen.push(place);
            let spot = match &step.on {
                Some(on) => spot::at(&self.db, home.clone(), on).await,
                None => Ok(Spot::Usual),
            };
            let far = match spot {
                Ok(spot) => spot.machine(),
                Err(why) => {
                    missing.push(why);
                    continue;
                }
            };
            let claude = settings.claude_allowed(task.template, StepKind::Implement);
            let any = AGENTS.iter().map(|it| it.0);
            let any = any.filter(|it| *it != CLAUDE || claude);
            let any = any.filter(|it| far.is_some() || computer.agents.contains(it));
            let who = Who {
                project: home.id.clone(),
                project_name: home.name.clone(),
                agents: match &step.agent {
                    Some(agent) => vec![agent.clone()],
                    None => any.map(str::to_owned).collect(),
                },
                ..Who::default()
            };
            let said = match far {
                Some(machine) => {
                    let said = (self.far.reach)(machine, Ask::Check(who)).await;
                    said.map_err(|why| {
                        format!("{why} Turn it on, or tell me which computer does it instead.")
                    })
                }
                None => {
                    let folder = task.wanted.as_ref().and_then(|it| it.folder.as_ref());
                    let folder = folder.unwrap_or(&home.repo_root);
                    guest::check(&self.db, &self.host, None, &who, Path::new(folder)).await
                }
            };
            match said {
                Ok(Said::No { why }) | Err(why) if !missing.contains(&why) => missing.push(why),
                _ => {}
            }
        }
        missing
    }

    /// Tells the person who works on a task. It is news only for the conversation: nothing waits
    /// for them, so it is put away at once.
    async fn on_it(&self, task: &JakeTask, who: &str) -> Result<(), String> {
        let id = task.id.clone();
        tell(&self.db, task, BriefKind::Working, who).await?;
        store(&self.db, move |db| {
            let mine = |it: &&noyce_store::BriefItemRow| {
                it.kind == BriefKind::Working && it.task_id.as_ref() == Some(&id)
            };
            for it in db.jake_brief_items(false)?.iter().filter(mine) {
                db.jake_dismiss_brief_item(it.id, Utc::now())?;
            }
            Ok(())
        })
        .await
    }

    /// Hands the step to the runs, unless the task changed while it was prepared.
    async fn launch(
        &self,
        task: &JakeTask,
        step: JakeStepRow,
        // An error is one that another computer will run.
        request: Result<RunRequest, &RunRequest>,
    ) -> Result<bool, String> {
        let db = self.db.lock().await;
        let text = |error: Error| error.to_string();
        let Some(mut now) = db.jake_task(&task.id).map_err(text)? else {
            return Ok(false);
        };
        if now.status != task.status {
            return Ok(false);
        }
        let about = request.as_ref().unwrap_or_else(|it| it);
        let mut step = JakeStepRow {
            id: about.event_key.clone(),
            task_id: task.id.clone(),
            agent: Some(about.agent.clone()),
            model: about.model.clone(),
            started_at: Utc::now(),
            state: StepState::Sending,
            ..step
        };
        if let Ok(request) = request {
            let agent = request.agent.clone();
            // If Noyce stops before the task is saved, the run belongs to nothing and is stopped.
            let run = runs::enqueue(&db, request, None)?;
            runs::start_without_approval(&db, &run.id)?;
            db.jake_add_session(&run.session_id, Some(&task.id), "step", &agent)
                .map_err(text)?;
            step.state = StepState::Running;
            step.tree.get_or_insert_with(|| run.id.clone());
            step.run_id = Some(run.id);
            step.chat = Some(run.session_id);
        }
        db.jake_save_step(&step).map_err(text)?;
        now.status = TaskStatus::Running;
        now.wait = None;
        now.updated_at = Utc::now();
        db.jake_save_task(&now).map_err(text)?;
        crate::changes::notify(&["jake"], Vec::new());
        Ok(true)
    }

    /// What the agent of `run` did, for the one that checks it. Without it the check still works.
    async fn brief(&self, run: String, agent: &str) -> Option<String> {
        let (db, agent) = (Arc::clone(&self.db), agent.to_owned());
        let read = tokio::task::spawn_blocking(move || {
            let handoff = {
                let db = db.blocking_lock();
                let chat = db.conversation_id(&run)?;
                crate::handoff_brief::Handoff::read(&db, &chat, &[], &agent)?
            };
            let (brief, _) = handoff.write(noyce_core::ledger::BriefTarget::Switch);
            Ok::<_, Error>(brief.text)
        });
        match read.await {
            Ok(Ok(brief)) => Some(brief),
            _ => None,
        }
    }

    /// Keeps what was settled in a step in the project's memory: only what the agent put on
    /// record, or the person marked.
    async fn learn(&self, task: &JakeTask, step: &JakeStepRow) {
        let Some(run) = step.run_id.clone() else {
            return;
        };
        let (project, agent) = (task.project_id.clone(), step.agent.clone());
        let kept = store(&self.db, move |db| {
            let marks = db.ledger_marks(&db.conversation_id(&run)?)?;
            Ok((
                marks,
                crate::commit_writer::agent_name(db, &agent.unwrap_or_default()),
            ))
        })
        .await;
        let Ok((marks, agent)) = kept else { return };
        let settled = move |it: &Mark| {
            it.kind == MarkKind::Decision
                && matches!(it.origin, Origin::AgentDeclared | Origin::UserPinned)
        };
        let kept = tokio::task::spawn_blocking(move || {
            for mark in marks.iter().filter(|it| settled(it)) {
                memory::change(&project, |before| {
                    let section = MemorySection::Decisions;
                    Ok((remember(before, section, &mark.text, Some(&agent)), ()))
                })?;
            }
            Ok::<_, String>(())
        });
        if let Ok(Err(error)) = kept.await {
            tracing::warn!("Jake could not remember a decision: {error}");
        }
    }

    async fn stop(&self, run: &str) {
        let request =
            serde_json::json!({"type":"automation_run_action", "id":run, "action":"stop"});
        let reply = runs::command(&self.db, &request).await;
        if reply["type"] == "error" {
            tracing::warn!("could not stop a step of Jake's: {}", reply["message"]);
        }
    }

    pub(super) async fn end(&self, step: &JakeStepRow, verdict: &str) -> Result<(), String> {
        let mut step = step.clone();
        step.finished_at = Some(Utc::now());
        step.state = StepState::Done;
        step.verdict = Some(redact_chat_content(verdict));
        store(&self.db, move |db| {
            // Given to somebody else meanwhile, it stays that.
            let mut now = db.jake_steps(&step.task_id)?.into_iter();
            match now.find(|it| it.id == step.id) {
                Some(it) if it.finished_at.is_some() => Ok(()),
                _ => db.jake_save_step(&step),
            }
        })
        .await
    }

    pub(super) async fn set(
        &self,
        task: &JakeTask,
        status: TaskStatus,
        wait: Option<WaitReason>,
    ) -> Result<bool, String> {
        set(&self.db, task, status, wait).await
    }

    pub(super) async fn ask(&self, task: &JakeTask, why: &str) -> Result<(), String> {
        ask(&self.db, task, why).await
    }
}

/// How a run that is a step of Jake's stands, on the computer it runs on. `waits`: its last
/// message is the result, and is read a moment after it ends.
pub(super) async fn stand(
    db: &Arc<Mutex<Database>>,
    run: &AutomationRun,
    since: DateTime<Utc>,
    waits: bool,
    budget: BudgetVerdict,
    settings: &JakeSettings,
) -> Result<Stand, String> {
    let failed = |why: &str| Stand::Failed { why: why.into() };
    Ok(match run.status {
        RunStatus::Completed => {
            if waits && run.output.is_none() {
                let ended = run.finished_at.as_deref();
                let ended = ended.and_then(|at| DateTime::parse_from_rfc3339(at).ok());
                if keep_answer(db, run, since).await?
                    || ended.is_some_and(|at| Utc::now() - at.to_utc() < ANSWER_WAIT)
                {
                    return Ok(Stand::Going);
                }
            }
            Stand::Done {
                report: run.output.as_deref().map(redact_chat_content),
            }
        }
        RunStatus::Failed => failed(run.error.as_deref().unwrap_or("The agent failed.")),
        RunStatus::Stopping => Stand::Going,
        // On another computer it was stopped for that, and is asked about again.
        _ if run.limit_hit => failed(LIMIT),
        RunStatus::Stopped => Stand::Stuck {
            why: run
                .error
                .clone()
                .unwrap_or_else(|| "The step was stopped.".to_owned()),
        },
        // It may have taken its text already; what it asks before any work is about itself.
        RunStatus::WaitingForAgent | RunStatus::Running
            if run.needs_you.is_some() && !run.saw_busy && Utc::now() - since > SETUP_WAIT =>
        {
            failed(NOT_SET_UP)
        }
        _ => match trouble(db, run, since, budget, settings).await? {
            Some(why) => Stand::Stuck { why },
            None => Stand::Going,
        },
    })
}

/// Keeps the last message of a finished agent as what its run found. `false` when it is not
/// in the record yet.
async fn keep_answer(
    db: &Arc<Mutex<Database>>,
    run: &AutomationRun,
    since: DateTime<Utc>,
) -> Result<bool, String> {
    let mut run = run.clone();
    store(db, move |db| {
        let native = run.native_id.as_ref().unwrap_or(&run.session_id);
        let Some(text) = db.finished_answer(native, since)? else {
            return Ok(false);
        };
        run.output = Some(redact_chat_content(&text));
        if let Err(error) = runs::save_one(db, &run) {
            tracing::warn!(%error, "could not keep what an agent found");
            return Ok(false);
        }
        Ok(true)
    })
    .await
}

/// Compares what was used with the caps the person set. Started again, a task counts anew.
pub(super) async fn budget(
    db: &Arc<Mutex<Database>>,
    task: &str,
    from: DateTime<Utc>,
    settings: &JakeSettings,
) -> Result<BudgetVerdict, String> {
    let id = task.to_owned();
    let (task, day) = store(db, move |db| {
        Ok((
            db.jake_usage(Some(&id), from)?,
            db.jake_usage(None, today(Utc::now(), db.zone()?))?,
        ))
    })
    .await?;
    Ok(budget_verdict(
        task.input_tokens,
        day.input_tokens,
        settings,
    ))
}

/// Why a running step has to stop, in words for the person.
async fn trouble(
    db: &Arc<Mutex<Database>>,
    run: &AutomationRun,
    since: DateTime<Utc>,
    budget: BudgetVerdict,
    settings: &JakeSettings,
) -> Result<Option<String>, String> {
    let session = run.session_id.clone();
    let did = store(db, move |db| {
        db.ledger_steps(&db.ledger_conversation_for_session(&session)?)
    })
    .await?;
    let verdict = step_verdict(since, Utc::now(), false, &did, budget, settings);
    Ok(match verdict {
        StepVerdict::Running | StepVerdict::Done => None,
        StepVerdict::TimedOut => Some(format!(
            "Stopped after {} minutes, the time limit for a step.",
            settings.step_timeout_minutes
        )),
        StepVerdict::RepeatedFailure { command } => Some(format!(
            "Stopped: this command failed {} times: {command}",
            settings.repeat_failure_limit
        )),
        StepVerdict::OverBudget => Some(CAP.to_owned()),
    })
}

/// Moves a task on, unless it was cancelled meanwhile. True when it moved.
pub(super) async fn set(
    db: &Arc<Mutex<Database>>,
    task: &JakeTask,
    status: TaskStatus,
    wait: Option<WaitReason>,
) -> Result<bool, String> {
    if (task.status, &task.wait) == (status, &wait) {
        return Ok(false);
    }
    let (id, before) = (task.id.clone(), task.status);
    let moved = store(db, move |db| {
        let Some(mut task) = db.jake_task(&id)?.filter(|it| it.status == before) else {
            return Ok(false);
        };
        task.status = status;
        task.wait = wait;
        task.updated_at = Utc::now();
        db.jake_save_task(&task)?;
        Ok(true)
    })
    .await?;
    crate::changes::notify(&["jake"], Vec::new());
    Ok(moved)
}

/// Holds a task until the person says how to go on, and tells them why.
pub(super) async fn ask(
    db: &Arc<Mutex<Database>>,
    task: &JakeTask,
    why: &str,
) -> Result<(), String> {
    let wait = Some(WaitReason::Approval);
    if !set(db, task, TaskStatus::Waiting, wait).await? {
        return Ok(());
    }
    tell(db, task, BriefKind::ApprovalWaiting, why).await
}

/// Puts something about a task in the brief.
pub(super) async fn tell(
    db: &Arc<Mutex<Database>>,
    task: &JakeTask,
    kind: BriefKind,
    text: &str,
) -> Result<(), String> {
    let (task, text) = (task.clone(), text.to_owned());
    store(db, move |db| tell_in(db, &task, kind, &text)).await
}

/// [`tell`], for whoever has the database.
pub(super) fn tell_in(
    db: &Database,
    task: &JakeTask,
    kind: BriefKind,
    text: &str,
) -> Result<(), noyce_store::Error> {
    let mut event = super::watch::event(
        EventSource::Local,
        EventKind::ApprovalWaiting,
        &task.id,
        &task.name(),
        Utc::now(),
    );
    event.payload_redacted = redact_chat_content(text);
    if let Some(event) = db.jake_insert_event(&event)? {
        db.jake_add_brief_item(event, kind, Some(&task.id), Utc::now())?;
    }
    Ok(())
}

/// Puts work into another folder of the project on this computer: Windows and WSL each have one.
pub(super) async fn carry(
    pack: work::Pack,
    steps: &[JakeStepRow],
    folder: &Path,
) -> Result<WorktreeRecord, String> {
    // An earlier step was there already.
    let root = worktrees::managed_root();
    let trees = steps.iter().rev();
    let mut trees = trees.filter_map(|it| worktrees::load_record(&root, it.tree.as_ref()?));
    let mine = trees.find(|it| is_there(it) && same(it, folder));
    let new = format!("jake-{}", super::accounts::new_id());
    work::unpack(&pack.filed_under(&new), folder, mine).await
}

/// Whether a folder belongs to the project at `repo`.
fn same(tree: &WorktreeRecord, repo: &Path) -> bool {
    // One folder can be written in more ways: short names and upper case on Windows, links.
    let of = |it: &Path| {
        let main = noyce_pty::mcp_servers::main_checkout(it).unwrap_or_else(|| it.into());
        std::fs::canonicalize(&main).unwrap_or(main)
    };
    of(Path::new(&tree.repo)) == of(repo)
}

pub(super) fn is_done(step: &JakeStepRow) -> bool {
    step.verdict.as_deref() == Some(DONE)
}

/// The steps the person asked for. None when the template says what is done.
pub(super) fn list(task: &JakeTask) -> &[WantedStep] {
    task.wanted.as_ref().map_or(&[], |it| &it.steps)
}

/// What the person asked for in this step.
fn list_step<'a>(task: &'a JakeTask, step: &JakeStepRow) -> Option<&'a WantedStep> {
    list(task).get((step.place? as usize).checked_sub(1)?)
}

/// What a task does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Next {
    /// This step. `place` is its place in the person's list.
    Step {
        kind: StepKind,
        place: Option<u32>,
        round: u32,
    },
    /// The person decides about this check.
    Ask { place: u32 },
    /// All is done.
    Over,
}

pub(super) fn next(task: &JakeTask, steps: &[JakeStepRow]) -> Next {
    let done = steps.iter().filter(|it| is_done(it));
    let list = list(task);
    if list.is_empty() {
        let done: Vec<StepKind> = done.map(|step| step.kind).collect();
        return match next_step(task.template, &done) {
            Some(StepKind::Draft) | None => Next::Over,
            Some(kind) => Next::Step {
                kind,
                place: None,
                round: 1,
            },
        };
    }
    let done: Vec<Did> = done
        .filter_map(|it| {
            Some(Did {
                place: it.place?,
                round: it.round,
                answer: it.report.as_deref().map(answer_of),
            })
        })
        .collect();
    match turn(list, &done) {
        Turn::Run { place, round } => Next::Step {
            kind: match list.get(place as usize - 1) {
                Some(it) if !it.changes => StepKind::Investigate,
                Some(it) if it.checks.is_some() => StepKind::Verify,
                _ => StepKind::Implement,
            },
            place: Some(place),
            round,
        },
        Turn::Ask { place } => Next::Ask { place },
        Turn::End => Next::Over,
    }
}

/// Says that the plan of a named agent has no room, and until when.
fn used_up(agent: &str, back: Option<DateTime<Utc>>, zone: Zone) -> String {
    let name = noyce_core::effort::agent_name(agent);
    let back = back.map(|at| at.with_timezone(&zone).format("%A at %H:%M"));
    match back {
        Some(back) => format!(
            "{name} has used up its limit until {back}. I go on then, or tell me who does it instead."
        ),
        None => format!(
            "{name} has used up its limit, and does not say until when. I look again and again, or tell me who does it instead."
        ),
    }
}

/// The task with this id that has a list and is not over, for a change the person asked for.
fn open_list(db: &Database, id: &str) -> Result<JakeTask, String> {
    db.jake_task(id)
        .map_err(|error| error.to_string())?
        .filter(|it| it.status.is_active() && !list(it).is_empty())
        .ok_or_else(|| "That task has no steps that are still to be done.".to_owned())
}

/// The person decided about a check that did not say yes: one `more` round, or on without it. A
/// step that waits for them because its agent stopped is tried again.
pub(crate) fn go_on(db: &Database, id: &str, more: bool, now: DateTime<Utc>) -> Result<(), String> {
    let task = db.jake_task(id).map_err(|error| error.to_string())?;
    if more && let Some(task) = task.filter(|it| it.wait == Some(WaitReason::Approval)) {
        let steps = db.jake_steps(id).map_err(|error| error.to_string())?;
        if !matches!(next(&task, &steps), Next::Ask { .. }) {
            return start_task(db, id, now);
        }
    }
    let mut task = open_list(db, id)?;
    let steps = db.jake_steps(id).map_err(|error| error.to_string())?;
    let Next::Ask { place } = next(&task, &steps) else {
        return Err("No check of that task waits for an answer.".to_owned());
    };
    let last = steps.iter().rfind(|it| is_done(it));
    let unclear = last
        .is_none_or(|it| answer_of(it.report.as_deref().unwrap_or_default()) == Answer::Unclear);
    let round = last.map_or(1, |it| it.round);
    if let Some(check) = task
        .wanted
        .as_mut()
        .and_then(|it| it.steps.get_mut(place as usize - 1))
    {
        match more {
            true if unclear => {}
            true => check.rounds = Some(round + 1),
            false => check.go_on = true,
        }
    }
    if more && unclear {
        // It says it again; nothing has to be changed first.
        let mut again = last.cloned().unwrap_or_default();
        again.verdict = Some("It did not say clearly whether it is fine.".to_owned());
        db.jake_save_step(&again)
            .map_err(|error| error.to_string())?;
    }
    db.jake_save_task(&task)
        .map_err(|error| error.to_string())?;
    start_task(db, id, now)
}

/// The person named somebody else, or another computer, for a step that is not done: the next
/// one, or the one at `place`.
pub(crate) fn name_another(
    db: &Database,
    id: &str,
    place: Option<u32>,
    other: &WantedStep,
    now: DateTime<Utc>,
) -> Result<(), String> {
    let mut task = open_list(db, id)?;
    let steps = db.jake_steps(id).map_err(|error| error.to_string())?;
    let next = match next(&task, &steps) {
        Next::Step { place, .. } => place,
        Next::Ask { place } => Some(place),
        Next::Over => None,
    };
    let step = place.or(next).and_then(|it| {
        let list = task.wanted.as_mut().map(|it| &mut it.steps)?;
        list.get_mut((it as usize).checked_sub(1)?)
    });
    let step = step.ok_or("There is no such step.")?;
    if other.agent.is_some() {
        step.agent.clone_from(&other.agent);
        step.model.clone_from(&other.model);
        step.effort.clone_from(&other.effort);
    }
    if other.on.is_some() {
        step.on.clone_from(&other.on);
    }
    let open = steps.last().filter(|it| it.finished_at.is_none());
    let given = open.filter(|it| it.place == place.or(next));
    if let Some(open) = given {
        // The next look stops its run. What it made stays on its branch.
        let mut open = open.clone();
        open.finished_at = Some(now);
        open.state = StepState::Done;
        open.verdict = Some(GIVEN.to_owned());
        db.jake_save_step(&open)
            .map_err(|error| error.to_string())?;
    }
    if task.status == TaskStatus::Waiting || given.is_some() {
        task.status = TaskStatus::Queued;
        task.wait = None;
        task.started_at = Some(now);
    }
    task.updated_at = now;
    db.jake_save_task(&task).map_err(|error| error.to_string())
}

/// The folder the task's work is in: the first of its runs made it.
pub(super) fn worktree(steps: &[JakeStepRow]) -> Option<WorktreeRecord> {
    let root = worktrees::managed_root();
    let of = |step: &JakeStepRow| {
        // What it made is not mixed in.
        if step.verdict.as_deref() == Some(GIVEN) {
            return None;
        }
        let tree = worktrees::load_record(&root, step.tree.as_ref().or(step.run_id.as_ref())?);
        Some((!step.kind.only_reads(), tree.filter(is_there)?))
    };
    // One that only read elsewhere had a copy.
    let trees = steps.iter().filter_map(of);
    trees.max_by_key(|it| it.0).map(|it| it.1)
}

/// One that was put away, or deleted by hand, takes no room.
pub(super) fn is_there(tree: &WorktreeRecord) -> bool {
    !tree.archived && Path::new(&tree.path).is_dir()
}

/// Makes the folder for a task, on `branch` or the next free name after it. It starts from the
/// project's default branch as its remote has it now, not from what the person has checked out.
pub(crate) async fn new_worktree(
    repo: &Path,
    session: &str,
    branch: &str,
) -> Result<WorktreeRecord, String> {
    let git = async |args: &[&str]| {
        // Nobody is there to sign in.
        let quiet = [("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")];
        let limit = std::time::Duration::from_secs(60);
        tokio::time::timeout(limit, worktrees::run_env("git", repo, args, &quiet))
            .await
            .ok()?
            .ok()
            .filter(|out| out.ok)
            .map(|out| out.stdout)
    };
    let main = git(&["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]).await;
    if let Some(main) = main.as_deref().and_then(|it| it.strip_prefix("origin/")) {
        // Offline, what was fetched last has to do.
        let _ = git(&["fetch", "--quiet", "origin", main]).await;
    }
    let base = main.as_deref().and_then(|commit| {
        let branch = commit.strip_prefix("origin/")?;
        Some((branch, commit))
    });
    let base = base.map(|(branch, commit)| worktrees::BaseRef { branch, commit });
    new_name(repo, session, branch, base).await
}

/// Makes a folder on `branch`, or on the next name after it that is free.
pub(super) async fn new_name(
    repo: &Path,
    session: &str,
    branch: &str,
    base: Option<worktrees::BaseRef<'_>>,
) -> Result<WorktreeRecord, String> {
    let root = worktrees::managed_root();
    let mut name = branch.to_owned();
    for next in 2..100 {
        let there = crate::ssh_host::scoped_add_worktree(repo, session, &name, base).await;
        let made = match there {
            Some(made) => made,
            None => worktrees::create_from(&root, repo, session, Some(&name), base).await,
        };
        match made {
            Err(WorktreeError::BranchExists(_)) => name = format!("{branch}-{next}"),
            made => return made.map_err(|error| error.to_string()),
        }
    }
    Err(format!("There are too many branches called {branch}."))
}

/// Puts a task to work: one that was offered, or one that waits for the person.
pub(crate) fn start_task(db: &Database, id: &str, now: DateTime<Utc>) -> Result<(), String> {
    let mut task = db
        .jake_task(id)
        .map_err(|error| error.to_string())?
        .ok_or("That task is gone.")?;
    let asked = task.status == TaskStatus::Waiting && task.wait == Some(WaitReason::Approval);
    if task.project_id.is_empty() {
        return Err("That waits for the person's yes, not for an agent.".into());
    }
    if !asked && task.status != TaskStatus::Proposed {
        return Err("That task has already started or ended.".into());
    }
    task.status = TaskStatus::Queued;
    task.wait = None;
    task.started_at = Some(now);
    task.updated_at = now;
    db.jake_save_task(&task).map_err(|error| error.to_string())
}

/// Ends a task. The next look stops its step.
pub(crate) fn cancel_task(db: &Database, id: &str, now: DateTime<Utc>) -> Result<(), String> {
    let mut task = db
        .jake_task(id)
        .map_err(|error| error.to_string())?
        .filter(|task| task.status.is_active())
        .ok_or("That task has already ended.")?;
    task.status = TaskStatus::Cancelled;
    task.wait = None;
    task.updated_at = now;
    db.jake_save_task(&task).map_err(|error| error.to_string())
}
