use super::*;

fn pr(number: u64, branch: &str) -> Pr {
    Pr {
        repo: "Acme/App".to_owned(),
        number,
        title: "Fix it".to_owned(),
        url: format!("https://github.com/Acme/App/pull/{number}"),
        draft: false,
        author: "ada".to_owned(),
        mine: true,
        review_requested: false,
        created_at: "2026-12-01T00:00:00Z".to_owned(),
        updated_at: format!("2026-12-0{number}T00:00:00Z"),
        checks: "passing",
        review: "none",
        conflicts: None,
        source_branch: branch.to_owned(),
        target_branch: "main".to_owned(),
        fork: false,
    }
}

fn remember(db: &Database, origin: Option<&str>, folder: &str) -> String {
    let project = noyce_core::Project::from_origin(origin, folder, None);
    db.remember_project(&project).expect("project");
    project.id
}

fn spot(folder: &str, place: Place) -> Spot {
    Spot {
        id: "p".to_owned(),
        name: "app".to_owned(),
        folder: folder.to_owned(),
        place,
    }
}

#[test]
fn addresses_with_a_port_or_a_user_find_their_host() {
    let found = |key: &str, gitlab: Option<&str>| {
        let forge = forge_of(key, gitlab);
        (forge.kind, forge.host, forge.project_path)
    };
    let is = |kind, host: &str, path: &str| (kind, host.to_owned(), path.to_owned());
    assert_eq!(
        found("github.com/acme/app", None),
        is(ForgeKind::Github, "github.com", "acme/app")
    );
    assert_eq!(
        found("gitlab.com/group/sub/app", None),
        is(ForgeKind::Gitlab, "gitlab.com", "group/sub/app")
    );
    assert_eq!(
        found("ada@bitbucket.org/ws/app", None),
        is(ForgeKind::Bitbucket, "bitbucket.org", "ws/app")
    );
    let own = Some("git.acme.com");
    assert_eq!(
        found("git.acme.com/2222/group/app", own),
        is(ForgeKind::Gitlab, "git.acme.com", "group/app")
    );
    assert_eq!(found("git.other.com/group/app", own).0, ForgeKind::Unknown);
}

#[test]
fn projects_are_put_together_by_host_and_repository() {
    let db = Database::open_in_memory().expect("db");
    remember(&db, Some("https://github.com/Acme/App.git"), "/w/app");
    remember(&db, Some("git@bitbucket.org:ws/site.git"), "/w/site");
    remember(&db, Some("https://git.acme.com/g/x.git"), "/w/x");
    remember(&db, None, "/w/notes");
    let gone = remember(&db, Some("https://github.com/acme/old.git"), "/w/old");
    db.set_project_archived(&gone, true).expect("archive");
    db.conn_execute_pref(
        "ssh_targets",
        &json!([{"id": "vm", "host": "vm.example", "cwd": "~"}]).to_string(),
    )
    .expect("machine");
    let session = |id: &str, folder: &str| {
        json!({
            "session_id": id, "target_id": "vm", "agent": "codex", "folder": folder, "tmux": null, "title": "t",
            "started_at": "2026-12-01T00:00:00Z", "attached_at": "2026-12-01T00:00:00Z", "state": "ended",
        })
    };
    db.conn_execute_pref(
        "ssh_sessions",
        &json!([session("s1", "/srv/app"), session("s2", "/srv/new")]).to_string(),
    )
    .expect("sessions");
    let origins = HashMap::from([(
        ("vm".to_owned(), "/srv/app".to_owned()),
        Some("git@github.com:acme/app.git".to_owned()),
    )]);
    let here = look_here(&db, &origins).expect("read");
    let github = here
        .groups
        .values()
        .find(|group| group.provider == Provider::Github)
        .expect("github");
    assert_eq!(github.repos.len(), 1, "the archived one is left out");
    let spots = &github.repos["acme/app"];
    assert_eq!(spots.len(), 2, "here and on the machine");
    assert!(matches!(spots[1].place, Place::Ssh { .. }));
    assert_eq!(here.groups.len(), 2);
    assert_eq!(here.elsewhere["git.acme.com"].len(), 1);
    assert_eq!(
        here.without.len(),
        1,
        "a folder not read yet is not called one without an address: {:?}",
        here.without
    );
    let (_, folders) = &here.machines[0];
    assert_eq!(folders.len(), 2);
}

#[test]
fn a_host_is_read_once_a_minute_and_less_when_it_fails() {
    let start = Instant::now();
    let after = |secs: u64| start + Duration::from_secs(secs);
    let mut kept = Kept::default();
    assert!(kept.is_due(start, false));
    kept.reading = Some(start);
    assert!(!kept.is_due(after(5), true), "one read at a time");
    assert!(kept.is_due(after(121), false), "a lost read does not block");

    let read = |wait: u64| {
        Ok(Read {
            prs: vec![pr(1, "fix")],
            wait: Duration::from_secs(wait),
            ..Read::default()
        })
    };
    kept.end(read(5), start);
    assert!(!kept.is_due(after(59), true), "Refresh keeps to the minute");
    assert!(kept.is_due(after(60), false));
    kept.end(read(300), start);
    assert!(!kept.is_due(after(299), true));

    let failed = |code, wait: Option<u64>| {
        Err(Failure {
            code,
            message: "no".to_owned(),
            wait: wait.map(Duration::from_secs),
        })
    };
    let mut kept = Kept::default();
    kept.end(read(60), start);
    for wait in [60, 120, 240, 480, 900, 900] {
        kept.end(failed("error", None), start);
        assert!(!kept.is_due(after(wait - 1), false), "{wait}");
        assert!(kept.is_due(after(wait), false), "{wait}");
        assert!(kept.is_due(after(60), true), "Refresh may try sooner");
    }
    assert_eq!(kept.prs.len(), 1, "what was read stays");
    kept.end(failed("rate_limited", Some(1200)), start);
    assert!(
        !kept.is_due(after(1199), true),
        "not sooner than the host said"
    );
    kept.end(failed("sign_in", None), start);
    assert!(kept.prs.is_empty(), "nothing of an account signed out of");
    assert!(kept.is_due(after(10), false));
    kept.end(read(60), start);
    assert!(kept.failure.is_none() && kept.fails == 0);
}

#[test]
fn a_pull_request_finds_the_chat_it_came_from() {
    let branch = |machine: Option<&str>, folder: &str, branch: &str| Work::Branch {
        machine: machine.map(str::to_owned),
        folder: folder.to_owned(),
        branch: branch.to_owned(),
    };
    let chats = vec![
        (branch(Some("vm"), "/w/app", "fix"), "remote".to_owned()),
        (branch(None, "/w/other", "fix"), "other".to_owned()),
        (branch(None, "/w/app", "fix"), "tree".to_owned()),
        (Work::Url(pr(2, "x").url), "opened".to_owned()),
    ];
    let here = [spot("/w/app", Place::Local)];
    assert_eq!(chat_of(&chats, &pr(1, "fix"), &here), Some("tree"));
    assert_eq!(chat_of(&chats, &pr(2, "fix"), &here), Some("opened"));
    assert_eq!(chat_of(&chats, &pr(3, "main"), &here), None);
    let mut fork = pr(1, "fix");
    fork.fork = true;
    assert_eq!(chat_of(&chats, &fork, &here), None);
    let there = [spot(
        "/w/app",
        Place::Ssh {
            machine_id: "vm".to_owned(),
            machine: "vm".to_owned(),
            folder: "/w/app".to_owned(),
            workspace: "ssh://vm/w/app".to_owned(),
        },
    )];
    assert_eq!(chat_of(&chats, &pr(1, "fix"), &there), Some("remote"));
}

#[tokio::test]
async fn the_chat_of_a_pull_request_is_remembered() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
    let note = |url: &str, chat: &str| json!({"type": "pull_request_chat", "url": url, "session_id": chat});
    let url = pr(1, "x").url;
    for chat in ["first", "second"] {
        assert_eq!(command(&db, &note(&url, chat)).await["ok"], true);
    }
    for (url, chat) in [("javascript:alert(1)", "c"), (url.as_str(), "")] {
        assert_eq!(command(&db, &note(url, chat)).await["type"], "error");
    }
    let db = db.lock().await;
    assert_eq!(remembered(&db), [(url, "second".to_owned())]);
    for n in 0..=MOST_CHATS {
        remember_chat(&db, &format!("https://github.com/a/b/pull/{n}"), "c");
    }
    assert_eq!(remembered(&db).len(), MOST_CHATS);
}

fn group(provider: Provider, host: &str) -> (String, Group) {
    let group = Group {
        profile: ("default".to_owned(), "Personal".to_owned()),
        provider,
        host: host.to_owned(),
        repos: BTreeMap::from([("acme/app".to_owned(), vec![spot("/w/app", Place::Local)])]),
        left_out: 0,
    };
    (provider.id().to_owned(), group)
}

#[test]
fn one_failing_host_leaves_the_others_on_the_page() {
    let board = Board::default();
    let now = Instant::now();
    {
        let mut hosts = lock(&board.hosts);
        let mut old = pr(3, "x");
        old.repo = "acme/archived".to_owned();
        hosts.entry("github".to_owned()).or_default().end(
            Ok(Read {
                prs: vec![pr(1, "a"), pr(2, "b"), old],
                ..Read::default()
            }),
            now,
        );
        let bitbucket = hosts.entry("bitbucket".to_owned()).or_default();
        bitbucket.end(Err(Failure::too_slow("Bitbucket")), now);
        hosts.entry("gitlab".to_owned()).or_default().reading = Some(now);
    }
    let here = Here {
        groups: BTreeMap::from([
            group(Provider::Github, "github.com"),
            group(Provider::Gitlab, "gitlab.com"),
            group(Provider::Bitbucket, "bitbucket.org"),
        ]),
        chats: vec![(Work::Url(pr(1, "a").url), "chat".to_owned())],
        ..Here::default()
    };
    let mut page = board.page(&here, now);
    assert_eq!(page["reading"], true);
    let numbers: Vec<_> = page["pull_requests"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["number"].as_u64())
        .collect();
    assert_eq!(numbers, [Some(2), Some(1)], "newest change first");
    let host = |id: &str| {
        let hosts = page["hosts"].as_array().expect("hosts");
        hosts.iter().find(|host| host["id"] == id).cloned()
    };
    assert_eq!(host("github").expect("listed")["error"], Value::Null);
    assert_eq!(host("github").expect("listed")["profile"], Value::Null);
    assert_eq!(
        host("bitbucket").expect("listed")["error"]["code"],
        "unreachable"
    );
    assert_eq!(host("gitlab").expect("listed")["reading"], true);

    // A phone sees the request but not a chat that is not shared with it.
    hide_chats(&mut page, |_| true);
    assert_eq!(page["pull_requests"][1]["chat_id"], "chat");
    hide_chats(&mut page, |_| false);
    assert_eq!(page["pull_requests"][1]["chat_id"], Value::Null);
    assert_eq!(page["pull_requests"][1]["chat_hidden"], true);
    assert_eq!(page["pull_requests"][0].get("chat_hidden"), None);
}

#[test]
fn a_phone_is_not_told_of_a_chat_that_is_not_shared() {
    let db = Database::open_in_memory().expect("db");
    assert!(crate::remote_scope::needs_remote_filter("pull_requests"));
    let mut reply =
        json!({"type": "pull_requests", "pull_requests": [{"chat_id": "claude-code:x"}]});
    crate::remote_scope::filter_remote_reply(&db, &mut reply);
    assert_eq!(reply["pull_requests"][0]["chat_id"], Value::Null);
    let asked = json!({"type": "pull_request_chat", "url": "https://github.com/a/b/pull/1", "session_id": "claude-code:x"});
    assert!(crate::remote_scope::remote_refusal(&db, &asked).is_some());
}

#[test]
fn a_stopped_wsl_distribution_is_left_out_and_named() {
    let wsl = [("Ubuntu", "/u/app"), ("Debian", "/d/app")]
        .map(|(distro, folder)| (distro.to_owned(), PathBuf::from(folder)));
    let (folders, asleep) = awake(wsl.clone(), &["ubuntu".to_owned()]);
    assert_eq!(folders, [PathBuf::from("/u/app")]);
    assert_eq!(asleep, ["Debian"]);
    assert!(awake(wsl, &[]).0.is_empty());

    let board = Board::default();
    let now = Instant::now();
    let here = Here {
        groups: BTreeMap::from([group(Provider::Github, "github.com")]),
        ..Here::default()
    };
    let named = |unseen: &[&str]| {
        let mut hosts = lock(&board.hosts);
        let kept = hosts.entry("github".to_owned()).or_default();
        kept.asleep = vec!["Debian".to_owned()];
        kept.unseen = unseen.iter().map(|repo| (*repo).to_owned()).collect();
        drop(hosts);
        board.page(&here, now)["hosts"][0]["asleep"].clone()
    };
    assert_eq!(named(&["acme/app"]), json!(["Debian"]));
    assert_eq!(named(&[]), json!([]), "nothing is missing");
}
