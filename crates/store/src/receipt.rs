//! Receipts for actions that hurt when they happen twice: a message to an agent, a new chat, a
//! merge, a push, a pull request. A repeat is told apart from a new action by its id, also after
//! a restart. What was said is never kept here, only a hash of it.

use crate::{Database, Error};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

/// How long a receipt is kept.
const KEEP_SECS: i64 = 30 * 86400;
/// The newest receipts stay whatever the clock says: one that jumps must not make a repeat new.
const KEEP_NEWEST: i64 = 1000;

/// What is known about an action when it is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Receipt {
    /// Never seen: it is recorded as begun, and the caller does it now.
    New,
    /// Begun, with no result recorded: it is running, or was cut off by a restart.
    Begun,
    /// Done: the result it had.
    Done(String),
    /// The id was used for something else.
    Other,
}

/// Applies schema v32: the receipts.
pub(crate) fn migrate_v32(conn: &mut Connection) -> Result<(), Error> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS action_receipt (
            seq INTEGER PRIMARY KEY AUTOINCREMENT,
            scope TEXT NOT NULL,
            id TEXT NOT NULL,
            words TEXT NOT NULL,
            result TEXT,
            created_at INTEGER NOT NULL,
            UNIQUE(scope, id)
        );",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (32, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Forgets old receipts, seen from a clock that says `now`.
pub(crate) fn expire(conn: &Connection, now: i64) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM action_receipt WHERE abs(?1 - created_at) > ?2
            AND seq <= (SELECT max(seq) FROM action_receipt) - ?3",
        params![now, KEEP_SECS, KEEP_NEWEST],
    )?;
    Ok(())
}

impl Database {
    /// Records that action `id` begins, or says what is known about it. `scope` is the chat it
    /// belongs to (any id the chat goes by) or empty; `words` is all that makes it this action.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn begin_action(&self, scope: &str, id: &str, words: &str) -> Result<Receipt, Error> {
        let scope = self.conversation_id(scope)?;
        let digest = Sha256::digest(words.as_bytes());
        let words: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        let begun = self.conn.execute(
            "INSERT OR IGNORE INTO action_receipt(scope,id,words,created_at) VALUES (?1,?2,?3,unixepoch())",
            params![scope, id, words],
        )?;
        if begun == 1 {
            return Ok(Receipt::New);
        }
        let known: Option<(String, Option<String>)> = self
            .conn
            .query_row(
                "SELECT words,result FROM action_receipt WHERE scope=?1 AND id=?2",
                params![scope, id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(match known {
            Some((said, _)) if said != words => Receipt::Other,
            Some((_, Some(result))) => Receipt::Done(result),
            _ => Receipt::Begun,
        })
    }

    /// Records how a begun action ended. `None`: nothing happened, so the same id may try again.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite failure.
    pub fn end_action(&self, scope: &str, id: &str, result: Option<&str>) -> Result<(), Error> {
        let scope = self.conversation_id(scope)?;
        match result {
            Some(result) => self.conn.execute(
                "UPDATE action_receipt SET result=?3 WHERE scope=?1 AND id=?2",
                params![scope, id, result],
            )?,
            None => self.conn.execute(
                "DELETE FROM action_receipt WHERE scope=?1 AND id=?2",
                params![scope, id],
            )?,
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeat_after_a_restart_gets_the_first_result() {
        let dir = tempfile::tempdir().expect("folder");
        let path = dir.path().join("noyce.db");
        let db = Database::open(&path).expect("open");
        assert_eq!(
            db.begin_action("chat", "m1", "hello").expect("begin"),
            Receipt::New
        );
        assert_eq!(
            db.begin_action("chat", "m1", "hello").expect("begin"),
            Receipt::Begun
        );
        db.end_action("chat", "m1", Some("sent")).expect("end");
        assert_eq!(
            db.begin_action("chat", "m2", "cut off").expect("begin"),
            Receipt::New
        );
        drop(db);

        let db = Database::open(&path).expect("open again");
        assert_eq!(
            db.begin_action("chat", "m1", "hello").expect("repeat"),
            Receipt::Done("sent".into())
        );
        assert_eq!(
            db.begin_action("chat", "m1", "goodbye")
                .expect("other words"),
            Receipt::Other
        );
        assert_eq!(
            db.begin_action("chat", "m2", "cut off").expect("cut off"),
            Receipt::Begun,
            "nobody knows whether it arrived"
        );
        assert_eq!(
            db.begin_action("chat-2", "m1", "goodbye").expect("begin"),
            Receipt::New,
            "ids are per chat"
        );
    }

    #[test]
    fn an_action_that_did_not_happen_may_be_tried_again() {
        let db = Database::open_in_memory().expect("db");
        assert_eq!(
            db.begin_action("", "a", "push").expect("begin"),
            Receipt::New
        );
        db.end_action("", "a", None).expect("end");
        assert_eq!(
            db.begin_action("", "a", "push").expect("begin"),
            Receipt::New
        );
    }

    #[test]
    fn what_was_said_is_not_stored() {
        let db = Database::open_in_memory().expect("db");
        db.begin_action("chat", "m1", "my private words")
            .expect("begin");
        let words: String = db
            .conn
            .query_row("SELECT words FROM action_receipt", [], |row| row.get(0))
            .expect("row");
        assert_eq!(words.len(), 64);
        assert!(!words.contains("private"));
    }

    #[test]
    fn old_receipts_go_but_a_clock_that_jumps_keeps_the_newest() {
        let db = Database::open_in_memory().expect("db");
        for i in 0..KEEP_NEWEST + 5 {
            db.begin_action("chat", &format!("m{i}"), "x")
                .expect("begin");
        }
        let count = || -> i64 {
            db.conn
                .query_row("SELECT count(*) FROM action_receipt", [], |row| row.get(0))
                .expect("count")
        };
        let now = chrono::Utc::now().timestamp();
        expire(&db.conn, now).expect("expire");
        assert_eq!(count(), KEEP_NEWEST + 5, "recent ones stay");
        for jumped in [now + 365 * 86400, now - 365 * 86400] {
            expire(&db.conn, jumped).expect("expire");
            assert_eq!(count(), KEEP_NEWEST);
        }
        assert_eq!(
            db.begin_action("chat", "m1004", "x").expect("repeat"),
            Receipt::Begun
        );
    }

    #[test]
    fn a_database_from_before_the_receipts_gets_them() {
        let mut db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "DROP TABLE action_receipt; DELETE FROM schema_migrations WHERE version=32;",
            )
            .expect("older");
        db.migrate().expect("migrate");
        assert_eq!(
            db.begin_action("chat", "m", "x").expect("begin"),
            Receipt::New
        );
    }
}
