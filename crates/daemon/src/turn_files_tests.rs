use super::*;
use noyce_core::ledger::{StepClass, StepOutcome, ToolStep};
use noyce_core::{AgentId, ChatEvent, ChatRole, Project, Session, SessionState, Surface};

pub(crate) const CHAT: &str = "codex:one";

pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=T", "-c", "user.email=t@t"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// A repository with one committed file `a.txt`, and chats that work in it.
pub(crate) struct World {
    _home: tempfile::TempDir,
    pub(crate) top: PathBuf,
    pub(crate) db: Db,
}

impl World {
    pub(crate) async fn new(chats: &[&str]) -> Self {
        let home = tempfile::tempdir().expect("dir");
        let base = home.path().canonicalize().expect("path");
        // Git for Windows makes no worktree below a `\\?\` path.
        let top = PathBuf::from(noyce_platform::workspaces::display_path(&base)).join("app");
        std::fs::create_dir(&top).expect("top");
        git(&top, &["init", "-q", "-b", "main"]);
        git(&top, &["config", "core.autocrlf", "false"]);
        std::fs::write(top.join("a.txt"), "one\n").expect("write");
        git(&top, &["add", "."]);
        git(&top, &["commit", "-qm", "first"]);
        let world = Self {
            _home: home,
            top,
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("db"))),
        };
        for chat in chats {
            world.state(chat, SessionState::Idle, &[]).await;
            let db = world.db.lock().await;
            db.record_session_cwd(chat, &world.top.to_string_lossy())
                .expect("folder");
        }
        world
    }

    pub(crate) async fn state(&self, chat: &str, state: SessionState, steps: &[ToolStep]) {
        let project = Project::from_origin(None, &self.top.to_string_lossy(), None);
        let now = Utc::now();
        let session = Session {
            id: chat.to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            pid: None,
            title: None,
            model: None,
            state,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        let mut db = self.db.lock().await;
        db.commit_batch_with_ledger(
            &[project],
            &[session],
            &[],
            &[],
            &[],
            &checkpoint,
            &[],
            steps,
        )
        .expect("commit");
    }

    pub(crate) async fn says(&self, chat: &str, event: &str) {
        let db = self.db.lock().await;
        db.insert_chat_event(&ChatEvent {
            event_id: event.into(),
            session_id: chat.into(),
            turn_index: db.newest_chat_seq().expect("seq") + 1,
            role: ChatRole::User,
            content: event.into(),
            created_at: Utc::now(),
            tool_name: None,
            status: None,
        })
        .expect("message");
    }

    pub(crate) fn write(&self, name: &str, text: &str) {
        std::fs::write(self.top.join(name), text).expect("write");
    }

    pub(crate) async fn turns(&self, chat: &str) -> Vec<TurnFiles> {
        self.db.lock().await.chat_turn_files(chat).expect("turns")
    }

    /// A whole turn of `chat`: the message `event`, what `work` does, and the end.
    pub(crate) async fn turn(&self, chat: &str, event: &str, work: impl FnOnce(&Self)) {
        begin_at(&self.db, chat, Utc::now(), false).await;
        self.says(CHAT, event).await;
        work(self);
        self.quiet(chat).await;
    }

    /// Ends the chat's open turn as the watcher does once the agent is quiet.
    pub(crate) async fn quiet(&self, chat: &str) -> TurnFiles {
        let open = self.turns(chat).await.pop().expect("a turn");
        assert!(open.ended_at.is_none(), "the turn is over already");
        end(&self.db, open, None, None).await;
        self.turns(chat).await.pop().expect("the turn")
    }
}

fn step(class: StepClass, at: DateTime<Utc>) -> ToolStep {
    ToolStep {
        session_id: CHAT.into(),
        call_id: format!("{class:?}-{at}"),
        turn_index: 1,
        started_at: at,
        ended_at: Some(at),
        class,
        tool_name: "tool".into(),
        paths: Vec::new(),
        command: None,
        query: None,
        outcome: StepOutcome::Ok,
        exit_code: None,
        test: None,
        error_line: None,
        todos: None,
        handle: None,
    }
}

#[tokio::test]
async fn prompt_begin_has_a_baseline_before_the_agent_can_edit() {
    let chat = "codex:prompt-baseline";
    let world = World::new(&[chat]).await;
    begin(&world.db, chat).await;
    let turns = world.turns(chat).await;
    assert_eq!(turns.len(), 1, "capture must finish before prompt delivery");
    assert!(turns[0].before.is_some());
    world.says(chat, "prompt").await;
    world.write("a.txt", "changed immediately\n");
    let turn = world.quiet(chat).await;
    assert_eq!(turn.files, 1);
    assert!(turn.note.is_none());
}

#[tokio::test]
async fn prompt_begin_does_not_wait_forever_for_busy_storage() {
    let chat = "codex:prompt-busy-storage";
    let world = World::new(&[chat]).await;
    let busy = world.db.lock().await;
    tokio::time::timeout(Duration::from_secs(7), begin(&world.db, chat))
        .await
        .expect("prompt must proceed even if storage is busy");
    drop(busy);
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if world
                .turns(chat)
                .await
                .iter()
                .any(|turn| turn.before.is_some())
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("timed-out capture must still finish in the background");
}

#[tokio::test]
async fn a_turn_knows_what_changed_while_it_ran_and_nothing_else() {
    let world = World::new(&[CHAT]).await;
    world.write("mine.txt", "not committed, from before\n");
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "first").await;
    world.write("a.txt", "one\ntwo\n");
    world.write("new.txt", "new\n");
    let first = world.quiet(CHAT).await;
    assert_eq!(first.event_id.as_deref(), Some("first"));
    assert_eq!((first.files, first.added, first.removed), (2, 2, 0));
    assert_eq!((first.note.as_deref(), first.shared), (None, false));
    assert_eq!(first.branch, "main");
    let refs = git(
        &world.top,
        &["for-each-ref", "--format=%(refname)", "refs/noyce"],
    );
    assert_eq!(
        refs.lines().collect::<Vec<_>>(),
        [
            reference(&first.id, "after"),
            reference(&first.id, "before")
        ]
    );

    // The person writes again at once: the turn before ends where this one begins.
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "second").await;
    world.write("a.txt", "three\n");
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "third").await;
    let third = world.quiet(CHAT).await;
    let turns = world.turns(CHAT).await;
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[1].event_id.as_deref(), Some("second"));
    assert_eq!(
        (turns[1].files, turns[1].added, turns[1].removed),
        (1, 1, 2)
    );
    assert_eq!(turns[1].after, third.before);
    assert_eq!((third.event_id.as_deref(), third.files), (Some("third"), 0));
}

/// A step in which the chat's agent makes the worktree `folder`.
fn adds_worktree(folder: &Path) -> ToolStep {
    ToolStep {
        command: Some(format!("git worktree add {} -b row", folder.display())),
        ..step(StepClass::Shell, Utc::now())
    }
}

/// Issue: an agent that made a worktree and worked there was told "its changes were not kept"
/// below its answer, which reads as if the work were gone.
#[tokio::test]
async fn a_turn_that_makes_a_worktree_shows_what_changed_there() {
    let world = World::new(&[CHAT]).await;
    world.write("mine.txt", "not committed, from before\n");
    let tree = world.top.with_file_name("row");
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "first").await;
    git(
        &world.top,
        &[
            "worktree",
            "add",
            "-q",
            &tree.to_string_lossy(),
            "-b",
            "row",
        ],
    );
    std::fs::write(tree.join("a.txt"), "one\ntwo\n").expect("write");
    git(&tree, &["commit", "-qam", "row"]);
    std::fs::write(tree.join("new.txt"), "new\n").expect("write");
    let made = adds_worktree(&tree);
    world.state(CHAT, SessionState::Idle, &[made]).await;
    let first = world.quiet(CHAT).await;
    assert_eq!(first.note, None);
    assert_eq!((first.files, first.added, first.removed), (2, 2, 0));
    assert_eq!(Path::new(&first.top), tree);
    assert_eq!(first.branch, "row");
    // The next turn begins there, and has its own.
    world
        .turn(CHAT, "second", |_| {
            std::fs::write(tree.join("new.txt"), "newer\n").expect("write");
        })
        .await;
    let second = world.turns(CHAT).await.pop().expect("turn");
    assert_eq!((second.note, second.files), (None, 1));
}

#[tokio::test]
async fn a_turn_in_two_folders_says_where_the_work_is() {
    // One made before the turn, whose files from then nobody knows, and one made after the agent
    // changed a file in the chat's own folder.
    for before in [true, false] {
        let world = World::new(&[CHAT]).await;
        let tree = world.top.with_file_name("row");
        let add = || {
            let folder = tree.to_string_lossy();
            git(&world.top, &["worktree", "add", "-q", &folder, "-b", "row"]);
        };
        if before {
            add();
            let log = git(
                &tree,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "logs/HEAD",
                ],
            );
            let text = std::fs::read_to_string(&log).expect("log");
            let at = text.find("> ").expect("time") + 2;
            let end = at + text[at..].find(' ').expect("end");
            let old = format!("{}1000000000{}", &text[..at], &text[end..]);
            std::fs::write(&log, old).expect("log");
        }
        begin_at(&world.db, CHAT, Utc::now(), false).await;
        world.says(CHAT, "first").await;
        if !before {
            world.write("a.txt", "changed here\n");
            add();
        }
        std::fs::write(tree.join("a.txt"), "two\n").expect("write");
        let made = adds_worktree(&tree);
        world.state(CHAT, SessionState::Idle, &[made]).await;
        let turn = world.quiet(CHAT).await;
        let note = turn.note.expect("note");
        assert!(note.contains("Its work is there"), "{note}");
        // Git writes a Windows folder with `/`.
        let said = |it: &str| it.replace('\\', "/");
        assert!(
            said(&note).contains(&said(&tree.to_string_lossy())),
            "{note}"
        );
        assert!(turn.before.is_some() && turn.after.is_none());
        assert_eq!(Path::new(&turn.top), world.top, "the way back stays");
    }
}

#[tokio::test]
async fn work_begun_before_the_picture_was_complete_leaves_the_turn_without_one() {
    let world = World::new(&[CHAT]).await;
    let sent = Utc::now();
    begin_at(&world.db, CHAT, sent, false).await;
    world.says(CHAT, "first").await;
    let ready = world.turns(CHAT).await[0].before_at.expect("a picture");
    // Reading a file early is harmless.
    let read = step(StepClass::Read, sent);
    let edit = step(StepClass::Edit, ready + chrono::Duration::seconds(1));
    world.state(CHAT, SessionState::Idle, &[read, edit]).await;
    assert_eq!(world.quiet(CHAT).await.note, None);

    let sent = Utc::now();
    begin_at(&world.db, CHAT, sent, false).await;
    world.says(CHAT, "second").await;
    let early = step(StepClass::Shell, sent);
    world.state(CHAT, SessionState::Idle, &[early]).await;
    let turn = world.quiet(CHAT).await;
    assert_eq!(turn.note.as_deref(), Some(TOO_LATE));
    assert_eq!((turn.before, turn.after), (None, None));
}

#[tokio::test]
async fn two_chats_in_one_folder_are_told_apart_by_nobody() {
    let world = World::new(&[CHAT, "codex:two"]).await;
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "first").await;
    begin_at(&world.db, "codex:two", Utc::now(), false).await;
    world.says("codex:two", "other").await;
    assert!(world.quiet(CHAT).await.shared);
    assert!(world.quiet("codex:two").await.shared);
}

#[tokio::test]
async fn a_folder_without_git_has_no_turns_and_too_much_is_said() {
    let world = World::new(&[CHAT, "codex:plain"]).await;
    let plain = tempfile::tempdir().expect("dir");
    world
        .db
        .lock()
        .await
        .record_session_cwd("codex:plain", &plain.path().to_string_lossy())
        .expect("folder");
    begin_at(&world.db, "codex:plain", Utc::now(), false).await;
    assert!(world.turns("codex:plain").await.is_empty());

    let big = std::fs::File::create(world.top.join("big.bin")).expect("file");
    big.set_len(65 * 1024 * 1024).expect("size");
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "first").await;
    assert_eq!(
        world.quiet(CHAT).await.note.as_deref(),
        Some("The files of this turn were not kept. More than 10 MB of new and changed files.")
    );
}

#[tokio::test]
async fn an_agent_that_goes_on_by_itself_is_still_in_its_last_turn() {
    let world = World::new(&[CHAT]).await;
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    world.says(CHAT, "first").await;
    world.write("a.txt", "two\n");
    world.quiet(CHAT).await;

    // A command it had left running ended, and it works again without a message.
    begin_at(&world.db, CHAT, Utc::now(), true).await;
    let again = world.turns(CHAT).await.pop().expect("a turn");
    seen().worked.insert(again.id.clone());
    world.write("b.txt", "more\n");
    end(&world.db, again, None, None).await;
    let turns = world.turns(CHAT).await;
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].event_id.as_deref(), Some("first"));
    assert_eq!(turns[0].files, 2);

    // A prompt that never reached the agent is no turn, and changes nothing about the last one.
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    let lost = world.turns(CHAT).await.pop().expect("a turn");
    world.write("c.txt", "the person's own\n");
    end(&world.db, lost, None, None).await;
    assert_eq!(world.turns(CHAT).await, turns);
}

#[tokio::test]
async fn a_prompt_typed_in_the_terminal_is_found_even_when_it_was_stored_first() {
    let world = World::new(&[CHAT]).await;
    world.says(CHAT, "typed").await;
    begin_at(&world.db, CHAT, Utc::now(), true).await;
    // The look at the chats comes a second time while the first is still at it.
    begin_at(&world.db, CHAT, Utc::now(), true).await;
    assert_eq!(world.turns(CHAT).await.len(), 1);
    assert_eq!(world.quiet(CHAT).await.event_id.as_deref(), Some("typed"));
}

#[tokio::test]
async fn pictures_past_their_time_leave_the_repository() {
    let world = World::new(&[CHAT, "codex:gone"]).await;
    for (chat, event) in [(CHAT, "old"), (CHAT, "new"), ("codex:gone", "deleted")] {
        begin_at(&world.db, chat, Utc::now(), false).await;
        world.says(chat, event).await;
        world.quiet(chat).await;
    }
    let turns = world.turns(CHAT).await;
    {
        let db = world.db.lock().await;
        db.save_turn_files(&TurnFiles {
            started_at: Utc::now() - chrono::Duration::days(KEEP_DAYS + 1),
            ..turns[0].clone()
        })
        .expect("save");
        db.delete_conversation_chat("codex:gone").expect("delete");
    }
    // An older copy of the database knows turns whose refs went before: they go from it too.
    for when in ["before", "after"] {
        git(
            &world.top,
            &["update-ref", "-d", &reference(&turns[0].id, when)],
        );
    }
    // And it does not know later ones: one past its time, and one of another Noyce maybe.
    let id = |days: i64| {
        let at = Utc::now() - chrono::Duration::days(days);
        format!("{:x}", at.timestamp_nanos_opt().expect("time"))
    };
    // One it does know goes on for that long.
    let (long, old, young) = (id(KEEP_DAYS + 2), id(KEEP_DAYS + 1), id(1));
    for turn in [&long, &old, &young] {
        git(
            &world.top,
            &["update-ref", &reference(turn, "before"), "HEAD"],
        );
    }
    let goes_on = TurnFiles {
        id: long.clone(),
        conversation_id: "codex:long".into(),
        started_at: Utc::now() - chrono::Duration::days(KEEP_DAYS + 2),
        ended_at: None,
        ..turns[1].clone()
    };
    world
        .db
        .lock()
        .await
        .save_turn_files(&goes_on)
        .expect("save");
    clean(&world.db).await;
    assert_eq!(world.turns(CHAT).await, turns[1..]);
    let refs = git(
        &world.top,
        &["for-each-ref", "--format=%(refname)", "refs/noyce"],
    );
    assert_eq!(
        refs.lines().collect::<Vec<_>>(),
        [
            reference(&long, "before"),
            reference(&young, "before"),
            reference(&turns[1].id, "after"),
            reference(&turns[1].id, "before")
        ]
    );
}

/// Turned off in Settings: what was kept goes at once, a turn that still runs included, and
/// nothing new is stored. The person's own refs stay, and what another Noyce may still use.
#[tokio::test]
async fn turning_pictures_off_removes_them_and_stores_no_new_one() {
    let world = World::new(&[CHAT]).await;
    world
        .turn(CHAT, "one", |world| world.write("a.txt", "two\n"))
        .await;
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    assert_eq!(world.turns(CHAT).await.len(), 2);
    let refs = || git(&world.top, &["for-each-ref", "--format=%(refname)"]);
    assert_eq!(refs().lines().count(), 4, "{}", refs());
    let other = reference(&format!("{:x}", crate::unique_id::unique_nanos()), "before");
    git(&world.top, &["update-ref", &other, "HEAD"]);
    let set = |on: bool| {
        crate::remote::dispatch(
            &world.db,
            serde_json::json!({
                "type": "features.set",
                "features": noyce_core::FeatureToggles {
                    turn_pictures_enabled: on,
                    ..Default::default()
                },
            }),
        )
    };
    assert_eq!(set(false).await["features"]["turn_pictures_enabled"], false);
    assert_eq!(world.turns(CHAT).await, []);
    assert_eq!(
        refs().lines().collect::<Vec<_>>(),
        ["refs/heads/main", other.as_str()]
    );
    begin_at(&world.db, CHAT, Utc::now(), false).await;
    assert_eq!(
        (world.turns(CHAT).await.len(), refs().lines().count()),
        (0, 2)
    );
    set(true).await;
    world
        .turn(CHAT, "two", |world| world.write("a.txt", "three\n"))
        .await;
    assert_eq!(world.turns(CHAT).await[0].files, 1, "and on again");
}

#[test]
fn looks_at_the_chats_find_beginnings_and_ends() {
    let turn = |id: &str, chat: &str, minutes: i64| TurnFiles {
        id: id.into(),
        conversation_id: chat.into(),
        event_id: None,
        after_seq: 0,
        folder: String::new(),
        top: String::new(),
        git_dir: String::new(),
        started_at: Utc::now() - chrono::Duration::minutes(minutes),
        ended_at: None,
        before: None,
        before_at: None,
        after: None,
        note: None,
        head: String::new(),
        branch: String::new(),
        shared: false,
        files: 0,
        added: 0,
        removed: 0,
    };
    let mut seen = Seen::default();
    let mut look = |working: &[&str], open: Vec<(TurnFiles, bool)>| {
        let working = working.iter().map(|chat| (*chat).to_owned()).collect();
        let (began, over, missed) = judge(&mut seen, working, open, Utc::now());
        let ids = |turns: Vec<TurnFiles>| turns.into_iter().map(|t| t.id).collect::<Vec<_>>();
        (began, ids(over), ids(missed))
    };
    let none = Vec::<String>::new;
    // Noyce starts: one agent is at work, another one finished while it was away.
    let open = || vec![(turn("goes", "a", 1), true), (turn("ended", "b", 1), true)];
    assert_eq!(
        look(&["a", "x"], open()),
        (none(), none(), vec!["ended".into()])
    );
    // A chat begins to work; one with a turn of its own has begun already.
    let open = || vec![(turn("goes", "a", 1), true), (turn("sent", "c", 0), false)];
    assert_eq!(
        look(&["a", "c", "d"], open()),
        (vec!["d".into()], none(), none())
    );
    // One quiet look is not the end. A prompt just sent waits until the agent has it.
    let open = || vec![(turn("goes", "a", 1), true), (turn("fresh", "e", 0), false)];
    assert_eq!(look(&[], open()), (none(), none(), none()));
    assert_eq!(look(&[], open()), (none(), vec!["goes".into()], none()));
    assert_eq!(look(&[], open()), (none(), none(), none()), "ended once");
    // Unless it never comes.
    let open = || vec![(turn("fresh", "e", 11), false)];
    assert_eq!(look(&[], open()), (none(), none(), none()));
    assert_eq!(look(&[], open()), (none(), vec!["fresh".into()], none()));
}

#[test]
fn it_looks_every_second_only_while_a_turn_is_open() {
    let mut rested = 0;
    let mut due = |open, changed| is_due(open, changed, &mut rested);
    assert!(due(true, false) && due(true, false));
    // Nobody at work: once in five seconds, and at once when an agent wrote something.
    let quiet: Vec<bool> = (0..10).map(|_| due(false, false)).collect();
    assert_eq!(quiet.iter().filter(|it| **it).count(), 2);
    assert!(!due(false, false) && due(false, true));
    assert!(!due(false, false));
}
