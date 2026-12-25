//! A list of steps on two computers, end to end: Jake on this one, and a second one the test makes
//! up, with its own database and clone. The test can cut the line between them.

use super::engine::{Computer, Engine, name_another, start_task};
use super::engine_tests::log;
use super::far::Reach;
use super::guest::{self, Host};
use super::guest_tests::{Db, all, clones, folder, host, knows, queued, sent, sh};
use super::outbox::Outbox;
use crate::automation_runs::{self as runs, AutomationRun, RunStatus};
use crate::integration_tools::Apis;
use chrono::{Duration, Utc};
use noyce_core::jake::{
    BriefKind, EventSource, JakeMachine, JakeSettings, LoadSnapshot, TaskStatus, Template,
    WaitReason, Wanted, WantedStep,
};
use noyce_store::{JakeStepRow, JakeTask};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const ALL: &[&str] = &["codex", "antigravity"];
const NO: &str = "The empty cart crashes.\nVERDICT: changes needed";

/// The line to the other computer.
const UP: u8 = 0;
const DOWN: u8 = 1;
/// It takes what is sent, but its answer is lost.
const MUTE: u8 = 2;

struct Two {
    home: tempfile::TempDir,
    id: String,
    here: Db,
    mini: Db,
    line: Arc<AtomicU8>,
    engine: Engine,
}

fn on(agent: &str, computer: Option<&str>, changes: bool, checks: Option<u32>) -> WantedStep {
    WantedStep {
        what: format!("What {agent} does"),
        agent: Some(agent.into()),
        on: computer.map(str::to_owned),
        changes,
        checks,
        ..WantedStep::default()
    }
}

fn engine(here: &Db, mini: &Db, there: &Host, line: &Arc<AtomicU8>) -> Engine {
    let (mini, there, line) = (mini.clone(), there.clone(), line.clone());
    let reach: Reach = Arc::new(move |machine, ask| {
        assert_eq!(machine.name, "Mac mini");
        let (mini, there, line) = (mini.clone(), there.clone(), line.clone());
        Box::pin(async move {
            let away = || Err("Mac mini does not answer.".to_owned());
            if line.load(Ordering::SeqCst) == DOWN {
                return away();
            }
            let said = guest::asked(&mini, &there, &sent(&ask)).await;
            // As it comes over the line.
            let said = serde_json::from_value(serde_json::to_value(said).unwrap()).unwrap();
            if line.load(Ordering::SeqCst) == MUTE {
                away()
            } else {
                Ok(said)
            }
        })
    });
    let look = || Computer {
        load: LoadSnapshot::default(),
        agents: ALL.to_vec(),
    };
    let outbox = Outbox::new(here.clone(), "no-gh", Apis::live());
    Engine::on(here.clone(), look, outbox).reaching(reach)
}

/// `name` keeps the folders of one test apart from those of the others.
async fn two(name: &str, there: &Host, steps: Vec<WantedStep>) -> Two {
    let home = clones();
    let (here, mini) = (
        knows(&home.path().join("here")),
        knows(&home.path().join("there")),
    );
    let machine = |id: &str, name: &str| JakeMachine {
        id: id.into(),
        name: name.into(),
    };
    let settings = JakeSettings {
        enabled: true,
        machines: vec![
            machine("laptop", &crate::bot_lease::machine_name()),
            machine("mini", "Mac mini"),
        ],
        ..JakeSettings::default()
    };
    let id = format!("{name}-{}", std::process::id());
    let now = Utc::now();
    let task = JakeTask {
        id: id.clone(),
        source: EventSource::Local,
        external_id: id.clone(),
        project_id: "p".into(),
        repo: None,
        ticket_key: id.clone(),
        title: "Fix export".into(),
        body: "First this, then that".into(),
        url: None,
        template: Template::ImplementOnly,
        status: TaskStatus::Queued,
        wait: None,
        branch: None,
        auto_started_at: None,
        started_at: Some(now),
        wanted: Some(Wanted {
            said: Some("First this, then that".into()),
            steps,
            ..Wanted::default()
        }),
        created_at: now,
        updated_at: now,
    };
    for db in [&here, &mini] {
        let db = db.lock().await;
        db.jake_set_settings(&settings).unwrap();
    }
    here.lock().await.jake_save_task(&task).unwrap();
    let line = Arc::new(AtomicU8::new(UP));
    let engine = engine(&here, &mini, there, &line);
    let two = Two {
        home,
        id,
        here,
        mini,
        line,
        engine,
    };
    two.tick().await;
    two
}

impl Two {
    async fn tick(&self) {
        self.engine.tick().await.unwrap();
        self.engine.settled().await;
    }
    fn line(&self, how: u8) {
        self.line.store(how, Ordering::SeqCst);
    }
    /// Noyce closes here and opens again.
    async fn restart(&mut self, there: &Host) {
        self.engine = engine(&self.here, &self.mini, there, &self.line);
        self.tick().await;
    }
    /// The other computer gets his tasks as they are now, as it does every few seconds.
    async fn sync(&self) {
        let rows = self.here.lock().await.jake_rows().unwrap();
        for (key, row) in rows {
            let row = row.as_object().unwrap();
            self.mini.lock().await.jake_put_row(&key, row).unwrap();
        }
        guest::tidy(&self.mini).await;
    }
    async fn task(&self) -> JakeTask {
        let db = self.here.lock().await;
        db.jake_task(&self.id).unwrap().unwrap()
    }
    fn named(&self, name: &str) -> String {
        format!("{}-{name}", self.id)
    }
    async fn other(&self, name: &str) -> JakeTask {
        let db = self.here.lock().await;
        db.jake_task(&self.named(name)).unwrap().unwrap()
    }
    /// The person asks for something else meanwhile.
    async fn more(&self, name: &str, steps: Vec<WantedStep>) {
        let id = self.named(name);
        let now = Utc::now();
        let task = JakeTask {
            external_id: id.clone(),
            ticket_key: id.clone(),
            id,
            status: TaskStatus::Queued,
            wait: None,
            branch: None,
            started_at: Some(now),
            wanted: Some(Wanted {
                steps,
                ..Wanted::default()
            }),
            created_at: now,
            updated_at: now,
            ..self.task().await
        };
        self.here.lock().await.jake_save_task(&task).unwrap();
        self.tick().await;
    }
    async fn steps(&self) -> Vec<JakeStepRow> {
        self.here.lock().await.jake_steps(&self.id).unwrap()
    }
    async fn asked(&self) -> Vec<String> {
        let items = self.here.lock().await.jake_brief_items(false).unwrap();
        items
            .into_iter()
            .filter(|it| it.kind == BriefKind::ApprovalWaiting)
            .map(|it| it.event.payload_redacted)
            .collect()
    }
    /// The newest run of `db` ends. `made`: a file its agent wrote.
    async fn ends(&self, db: &Db, report: &str, made: Option<&str>) -> AutomationRun {
        let mut run = queued(db).await;
        if let Some(made) = made {
            std::fs::write(self.place(&run).await.join(made), "x\n").unwrap();
        }
        run.status = RunStatus::Completed;
        run.output = Some(report.into());
        runs::save_one(&*db.lock().await, &run).unwrap();
        self.tick().await;
        run
    }
    /// The folder of a run. On this computer the run loop would have made it.
    async fn place(&self, run: &AutomationRun) -> PathBuf {
        if run.request.worktree_of.is_some() {
            return folder(run);
        }
        let branch = run.request.branch.as_deref().unwrap();
        let repo = Path::new(&run.request.repo);
        let tree = super::engine::new_worktree(repo, &run.session_id, branch);
        tree.await.unwrap().path.into()
    }
}

#[tokio::test]
async fn two_computers_work_in_order_and_the_work_comes_back() {
    let two = two(
        "order",
        &host(ALL),
        vec![
            on("codex", None, false, None),
            on("antigravity", Some("the Mac mini"), true, None),
            on("codex", None, false, Some(2)),
        ],
    )
    .await;
    assert!(all(&two.mini).await.is_empty());
    two.ends(&two.here, "The plan forgets empty carts.", None)
        .await;
    let build = queued(&two.mini).await;
    assert_eq!(build.request.agent, "antigravity");
    assert!(
        build
            .request
            .prompt
            .contains("The plan forgets empty carts.")
    );
    assert!(build.request.prompt.contains("First this, then that"));
    let row = two.steps().await.pop().unwrap();
    assert_eq!(row.machine_id.as_deref(), Some("mini"));
    assert_eq!(row.chat.as_deref(), Some(build.session_id.as_str()));
    two.tick().await;
    assert_eq!(all(&two.here).await.len(), 1, "one step at a time");

    two.ends(&two.mini, "Built.", Some("built")).await;
    two.tick().await;
    let check = queued(&two.here).await;
    assert_eq!(check.request.agent, "codex");
    assert!(check.request.prompt.contains("Built."));
    assert!(folder(&check).join("built").is_file(), "the work is here");
    two.ends(&two.here, "VERDICT: ok", None).await;
    assert_eq!(two.task().await.status, TaskStatus::Drafted);
    assert_eq!(two.asked().await, [""; 0]);

    let there = folder(&build);
    assert!(there.is_dir());
    let over = JakeTask {
        status: TaskStatus::Cancelled,
        ..two.task().await
    };
    two.here.lock().await.jake_save_task(&over).unwrap();
    two.sync().await;
    assert!(!there.exists(), "no folder is left on the other computer");
    let origin = two.home.path().join("origin");
    assert_eq!(sh(&origin, &["branch"]), "* main", "nothing was pushed");
}

/// "Do this on the laptop while you do that on the Mac mini."
#[tokio::test]
async fn each_computer_has_its_own_room_so_two_tasks_run_side_by_side() {
    let mini_only = || vec![on("codex", Some("Mac mini"), true, None)];
    let two = two("side", &host(ALL), mini_only()).await;
    let first = queued(&two.mini).await;

    two.more("here", vec![on("codex", None, true, None)]).await;
    two.more("later", mini_only()).await;
    let here = queued(&two.here).await;
    assert_eq!(here.request.source_id, two.named("here"));
    assert_eq!(all(&two.mini).await.len(), 1, "one at a time there too");
    let later = two.other("later").await;
    assert_eq!(later.wait, Some(WaitReason::Concurrency));
    assert_eq!(two.task().await.status, TaskStatus::Running);

    // One that ends makes room on its own computer, and on no other.
    two.more("last", vec![on("codex", None, true, None)]).await;
    assert_eq!(
        two.ends(&two.mini, "Built.", Some("built")).await.id,
        first.id
    );
    two.tick().await;
    assert_eq!(all(&two.mini).await.len(), 2);
    assert_eq!(all(&two.here).await.len(), 1);
    let last = two.other("last").await;
    assert_eq!(last.wait, Some(WaitReason::Concurrency));
}

#[tokio::test]
async fn one_that_goes_away_halfway_is_waited_for_and_the_person_is_told_once() {
    let steps = vec![
        on("antigravity", Some("Mac mini"), true, None),
        on("codex", None, true, None),
    ];
    let two = two("away", &host(ALL), steps).await;
    queued(&two.mini).await;
    two.tick().await;
    two.line(DOWN);
    two.tick().await;
    assert_eq!(two.task().await.status, TaskStatus::Running);
    assert_eq!(two.asked().await, [""; 0], "not at once");
    let step = two.steps().await.pop().unwrap().id;
    two.engine
        .lost_since(&step, Utc::now() - Duration::minutes(11));
    two.tick().await;
    two.tick().await;
    let asked = two.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("Mac mini") && asked[0].contains("ten minutes"));
    // It went on there meanwhile.
    let run = two.ends(&two.mini, "Built.", Some("built")).await;
    assert_eq!(two.steps().await.len(), 1);
    two.line(UP);
    two.tick().await;
    two.tick().await;
    assert!(folder(&queued(&two.here).await).join("built").is_file());
    assert_eq!(all(&two.mini).await.len(), 1);
    assert_eq!(all(&two.mini).await[0].id, run.id);
}

#[tokio::test]
async fn a_step_given_to_another_computer_ends_on_the_first_and_is_not_mixed_in() {
    let steps = vec![on("codex", Some("Mac mini"), true, None)];
    let two = two("other", &host(ALL), steps).await;
    let first = queued(&two.mini).await;
    std::fs::write(folder(&first).join("half"), "x\n").unwrap();
    two.tick().await;
    two.line(DOWN);
    two.tick().await;
    let other = WantedStep {
        on: Some(crate::bot_lease::machine_name()),
        ..WantedStep::default()
    };
    name_another(
        &*two.here.lock().await,
        &two.id,
        Some(1),
        &other,
        Utc::now(),
    )
    .unwrap();
    two.tick().await;
    let second = queued(&two.here).await;
    let place = two.place(&second).await;
    assert!(!place.join("half").exists());
    two.line(UP);
    two.sync().await;
    assert!(!all(&two.mini).await[0].status.active());
    assert!(folder(&first).join("half").is_file(), "it stays there");
    two.ends(&two.here, "Built.", None).await;
    assert_eq!(two.task().await.status, TaskStatus::Drafted);
}

#[tokio::test]
async fn after_a_restart_he_asks_by_id_and_starts_nothing_twice() {
    let there = host(ALL);
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
        on("codex", None, true, None),
    ];
    let mut two = two("restart", &there, steps).await;
    // Between two steps.
    let mut run = queued(&two.here).await;
    run.status = RunStatus::Completed;
    run.output = Some("Fine.".into());
    runs::save_one(&*two.here.lock().await, &run).unwrap();
    two.restart(&there).await;
    queued(&two.mini).await;
    // While one runs.
    two.restart(&there).await;
    two.restart(&there).await;
    assert_eq!(all(&two.mini).await.len(), 1);
    two.ends(&two.mini, "Built.", None).await;
    two.tick().await;
    assert_eq!(two.steps().await.len(), 3);
}

#[tokio::test]
async fn a_restart_while_a_step_is_sent_starts_it_once() {
    let there = host(ALL);
    let steps = vec![on("codex", Some("Mac mini"), true, None)];
    // It arrived, and only the answer is missing.
    let mut one = two("sent", &there, steps.clone()).await;
    let step = one.steps().await.pop().unwrap();
    queued(&one.mini).await;
    let back = JakeStepRow {
        state: noyce_core::jake::StepState::Sending,
        run_id: None,
        chat: None,
        ..step.clone()
    };
    one.here.lock().await.jake_save_step(&back).unwrap();
    one.restart(&there).await;
    let now = one.steps().await;
    assert_eq!((now.len(), all(&one.mini).await.len()), (1, 1));
    assert_eq!(now[0].state, noyce_core::jake::StepState::Running);
    assert_eq!(now[0].chat, step.chat);

    // It never arrived.
    let mut none = two("unsent", &there, steps).await;
    queued(&none.mini).await;
    runs::save(&*none.mini.lock().await, &[]).unwrap();
    let unsent = JakeStepRow {
        state: noyce_core::jake::StepState::Sending,
        ..none.steps().await.pop().unwrap()
    };
    none.here.lock().await.jake_save_step(&unsent).unwrap();
    none.restart(&there).await;
    none.tick().await;
    assert_eq!(all(&none.mini).await.len(), 1);
    assert_eq!(none.steps().await.len(), 2);
    assert_eq!(none.task().await.status, TaskStatus::Running);
}

#[tokio::test]
async fn an_answer_that_is_lost_is_asked_for_again() {
    let steps = vec![
        on("codex", None, false, None),
        on("codex", Some("Mac mini"), true, None),
    ];
    let two = two("mute", &host(ALL), steps).await;
    two.line(MUTE);
    two.ends(&two.here, "Fine.", None).await;
    assert_eq!(two.task().await.wait, Some(WaitReason::Machine));
    two.line(UP);
    two.tick().await;
    two.tick().await;
    assert_eq!(all(&two.mini).await.len(), 1);
}

#[tokio::test]
async fn a_check_that_fails_twice_goes_back_to_the_same_chat_there() {
    let steps = vec![
        on("antigravity", Some("Mac mini"), true, None),
        on("codex", None, false, Some(1)),
    ];
    let two = two("twice", &host(ALL), steps).await;
    let first = two.ends(&two.mini, "Built.", Some("built")).await;
    two.tick().await;
    two.ends(&two.here, NO, None).await;
    let again = queued(&two.mini).await;
    assert_eq!(again.request.continues.as_ref(), Some(&first.id));
    assert!(again.request.prompt.contains("empty cart"));
    assert_eq!(folder(&again), folder(&first));
    two.ends(&two.mini, "Fixed.", Some("fixed")).await;
    two.tick().await;
    assert!(folder(&queued(&two.here).await).join("fixed").is_file());
    two.ends(&two.here, NO, None).await;
    assert_eq!(two.task().await.wait, Some(WaitReason::Approval));
    let asked = two.asked().await;
    assert!(asked[0].contains("One more round"), "{asked:?}");
    assert_eq!(all(&two.mini).await.len(), 2);
}

#[tokio::test]
async fn what_is_ready_is_told_in_the_words_of_who_did_it_last() {
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
    ];
    let two = two("told", &host(ALL), steps).await;
    two.ends(&two.here, "The plan is fine.", None).await;
    two.ends(&two.mini, "The export is built.", Some("built"))
        .await;
    two.tick().await;
    let mut told = String::new();
    for _ in 0..200 {
        let items = two.here.lock().await.jake_brief_items(false).unwrap();
        if let Some(it) = items.iter().find(|it| it.kind == BriefKind::DraftReady) {
            told.clone_from(&it.event.payload_redacted);
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(told.contains("The export is built."), "{told}");
}

#[tokio::test]
async fn a_failure_there_names_that_computer() {
    let steps = vec![on("antigravity", Some("Mac mini"), true, None)];
    let two = two("failed", &host(ALL), steps).await;
    for _ in 0..4 {
        if !two.asked().await.is_empty() {
            break;
        }
        let mut run = queued(&two.mini).await;
        run.status = RunStatus::Failed;
        run.error = Some("Antigravity is signed out on this computer. Sign in.".into());
        runs::save_one(&*two.mini.lock().await, &run).unwrap();
        two.tick().await;
    }
    let asked = two.asked().await;
    assert!(asked[0].contains("signed out on Mac mini"), "{asked:?}");
}

#[tokio::test]
async fn a_used_up_plan_there_is_waited_for_and_said_with_its_time() {
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
    ];
    let two = two("plan", &host(ALL), steps).await;
    let now = Utc::now();
    let reading = noyce_core::QuotaSnapshot {
        provider: "antigravity".into(),
        limit_id: "antigravity".into(),
        window: noyce_core::QuotaWindow::FiveHour,
        used_pct: 100.0,
        resets_at: Some(now + Duration::hours(2)),
        plan: None,
        basis: noyce_core::TrustLevel::Exact,
        observed_at: now,
        origin: String::new(),
    };
    let mut db = two.mini.lock().await;
    db.commit_batch(&[], &[], &[], &[], &[reading], &log("limits"))
        .unwrap();
    drop(db);
    two.ends(&two.here, "Fine.", None).await;
    two.tick().await;
    let wait = two.task().await.wait;
    assert!(matches!(
        wait,
        Some(WaitReason::Quota {
            resumes_at: Some(_)
        })
    ));
    let asked = two.asked().await;
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("Antigravity") && asked[0].contains("until"));
    assert!(all(&two.mini).await.is_empty(), "nobody else is taken");
}

#[tokio::test]
async fn a_plan_there_that_is_not_used_up_does_what_it_was_named_for() {
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
    ];
    let two = two("plan", &host(ALL), steps).await;
    let now = Utc::now();
    let reading = noyce_core::QuotaSnapshot {
        provider: "antigravity".into(),
        limit_id: "antigravity".into(),
        window: noyce_core::QuotaWindow::FiveHour,
        used_pct: 90.0,
        resets_at: Some(now + Duration::hours(2)),
        plan: None,
        basis: noyce_core::TrustLevel::Exact,
        observed_at: now,
        origin: String::new(),
    };
    let mut db = two.mini.lock().await;
    db.commit_batch(&[], &[], &[], &[], &[reading], &log("limits"))
        .unwrap();
    drop(db);
    two.ends(&two.here, "Fine.", None).await;
    two.tick().await;
    assert_eq!(all(&two.mini).await.len(), 1, "{:?}", two.asked().await);
}

#[tokio::test]
async fn what_is_missing_anywhere_is_said_before_the_first_step() {
    let there = host(&["codex"]);
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
    ];
    let two = two("missing", &there, steps).await;
    assert!(all(&two.here).await.is_empty(), "nothing begins");
    let asked = two.asked().await;
    assert!(
        asked[0].contains("antigravity is not signed in"),
        "{asked:?}"
    );
    // The project is not there either.
    let gone = noyce_store::Database::open_in_memory().unwrap();
    *two.mini.lock().await = gone;
    start_task(&*two.here.lock().await, &two.id, Utc::now()).unwrap();
    two.tick().await;
    let asked = two.asked().await;
    assert!(
        asked.iter().any(|it| it.contains("no folder of shop")),
        "{asked:?}"
    );
    // Or the computer is off.
    two.line(DOWN);
    start_task(&*two.here.lock().await, &two.id, Utc::now()).unwrap();
    two.tick().await;
    let asked = two.asked().await;
    assert!(
        asked.iter().any(|it| it.contains("does not answer")),
        "{asked:?}"
    );
    assert!(all(&two.here).await.is_empty());
}

impl Two {
    /// The rows of the message: who, where, how it stands.
    async fn rows(&self) -> Vec<[String; 3]> {
        let task = self.task().await;
        let steps = self.steps().await;
        let rows = super::steps::shown(&*self.here.lock().await, &task, &steps);
        let part = |it: &serde_json::Value, key: &str| it[key].as_str().unwrap().to_owned();
        rows.iter()
            .map(|it| [part(it, "who"), part(it, "on"), part(it, "how")])
            .collect()
    }
}

#[tokio::test]
async fn the_message_says_who_where_and_how_each_step_stands() {
    let steps = vec![
        on("codex", None, false, None),
        on("antigravity", Some("Mac mini"), true, None),
        on("codex", None, false, Some(2)),
    ];
    let two = two("rows", &host(ALL), steps).await;
    let me = crate::bot_lease::machine_name();
    let row = |who: &str, on: &str, how: &str| [who.to_owned(), on.to_owned(), how.to_owned()];
    let rows = |how: [&str; 3]| {
        [
            row("Codex", &me, how[0]),
            row("Antigravity", "Mac mini", how[1]),
            row("Codex", &me, how[2]),
        ]
    };
    assert_eq!(two.rows().await, rows(["working", "next", "next"]));
    two.ends(&two.here, "It forgets empty carts.", None).await;
    assert_eq!(two.rows().await, rows(["done", "working", "next"]));
    two.ends(&two.mini, "Built.", None).await;
    two.tick().await;
    assert_eq!(two.rows().await, rows(["done", "done", "working"]));
    two.ends(&two.here, NO, None).await;
    two.tick().await;
    assert_eq!(two.rows().await, rows(["done", "working", "changes"]));
    two.ends(&two.mini, "Fixed.", None).await;
    two.tick().await;
    two.ends(&two.here, NO, None).await;
    assert_eq!(two.rows().await, rows(["done", "done", "asks"]));
}

#[tokio::test]
async fn a_phone_does_not_read_the_chat_of_a_step_that_is_not_shared() {
    let two = two("phone", &host(ALL), vec![on("codex", None, true, None)]).await;
    let run = queued(&two.here).await;
    let step = two.steps().await.pop().unwrap();
    let reach = two.engine.reach();
    let ask = async |phone: bool| {
        let request = json!({"type": "sessions"});
        super::steps::chat(&two.here, &reach, &step.id, request, phone).await
    };
    let no = ask(true).await.unwrap_err();
    assert!(no.contains("not shown on your phone"), "{no}");
    assert!(ask(false).await.is_ok(), "the person sits at it");
    let db = two.here.lock().await;
    db.set_conversation_remote_exposed(&run.session_id, true)
        .unwrap();
    drop(db);
    assert!(ask(true).await.is_ok());
}

#[tokio::test]
async fn a_chat_on_another_computer_is_read_over_the_link_and_only_that_one() {
    let steps = vec![on("codex", Some("Mac mini"), true, None)];
    let two = two("chat", &host(ALL), steps).await;
    let run = queued(&two.mini).await;
    two.tick().await;
    let step = two.steps().await.pop().unwrap();
    super::engine_tests::wrote(
        &mut *two.mini.lock().await,
        &run,
        "I build it now.",
        noyce_core::SessionState::Thinking,
    );
    let mine = AutomationRun {
        id: "private".into(),
        session_id: "mine".into(),
        ..run.clone()
    };
    let idle = noyce_core::SessionState::Idle;
    super::engine_tests::wrote(&mut *two.mini.lock().await, &mine, "Mine", idle);
    // As the run loop does when the agent starts.
    let show = async |on: bool| {
        let db = two.mini.lock().await;
        db.set_conversation_remote_exposed(&run.session_id, on)
            .unwrap();
    };
    show(true).await;
    let reach = two.engine.reach();
    let ask = async |request: Value| {
        let reply = super::steps::chat(&two.here, &reach, &step.id, request, false).await;
        reply.map(|it| it["reply"].clone())
    };
    // What the app's own chat screen asks for, about that chat.
    let listed = ask(json!({"type": "sessions"})).await.unwrap();
    assert_eq!(listed["sessions"].as_array().unwrap().len(), 1);
    let id = listed["sessions"][0]["id"].clone();
    let read = ask(json!({"type": "chat", "session_id": id, "limit": 50})).await;
    assert_eq!(read.unwrap()["events"][0]["content"], "I build it now.");
    // Nothing about another chat there, and nothing that is not about a chat.
    for request in [
        json!({"type": "chat", "session_id": "codex:private"}),
        json!({"type": "chat"}),
        json!({"type": "chat_queue_list", "session_id": id, "main_id": "codex:private"}),
        json!({"type": "terminal_input", "session_id": id, "data": "x"}),
        json!({"type": "chat_controls", "session_id": id, "permission_mode": "bypass"}),
        json!({"type": "launch", "agent": "codex"}),
    ] {
        assert!(ask(request.clone()).await.is_err(), "{request}");
    }
    // Refused before anything is looked up or sent.
    let far = json!({"type":"jake","op":"step_chat","step":"none","request":{"type":"launch"}});
    let no = crate::remote::dispatch(&two.here, far).await;
    assert!(
        no["message"]
            .as_str()
            .unwrap()
            .contains("the computer the chat is on"),
        "{no}"
    );
    // Only chats of Jake's steps, by the step.
    let other = super::guest::Ask::Chat {
        id: run.session_id.clone(),
        request: json!({"type": "sessions"}),
    };
    let said = guest::asked(&two.mini, &host(ALL), &sent(&other)).await;
    assert!(matches!(said, guest::Said::No { .. }));
    // Taken off Remote on its own computer, it stays there.
    show(false).await;
    for request in [
        json!({"type": "sessions"}),
        json!({"type": "chat", "session_id": id}),
        json!({"type": "prompt", "session_id": id, "text": "Go on"}),
    ] {
        let no = ask(request).await.unwrap_err();
        assert!(no.contains("not shown on your phone"), "{no}");
    }
    show(true).await;
    assert!(ask(json!({"type": "sessions"})).await.is_ok());
    two.line(DOWN);
    let away = ask(json!({"type": "sessions"})).await;
    assert!(away.unwrap_err().contains("Mac mini"));
}
