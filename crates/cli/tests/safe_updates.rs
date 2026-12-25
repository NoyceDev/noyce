//! An update of the database that ends in the middle, and going back to a copy, with the real
//! program.
#![allow(clippy::expect_used)]

mod common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

const CHATS: i64 = 20_000;

/// A database as an older version left it, with enough in it that an update takes a moment.
fn old_database(home: &Path) -> PathBuf {
    let data = home.join(".noyce");
    std::fs::create_dir_all(&data).expect("data folder");
    let path = data.join("state.db");
    drop(noyce_store::Database::open(&path).expect("new database"));
    let conn = rusqlite::Connection::open(&path).expect("open");
    conn.execute_batch(&format!(
        "ALTER TABLE automation_notice DROP COLUMN title;
         DELETE FROM schema_migrations WHERE version >= 29;
         INSERT OR IGNORE INTO schema_migrations(version,applied_at) VALUES (1001,'repaired'),(1002,'repaired');
         INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
         INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
             VALUES ('codex:a','codex','cli','p','idle','2026-11-10T09:00:00Z','2026-11-10T10:00:00Z');
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i < {})
         INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
             SELECT 'e' || i,'codex:a',i,'user',hex(randomblob(1000)),'2026-11-10T09:00:00Z' FROM n;",
        CHATS - 1
    ))
    .expect("make it old");
    path
}

fn messages(path: &Path) -> i64 {
    rusqlite::Connection::open(path)
        .expect("open")
        .query_row("SELECT count(*) FROM chat_event", [], |row| row.get(0))
        .expect("messages")
}

fn command(home: &Path, args: &[&str]) -> Command {
    let mut command = common::noyce(home);
    command.args(args).stdin(Stdio::null());
    command
}

fn run(home: &Path, args: &[&str]) -> Output {
    command(home, args).output().expect("noyce runs")
}

fn said(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// The program is killed at one moment after the other while it copies and changes the database.
#[test]
fn an_update_that_is_killed_costs_no_chat() {
    let home = tempfile::tempdir().expect("home");
    let path = old_database(home.path());
    let mut killed = 0;
    let mut wait = Duration::from_millis(5);
    loop {
        let mut child = command(home.path(), &["status"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("start");
        let started = Instant::now();
        while started.elapsed() < wait && child.try_wait().expect("child").is_none() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let ended = child.try_wait().expect("child").is_some();
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(messages(&path), CHATS, "killed after {wait:?}");
        if ended {
            break;
        }
        killed += 1;
        wait += Duration::from_millis(15);
        assert!(killed < 400, "the update never ends");
    }
    assert!(killed > 3, "it was too fast to be killed: {killed}");
    let output = run(home.path(), &["status"]);
    assert!(output.status.success(), "{}", said(&output));
    let db = noyce_store::Database::open(&path).expect("open");
    assert_eq!(
        db.schema_version().expect("version"),
        noyce_store::SCHEMA_VERSION
    );
    assert!(!noyce_store::Copies::of(&path).list().is_empty());
    let folder = home.path().join(".noyce").join("state.db-copies");
    noyce_store::Copies::of(&path).tidy_up();
    let left: Vec<_> = std::fs::read_dir(folder)
        .expect("copies")
        .flatten()
        .filter(|it| it.file_name().to_string_lossy().contains(".part"))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn copies_are_listed_used_and_deleted_by_command() {
    let home = tempfile::tempdir().expect("home");
    let path = old_database(home.path());
    assert!(said(&run(home.path(), &["copies"])).contains("There are no copies."));
    assert!(run(home.path(), &["status"]).status.success());
    let listed = said(&run(home.path(), &["copies"]));
    assert!(listed.contains("before the update to Noyce"), "{listed}");
    let name = listed.lines().next().expect("name").to_owned();

    rusqlite::Connection::open(&path)
        .expect("open")
        .execute(
            "INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
             VALUES ('new','codex:a',99999,'user','since then','2026-12-10T09:00:00Z')",
            [],
        )
        .expect("write");
    let output = run(home.path(), &["copies", "use", &name]);
    assert!(output.status.success(), "{}", said(&output));
    assert_eq!(messages(&path), CHATS);
    let listed = said(&run(home.path(), &["copies"]));
    let had = listed
        .lines()
        .find(|line| line.starts_with("aside_"))
        .expect("what the person had")
        .to_owned();
    let output = run(home.path(), &["copies", "use", &had]);
    assert!(output.status.success(), "{}", said(&output));
    assert_eq!(messages(&path), CHATS + 1, "and forward again");

    let output = run(home.path(), &["copies", "delete", &name]);
    assert!(output.status.success(), "{}", said(&output));
    assert!(!said(&run(home.path(), &["copies"])).contains(&name));
    let output = run(home.path(), &["copies", "use", &name]);
    assert!(!output.status.success());
    assert!(said(&output).contains("Noyce no longer has this copy."));
    assert_eq!(messages(&path), CHATS + 1);
}
