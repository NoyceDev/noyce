//! Copies of projects, made from bare repositories in a folder that stand in for the servers.

use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "init.defaultBranch=main", "-c", "core.autocrlf=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "git {args:?} failed: {error}");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

/// The account, as the others left it.
#[derive(Default)]
struct Fake {
    alone: AtomicBool,
    holder: AtomicBool,
    next: AtomicBool,
    item: StdMutex<Option<Value>>,
    writes: AtomicU64,
    told: StdMutex<Vec<Value>>,
}

impl Shared for Fake {
    fn several(&self) -> bool {
        !self.alone.load(Ordering::SeqCst)
    }
    fn is_holder(&self) -> bool {
        self.holder.load(Ordering::SeqCst)
    }
    fn next_in_line(&self) -> bool {
        self.next.load(Ordering::SeqCst)
    }
    fn read(&self) -> Option<Value> {
        open(&self.item).clone()
    }
    fn write(&self, projects: Value) -> BoxFuture<'_, Result<(), String>> {
        assert!(self.is_holder(), "only the computer that has him writes");
        self.writes.fetch_add(1, Ordering::SeqCst);
        *open(&self.item) = Some(projects);
        Box::pin(async { Ok(()) })
    }
    fn tell(&self, projects: Value) -> BoxFuture<'_, Result<(), String>> {
        open(&self.told).push(projects);
        Box::pin(async { Ok(()) })
    }
}

/// Signed in nowhere, and lists what was cloned like the real one.
struct Host {
    db: Arc<Mutex<Database>>,
}

impl PrepHost for Host {
    fn credential<'a>(
        &'a self,
        _spec: &'a PrepSpec,
    ) -> BoxFuture<'a, Result<Option<GitCred>, String>> {
        Box::pin(async { Err("Noyce is not signed in there.".to_owned()) })
    }
    fn agent_ready<'a>(
        &'a self,
        _spec: &'a PrepSpec,
        _root: &'a Path,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async { Err("No agent is started for this.".to_owned()) })
    }
    fn launch<'a>(
        &'a self,
        _spec: &'a PrepSpec,
        _record: &'a WorktreeRecord,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async { Err("No agent is started for this.".to_owned()) })
    }
    fn cloned<'a>(&'a self, folder: &'a Path) -> BoxFuture<'a, ()> {
        Box::pin(crate::folders::remember(&self.db, folder))
    }
}

struct Desk {
    dir: tempfile::TempDir,
    ready: Ready,
    shared: Arc<Fake>,
    around: Arc<StdMutex<Around>>,
}

const PLENTY: Around = Around {
    on_battery: Some(false),
    metered: None,
    free: Some(FREE_BYTES),
};

impl Desk {
    /// A computer that has him, with a second one somewhere.
    fn new() -> Self {
        // Everything in the temp folder of the system is one project, so not there.
        let beside = std::env::current_exe().unwrap();
        let dir = tempfile::Builder::new()
            .prefix("noyce-ready")
            .tempdir_in(beside.parent().unwrap())
            .unwrap();
        let db = Arc::new(Mutex::new(Database::open_in_memory().unwrap()));
        let shared = Arc::new(Fake::default());
        shared.holder.store(true, Ordering::SeqCst);
        let around = Arc::new(StdMutex::new(PLENTY));
        let says = around.clone();
        let ready = Ready {
            db: db.clone(),
            shared: shared.clone(),
            env: PrepEnv {
                local_root: dir.path().join("repos"),
                worktree_root: dir.path().join("worktrees"),
                state_dir: dir.path().join("state"),
                allow_local_urls: true,
                host: Arc::new(Host { db }),
            },
            file: dir.path().join("jake-projects.json"),
            look: Arc::new(move |_| *open(&says)),
            most_bytes: MOST_BYTES,
            board: Arc::default(),
        };
        Self {
            dir,
            ready,
            shared,
            around,
        }
    }

    /// A project on a server, with one commit.
    fn server(&self, name: &str) -> String {
        let bare = self.dir.path().join("servers/acme").join(name);
        std::fs::create_dir_all(&bare).unwrap();
        git(&bare, &["init", "--bare", "-b", "main"]);
        git(&bare, &["config", "uploadpack.allowFilter", "true"]);
        git(&bare, &["config", "uploadpack.allowAnySHA1InWant", "true"]);
        self.push(name, "first.txt");
        let path = bare.to_string_lossy().replace('\\', "/");
        format!("file:///{}", path.trim_start_matches('/'))
    }

    /// Somebody pushes a file to a project.
    fn push(&self, name: &str, file: &str) {
        let work = self.dir.path().join("elsewhere").join(name);
        if !work.exists() {
            std::fs::create_dir_all(&work).unwrap();
            git(&work, &["init", "-b", "main"]);
            let bare = self.dir.path().join("servers/acme").join(name);
            git(&work, &["remote", "add", "origin", &bare.to_string_lossy()]);
        }
        std::fs::write(work.join(file), format!("{file}\n")).unwrap();
        git(&work, &["add", "."]);
        git(&work, &["commit", "-m", file]);
        git(&work, &["push", "origin", "main"]);
    }

    /// The list in the account, the project used last first.
    fn list(&self, projects: &[(&str, &str)]) {
        let one = |(place, (name, remote)): (usize, &(&str, &str))| {
            let day = 28 - u32::try_from(place).unwrap();
            json!({"name": name, "remote": remote, "used_at": format!("2025-12-{day}T00:00:00Z")})
        };
        *open(&self.shared.item) = Some(projects.iter().enumerate().map(one).collect());
    }

    fn copy(&self, name: &str) -> PathBuf {
        // `file:///a/b/servers/acme/shop` is kept under its last three parts.
        self.dir.path().join("repos/local/servers/acme").join(name)
    }

    async fn ask(&self, request: Value) -> Value {
        self.ready.command(&request).await.unwrap()
    }

    async fn shown(&self) -> Value {
        self.ask(json!({})).await
    }

    /// The next look is a day later.
    fn a_day_later(&self) {
        self.ready.change(|kept| {
            let day = chrono::Duration::days(1);
            kept.copies.iter_mut().for_each(|it| it.fetched_at -= day);
            kept.missing.iter_mut().for_each(|it| it.again_at -= day);
        });
    }
}

fn names(list: &Value) -> Vec<&str> {
    let all = list.as_array().unwrap().iter();
    all.map(|it| it["name"].as_str().unwrap()).collect()
}

/// Contents that Git would have to ask the server for.
fn lacks(folder: &Path, commit: &str) -> usize {
    let args = ["rev-list", "--objects", "--missing=print", "--no-walk"];
    let all = git(folder, &[&args[..], &[commit]].concat());
    all.lines().filter(|it| it.starts_with('?')).count()
}

#[tokio::test]
async fn a_project_is_cloned_once_and_stays_fresh_without_touching_its_files() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    desk.push("shop", "second.txt");
    desk.list(&[("shop", &shop)]);
    desk.ready.pass().await;
    let copy = desk.copy("shop");
    assert!(copy.join("second.txt").is_file());
    // What only an old version has stays on the server until somebody looks at it.
    let filter = git(&copy, &["config", "remote.origin.partialclonefilter"]);
    assert_eq!(filter, "blob:none");
    let shown = desk.shown().await;
    assert_eq!(names(&shown["copies"]), ["shop"]);
    assert!(shown["bytes"].as_u64().unwrap() > 0, "{shown}");
    assert_eq!(shown["missing"], json!([]));
    // Jake finds it like any other project.
    let known = crate::folders::projects(&*desk.ready.db.lock().await).unwrap();
    assert!(known.iter().any(|it| it.name == "shop"));

    let was = git(&copy, &["rev-parse", "HEAD"]);
    desk.push("shop", "third.txt");
    desk.ready.pass().await;
    let main = "refs/remotes/origin/main";
    assert_eq!(git(&copy, &["rev-parse", main]), was, "not within the hour");
    desk.a_day_later();
    desk.ready.pass().await;
    assert_ne!(git(&copy, &["rev-parse", main]), was);
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), was);
    assert!(!copy.join("third.txt").exists());
    // A task can start from it without a connection.
    assert_eq!(lacks(&copy, main), 0);
    let state = std::fs::read_dir(desk.dir.path().join("state")).unwrap();
    assert_eq!(state.count(), 0, "no record is left of it");
}

#[tokio::test]
async fn only_the_one_that_has_him_and_the_next_in_line_copy() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    desk.list(&[("shop", &shop)]);
    desk.shared.holder.store(false, Ordering::SeqCst);
    desk.ready.pass().await;
    assert!(!desk.copy("shop").exists());
    desk.shared.next.store(true, Ordering::SeqCst);
    // With one computer there is nobody to be ready for.
    desk.shared.alone.store(true, Ordering::SeqCst);
    desk.ready.pass().await;
    assert!(!desk.copy("shop").exists());
    desk.shared.alone.store(false, Ordering::SeqCst);
    desk.ready.pass().await;
    assert!(desk.copy("shop").exists());
    assert_eq!(desk.shared.writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn nothing_is_copied_on_battery_on_a_metered_line_or_on_a_full_disk() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    desk.list(&[("shop", &shop)]);
    for (around, why) in [
        (
            Around {
                on_battery: Some(true),
                ..PLENTY
            },
            "plugged in",
        ),
        (
            Around {
                metered: Some(true),
                ..PLENTY
            },
            "not metered",
        ),
        (
            Around {
                free: Some(FREE_BYTES - 1),
                ..PLENTY
            },
            "10 GB",
        ),
        (
            Around {
                free: None,
                ..PLENTY
            },
            "10 GB",
        ),
    ] {
        *open(&desk.around) = around;
        desk.ready.pass().await;
        assert!(!desk.copy("shop").exists(), "{around:?}");
        let shown = desk.shown().await;
        assert!(shown["waits"].as_str().unwrap().contains(why), "{shown}");
        assert_eq!(shown["missing"], json!([]), "waiting is no failure");
    }
    // A system that does not say is not one that says no.
    *open(&desk.around) = Around {
        on_battery: None,
        ..PLENTY
    };
    desk.ready.pass().await;
    assert!(desk.copy("shop").exists());
    assert_eq!(desk.shown().await["waits"], Value::Null);
}

#[tokio::test]
async fn a_folder_of_the_persons_is_used_and_never_touched() {
    let desk = Desk::new();
    let (shop, api) = (desk.server("shop"), desk.server("api"));
    // The project is on this computer already.
    let own = desk.dir.path().join("code/shop");
    std::fs::create_dir_all(own.parent().unwrap()).unwrap();
    git(own.parent().unwrap(), &["clone", &shop, "shop"]);
    crate::folders::remember(&desk.ready.db, &own).await;
    // Something else is where the copy would be.
    let taken = desk.copy("api");
    std::fs::create_dir_all(&taken).unwrap();
    std::fs::write(taken.join("notes.txt"), "mine").unwrap();
    desk.push("shop", "second.txt");
    let before = git(&own, &["for-each-ref"]);

    desk.list(&[("shop", &shop), ("api", &api)]);
    desk.ready.pass().await;
    assert!(!desk.copy("shop").exists());
    assert_eq!(git(&own, &["for-each-ref"]), before);
    assert_eq!(std::fs::read_dir(&taken).unwrap().count(), 1);
    assert!(desk.copy("api-2").join("first.txt").is_file());
    desk.ask(json!({"do": "remove"})).await;
    assert!(!desk.copy("api-2").exists());
    assert_eq!(std::fs::read(taken.join("notes.txt")).unwrap(), b"mine");
    assert!(own.join("first.txt").is_file());
}

#[tokio::test]
async fn one_that_fails_is_named_with_its_reason_and_tried_again() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    let gone = shop.replace("shop", "gone");
    desk.list(&[("gone", &gone), ("shop", &shop)]);
    desk.ready.pass().await;
    let shown = desk.shown().await;
    assert_eq!(names(&shown["copies"]), ["shop"], "the others go on");
    assert_eq!(names(&shown["missing"]), ["gone"]);
    let why = shown["missing"][0]["why"].as_str().unwrap();
    assert!(
        why.contains("Git could not read servers/acme/gone"),
        "{why}"
    );
    // It is there now, but its time has not come.
    desk.server("gone");
    desk.ready.pass().await;
    assert!(!desk.copy("gone").exists());
    let after = desk.ask(json!({"do": "again", "remote": gone})).await;
    assert_eq!(names(&after["missing"]), ["gone"], "until it worked");
    desk.ready.pass().await;
    assert!(desk.copy("gone").exists());
    assert_eq!(desk.shown().await["missing"], json!([]));
}

#[tokio::test]
async fn a_large_project_is_not_kept() {
    let mut desk = Desk::new();
    let shop = desk.server("shop");
    desk.list(&[("shop", &shop)]);
    desk.ready.most_bytes = 100;
    desk.ready.pass().await;
    let shown = desk.shown().await;
    assert_eq!(shown["missing"][0]["large"], true, "{shown}");
    let left = std::fs::read_dir(desk.copy("shop").parent().unwrap());
    assert_eq!(left.unwrap().count(), 0, "nothing half made stays");
    desk.a_day_later();
    desk.ready.most_bytes = MOST_BYTES;
    desk.ready.pass().await;
    assert!(!desk.copy("shop").exists(), "not downloaded every day");
}

#[tokio::test]
async fn there_are_never_more_than_five_and_work_is_not_deleted_for_a_new_one() {
    let desk = Desk::new();
    let all: Vec<(String, String)> = (0..7)
        .map(|it| (format!("p{it}"), desk.server(&format!("p{it}"))))
        .collect();
    let list = |places: &[usize]| {
        let some = places.iter().map(|it| (&*all[*it].0, &*all[*it].1));
        desk.list(&some.collect::<Vec<_>>());
    };
    list(&[0, 1, 2, 3, 4, 5]);
    desk.ready.pass().await;
    assert_eq!(names(&desk.shown().await["copies"]).len(), 5);
    assert!(
        !desk.copy("p5").exists(),
        "the sixth is not among the newest"
    );
    // p3 and p4 are not used any more. In p3 is something that is nowhere else.
    std::fs::write(desk.copy("p3").join("new.txt"), "mine").unwrap();
    list(&[5, 0, 1, 2, 6]);
    desk.ready.pass().await;
    assert!(desk.copy("p5").exists() && !desk.copy("p4").exists());
    assert!(desk.copy("p3").join("new.txt").is_file());
    let shown = desk.shown().await;
    assert_eq!(names(&shown["copies"]).len(), 5);
    assert_eq!(names(&shown["missing"]), ["p6"]);
    assert!(
        shown["missing"][0]["why"]
            .as_str()
            .unwrap()
            .contains("5 copies")
    );
}

#[tokio::test]
async fn removing_the_copies_keeps_every_kind_of_work() {
    let desk = Desk::new();
    let kinds = [
        "clean", "file", "ignored", "commit", "stash", "saved", "tree",
    ];
    let servers: Vec<String> = kinds.iter().map(|it| desk.server(it)).collect();
    for (kind, server) in kinds.iter().zip(&servers) {
        // Past the limit of five, to have one of each.
        desk.list(&[(kind, server)]);
        let project = desk.ready.list().remove(0);
        assert!(desk.ready.prepare(&project, None).await == Next::Go);
    }
    let at = |kind: &str| desk.copy(kind);
    std::fs::write(at("file").join("new.txt"), "mine").unwrap();
    std::fs::write(at("ignored").join(".git/info/exclude"), ".env\n").unwrap();
    std::fs::write(at("ignored").join(".env"), "KEY=1").unwrap();
    git(&at("commit"), &["commit", "--allow-empty", "-m", "mine"]);
    std::fs::write(at("stash").join("first.txt"), "mine").unwrap();
    git(&at("stash"), &["stash"]);
    let work = git(
        &at("saved"),
        &["commit-tree", "HEAD^{tree}", "-p", "HEAD", "-m", "x"],
    );
    git(&at("saved"), &["update-ref", "refs/noyce/jake/one", &work]);
    let tree = desk.dir.path().join("tree-of-a-task");
    git(
        &at("tree"),
        &["worktree", "add", "-b", "task", &tree.to_string_lossy()],
    );

    let shown = desk.ask(json!({"do": "remove"})).await;
    assert!(!at("clean").exists());
    assert_eq!(names(&shown["copies"]), kinds[1..], "{shown}");
    for copy in shown["copies"].as_array().unwrap() {
        let note = copy["note"].as_str().unwrap_or_default();
        assert!(
            note.starts_with("It has") || note.starts_with("Tasks"),
            "{copy}"
        );
    }
    assert_eq!(shown["on"], false);
    // Off is off, also for what is new.
    desk.list(&[("clean", &servers[0])]);
    desk.ready.pass().await;
    assert!(!at("clean").exists());
    // On again, it comes back. The task is over, so its project makes room.
    desk.ask(json!({"do": "on"})).await;
    std::fs::remove_dir_all(&tree).unwrap();
    desk.ready.pass().await;
    assert!(at("clean").exists() && !at("tree").exists());
    assert!(kinds[1..6].iter().all(|it| at(it).exists()));
}

/// The list is a file: whatever it says, only Noyce's own folder is touched.
#[tokio::test]
async fn nothing_outside_noyces_folder_is_deleted() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    let own = desk.dir.path().join("code");
    std::fs::create_dir_all(&own).unwrap();
    git(&own, &["clone", &shop, "shop"]);
    let copied = |folder: PathBuf| Copied {
        name: "shop".into(),
        remote: shop.clone(),
        folder,
        bytes: 0,
        fetched_at: Utc::now(),
        note: None,
    };
    let sneaky = desk.dir.path().join("repos/../code/shop");
    std::fs::create_dir_all(desk.dir.path().join("repos")).unwrap();
    desk.ready
        .change(|kept| kept.copies = vec![copied(own.join("shop")), copied(sneaky)]);
    let shown = desk.ask(json!({"do": "remove"})).await;
    assert_eq!(names(&shown["copies"]).len(), 2);
    assert!(own.join("shop/first.txt").is_file());
}

#[tokio::test]
async fn what_a_restart_cut_off_is_cleared_and_begins_again() {
    let desk = Desk::new();
    let shop = desk.server("shop");
    let copy = desk.copy("shop");
    let half = copy.with_file_name(".shop.noyce-partial-quiet-1");
    let other = copy.with_file_name(".shop-front.noyce-partial-prep-1");
    std::fs::create_dir_all(half.join("objects")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    desk.ready.change(|kept| kept.begun = Some(shop.clone()));
    desk.ready.pass().await;
    assert!(!half.exists());
    assert!(other.exists(), "of another project");
    assert_eq!(desk.ready.kept().begun, None);
}

/// A clone that never ends, until the person turns it off.
#[tokio::test]
async fn turning_it_off_ends_what_runs() {
    let desk = Desk::new();
    let host = Quiet {
        ready: desk.ready.clone(),
        ended: StdMutex::default(),
    };
    let folder = desk.dir.path().join("half");
    let off = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        desk.ask(json!({"do": "off"})).await;
    };
    let ends = tokio::time::timeout(4 * MEASURE, host.ends(&folder));
    let (why, ()) = tokio::join!(ends, off);
    assert_eq!(why.as_deref(), Ok("Turned off."));
    assert_eq!(*open(&host.ended), Some(Ended::Off));
}

/// One chat in a project with that remote, on this computer.
async fn worked_in(desk: &Desk, name: &str, remote: &str) -> PathBuf {
    let folder = desk.dir.path().join("code").join(name);
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    let config = format!("[remote \"origin\"]\n\turl = {remote}\n");
    std::fs::write(folder.join(".git/config"), config).unwrap();
    let path = folder.to_string_lossy().into_owned();
    let project = crate::folders::project_at(&path);
    let log = noyce_store::SourceCheckpoint {
        file_path: name.into(),
        last_read_offset: 0,
        file_size: 0,
        fingerprint: String::new(),
        last_ingested_at: Utc::now(),
    };
    let session: noyce_core::Session = serde_json::from_value(json!({
        "id": format!("codex:{name}"), "agent": "codex", "surface": "cli",
        "project_id": project.id, "parent_session_id": null, "model": null, "title": null,
        "state": "idle", "pid": null, "started_at": Utc::now(), "last_event_at": Utc::now(),
    }))
    .unwrap();
    let mut db = desk.ready.db.lock().await;
    db.commit_batch(&[project], &[session], &[], &[], &[], &log)
        .unwrap();
    folder
}

#[tokio::test]
async fn the_list_has_addresses_without_secrets_and_is_written_when_it_changes() {
    let desk = Desk::new();
    let secret = "https://me:tok-SECRET@github.com/acme/shop.git";
    worked_in(&desk, "shop", secret).await;
    worked_in(&desk, "local", "/srv/local.git").await;
    desk.list(&[("api", "https://github.com/acme/api.git")]);
    // Not cloned from the real servers.
    *open(&desk.around) = Around::default();
    desk.ready.pass().await;
    let item = open(&desk.shared.item).clone().unwrap();
    assert_eq!(names(&item), ["shop", "api"], "what others used stays");
    assert_eq!(item[0]["remote"], "https://github.com/acme/shop.git");
    assert!(!item.to_string().contains("SECRET"));
    // It is on this computer, so no second one is made.
    let here = desk.ready.known().await.unwrap().1;
    assert!(here.contains("github.com/acme/shop"), "{here:?}");
    desk.ready.pass().await;
    assert_eq!(desk.shared.writes.load(Ordering::SeqCst), 1);
    // Hidden from the projects, it is off the list too.
    let shop = crate::folders::projects(&*desk.ready.db.lock().await).unwrap();
    let shop = shop.iter().find(|it| it.name == "shop").unwrap().id.clone();
    let db = desk.ready.db.clone();
    db.lock().await.set_project_archived(&shop, true).unwrap();
    desk.ready.pass().await;
    assert_eq!(names(open(&desk.shared.item).as_ref().unwrap()), ["api"]);
}

#[tokio::test]
async fn a_computer_without_him_tells_what_is_used_there() {
    let desk = Desk::new();
    desk.shared.holder.store(false, Ordering::SeqCst);
    let folder = worked_in(&desk, "shop", "git@github.com:acme/shop.git").await;
    desk.ready.pass().await;
    desk.ready.pass().await;
    let told = open(&desk.shared.told).clone();
    assert_eq!(told.len(), 1, "once");
    assert_eq!(told[0][0]["remote"], "https://github.com/acme/shop.git");
    assert_eq!(desk.shared.writes.load(Ordering::SeqCst), 0);
    // The one that has him puts it on the list. What is no address stays out.
    let holder = Desk::new();
    let bad = json!([{"name": "x", "remote": "ext::sh -c id", "used_at": Utc::now()}, 7]);
    assert_eq!(holder.ready.projects(&bad), []);
    let used = holder.ready.projects(&told[0]);
    holder.ready.share(&used).await;
    assert_eq!(names(open(&holder.shared.item).as_ref().unwrap()), ["shop"]);
    // Deleted by the person, it is not brought up again.
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!(desk.ready.known().await.unwrap().0, []);
}

#[tokio::test]
async fn a_task_gets_a_project_that_is_only_on_another_computer() {
    let desk = Desk::new();
    let remotes: Vec<String> = ["a", "b", "c", "d", "e", "site"]
        .map(|it| desk.server(it))
        .into();
    let names = ["a", "b", "c", "d", "e", "site"].into_iter();
    let list: Vec<(&str, &str)> = names.zip(remotes.iter().map(String::as_str)).collect();
    desk.list(&list);
    let site = of(desk.ready.list().last().unwrap());
    assert_eq!(site.name, "site");
    assert_eq!(only_there(&desk.ready.list(), &[]).len(), 6);
    // Nobody waits for the sixth, so it is not kept ready.
    desk.ready.pass().await;
    assert!(!desk.copy("site").exists());
    assert_eq!(desk.ready.want("unknown").await, None);
    // The task says why it does not begin, and gets it before the others.
    open(&desk.around).on_battery = Some(true);
    let said = desk.ready.want(&site.id).await.unwrap().unwrap();
    assert!(
        said.contains("I copy it here first") && said.contains("plugged in"),
        "{said}"
    );
    open(&desk.around).on_battery = Some(false);
    desk.ready.pass().await;
    assert!(desk.copy("site").join("first.txt").exists());
    let here = desk.ready.db.lock().await.list_projects().unwrap();
    assert!(here.iter().any(|it| it.id == site.id), "the task finds it");
    assert!(!only_there(&desk.ready.list(), &here).contains(&site));
}

#[tokio::test]
async fn a_task_hears_why_a_project_cannot_be_copied() {
    let desk = Desk::new();
    let nowhere = "file:///nowhere/acme/site";
    desk.list(&[("site", nowhere)]);
    let id = of(&desk.ready.list()[0]).id;
    assert!(desk.ready.want(&id).await.unwrap().is_ok());
    desk.ready.pass().await;
    let why = desk.ready.want(&id).await.unwrap().unwrap_err();
    assert!(why.contains("I could not copy it here"), "{why}");
    // Said again, it is tried again.
    assert!(desk.ready.want(&id).await.unwrap().is_ok());
    desk.ask(json!({"do": "off"})).await;
    let why = desk.ready.want(&id).await.unwrap().unwrap_err();
    assert!(why.contains("Settings > Jake"), "{why}");
}
