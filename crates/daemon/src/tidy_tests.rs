use super::*;
use noyce_core::{AgentId, Project, Session, SessionState, Surface};

fn sh(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("repo");
    sh(dir.path(), &["init", "-q", "-b", "main"]);
    sh(dir.path(), &["config", "user.email", "t@example.com"]);
    sh(dir.path(), &["config", "user.name", "Test"]);
    sh(dir.path(), &["config", "commit.gpgsign", "false"]);
    std::fs::write(dir.path().join("a.txt"), "one\n").expect("a");
    sh(dir.path(), &["add", "-A"]);
    sh(dir.path(), &["commit", "-q", "-m", "init"]);
    dir
}

/// Chats last used `days` ago, each started by Noyce in `folder`.
fn chats(folder: &Path, rows: &[(&str, i64, SessionState)]) -> Arc<Mutex<Database>> {
    let mut db = Database::open_in_memory().expect("db");
    let folder = folder.to_string_lossy();
    let project = Project::from_origin(None, &folder, None);
    let sessions: Vec<Session> = rows
        .iter()
        .map(|(id, days, state)| {
            let at = Utc::now() - chrono::Duration::days(*days);
            Session {
                id: (*id).to_owned(),
                agent: AgentId::Codex,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: None,
                state: *state,
                pid: None,
                started_at: at,
                last_event_at: at,
            }
        })
        .collect();
    let checkpoint = noyce_store::SourceCheckpoint {
        file_path: "/tidy.jsonl".into(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: "tidy".into(),
        last_ingested_at: Utc::now(),
    };
    db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
        .expect("sessions");
    Arc::new(Mutex::new(db))
}

/// A worktree Noyce made for `id`, with one commit in it that `main` has when `merged`.
async fn worktree(root: &Path, repo: &Path, id: &str, merged: bool) -> WorktreeRecord {
    let record = wt::create(root, repo, id, None).await.expect("worktree");
    let path = Path::new(&record.path);
    std::fs::write(path.join(format!("{id}.txt")), id).expect("work");
    sh(path, &["add", "-A"]);
    sh(path, &["commit", "-q", "-m", id]);
    if merged {
        sh(repo, &["merge", "-q", "--no-edit", &record.branch]);
    }
    record
}

fn row(db: &Database, id: &str) -> Value {
    let mut row = json!({});
    describe(db, id, &mut row);
    row
}

#[tokio::test]
async fn a_chat_is_pinned_and_snoozed_by_command_and_bad_times_are_refused() {
    let folder = tempfile::tempdir().expect("folder");
    let db = chats(folder.path(), &[("a", 0, SessionState::Idle)]);
    let db = db.lock().await;
    let ask = |request: Value| act(&db, "a", &request);
    assert_eq!(ask(json!({"action": "pin"})), Some(Ok(())));
    let until = Utc::now() + chrono::Duration::hours(3);
    assert_eq!(
        ask(json!({"action": "snooze", "until": until.to_rfc3339()})),
        Some(Ok(()))
    );
    let shown = row(&db, "a");
    assert_eq!(shown["pinned"], true);
    assert_eq!(shown["snoozed_until"], json!(until));
    for wrong in [json!(null), json!("later"), json!("2020-01-01T00:00:00Z")] {
        assert!(matches!(
            ask(json!({"action": "snooze", "until": wrong})),
            Some(Err(_))
        ));
    }
    assert_eq!(row(&db, "a")["snoozed_until"], json!(until), "unchanged");
    assert_eq!(ask(json!({"action": "unsnooze"})), Some(Ok(())));
    assert_eq!(ask(json!({"action": "unpin"})), Some(Ok(())));
    assert_eq!(
        row(&db, "a"),
        json!({"archived": false, "pinned": false, "snoozed_until": null})
    );
    assert_eq!(ask(json!({"action": "rename"})), None, "not one of these");
}

#[tokio::test]
async fn a_snoozed_chat_comes_back_at_its_time_or_when_it_asks() {
    let folder = tempfile::tempdir().expect("folder");
    let db = chats(
        folder.path(),
        &[
            ("quiet", 0, SessionState::Idle),
            ("asks", 0, SessionState::AwaitingApproval),
            ("known", 0, SessionState::AwaitingApproval),
        ],
    );
    let db = db.lock().await;
    let now = Utc::now();
    let until = now + chrono::Duration::hours(3);
    db.snooze_chat("quiet", Some(until), false, now).expect("a");
    db.snooze_chat("asks", Some(until), false, now).expect("b");
    // Snoozed with its question open: the person has seen that one.
    assert_eq!(
        act(
            &db,
            "known",
            &json!({"action": "snooze", "until": until.to_rfc3339()})
        ),
        Some(Ok(()))
    );
    assert!(wake_due(&db, now).expect("sweep"));
    let away = || -> Vec<String> {
        let mut ids: Vec<_> = db
            .snoozed_chats()
            .expect("read")
            .into_iter()
            .map(|it| it.id)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(away(), ["known", "quiet"]);
    assert!(!wake_due(&db, now).expect("sweep"), "nothing new");
    assert!(wake_due(&db, until).expect("sweep"));
    assert!(away().is_empty());
}

#[tokio::test]
async fn only_finished_chats_leave_the_list_and_only_when_asked() {
    // Without it nobody can tell which agents run, and nothing is put away.
    std::fs::create_dir_all(noyce_platform::noyce_home().join("sessions")).expect("sessions");
    let repo = repo();
    let root = tempfile::tempdir().expect("root");
    let old = SessionState::Idle;
    let db = chats(
        repo.path(),
        &[
            ("plain", 20, old),
            ("fresh", 1, old),
            ("pinned", 20, old),
            ("queued", 20, old),
            ("merged", 20, old),
            ("unmerged", 20, old),
            ("dirty", 20, old),
        ],
    );
    worktree(root.path(), repo.path(), "merged", true).await;
    worktree(root.path(), repo.path(), "unmerged", false).await;
    let dirty = worktree(root.path(), repo.path(), "dirty", true).await;
    std::fs::write(Path::new(&dirty.path).join("new.txt"), "x").expect("change");
    let now = Utc::now();
    {
        let db = db.lock().await;
        db.pin_chat("pinned", true, now - chrono::Duration::days(20))
            .expect("pin");
        db.schedule_message("m1", "queued", "go on", now.timestamp() + 900)
            .expect("queue");
    }
    let archived = || async {
        let db = db.lock().await;
        let mut ids = Vec::new();
        for id in [
            "dirty", "fresh", "merged", "pinned", "plain", "queued", "unmerged",
        ] {
            if row(&db, id)["archived"] == true {
                ids.push(id);
            }
        }
        ids
    };
    run(&db, root.path(), now).await;
    assert!(archived().await.is_empty(), "off by default");
    db.lock()
        .await
        .conn_execute_pref(SETTINGS_KEY, r#"{"archive_after_days":7}"#)
        .expect("turn on");
    run(&db, root.path(), now).await;
    assert_eq!(archived().await, ["merged", "plain"]);
    // Put back by hand, it stays: the next pass does not take it away again.
    db.lock().await.archive_chat("plain", false).expect("back");
    run(&db, root.path(), now).await;
    assert_eq!(archived().await, ["merged"]);
}

#[tokio::test]
async fn a_chat_in_a_worktree_made_by_hand_stays() {
    let repo = repo();
    let holder = tempfile::tempdir().expect("holder");
    let own = holder.path().join("own");
    sh(
        repo.path(),
        &["worktree", "add", "-q", &own.to_string_lossy(), "-b", "own"],
    );
    std::fs::create_dir(own.join("sub")).expect("sub");
    assert!(own_worktree(&own.join("sub").to_string_lossy()));
    assert!(!own_worktree(&repo.path().to_string_lossy()));
    assert!(!own_worktree("/no/such/folder"));
}

#[tokio::test]
async fn only_merged_and_clean_worktrees_are_offered_and_each_is_checked_again() {
    let repo = repo();
    let root = tempfile::tempdir().expect("root");
    let ids = ["merged", "later", "kept", "unmerged", "dirty", "fresh"];
    let db = chats(repo.path(), &ids.map(|id| (id, 0, SessionState::Idle)));
    let merged = worktree(root.path(), repo.path(), "merged", true).await;
    let later = worktree(root.path(), repo.path(), "later", true).await;
    worktree(root.path(), repo.path(), "kept", true).await;
    let unmerged = worktree(root.path(), repo.path(), "unmerged", false).await;
    let dirty = worktree(root.path(), repo.path(), "dirty", true).await;
    std::fs::write(Path::new(&dirty.path).join("new.txt"), "x").expect("change");
    wt::create(root.path(), repo.path(), "fresh", None)
        .await
        .expect("fresh");
    let offered = || async {
        find_offers(&db, root.path())
            .await
            .into_iter()
            .map(|it| it.session_id)
            .collect::<Vec<_>>()
    };
    assert_eq!(offered().await, ["kept", "later", "merged"]);

    let keep = Decision {
        keep: vec!["kept".into()],
        ..Decision::default()
    };
    decide(&db, root.path(), keep, |_| false).await;
    assert_eq!(offered().await, ["later", "merged"]);

    // Work that came after the offer, and one that never was offered.
    std::fs::write(Path::new(&later.path).join("late.txt"), "x").expect("late");
    let remove = |ids: &[&str]| Decision {
        remove: ids.iter().map(|id| (*id).to_owned()).collect(),
        ..Decision::default()
    };
    let busy = decide(&db, root.path(), remove(&["merged"]), |_| true).await;
    assert_eq!(busy["removed"], json!([]));
    let done = decide(
        &db,
        root.path(),
        remove(&["merged", "later", "unmerged", "dirty", "fresh"]),
        |_| false,
    )
    .await;
    assert_eq!(
        done["removed"],
        json!([{"session_id": "merged", "branch": merged.branch}])
    );
    assert_eq!(done["failed"].as_array().map(Vec::len), Some(4));
    assert!(!Path::new(&merged.path).exists());
    for kept in [&later, &unmerged, &dirty] {
        assert!(Path::new(&kept.path).is_dir(), "{}", kept.branch);
    }
}

/// What the list shows of `id`, or `None` when it is not in it.
async fn shown(db: &Arc<Mutex<Database>>, root: &Path, id: &str) -> Option<Value> {
    crate::tidy_review::list(db, root, |_| false)
        .await
        .into_iter()
        .find(|it| it["session_id"] == id)
}

fn confirmed(row: &Value) -> Decision {
    Decision {
        delete: vec![serde_json::from_value(row["seen"].clone()).expect("seen")],
        ..Decision::default()
    }
}

#[tokio::test]
async fn unfinished_work_only_goes_as_the_person_saw_it() {
    let repo = repo();
    let root = tempfile::tempdir().expect("root");
    let ids = ["merged", "unmerged", "dirty"];
    let db = chats(repo.path(), &ids.map(|id| (id, 0, SessionState::Idle)));
    worktree(root.path(), repo.path(), "merged", true).await;
    let unmerged = worktree(root.path(), repo.path(), "unmerged", false).await;
    let dirty = worktree(root.path(), repo.path(), "dirty", true).await;
    let note = Path::new(&dirty.path).join("note.txt");
    std::fs::write(&note, "one").expect("change");

    let see = async |id| shown(&db, root.path(), id).await.expect("listed");
    let merged = see("merged").await;
    assert_eq!(
        (&merged["safe"], &merged["made"]),
        (&json!(true), &json!(1))
    );
    let first = see("unmerged").await;
    assert_eq!(
        (&first["safe"], &first["commits"], &first["files"]),
        (&json!(false), &json!(1), &json!(0))
    );
    let changed = see("dirty").await;
    assert_eq!(
        (&changed["commits"], &changed["files"]),
        (&json!(0), &json!(1))
    );
    // Noyce by itself still offers the merged one only.
    let offers = find_offers(&db, root.path()).await;
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].session_id, "merged");

    let decide = async |decision, busy| decide(&db, root.path(), decision, busy).await;
    let kept = async |decision, busy: fn(&WorktreeRecord) -> bool, why: &str| {
        let done = decide(decision, busy).await;
        assert_eq!(done["removed"], json!([]));
        let message = done["failed"][0]["message"].as_str().unwrap_or_default();
        assert!(message.contains(why), "{message}");
    };
    // Without what was seen, with another commit, and with an agent in it.
    let bare = Decision {
        remove: vec!["unmerged".into()],
        ..Decision::default()
    };
    kept(bare, |_| false, "not merged").await;
    kept(confirmed(&first), |_| true, "Stop this session").await;
    std::fs::write(Path::new(&unmerged.path).join("more.txt"), "x").expect("more");
    sh(Path::new(&unmerged.path), &["add", "-A"]);
    sh(Path::new(&unmerged.path), &["commit", "-q", "-m", "more"]);
    kept(confirmed(&first), |_| false, "changed after").await;
    // The same file is changed as before, but not in the same way.
    std::fs::write(&note, "two, longer").expect("again");
    kept(confirmed(&changed), |_| false, "changed after").await;
    assert!(Path::new(&unmerged.path).is_dir() && note.is_file());

    let now = see("unmerged").await;
    assert_eq!(now["commits"], json!(2));
    let done = decide(confirmed(&now), |_| false).await;
    assert_eq!(done["failed"], json!([]));
    assert_eq!(done["removed"][0]["branch"], json!(unmerged.branch));
    let commit = done["removed"][0]["commit"].as_str().expect("commit");
    assert!(!Path::new(&unmerged.path).exists());
    // Somebody who knows Git can still get the commits back.
    sh(repo.path(), &["cat-file", "-e", commit]);
    assert!(shown(&db, root.path(), "unmerged").await.is_none());
    let done = decide(confirmed(&see("dirty").await), |_| false).await;
    assert_eq!(done["removed"][0]["branch"], json!(dirty.branch));
    assert!(!note.exists());
}

#[tokio::test]
async fn commits_on_no_branch_count_and_what_git_cannot_tell_is_not_chosen() {
    let repo = repo();
    let root = tempfile::tempdir().expect("root");
    let ids = ["loose", "lost", "fresh"];
    let db = chats(repo.path(), &ids.map(|id| (id, 0, SessionState::Idle)));
    let loose = worktree(root.path(), repo.path(), "loose", true).await;
    let path = Path::new(&loose.path);
    sh(path, &["checkout", "-q", "--detach"]);
    std::fs::write(path.join("loose.txt"), "more").expect("more");
    sh(path, &["commit", "-qam", "loose"]);
    let lost = worktree(root.path(), repo.path(), "lost", true).await;
    std::fs::write(Path::new(&lost.path).join(".git"), "gitdir: /none").expect("break");
    wt::create(root.path(), repo.path(), "fresh", None)
        .await
        .expect("fresh");
    let see = async |id| shown(&db, root.path(), id).await.expect("listed");
    assert_eq!(see("loose").await["commits"], json!(1));
    let lost = see("lost").await;
    assert_eq!(
        (&lost["seen"], &lost["safe"]),
        (&json!(null), &json!(false))
    );
    let fresh = see("fresh").await;
    assert_eq!((&fresh["safe"], &fresh["made"]), (&json!(true), &json!(0)));
    // One with an agent in it is not in the list at all.
    let busy = crate::tidy_review::list(&db, root.path(), |_| true).await;
    assert!(busy.is_empty());
}
