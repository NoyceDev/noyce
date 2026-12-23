//! Works on tasks: one step after another, each a run of one of the person's own agents.

use super::intake::today;
use super::limits;
use super::memory;
use super::outbox::Outbox;
use crate::automation::store;
use crate::automation_runs::{self as runs, AutomationRun, RunRequest, RunStatus};
use crate::worktree_session::{self as worktrees, WorktreeError, WorktreeRecord};
use chrono::{DateTime, Datelike as _, Utc};
use noyce_core::jake::{
    AlertScope, Answer, BriefKind, BudgetVerdict, Did, EventKind, EventSource, Handed,
    JakeSettings, LoadSnapshot, MemorySection, PickPolicy, StepKind, StepState, StepVerdict,
    TaskStatus, Ticket, Turn, WaitReason, Wanted, WantedStep, alerts_crossed, answer_of,
    branch_for, budget_verdict, listed_prompt, may_start_step, next_step, remember, step_prompt,
    step_verdict, turn,
};
use noyce_core::ledger::{Mark, MarkKind, Origin};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, Error, JakeStepRow, JakeTask};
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
pub(super) const DONE: &str = "Finished.";
const LIMIT: &str = "The agent reached its usage limit.";
const LOST: &str = "Noyce lost track of this step.";
const CAP: &str = "Stopped at the token cap you set.";
const NOT_SET_UP: &str =
    "The agent has a question only you can answer, such as a sign-in. Open it once yourself.";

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
            jake_worktrees: 0,
        },
        agents: installed(),
    }
}

/// Whether one of his steps is running, so the computer must not sleep.
pub(crate) fn working(db: &Database) -> Result<bool, Error> {
    if !super::hop::here() {
        return Ok(false);
    }
    let tasks = db.jake_tasks(true)?;
    Ok(tasks.iter().any(|task| task.status == TaskStatus::Running))
}

pub(super) struct Engine {
    db: Arc<Mutex<Database>>,
    look: Arc<dyn Fn() -> Computer + Send + Sync>,
    outbox: Outbox,
}

impl Engine {
    pub(super) fn new(db: Arc<Mutex<Database>>) -> Self {
        let outbox = Outbox::shared(&db);
        Self::on(db, look, outbox)
    }

    pub(super) fn on(
        db: Arc<Mutex<Database>>,
        look: impl Fn() -> Computer + Send + Sync + 'static,
        outbox: Outbox,
    ) -> Self {
        Self {
            db,
            look: Arc::new(look),
            outbox,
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
        let Some(run) = all.iter().find(|run| Some(&run.id) == step.run_id.as_ref()) else {
            self.end(step, LOST).await?;
            self.set(task, TaskStatus::Queued, None).await?;
            return Ok(None);
        };
        match run.status {
            RunStatus::Completed => {
                let listed = step.place.is_some();
                if (step.kind.only_reads() || listed) && run.output.is_none() {
                    // Its last message is the result, and is read a moment after it ends.
                    let ended = run.finished_at.as_deref();
                    let ended = ended.and_then(|at| DateTime::parse_from_rfc3339(at).ok());
                    if self.keep_answer(run, step.started_at).await? {
                        return Ok(Some(run.id.clone()));
                    }
                    if ended.is_some_and(|at| Utc::now() - at.to_utc() < ANSWER_WAIT) {
                        return Ok(Some(run.id.clone()));
                    }
                    // What it changed is there all the same.
                    let checks =
                        listed && list_step(task, step).is_some_and(|it| it.checks.is_some());
                    if step.kind.only_reads() || checks {
                        self.end(step, NO_ANSWER).await?;
                        self.ask(task, NO_ANSWER).await?;
                        return Ok(None);
                    }
                }
                let mut step = step.clone();
                step.report = run
                    .output
                    .as_deref()
                    .filter(|_| listed)
                    .map(redact_chat_content);
                self.end(&step, DONE).await?;
                self.learn(task, &step).await;
                self.move_on(task).await?;
                Ok(None)
            }
            // The next agent tries; when none is left the person is asked.
            RunStatus::Failed => {
                self.end(step, run.error.as_deref().unwrap_or("The agent failed."))
                    .await?;
                self.set(task, TaskStatus::Queued, None).await?;
                Ok(None)
            }
            RunStatus::Stopping => Ok(Some(run.id.clone())),
            RunStatus::Stopped => {
                self.end(step, "Stopped.").await?;
                let why = run.error.as_deref().unwrap_or("The step was stopped.");
                self.ask(task, why).await?;
                Ok(None)
            }
            _ if run.limit_hit => {
                self.end(step, LIMIT).await?;
                self.set(task, TaskStatus::Queued, None).await?;
                Ok(None)
            }
            // It may have taken its text already; what it asks before any work is about itself.
            RunStatus::WaitingForAgent | RunStatus::Running
                if run.needs_you.is_some()
                    && !run.saw_busy
                    && Utc::now() - step.started_at > SETUP_WAIT =>
            {
                self.end(step, NOT_SET_UP).await?;
                self.set(task, TaskStatus::Queued, None).await?;
                Ok(None)
            }
            _ => {
                let Some(why) = self.trouble(task, step, run, settings).await? else {
                    return Ok(Some(run.id.clone()));
                };
                self.end(step, &why).await?;
                self.ask(task, &why).await?;
                Ok(None)
            }
        }
    }

    /// Keeps the last message of a finished agent as what its run found. `false` when it is not
    /// in the record yet.
    async fn keep_answer(&self, run: &AutomationRun, since: DateTime<Utc>) -> Result<bool, String> {
        let mut run = run.clone();
        store(&self.db, move |db| {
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
    async fn budget(
        &self,
        task: &JakeTask,
        settings: &JakeSettings,
    ) -> Result<BudgetVerdict, String> {
        let (id, from) = (task.id.clone(), task.started_at.unwrap_or(task.created_at));
        let (task, day) = store(&self.db, move |db| {
            Ok((
                db.jake_usage(Some(&id), from)?,
                db.jake_usage(None, today(Utc::now()))?,
            ))
        })
        .await?;
        Ok(budget_verdict(
            task.input_tokens,
            day.input_tokens,
            settings,
        ))
    }

    /// Tells the person once about each figure they asked to hear about. Stops nothing.
    async fn alert(&self, tasks: &[JakeTask], settings: &JakeSettings) -> Result<(), String> {
        if settings.alerts.is_empty() {
            return Ok(());
        }
        let day = today(Utc::now());
        let weekday = day.with_timezone(&chrono::Local).weekday();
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

    /// Why a running step has to stop, in words for the person.
    async fn trouble(
        &self,
        task: &JakeTask,
        step: &JakeStepRow,
        run: &AutomationRun,
        settings: &JakeSettings,
    ) -> Result<Option<String>, String> {
        let session = run.session_id.clone();
        let did = store(&self.db, move |db| {
            db.ledger_steps(&db.ledger_conversation_for_session(&session)?)
        })
        .await?;
        let budget = self.budget(task, settings).await?;
        let verdict = step_verdict(step.started_at, Utc::now(), false, &did, budget, settings);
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

    async fn start_due(&self, settings: &JakeSettings) -> Result<(), String> {
        let tasks = store(&self.db, |db| db.jake_tasks(true)).await?;
        let due = |task: &&JakeTask| {
            task.status == TaskStatus::Queued
                || task.status == TaskStatus::Waiting && task.wait != Some(WaitReason::Approval)
        };
        if !tasks.iter().any(|task| due(&task)) {
            return Ok(());
        }
        let look = Arc::clone(&self.look);
        let mut computer = tokio::task::spawn_blocking(move || {
            let mut computer = look();
            let trees = worktrees::record_index(&worktrees::managed_root());
            let his = trees
                .values()
                .filter(|it| it.branch.starts_with("jake/") && is_there(it));
            computer.load.jake_worktrees = u32::try_from(his.count()).unwrap_or(u32::MAX);
            computer
        })
        .await
        .map_err(|error| error.to_string())?;
        let running = tasks.iter().filter(|it| it.status == TaskStatus::Running);
        computer.load.running_steps = u8::try_from(running.count()).unwrap_or(u8::MAX);
        // Oldest first.
        for task in tasks.iter().rev().filter(due) {
            if self.start_next(task, &computer, settings).await? {
                computer.load.running_steps = computer.load.running_steps.saturating_add(1);
                computer.load.jake_worktrees = computer.load.jake_worktrees.saturating_add(1);
            }
        }
        Ok(())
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
                db.list_projects()?,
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
        let load = LoadSnapshot {
            // A step in a folder he already has needs no other.
            jake_worktrees: if tree.is_some() {
                0
            } else {
                computer.load.jake_worktrees
            },
            ..computer.load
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
        match self.budget(task, settings).await? {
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
        // Which agents a WSL distribution has is seen when one starts there.
        let in_wsl = at
            .as_ref()
            .is_some_and(|it| noyce_core::wsl::distro_of(it).is_some());
        // The limits are those of the account there.
        let home = projects.iter().find(|it| it.id == task.project_id);
        let place = at.as_deref().or(home.map(|it| it.repo_root.as_str()));
        let origin = place.map_or_else(String::new, noyce_core::quota::workspace_origin);
        let quotas = limits::of(quotas, &origin);
        let agents = if in_wsl {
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
                    "{} cannot do this on this computer. Name another agent, or install it and sign in.",
                    noyce_core::effort::agent_name(it)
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
        let choice =
            limits::choose(&self.db, &usable, model.as_deref(), &quotas, &policy, now).await;
        let (agent, model) = match choice {
            Ok(choice) => (choice.agent, choice.model),
            Err(resumes_at) => {
                let new = !matches!(task.wait, Some(WaitReason::Quota { .. }));
                wait(WaitReason::Quota { resumes_at }).await?;
                if let Some(agent) = named.filter(|_| new && listed.is_some()) {
                    let why = used_up(agent, resumes_at);
                    tell(&self.db, task, BriefKind::ApprovalWaiting, &why).await?;
                }
                return Ok(false);
            }
        };
        // Once there is work, its folder says where it belongs, also when the project is gone.
        let of_task = |it: noyce_core::Project| (it.id == task.project_id).then_some(it.repo_root);
        let Some(folder) = at.or_else(|| projects.into_iter().find_map(of_task)) else {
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
        let mut ticket = Ticket {
            key: task.ticket_key.clone(),
            title: task.title.clone(),
            body: task.body.clone(),
            url: task.url.clone(),
            said: said.unwrap_or_default(),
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
        let access = if kind.only_reads() {
            "read"
        } else {
            "commands"
        };
        let mut prompt = match listed {
            Some(step) => {
                let chat = match &step.from_chat {
                    Some(chat) => match super::chats::last_words(&self.db, chat).await {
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
            worktree_of: tree.map(|tree| tree.session_id),
            continues: made
                .filter(|it| it.agent.as_ref() == Some(&agent))
                .filter(|_| !tried.iter().any(|it| went_on(it)))
                .and_then(|it| it.run_id.clone()),
            review,
            ..RunRequest::default()
        };
        let row = JakeStepRow {
            kind,
            seq,
            place: nth,
            round,
            ..JakeStepRow::default()
        };
        let begun = self.launch(task, row, request).await?;
        if begun
            && !steps
                .iter()
                .any(|it| Some(it.started_at) >= task.started_at)
        {
            self.on_it(task, &agent).await?;
        }
        Ok(begun)
    }

    /// Tells the person who works on a task. It is news only for the conversation: nothing waits
    /// for them, so it is put away at once.
    async fn on_it(&self, task: &JakeTask, agent: &str) -> Result<(), String> {
        let (id, agent) = (task.id.clone(), agent.to_owned());
        let who = store(&self.db, move |db| {
            Ok(crate::commit_writer::agent_name(db, &agent))
        })
        .await?;
        tell(&self.db, task, BriefKind::Working, &who).await?;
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
        request: RunRequest,
    ) -> Result<bool, String> {
        let db = self.db.lock().await;
        let text = |error: Error| error.to_string();
        let Some(mut now) = db.jake_task(&task.id).map_err(text)? else {
            return Ok(false);
        };
        if now.status != task.status {
            return Ok(false);
        }
        let (id, agent) = (request.event_key.clone(), request.agent.clone());
        let model = request.model.clone();
        // If Noyce stops before the task is saved, the run belongs to nothing and is stopped.
        let run = runs::enqueue(&db, request, None)?;
        runs::start_without_approval(&db, &run.id)?;
        db.jake_add_session(&run.session_id, Some(&task.id), "step", &agent)
            .map_err(text)?;
        db.jake_save_step(&JakeStepRow {
            id,
            task_id: task.id.clone(),
            agent: Some(agent),
            model,
            run_id: Some(run.id.clone()),
            chat: Some(run.session_id.clone()),
            started_at: Utc::now(),
            ..step
        })
        .map_err(text)?;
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

    async fn end(&self, step: &JakeStepRow, verdict: &str) -> Result<(), String> {
        let mut step = step.clone();
        step.finished_at = Some(Utc::now());
        step.state = StepState::Done;
        step.verdict = Some(redact_chat_content(verdict));
        store(&self.db, move |db| db.jake_save_step(&step)).await
    }

    async fn set(
        &self,
        task: &JakeTask,
        status: TaskStatus,
        wait: Option<WaitReason>,
    ) -> Result<bool, String> {
        set(&self.db, task, status, wait).await
    }

    async fn ask(&self, task: &JakeTask, why: &str) -> Result<(), String> {
        ask(&self.db, task, why).await
    }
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
    let mut event = super::watch::event(
        EventSource::Local,
        EventKind::ApprovalWaiting,
        &task.id,
        &task.name(),
        Utc::now(),
    );
    event.payload_redacted = redact_chat_content(text);
    let id = task.id.clone();
    store(db, move |db| {
        if let Some(event) = db.jake_insert_event(&event)? {
            db.jake_add_brief_item(event, kind, Some(&id), Utc::now())?;
        }
        Ok(())
    })
    .await
}

fn is_done(step: &JakeStepRow) -> bool {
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
fn used_up(agent: &str, back: Option<DateTime<Utc>>) -> String {
    let name = noyce_core::effort::agent_name(agent);
    let back = back.map(|at| at.with_timezone(&chrono::Local).format("%A at %H:%M"));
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

/// The person decided about a check that did not say yes: one `more` round, or on without it.
pub(crate) fn go_on(db: &Database, id: &str, more: bool, now: DateTime<Utc>) -> Result<(), String> {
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
        open.verdict = Some("Given to somebody else.".to_owned());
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
    let of = |step: &JakeStepRow| worktrees::load_record(&root, step.run_id.as_deref()?);
    steps.iter().filter_map(of).find(is_there)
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
        match worktrees::create_from(&root, repo, session, Some(&name), base).await {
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
