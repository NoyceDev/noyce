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
    routines: Option<String>,
}

impl Chat for FakeChat {
    async fn look(&mut self) -> Result<Look, Error> {
        self.looks += 1;
        Ok(Look {
            working: !self.ends || self.looks < 3,
            answered: u32::from(self.looks == 1),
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
