//! Tests of the runner with a stand-in for the agent, its daemon and the registry.

use std::collections::BTreeMap;
use std::sync::Mutex;

use super::*;

const KEY: &str = r"HKCU\Software\Noyce test";

/// What the stand-in agent does with its folder, and whether it ever ends.
type Work = fn(&Start<'_>);

struct Fake {
    work: Work,
    ends: bool,
    /// The routines a finished run leaves.
    leaves: Option<fn(&Path) -> String>,
    /// Fails to start.
    broken: bool,
    /// From its second look on, the agent waits at a question in its own terminal.
    asks: bool,
    registry: Mutex<BTreeMap<String, u32>>,
    /// Every chat started: its folder and the routines it got.
    started: Mutex<Vec<(PathBuf, String, Option<String>)>>,
}

impl Fake {
    fn new(work: Work) -> Self {
        Self {
            work,
            ends: true,
            leaves: None,
            broken: false,
            asks: false,
            registry: Mutex::default(),
            started: Mutex::default(),
        }
    }

    fn folders(&self) -> Vec<PathBuf> {
        let started = self.started.lock().expect("started");
        started.iter().map(|(work, ..)| work.clone()).collect()
    }
}

struct FakeChat {
    looks: u32,
    ends: bool,
    asks: bool,
    routines: Option<String>,
}

const ASKED: &str = "It asked in its own terminal.";

impl Chat for FakeChat {
    async fn look(&mut self) -> Result<Look, Error> {
        self.looks += 1;
        Ok(Look {
            working: !self.ends || self.looks < 3,
            answered: u32::from(self.looks == 1),
            asks: (self.asks && self.looks > 1).then(|| ASKED.to_owned()),
        })
    }

    async fn used(&mut self, _save_as: Option<&str>) -> Result<Used, Error> {
        Ok(Used {
            tokens: Some(SessionTokens {
                calls: 2,
                input: 30,
                output: 4,
                trust: TrustLevel::Exact,
            }),
            steps: 5,
            routines: self.routines.clone(),
            ..Used::default()
        })
    }
}

impl Launcher for Fake {
    type Chat = FakeChat;

    async fn start(&self, start: Start<'_>) -> Result<FakeChat, Error> {
        self.started.lock().expect("started").push((
            start.work.to_path_buf(),
            start.prompt.to_owned(),
            start.routines.map(str::to_owned),
        ));
        if self.broken {
            return Err(Error::Agent("It did not start.".to_owned()));
        }
        (self.work)(&start);
        Ok(FakeChat {
            looks: 0,
            ends: self.ends,
            asks: self.asks,
            routines: self.leaves.map(|leaves| leaves(start.work)),
        })
    }

    fn limits(&self) -> Limits {
        Limits {
            quiet: Duration::from_millis(20),
            longest: Duration::from_millis(200),
            tick: Duration::from_millis(1),
        }
    }

    fn open_app(&self, _app: &str, _args: &[String]) -> Result<Option<Child>, Error> {
        Ok(None)
    }

    fn registry(&self, _key: &str, name: &str) -> Result<Option<u32>, Error> {
        Ok(self.registry.lock().expect("registry").get(name).copied())
    }

    fn set_registry(&self, _key: &str, name: &str, value: Option<u32>) -> Result<(), Error> {
        let mut registry = self.registry.lock().expect("registry");
        match value {
            Some(value) => registry.insert(name.to_owned(), value),
            None => registry.remove(name),
        };
        Ok(())
    }

    fn window_titled(&self, _app: &str, _text: &str) -> Result<bool, Error> {
        Ok(true)
    }
}

/// A case whose file starts as `old` and must hold `new` afterwards.
fn case(checks: Vec<Check>) -> DesktopCase {
    DesktopCase {
        id: "note".into(),
        suite: Suite::Waa40,
        upstream_id: String::new(),
        app: "notepad.exe".into(),
        instruction: r"Write new into {work}\in\note.txt.".into(),
        setup: vec![
            SetupStep::WriteFile {
                path: "{work}/in/note.txt".into(),
                text: "old".into(),
            },
            SetupStep::Launch {
                app: "notepad.exe".into(),
                args: vec!["{work}/in/note.txt".into()],
            },
        ],
        checks,
        human_steps: Some(3),
        small: false,
    }
}

fn holds(text: &str) -> Check {
    Check::FileContains {
        path: "{work}/in/note.txt".into(),
        text: text.into(),
    }
}

fn writes_new(start: &Start<'_>) {
    let note = start.work.join("in").join("note.txt");
    assert_eq!(std::fs::read_to_string(&note).expect("set up"), "old");
    std::fs::write(note, "\u{feff}a new\r\nline\r\n").expect("write");
}

fn temp_home() -> tempfile::TempDir {
    tempfile::tempdir().expect("home")
}

#[tokio::test]
async fn run_case_applies_setup_and_checks() {
    let home = temp_home();
    let fake = Fake::new(writes_new);
    let right = case(vec![
        holds("new"),
        Check::FileEquals {
            path: "{work}/in/note.txt".into(),
            text: "a new\nline".into(),
        },
    ]);
    let done = run_case(&right, Arm::TreeBatch, "codex", home.path(), &fake)
        .await
        .expect("run");
    assert!(done.success);
    assert_eq!(done.ended_early, None);
    assert_eq!(
        (done.model_calls, done.input_tokens, done.output_tokens),
        (Some(2), Some(30), Some(4))
    );
    assert_eq!((done.agent_steps, done.approvals), (5, 1));
    let wrong = case(vec![holds("something else")]);
    let done = run_case(&wrong, Arm::TreeBatch, "codex", home.path(), &fake)
        .await
        .expect("run");
    assert!(!done.success);

    let started = fake.started.lock().expect("started");
    let (work, prompt, _) = &started[0];
    assert!(
        prompt.contains(work.to_str().expect("path")),
        "the folder is named: {prompt}"
    );
    assert!(prompt.ends_with(CLOSING), "{prompt}");
}

#[tokio::test]
async fn a_run_that_times_out_is_not_a_success() {
    let home = temp_home();
    let mut fake = Fake::new(writes_new);
    fake.ends = false;
    // The file is right, but the agent never ended.
    let done = run_case(
        &case(vec![holds("new")]),
        Arm::TreeSingle,
        "codex",
        home.path(),
        &fake,
    )
    .await
    .expect("run");
    assert!(!done.success);
    assert!(done.wall_ms >= 200, "{}", done.wall_ms);
    let why = done.ended_early.expect("why");
    assert!(why.contains("longest time"), "{why}");
}

#[tokio::test]
async fn a_question_nobody_can_answer_ends_the_run_at_once_and_says_why() {
    let mut fake = Fake::new(writes_new);
    // It would neither end by itself nor go quiet: only the question ends it.
    fake.ends = false;
    fake.asks = true;
    let began = Instant::now();
    let mut lines = Vec::new();
    let report = run_suite(
        Plan {
            cases: &[case(vec![holds("new")])],
            agents: &["claude-code".to_owned()],
            arms: &[Arm::TreeBatch],
            runs: 1,
        },
        &fake,
        |line| lines.push(line.to_owned()),
    )
    .await
    .expect("suite");
    // Long before the longest time, and not after it.
    assert!(
        began.elapsed() < fake.limits().longest,
        "{:?}",
        began.elapsed()
    );
    // The file is right, but the agent did not finish: a run that counts, as not done.
    assert!(report.skipped.is_empty(), "{:?}", report.skipped);
    let done = &report.runs[0].metrics;
    assert!(!done.success);
    assert_eq!(done.ended_early.as_deref(), Some(ASKED));
    // What it used until then is still measured.
    assert_eq!((done.model_calls, done.approvals), (Some(2), 1));
    assert!(lines.iter().any(|line| line.ends_with(ASKED)), "{lines:?}");
    let text = noyce_core::desktop_eval::render_markdown(&report);
    assert!(
        text.contains(&format!("- note, tree-batch, claude-code: {ASKED}")),
        "{text}"
    );
    // Its folder is gone, as after any run.
    assert!(fake.folders().iter().all(|work| !work.exists()));
}

#[tokio::test]
async fn the_runner_cleans_up_and_restores() {
    let home = temp_home();
    let mut shown = case(vec![Check::RegistryEquals {
        key: KEY.into(),
        name: "Checked".into(),
        value: "1".into(),
    }]);
    shown.setup.push(SetupStep::Registry {
        key: KEY.into(),
        name: "Set".into(),
        value: "0".into(),
    });
    for broken in [false, true] {
        let mut fake = Fake::new(|_| {});
        fake.broken = broken;
        fake.registry
            .lock()
            .expect("registry")
            .insert("Set".to_owned(), 7);
        let result = run_case(&shown, Arm::TreeBatch, "codex", home.path(), &fake).await;
        assert_eq!(result.is_err(), broken, "{result:?}");
        // What was there is back, and what was not is gone again.
        assert_eq!(
            *fake.registry.lock().expect("registry"),
            BTreeMap::from([("Set".to_owned(), 7)])
        );
        assert!(fake.folders().iter().all(|work| !work.exists()));
    }

    let fake = Fake::new(writes_new);
    let report = run_suite(
        Plan {
            cases: &[case(vec![holds("new")])],
            agents: &["codex".to_owned()],
            arms: &[Arm::TreeSingle],
            runs: 2,
        },
        &fake,
        |_| {},
    )
    .await
    .expect("suite");
    assert_eq!((report.runs.len(), report.skipped.len()), (2, 0));
    let folders = fake.folders();
    let home = folders[0].parent().expect("home");
    assert!(home.starts_with(std::env::temp_dir()) && !home.exists());
}

#[tokio::test]
async fn replay_without_a_routine_is_skipped() {
    let plan = |arms: &'static [Arm], fake: Fake| async move {
        let cases = [case(vec![holds("new")])];
        let agents = ["codex".to_owned()];
        let plan = Plan {
            cases: &cases,
            agents: &agents,
            arms,
            runs: 1,
        };
        let report = run_suite(plan, &fake, |_| {}).await.expect("suite");
        (report, fake.started.into_inner().expect("started"))
    };
    let (report, started) = plan(&[Arm::Replay], Fake::new(writes_new)).await;
    assert!(report.runs.is_empty() && started.is_empty());
    assert!(
        report.skipped[0].reason.contains("no saved routine"),
        "{:?}",
        report.skipped
    );

    // After a batch run, its routine is replayed in the new run's own folder.
    let mut fake = Fake::new(writes_new);
    fake.leaves = Some(|work| json!({ "r": work.join("in").to_str() }).to_string());
    let (report, started) = plan(&[Arm::Replay, Arm::TreeBatch], fake).await;
    assert_eq!((report.runs.len(), report.skipped.len()), (2, 0));
    let (work, _, routines) = &started[1];
    assert_ne!(*work, started[0].0);
    let given: Value = serde_json::from_str(routines.as_deref().expect("routines")).expect("json");
    assert_eq!(given["r"], json!(work.join("in").to_str()));
}

#[tokio::test]
async fn only_a_temporary_folder_will_do() {
    let fake = Fake::new(writes_new);
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let refused = run_case(&case(Vec::new()), Arm::TreeBatch, "codex", here, &fake).await;
    assert!(matches!(refused, Err(Error::NotTemporary(_))));
    let refused = check_home(&std::env::temp_dir(), here);
    assert!(matches!(refused, Err(Error::NotTemporary(_))));
    let own = temp_home();
    let inside = own.path().join("inside");
    std::fs::create_dir(&inside).expect("folder");
    for (home, own) in [(own.path(), inside.as_path()), (&inside, own.path())] {
        assert!(check_home(home, own).is_err(), "{}", home.display());
    }
    assert!(check_home(&inside, here).is_ok());
}

#[test]
fn cards_and_readings() {
    let labels = |labels: &[&str]| -> Vec<Value> {
        labels
            .iter()
            .map(|label| json!({ "label": label }))
            .collect()
    };
    let card = json!({ "questions": [
        { "id": "app", "options": labels(&["Just this once", "For 10 minutes", "Always", "No"]) },
        { "id": "steps", "options": labels(&["Allow", "No"]) },
        { "id": "open", "options": labels(&["Open", "No"]) },
    ] });
    assert_eq!(
        answers(&card),
        json!({ "answers": [
            { "question_id": "app", "values": ["Always"] },
            { "question_id": "steps", "values": ["Allow"] },
            { "question_id": "open", "values": ["Open"] },
        ] })
    );
    let readings: Vec<f32> = (1..=100_u8).rev().map(f32::from).collect();
    assert_eq!(p95(&readings), Some(95.0));
    assert_eq!(p95(&[3.0]), Some(3.0));
    assert_eq!(p95(&[]), None);
}

#[test]
fn every_card_gets_an_answer_and_only_the_desktop_tools_a_yes() {
    let decision = |id: &str, word: &str| {
        (
            format!("/api/v1/approvals/{id}/decision"),
            json!({ "decision": word }),
        )
    };
    let plain = |tool: &str, summary: &str| json!({ "id": "c1", "tool": tool, "summary": summary });
    let reply = |card: &Value| Reply::to(card).request(card["id"].as_str().expect("id"));
    // The agent asks to call the desktop tool: through its protocol, or as Claude Code's hook
    // names it.
    for own in [
        plain("execute", "execute: MCP Tool noyce_desktop"),
        plain("mcp__noyce__noyce_desktop", "noyce_desktop: look"),
    ] {
        assert_eq!(reply(&own), decision("c1", "allow"), "{own}");
    }
    // A command, a file, another tool, another server's tool of the same name.
    for other in [
        plain("Bash", "Bash: Remove-Item note.txt"),
        plain("execute", "execute: powershell -c Set-Content note.txt new"),
        plain("Write", "Write: note.txt"),
        plain("mcp__noyce__noyce_github", "noyce_github: comment"),
        plain("mcp__other__noyce_desktop", "noyce_desktop: look"),
        plain("Permissions", "Permissions: full access"),
        // Its summary says the desktop tool, its tool does not: the tool counts.
        plain("Bash", "Bash: echo mcp__noyce__noyce_desktop"),
    ] {
        assert_eq!(reply(&other), decision("c1", "deny"), "{other}");
    }
    // A question for the person, which is not the desktop tool's, has no answer from here.
    let asks = json!({ "id": "q1", "tool": "AskUserQuestion", "summary": "",
        "questions": [{ "id": "which", "options": [{ "label": "Yes" }, { "label": "No" }] }] });
    assert_eq!(reply(&asks), decision("q1", "deny"));
    // The desktop tool's own card is answered with one of its choices.
    let own = json!({ "id": "d1", "tool": "noyce_desktop", "summary": "noyce_desktop",
        "questions": [{ "id": "app", "options": [{ "label": "Allow" }, { "label": "No" }] }] });
    assert_eq!(
        reply(&own),
        (
            "/api/v1/approvals/d1/answer".to_owned(),
            json!({ "answers": [{ "question_id": "app", "values": ["Allow"] }] })
        )
    );
}

/// Through the daemon's own handlers, as Claude Code's hook and the runner reach them.
#[tokio::test]
async fn what_claude_codes_hook_asks_is_held_as_a_card_and_refused() {
    const CHILD: &str = "NOYCE_TEST_BENCH_CARDS";
    if std::env::var_os(CHILD).is_none() {
        // The waiting cards are one list for the whole process, and this answers all of them.
        let home = temp_home();
        let status = Command::new(std::env::current_exe().expect("test binary"))
            .args([
                "--exact",
                "desktop_eval::tests::what_claude_codes_hook_asks_is_held_as_a_card_and_refused",
            ])
            .env(CHILD, "1")
            .env("NOYCE_HOME", home.path())
            .status()
            .expect("isolated test");
        assert!(status.success());
        return;
    }
    let state = crate::api::AppState {
        db: std::sync::Arc::new(tokio::sync::Mutex::new(
            Database::open_in_memory().expect("database"),
        )),
        bearer_token: "bench-test-token".to_owned(),
        orchestrator: None,
        remote: std::sync::Arc::new(crate::remote::RemoteManager::new()),
    };
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let endpoint = Endpoint {
        port: listener.local_addr().expect("addr").port(),
        token: state.bearer_token.clone(),
    };
    let router = crate::api::build_router(state);
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });
    let hook = |tool: &str, summary: &str| {
        let asked = json!({
            "agent": "claude-code", "session_id": "claude-code:bench", "tool": tool,
            "summary": summary, "questions": [], "paths": [],
        });
        ask(
            &endpoint,
            "POST",
            "/api/v1/approvals".to_owned(),
            Some(asked),
        )
    };
    let outcome = |card: &Value| {
        let id = card["id"].as_str().expect("id");
        ask(
            &endpoint,
            "GET",
            format!("/api/v1/approvals/{id}/wait"),
            None,
        )
    };

    // Before the runner looked, nobody is there: the question stays in Claude Code's terminal.
    let alone = hook("Bash", "Bash: del note.txt").await.expect("answer");
    assert_eq!(alone["hold"], false, "{alone}");
    // One look, and from then on what it asks is held as a card.
    assert_eq!(answer_cards(&endpoint).await.expect("look"), (0, false));
    let command = hook("Bash", "Bash: del note.txt").await.expect("answer");
    let tool = hook("mcp__noyce__noyce_desktop", "noyce_desktop")
        .await
        .expect("answer");
    assert_eq!(
        (&command["hold"], &tool["hold"]),
        (&json!(true), &json!(true))
    );
    // The next look answers both: no to the command, yes to the desktop tool.
    assert_eq!(answer_cards(&endpoint).await.expect("look"), (2, true));
    assert_eq!(outcome(&command).await.expect("outcome")["outcome"], "deny");
    assert_eq!(outcome(&tool).await.expect("outcome")["outcome"], "allow");
    assert_eq!(answer_cards(&endpoint).await.expect("look"), (0, false));
}

#[test]
fn a_question_in_the_agents_terminal_counts_once_it_stays() {
    let mut question = TerminalQuestion::default();
    let stays = |question: &mut TerminalQuestion, looks: &[(Option<&str>, bool)]| -> Vec<bool> {
        looks
            .iter()
            .map(|(blocker, cards)| question.stays(*blocker, *cards))
            .collect()
    };
    let asks = (Some("permission"), false);
    // Not at the first sight of it: at the third look in a row.
    assert_eq!(
        stays(&mut question, &[asks, asks, asks, asks]),
        [false, false, true, true]
    );
    // One the daemon holds as a card shows in the terminal too, until the card is answered,
    // and a screen that went away was no question to wait at.
    let held = (Some("permission"), true);
    let gone = (None, false);
    assert_eq!(
        stays(
            &mut question,
            &[held, asks, asks, gone, asks, asks, held, asks, asks, asks]
        ),
        [
            false, false, false, false, false, false, false, false, false, true
        ]
    );

    let why = terminal_reason("Claude Code", "permission");
    assert!(
        why.starts_with("Claude Code asked in its own terminal whether it may run"),
        "{why}"
    );
    let why = terminal_reason("Codex", "setup");
    assert!(
        why.starts_with("Codex stopped at a question in its own terminal."),
        "{why}"
    );
}

/// Totals read one after another, then nothing more.
async fn totals_of(readings: &[Option<u32>], limit: Duration) -> (Option<u32>, usize) {
    let tokens = |calls: u32| SessionTokens {
        calls,
        input: u64::from(calls) * 100,
        output: u64::from(calls),
        trust: TrustLevel::Exact,
    };
    let mut read = 0;
    let settled = settled_totals(
        || {
            let now = readings.get(read).copied().flatten().map(tokens);
            read += 1;
            async move { now }
        },
        Duration::from_millis(1),
        limit,
    )
    .await;
    (settled.map(|totals| totals.calls), read)
}

#[tokio::test]
async fn token_totals_wait_until_the_log_is_read() {
    let long = Duration::from_secs(30);
    // Nothing yet, then the calls come in as the log is read: the wait ends once three
    // readings in a row agree, not at the first one.
    let (settled, read) = totals_of(
        &[
            None,
            None,
            Some(1),
            Some(3),
            Some(3),
            Some(4),
            Some(4),
            Some(4),
            Some(9),
        ],
        long,
    )
    .await;
    assert_eq!((settled, read), (Some(4), 8));
    // A reading that fails in between does not pass for agreement.
    let (settled, read) =
        totals_of(&[Some(2), Some(2), None, Some(2), Some(2), Some(2)], long).await;
    assert_eq!((settled, read), (Some(2), 6));
}

#[tokio::test]
async fn token_totals_that_never_come_are_not_reported_and_never_zero() {
    let short = Duration::from_millis(40);
    // No reading at all, and a log with no model call in it: both are "not reported".
    assert_eq!(totals_of(&[], short).await.0, None);
    assert_eq!(totals_of(&[Some(0); 64], short).await.0, None);
    // Still moving when the time is over: the last reading, which is what is known.
    let moving: Vec<Option<u32>> = (1..=2000).map(Some).collect();
    let (settled, read) = totals_of(&moving, short).await;
    assert!(
        read > 1 && settled == u32::try_from(read).ok(),
        "{settled:?} after {read}"
    );
    // One reading before the log went unreadable is kept.
    let (settled, _) = totals_of(&[Some(5)], short).await;
    assert_eq!(settled, Some(5));
}

#[test]
fn only_a_call_of_the_desktop_tool_is_allowed_for_the_agent() {
    let asks = |summary: &str| json!({ "id": "a", "tool": "execute", "summary": summary });
    assert!(own_tool_call(&asks("execute: MCP Tool noyce_desktop")));
    assert!(!own_tool_call(&asks("execute: MCP Tool noyce_github")));
    assert!(!own_tool_call(&asks("execute: rm -rf noyce_desktop_files")));
    assert!(!own_tool_call(&asks(
        "execute: rm -rf work # noyce_desktop"
    )));
    assert!(!own_tool_call(&asks(
        "execute: rm -rf work # MCP Tool noyce_desktop"
    )));
    // A card of the tool itself is answered, not decided.
    let card = json!({ "tool": "noyce_desktop", "summary": "noyce_desktop", "questions": [{ "id": "app" }] });
    assert!(!own_tool_call(&card));
}
