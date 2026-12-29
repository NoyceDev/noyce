use super::*;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// Undoes v25 and everything after it, and puts one chat in, as an older Noyce left it: with the
/// marks of its repairs, which every database in use has.
const OLD: &str = "
    DROP TABLE jake_event; DROP TABLE jake_cursor; DROP TABLE jake_brief_item; DROP TABLE jake_task;
    DROP TABLE jake_step; DROP TABLE jake_session; DROP TABLE jake_outbox; DROP TABLE jake_message;
    DROP TABLE jake_list_item; DROP TABLE jake_reminder; DROP TABLE jake_reply;
    DROP TABLE jake_reaction; DROP TABLE jake_star;
    ALTER TABLE automation_notice DROP COLUMN title;
    DROP INDEX idx_usage_session_totals;
    DROP TABLE action_receipt;
    DROP INDEX idx_presentation_pinned; DROP INDEX idx_presentation_snoozed; DROP INDEX idx_presentation_tidied;
    ALTER TABLE conversation_presentation DROP COLUMN pinned;
    ALTER TABLE conversation_presentation DROP COLUMN snoozed_until;
    ALTER TABLE conversation_presentation DROP COLUMN snooze_waited;
    ALTER TABLE conversation_presentation DROP COLUMN kept_at;
    ALTER TABLE conversation_presentation DROP COLUMN tidied_at;
    DELETE FROM schema_migrations WHERE version >= 25;
    INSERT INTO schema_migrations(version, applied_at) VALUES (1001, 'repaired'), (1002, 'repaired');
    INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
    INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
        VALUES ('codex:a','codex','cli','p','idle','2026-11-10T09:00:00+00:00','2026-11-10T10:00:00+00:00');";
const OLD_SCHEMA: i64 = 24;

fn old(path: &Path) {
    drop(Database::open(path).expect("new database"));
    let conn = Connection::open(path).expect("open");
    conn.execute_batch(OLD).expect("make it old");
    say(&conn, 0..400);
}

fn say(conn: &Connection, turns: std::ops::Range<i64>) {
    for turn in turns {
        conn.execute(
            "INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
             VALUES (?1,'codex:a',?2,'user',?3,'2026-11-10T09:00:00+00:00')",
            params![format!("e{turn}"), turn, "words ".repeat(100)],
        )
        .expect("message");
    }
}

/// The layout of a database and how much is in it.
fn holds(conn: &Connection) -> BTreeMap<String, String> {
    let mut statement = conn
        .prepare("SELECT type || ' ' || name, COALESCE(sql, '') FROM sqlite_master")
        .expect("layout");
    let mut all: BTreeMap<String, String> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("layout")
        .map(|row| row.expect("row"))
        .collect();
    for table in ["schema_migrations", "chat_event", "session", "usage_record"] {
        let rows: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .expect("rows");
        all.insert(format!("rows of {table}"), rows.to_string());
    }
    all
}

fn read(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).expect("read")
}

fn messages(path: &Path) -> i64 {
    read(path)
        .query_row("SELECT count(*) FROM chat_event", [], |row| row.get(0))
        .expect("messages")
}

fn refused(opened: Result<Database, Error>) -> Error {
    opened.err().expect("the database is not opened")
}

struct Home {
    dir: tempfile::TempDir,
    path: PathBuf,
}

fn home() -> Home {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    old(&path);
    Home { dir, path }
}

impl Home {
    fn copies(&self) -> Copies {
        Copies::of(&self.path)
    }

    fn file(&self, copy: &DatabaseCopy) -> PathBuf {
        self.copies().dir.join(&copy.name)
    }
}

/// A newer version was here: it raised the number and the person went on writing.
fn newer_was_here(path: &Path) {
    drop(Database::open(path).expect("update"));
    let conn = Connection::open(path).expect("open");
    conn.execute_batch(&format!(
        "INSERT INTO schema_migrations(version, applied_at) VALUES ({}, 'later');",
        SCHEMA_VERSION + 1
    ))
    .expect("newer");
    say(&conn, 400..450);
}

#[test]
fn schema_version_is_the_number_of_the_newest_migration() {
    let db = Database::open_in_memory().expect("database");
    assert_eq!(
        db.schema_version().expect("version"),
        SCHEMA_VERSION,
        "a migration was added: raise SCHEMA_VERSION with it, or no copy is kept before it"
    );
}

#[test]
fn an_update_keeps_a_copy_of_everything_first() {
    let home = home();
    // Another program still has the database open, so the last messages are only in its log.
    let other = Connection::open(&home.path).expect("other");
    say(&other, 400..410);
    let before = holds(&other);
    let log = fs::metadata(home.dir.path().join("state.db-wal")).expect("log");
    assert!(log.len() > 0);

    let db = Database::open(&home.path).expect("update");
    assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
    let copies = home.copies().list();
    assert_eq!(copies.len(), 1);
    let copy = &copies[0];
    assert_eq!(
        (copy.kind, copy.schema, copy.version.as_str()),
        (CopyKind::Before, OLD_SCHEMA, VERSION)
    );
    assert!(copy.readable && copy.bytes > 0);
    assert_eq!(holds(&read(&home.file(copy))), before);
    assert_eq!(home.copies().now(), None);
    let header = fs::read(home.file(copy)).expect("copy");
    assert_eq!(header[18..20], [1, 1], "whole without a log beside it");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |path: &Path| fs::metadata(path).expect("mode").permissions().mode() & 0o777;
        assert_eq!(mode(&home.file(copy)), 0o600);
        assert_eq!(mode(&home.copies().dir), 0o700);
    }

    drop(db);
    drop(Database::open(&home.path).expect("again"));
    assert_eq!(home.copies().list().len(), 1, "no copy without an update");
}

#[test]
fn a_new_database_has_nothing_to_copy() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    drop(Database::open(&path).expect("new"));
    drop(Database::open(&path).expect("again"));
    assert!(!Copies::of(&path).dir.exists());
}

/// A change somebody forgot to number is only seen when it has run, but still in time.
#[test]
fn a_change_without_a_number_gets_its_copy_too() {
    let home = home();
    drop(Database::open(&home.path).expect("update"));
    let first = home.copies().list();
    Connection::open(&home.path)
        .expect("open")
        .execute_batch("DROP INDEX idx_usage_session_totals;")
        .expect("without the index");
    drop(Database::open(&home.path).expect("open"));
    let copies = home.copies().list();
    assert_eq!(copies.len(), first.len() + 1);
    let index = |path: &Path| holds(&read(path)).contains_key("index idx_usage_session_totals");
    assert!(!index(&home.file(&copies[0])), "it is from before");
    assert!(index(&home.path));
    drop(Database::open(&home.path).expect("again"));
    assert_eq!(home.copies().list().len(), copies.len());
}

#[test]
fn too_little_room_is_said_and_nothing_starts() {
    let home = home();
    let before = holds(&read(&home.path));
    let full = Copies {
        free: Some(|_| Some(3_000_000)),
        ..home.copies()
    };
    let error = refused(Database::open_with(&home.path, &full));
    assert!(matches!(error, Error::NoRoom { .. }), "{error}");
    let said = error.to_string();
    assert!(
        said.contains("and 3 MB is free. Nothing was changed."),
        "{said}"
    );
    assert!(
        matches!(full.now(), Some(DatabaseNow::Stopped(why))
            if why.starts_with("keeping a copy of your chats first needs")),
        "the app can read why"
    );
    assert_eq!(holds(&read(&home.path)), before);
    assert!(full.list().is_empty());

    drop(Database::open(&home.path).expect("with room"));
    assert_eq!(home.copies().list().len(), 1);
    assert_eq!(home.copies().now(), None);
}

#[test]
fn a_copy_that_cannot_be_written_stops_the_update() {
    let home = home();
    let before = holds(&read(&home.path));
    fs::write(&home.copies().dir, "in the way").expect("file");
    let error = refused(Database::open(&home.path));
    assert!(matches!(error, Error::NoCopy(_)), "{error}");
    assert_eq!(holds(&read(&home.path)), before);
}

/// The update is ended by an error at one step after the other. Each time the old database is
/// there as it was, and in the end the update goes through.
#[test]
fn an_update_that_fails_at_any_step_changes_nothing() {
    let home = home();
    let before = holds(&read(&home.path));
    let mut failed = 0;
    for stop in (0..).step_by(17) {
        let mut db = Database::open_migrated(&home.path).expect("open");
        let steps = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&steps);
        db.conn
            .progress_handler(
                20,
                Some(move || count.fetch_add(1, Ordering::Relaxed) == stop),
            )
            .expect("handler");
        match db.brought_up_to_date(&home.copies()) {
            Err(_) => failed += 1,
            Ok(_) if steps.load(Ordering::Relaxed) <= stop => break,
            // The error fell on something the update can do without.
            Ok(_) => {}
        }
        assert_eq!(messages(&home.path), 400, "after a stop at {stop}");
        let now = holds(&read(&home.path));
        if now.get("rows of schema_migrations") == before.get("rows of schema_migrations") {
            assert_eq!(now, before, "stopped at {stop}");
        }
    }
    assert!(failed > 10, "only {failed} steps were tried");
    let db = Database::open(&home.path).expect("whole");
    assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
    let copies = home.copies().list();
    assert_eq!(copies.len(), 1, "the same copy served every try");
    assert_eq!(holds(&read(&home.file(&copies[0]))), before);
}

/// The computer stops in the middle of the update. What is on the drive at each step is set
/// aside, and each of these opens as either the old database or the new one, never as a mix.
#[test]
fn a_power_cut_at_any_step_leaves_a_whole_database() {
    let home = home();
    let before = holds(&read(&home.path));
    let cuts = Arc::new(Mutex::new(Vec::<PathBuf>::new()));
    let mut db = Database::open_migrated(&home.path).expect("open");
    // Little memory, so that unfinished changes really reach the log.
    db.conn.pragma_update(None, "cache_size", 4).expect("cache");
    let (root, seen) = (home.dir.path().to_path_buf(), Arc::clone(&cuts));
    let mut steps = 0;
    db.conn
        .progress_handler(
            50,
            Some(move || {
                steps += 1;
                if steps % 40 != 0 {
                    return false;
                }
                let mut seen = seen.lock().expect("cuts");
                let cut = root.join(format!("cut-{}", seen.len()));
                fs::create_dir(&cut).expect("folder");
                for file in ["state.db", "state.db-wal"] {
                    let _ = fs::copy(root.join(file), cut.join(file));
                }
                seen.push(cut);
                false
            }),
        )
        .expect("handler");
    let db = db.brought_up_to_date(&home.copies()).expect("update");
    let after = holds(&db.conn);
    let cuts = cuts.lock().expect("cuts");
    let mut unfinished = 0;
    let mut in_the_log = 0;
    for cut in cuts.iter() {
        let path = cut.join("state.db");
        if fs::metadata(cut.join("state.db-wal")).is_ok_and(|log| log.len() > 0) {
            in_the_log += 1;
        }
        let found = holds(&Connection::open(&path).expect("open"));
        if found == before {
            unfinished += 1;
        } else {
            assert_eq!(found, after, "{}", cut.display());
        }
        let next = Database::open(&path).expect("the next start");
        assert_eq!(holds(&next.conn), after, "{}", cut.display());
    }
    assert!(unfinished > 5, "only {unfinished} of {}", cuts.len());
    assert!(in_the_log > 0, "no unfinished change was on the drive");
}

#[test]
fn a_service_that_restarts_after_a_failed_update_does_not_copy_again() {
    let home = home();
    let conn = Connection::open(&home.path).expect("open");
    // A view where the update wants a table with an index.
    conn.execute_batch("CREATE VIEW jake_event AS SELECT 1 AS seen_at;")
        .expect("in the way");
    let mut names = Vec::new();
    for _ in 0..3 {
        let error = refused(Database::open(&home.path));
        assert!(matches!(error, Error::NotUpdated(_)), "{error}");
        assert_eq!(schema_version(&conn).expect("version"), OLD_SCHEMA);
        names.push(home.copies().list().remove(0).name);
    }
    assert_eq!(names[0], names[1]);
    assert_eq!(names[1], names[2]);
    // The old version writes on: the next try needs a copy of that.
    std::thread::sleep(Duration::from_millis(20));
    say(&conn, 400..401);
    assert!(Database::open(&home.path).is_err());
    let copies = home.copies().list();
    assert_ne!(copies[0].name, names[0]);
    assert_eq!(messages(&home.file(&copies[0])), 401);
}

#[test]
fn two_programs_that_start_together_update_once() {
    let home = home();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let db = Database::open(&home.path).expect("open");
                assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
            });
        }
    });
    let copies = home.copies().list();
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].schema, OLD_SCHEMA);
}

#[test]
fn copies_go_by_rule_but_never_what_the_person_had() {
    let home = home();
    let copies = home.copies();
    private_folder(&copies.dir).expect("folder");
    let put = |kind, days| {
        let copy = DatabaseCopy {
            name: String::new(),
            kind,
            version: "2.6.0".into(),
            schema: 30,
            made_at: Utc::now() - chrono::Duration::days(days),
            bytes: 0,
            readable: true,
        };
        let name = write_name(&copy);
        fs::write(copies.dir.join(&name), "").expect("copy");
        name
    };
    let newest = put(CopyKind::Before, 1);
    let second = put(CopyKind::Before, 20);
    let third = put(CopyKind::Before, 25);
    let aside = put(CopyKind::Aside, 400);
    fs::write(copies.dir.join("before_2.6.0_30_x.db.part"), "").expect("part");
    fs::write(copies.dir.join("notes.txt"), "").expect("something else");
    let names = || -> Vec<String> { copies.list().into_iter().map(|it| it.name).collect() };
    assert_eq!(
        names(),
        [&newest, &second, &third, &aside].map(Clone::clone)
    );
    copies.tidy_up();
    assert_eq!(names(), [&newest, &second, &aside].map(Clone::clone));
    assert!(!copies.dir.join("before_2.6.0_30_x.db.part").exists());
    assert!(copies.dir.join("notes.txt").exists());

    copies.delete(&newest).expect("delete");
    let old = put(CopyKind::Before, 31);
    copies.tidy_up();
    assert_eq!(names(), [&second, &aside].map(Clone::clone));
    assert!(copies.delete(&old).is_err());
    assert!(copies.delete("../state.db").is_err());
    assert!(home.path.exists());
}

#[test]
fn the_older_version_is_offered_the_copy_it_can_read() {
    let home = home();
    assert_eq!(home.copies().offer(OLD_SCHEMA), None);
    newer_was_here(&home.path);
    // The newer version kept one as well, which this one cannot read.
    let theirs = write_name(&DatabaseCopy {
        name: String::new(),
        kind: CopyKind::Before,
        version: "99.0.0".into(),
        schema: SCHEMA_VERSION + 1,
        made_at: Utc::now() + chrono::Duration::hours(1),
        bytes: 0,
        readable: false,
    });
    fs::write(home.copies().dir.join(&theirs), "").expect("copy");

    // It still opens the database, as versions always could, and offers the copy.
    let db = Database::open(&home.path).expect("the older version");
    let offer = home
        .copies()
        .offer(db.schema_version().expect("version"))
        .expect("a copy");
    assert_eq!(offer.schema, OLD_SCHEMA);
    assert!(home.copies().ask(&theirs, None).is_err());
}

#[test]
fn going_back_keeps_what_was_written_since() {
    let home = home();
    newer_was_here(&home.path);
    let offer = home.copies().offer(SCHEMA_VERSION + 1).expect("offer");
    // A tool of a running agent still has the database open.
    let other = Connection::open(&home.path).expect("other");
    let count = |conn: &Connection| -> i64 {
        conn.query_row("SELECT count(*) FROM chat_event", [], |row| row.get(0))
            .expect("messages")
    };
    assert_eq!(count(&other), 450);

    let copies = home.copies();
    copies.ask(&offer.name, Some("1.0.0")).expect("ask");
    assert_eq!(copies.go_back_if_asked(VERSION).expect("not now"), None);
    assert_eq!(messages(&home.path), 450, "meant for another version");

    copies.ask(&offer.name, None).expect("ask");
    let aside = copies
        .go_back_if_asked(VERSION)
        .expect("go back")
        .expect("what was there");
    assert_eq!(copies.go_back_if_asked(VERSION).expect("once"), None);
    assert_eq!(messages(&home.path), 400);
    assert_eq!(count(&other), 400, "seen by who had it open");
    assert_eq!(messages(&copies.dir.join(&aside)), 450);
    let kept = copies.find(&aside).expect("listed");
    assert_eq!(
        (kept.kind, kept.schema),
        (CopyKind::Aside, SCHEMA_VERSION + 1)
    );

    // The copy is still there, and the database works and can be updated again.
    assert!(copies.find(&offer.name).is_ok());
    let db = Database::open(&home.path).expect("open");
    assert_eq!(db.schema_version().expect("version"), SCHEMA_VERSION);
    let check: String = db
        .conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .expect("check");
    assert_eq!(check, "ok");
}

/// The computer stops after what the person had was kept, or after the copy took its place.
#[test]
fn going_back_can_be_stopped_and_goes_on_at_the_next_start() {
    let home = home();
    newer_was_here(&home.path);
    let copies = home.copies();
    let offer = copies.offer(SCHEMA_VERSION + 1).expect("offer");
    for _ in ["before the copy is in place", "after"] {
        copies.ask(&offer.name, None).expect("ask");
        let mut asked = copies.asked().expect("asked");
        asked.aside = copies
            .list()
            .into_iter()
            .find(|copy| copy.kind == CopyKind::Aside)
            .map(|copy| copy.name)
            .or_else(|| {
                let live = Database::open_migrated(&home.path).expect("open").conn;
                let kept = copies.keep(&live, CopyKind::Aside, 0).expect("kept");
                Some(kept.name)
            });
        copies.save_asked(&asked).expect("save");
        copies.go_back_if_asked(VERSION).expect("the next start");
        assert_eq!(messages(&home.path), 400);
        let asides: Vec<_> = copies
            .list()
            .into_iter()
            .filter(|copy| copy.kind == CopyKind::Aside)
            .collect();
        assert_eq!(asides.len(), 1, "kept once");
        assert_eq!(messages(&home.file(&asides[0])), 450);
    }
}

#[test]
fn going_back_without_room_leaves_the_chats_and_says_so() {
    let home = home();
    newer_was_here(&home.path);
    let full = Copies {
        free: Some(|_| Some(1_000_000)),
        ..home.copies()
    };
    let offer = full.offer(SCHEMA_VERSION + 1).expect("offer");
    full.ask(&offer.name, None).expect("ask");
    assert!(full.go_back_if_asked(VERSION).is_err());
    assert_eq!(messages(&home.path), 450);
    assert!(
        full.problem()
            .is_some_and(|why| why.contains("1 MB is free"))
    );
    assert_eq!(full.go_back_if_asked(VERSION).expect("not again"), None);
    full.forget_asked();
    assert_eq!(full.problem(), None);
}

/// Newer versions may change more than this one can cope with.
#[test]
fn a_database_this_version_cannot_open_names_the_copy_to_go_back_to() {
    let home = home();
    newer_was_here(&home.path);
    let conn = Connection::open(&home.path).expect("open");
    conn.execute_batch("DROP TABLE jake_event; CREATE VIEW jake_event AS SELECT 1 AS seen_at;")
        .expect("changed");
    let before = holds(&conn);
    let error = refused(Database::open(&home.path));
    assert!(matches!(error, Error::Newer(_)), "{error}");
    assert_eq!(holds(&conn), before);
    let now: serde_json::Value =
        serde_json::from_slice(&fs::read(home.copies().now_file()).expect("now")).expect("json");
    let offer = home.copies().offer(SCHEMA_VERSION + 1).expect("offer");
    assert_eq!(now["offer"]["name"], offer.name);
    assert!(now["offer"]["made_at"].is_string());
    home.copies().go_back(&offer.name).expect("go back");
    assert_eq!(messages(&home.path), 400);
    drop(Database::open(&home.path).expect("open"));
}

#[test]
fn the_copy_for_an_older_version_is_from_before_the_first_update_after_it() {
    let home = home();
    let copies = home.copies();
    private_folder(&copies.dir).expect("folder");
    let put = |version: &str, hours| {
        let name = write_name(&DatabaseCopy {
            name: String::new(),
            kind: CopyKind::Before,
            version: version.into(),
            schema: 30,
            made_at: Utc::now() - chrono::Duration::hours(hours),
            bytes: 0,
            readable: true,
        });
        fs::write(copies.dir.join(&name), "").expect("copy");
        name
    };
    let _earlier = put("2.6.0", 9);
    let first = put("2.6.0", 5);
    let second = put("2.7.0", 1);
    let fits = |version: &str| copies.fitting(version).map(|copy| copy.name);
    assert_eq!(fits("2.5.2"), Some(first));
    assert_eq!(fits("2.6.0"), Some(second));
    assert_eq!(fits("2.7.0"), None);
}

/// Deleting a chat leaves it in the copies that were made while it was there, and in no other.
#[test]
fn a_deleted_chat_is_counted_in_the_copies_that_hold_it() {
    let home = home();
    let db = Database::open(&home.path).expect("update");
    let of = |db: &Database, id: &str| db.copies_holding(&[id.to_owned()]).expect("count");
    // It went on in Noyce after the copy, and is known by another id since then.
    db.conn
        .execute_batch(
            "INSERT INTO conversation_member(conversation_id,host_id,native_id,position)
                 VALUES ('talk','host','codex:a',0);
             INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                 VALUES ('codex:new','codex','cli','p','idle','2026-12-10T09:00:00Z','2026-12-10T09:00:00Z');
             INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
                 VALUES ('n1','codex:new',0,'user','after the copy','2026-12-10T09:00:00Z');",
        )
        .expect("later");
    for id in ["codex:a", "talk", "host"] {
        assert_eq!(of(&db, id), 1, "{id}");
    }
    assert_eq!(of(&db, "codex:new"), 0, "it is newer than the copy");
    let both = ["codex:new".to_owned(), "codex:a".to_owned()];
    assert_eq!(db.copies_holding(&both).expect("count"), 1);
    assert_eq!(
        db.copies_holding_jake().expect("count"),
        0,
        "from before Jake"
    );

    db.delete_conversation_chat("talk").expect("delete");
    assert_eq!(messages(&home.path), 1);
    assert_eq!(of(&db, "talk"), 1, "deleting reaches no copy");
    let copies = home.copies();
    let live = Database::open_migrated(&home.path).expect("open").conn;
    live.execute(
        "INSERT INTO jake_message(id,text,created_at) VALUES ('m','hello','2026-12-10T09:00:00Z')",
        [],
    )
    .expect("to Jake");
    copies.keep(&live, CopyKind::Aside, 0).expect("kept");
    assert_eq!(of(&db, "codex:new"), 1);
    assert_eq!(of(&db, "talk"), 1, "the later copy is without it");
    assert_eq!(db.copies_holding_jake().expect("count"), 1);

    for copy in copies.list() {
        copies.delete(&copy.name).expect("delete");
    }
    assert_eq!(of(&db, "talk"), 0);
    let memory = Database::open_in_memory().expect("memory");
    assert_eq!(of(&memory, "codex:a"), 0);
}
