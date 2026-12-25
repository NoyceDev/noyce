//! Which picture of the files belongs to which turn of a chat.
//!
//! The pictures themselves are Git objects in the person's repository; a row here only says where
//! they are, what they are of, and why there is none when a turn could not be stored.

use super::*;
use crate::chat_cut::NOT_REPEATED;
use rusqlite::Row;

/// One turn of a chat and the pictures of its folder before and after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnFiles {
    /// Names the turn, and its refs in the repository.
    pub id: String,
    /// The chat.
    pub conversation_id: String,
    /// The person's message that began the turn, once the agent's own history has it.
    pub event_id: Option<String>,
    /// Messages stored after this one belong to the turn or to later ones.
    pub after_seq: i64,
    /// The folder the agent worked in.
    pub folder: String,
    /// Top folder of its checkout, as Git spells it.
    pub top: String,
    /// The repository's own folder, which stays when a worktree is removed.
    pub git_dir: String,
    /// When the turn began.
    pub started_at: DateTime<Utc>,
    /// When it was over; `None` while the agent works.
    pub ended_at: Option<DateTime<Utc>>,
    /// The picture taken as it began.
    pub before: Option<String>,
    /// When that picture was complete: work begun earlier may already be in it.
    pub before_at: Option<DateTime<Utc>>,
    /// The picture taken when it was over.
    pub after: Option<String>,
    /// Why this turn has no pictures, in words for the person.
    pub note: Option<String>,
    /// Commit checked out as it began; empty in a repository without one.
    pub head: String,
    /// Branch checked out as it began; empty when none was.
    pub branch: String,
    /// Another chat worked in the same checkout meanwhile.
    pub shared: bool,
    /// Files that differ between the two pictures.
    pub files: u32,
    /// Lines added.
    pub added: u32,
    /// Lines removed.
    pub removed: u32,
}

const COLUMNS: &str = "id, conversation_id, event_id, after_seq, folder, top, git_dir, started_at, \
     ended_at, before_tree, before_at, after_tree, note, head, branch, shared, files, added, removed";

fn from_row(row: &Row<'_>) -> rusqlite::Result<TurnFiles> {
    Ok(TurnFiles {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        event_id: row.get(2)?,
        after_seq: row.get(3)?,
        folder: row.get(4)?,
        top: row.get(5)?,
        git_dir: row.get(6)?,
        started_at: row.get(7)?,
        ended_at: row.get(8)?,
        before: row.get(9)?,
        before_at: row.get(10)?,
        after: row.get(11)?,
        note: row.get(12)?,
        head: row.get(13)?,
        branch: row.get(14)?,
        shared: row.get(15)?,
        files: row.get(16)?,
        added: row.get(17)?,
        removed: row.get(18)?,
    })
}

/// Applies schema v33: the pictures of the files at each turn, and the places a person went back
/// to. Turns made before have none.
pub(crate) fn migrate_v33(conn: &mut Connection) -> Result<(), Error> {
    let step = conn.savepoint()?;
    step.execute_batch(
        "CREATE TABLE IF NOT EXISTS turn_files (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            event_id TEXT,
            after_seq INTEGER NOT NULL,
            folder TEXT NOT NULL,
            top TEXT NOT NULL,
            git_dir TEXT NOT NULL,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            before_tree TEXT,
            before_at TEXT,
            after_tree TEXT,
            note TEXT,
            head TEXT NOT NULL DEFAULT '',
            branch TEXT NOT NULL DEFAULT '',
            shared INTEGER NOT NULL DEFAULT 0,
            files INTEGER NOT NULL DEFAULT 0,
            added INTEGER NOT NULL DEFAULT 0,
            removed INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS idx_turn_files_chat ON turn_files(conversation_id, started_at);
        CREATE INDEX IF NOT EXISTS idx_turn_files_open ON turn_files(id) WHERE ended_at IS NULL;",
    )?;
    crate::chat_cut::create(&step)?;
    step.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (33, datetime('now'))",
        [],
    )?;
    step.commit()?;
    Ok(())
}

/// Leaves a deleted chat's pictures without a chat, so the next clean-up removes them from the
/// repository too.
pub(crate) fn orphan(conn: &Connection, conversation: &str) -> Result<(), Error> {
    conn.execute(
        "UPDATE turn_files SET conversation_id='', ended_at=COALESCE(ended_at, started_at)
         WHERE conversation_id=?1",
        [conversation],
    )?;
    Ok(())
}

impl Database {
    /// Saves a turn, new or changed.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn save_turn_files(&self, turn: &TurnFiles) -> Result<(), Error> {
        self.conn.execute(
            &format!(
                "INSERT OR REPLACE INTO turn_files({COLUMNS})
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)"
            ),
            params![
                turn.id,
                turn.conversation_id,
                turn.event_id,
                turn.after_seq,
                turn.folder,
                turn.top,
                turn.git_dir,
                turn.started_at,
                turn.ended_at,
                turn.before,
                turn.before_at,
                turn.after,
                turn.note,
                turn.head,
                turn.branch,
                turn.shared,
                turn.files,
                turn.added,
                turn.removed,
            ],
        )?;
        Ok(())
    }

    /// One turn by its id.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn turn_files(&self, id: &str) -> Result<Option<TurnFiles>, Error> {
        Ok(self
            .conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM turn_files WHERE id=?1"))?
            .query_row([id], from_row)
            .optional()?)
    }

    /// Every stored turn of a chat, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn chat_turn_files(&self, id: &str) -> Result<Vec<TurnFiles>, Error> {
        let root = self.conversation_id(id)?;
        self.turns("conversation_id=?1 ORDER BY started_at, rowid", [root])
    }

    /// Turns that are not over yet, in every chat.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn open_turn_files(&self) -> Result<Vec<TurnFiles>, Error> {
        self.turns("ended_at IS NULL ORDER BY started_at, rowid", [])
    }

    /// Whether another chat had a turn in this checkout while `turn` ran.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn turn_was_shared(&self, turn: &TurnFiles) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM turn_files WHERE top=?1 AND conversation_id<>?2
                AND started_at < ?3 AND (ended_at IS NULL OR ended_at > ?4))",
            params![
                turn.top,
                turn.conversation_id,
                turn.ended_at.unwrap_or_else(Utc::now),
                turn.started_at
            ],
            |row| row.get(0),
        )?)
    }

    /// Turns whose pictures go: older than `cutoff`, past the newest `keep` of their chat, or of
    /// a deleted chat. At most `limit` at once.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn expired_turn_files(
        &self,
        cutoff: DateTime<Utc>,
        keep: u32,
        limit: u32,
    ) -> Result<Vec<TurnFiles>, Error> {
        self.turns(
            "ended_at IS NOT NULL AND id IN (SELECT id FROM (SELECT id, conversation_id, started_at,
                 ROW_NUMBER() OVER (PARTITION BY conversation_id ORDER BY started_at DESC) AS place
               FROM turn_files) WHERE conversation_id='' OR started_at < ?1 OR place > ?2)
             ORDER BY started_at LIMIT ?3",
            params![cutoff, keep, limit],
        )
    }

    /// Forgets turns whose pictures are gone from the repository.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn delete_turn_files(&self, ids: &[String]) -> Result<(), Error> {
        for id in ids {
            self.conn
                .prepare_cached("DELETE FROM turn_files WHERE id=?1")?
                .execute([id])?;
        }
        Ok(())
    }

    /// The newest stored message of all chats: what comes after it is new.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn newest_chat_seq(&self) -> Result<i64, Error> {
        Ok(self.conn.query_row(
            "SELECT COALESCE(MAX(rowid), 0) FROM chat_event",
            [],
            |row| row.get(0),
        )?)
    }

    /// The first message of the person stored after `after_seq` in a chat: its place, id and
    /// time.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn first_user_event_after(
        &self,
        id: &str,
        after_seq: i64,
    ) -> Result<Option<(i64, String, DateTime<Utc>)>, Error> {
        self.user_event(id, "ce.rowid > ?2 ORDER BY ce.rowid LIMIT 1", after_seq)
    }

    /// The newest message of the person in a chat: its place, id and time.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn newest_user_event(
        &self,
        id: &str,
    ) -> Result<Option<(i64, String, DateTime<Utc>)>, Error> {
        self.user_event(id, "ce.rowid > ?2 ORDER BY ce.rowid DESC LIMIT 1", 0)
    }

    fn user_event(
        &self,
        id: &str,
        which: &str,
        after_seq: i64,
    ) -> Result<Option<(i64, String, DateTime<Utc>)>, Error> {
        let members = self.conversation_member_ids(id)?;
        let members = serde_json::to_string(&members).unwrap_or_else(|_| "[]".into());
        Ok(self
            .conn
            .prepare_cached(&format!(
                "SELECT ce.rowid, ce.event_id, ce.created_at FROM chat_event ce
                 WHERE ce.session_id IN (SELECT value FROM json_each(?1)) AND ce.role='user'
                   AND {NOT_REPEATED} AND {which}"
            ))?
            .query_row(params![members, after_seq], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?)
    }

    /// Whether the chat's agent, or one it started, may have changed a file from `from` until
    /// `until`: every kind of step counts except those that only read.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn may_have_changed_files(
        &self,
        id: &str,
        from: DateTime<Utc>,
        until: DateTime<Utc>,
    ) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM ledger_step WHERE conversation_id=?1
                AND started_at>=?2 AND started_at<?3
                AND class NOT IN ('read','search','web','todo'))",
            params![
                self.conversation_id(id)?,
                from.to_rfc3339(),
                until.to_rfc3339()
            ],
            |row| row.get(0),
        )?)
    }

    /// Chats of this computer whose own agent works right now, each once.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn working_chats(&self) -> Result<Vec<String>, Error> {
        self.chats_at_work("AND parent_session_id IS NULL")
    }

    /// Like [`Self::working_chats`], and those whose subagents still work.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn chats_with_work(&self) -> Result<Vec<String>, Error> {
        self.chats_at_work("")
    }

    fn chats_at_work(&self, which: &str) -> Result<Vec<String>, Error> {
        let sessions = self
            .conn
            .prepare_cached(&format!(
                "SELECT id FROM session WHERE state IN ('thinking','tool','awaiting_approval')
                   AND surface <> 'cloud' {which}"
            ))?
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut chats = Vec::new();
        for session in sessions {
            // A subagent works for the chat that started it.
            let chat = self.ledger_conversation_for_session(&session)?;
            if !chats.contains(&chat) {
                chats.push(chat);
            }
        }
        Ok(chats)
    }

    fn turns(&self, rest: &str, params: impl rusqlite::Params) -> Result<Vec<TurnFiles>, Error> {
        let mut statement = self
            .conn
            .prepare_cached(&format!("SELECT {COLUMNS} FROM turn_files WHERE {rest}"))?;
        let rows = statement.query_map(params, from_row)?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn turn(id: &str, chat: &str, minutes_ago: i64) -> TurnFiles {
        let started_at = Utc::now() - Duration::minutes(minutes_ago);
        TurnFiles {
            id: id.into(),
            conversation_id: chat.into(),
            event_id: Some(format!("event-{id}")),
            after_seq: 7,
            folder: "/w/pkg".into(),
            top: "/w".into(),
            git_dir: "/w/.git".into(),
            started_at,
            ended_at: Some(started_at + Duration::minutes(1)),
            before: Some("aaaa".into()),
            before_at: Some(started_at + Duration::seconds(1)),
            after: Some("bbbb".into()),
            note: None,
            head: "cccc".into(),
            branch: "main".into(),
            shared: true,
            files: 3,
            added: 20,
            removed: 4,
        }
    }

    fn message(db: &Database, session: &str, event: &str, role: ChatRole) {
        db.conn
            .execute_batch(&format!(
                "INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','fixture','p');
                 INSERT OR IGNORE INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                 VALUES ('{session}','codex','cli','p','idle','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z');"
            ))
            .unwrap();
        db.insert_chat_event(&ChatEvent {
            event_id: event.into(),
            session_id: session.into(),
            turn_index: 0,
            role,
            content: event.into(),
            created_at: Utc::now(),
            tool_name: None,
            status: None,
        })
        .unwrap();
    }

    #[test]
    fn v33_upgrades_a_database_without_the_pictures_and_may_run_twice() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v32.sqlite");
        drop(Database::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch("DROP TABLE turn_files; DROP TABLE chat_cut; DELETE FROM schema_migrations WHERE version=33;")
            .unwrap();
        let mut db = Database::open(&path).unwrap();
        let kept = turn("t", "chat", 5);
        db.save_turn_files(&kept).unwrap();
        // Again, inside another step that is still open: a savepoint can do that.
        db.conn.execute_batch("BEGIN").unwrap();
        migrate_v33(&mut db.conn).unwrap();
        db.conn.execute_batch("COMMIT").unwrap();
        assert_eq!(db.turn_files("t").unwrap(), Some(kept));
        let stored: i64 = db
            .conn
            .query_row(
                "SELECT count(*) FROM schema_migrations WHERE version=33",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, 1);
    }

    #[test]
    fn old_turns_go_by_age_by_number_and_with_their_chat() {
        let db = Database::open_in_memory().unwrap();
        for (id, chat, ago) in [
            ("ancient", "one", 90_000),
            ("old", "one", 30),
            ("newer", "one", 20),
            ("newest", "one", 10),
            ("other", "two", 40),
        ] {
            db.save_turn_files(&turn(id, chat, ago)).unwrap();
        }
        let expired = |keep| -> Vec<String> {
            let month = Utc::now() - Duration::days(30);
            let turns = db.expired_turn_files(month, keep, 10).unwrap();
            turns.into_iter().map(|turn| turn.id).collect()
        };
        assert_eq!(expired(10), ["ancient"]);
        assert_eq!(expired(2), ["ancient", "old"]);
        db.delete_conversation_chat("two").unwrap();
        assert!(db.chat_turn_files("two").unwrap().is_empty());
        assert_eq!(
            expired(10),
            ["ancient", "other"],
            "a deleted chat keeps no picture"
        );
        db.delete_turn_files(&expired(10)).unwrap();
        assert!(expired(10).is_empty());
        assert_eq!(db.chat_turn_files("one").unwrap().len(), 3);
    }

    #[test]
    fn a_turn_is_shared_only_when_another_chat_worked_in_the_checkout_at_that_time() {
        let db = Database::open_in_memory().unwrap();
        let mine = turn("mine", "one", 10);
        db.save_turn_files(&mine).unwrap();
        db.save_turn_files(&turn("again", "one", 10)).unwrap();
        db.save_turn_files(&turn("earlier", "two", 20)).unwrap();
        db.save_turn_files(&TurnFiles {
            top: "/elsewhere".into(),
            ..turn("elsewhere", "three", 10)
        })
        .unwrap();
        assert!(!db.turn_was_shared(&mine).unwrap());
        // One that began before and is still going on.
        db.save_turn_files(&TurnFiles {
            ended_at: None,
            ..turn("long", "two", 20)
        })
        .unwrap();
        assert!(db.turn_was_shared(&mine).unwrap());
    }

    #[test]
    fn a_turn_finds_its_message_and_work_begun_before_its_picture() {
        let db = Database::open_in_memory().unwrap();
        message(&db, "codex:a", "first", ChatRole::User);
        let after = db.newest_chat_seq().unwrap();
        assert_eq!(db.first_user_event_after("codex:a", after).unwrap(), None);
        message(&db, "codex:b", "not-mine", ChatRole::User);
        message(&db, "codex:a", "answer", ChatRole::Assistant);
        message(&db, "codex:a", "second", ChatRole::User);
        message(&db, "codex:a", "third", ChatRole::User);
        let found = |event: Option<(i64, String, _)>| event.map(|(_, id, _)| id);
        assert_eq!(
            found(db.first_user_event_after("codex:a", after).unwrap()).as_deref(),
            Some("second")
        );
        assert_eq!(
            found(db.newest_user_event("codex:a").unwrap()).as_deref(),
            Some("third")
        );

        let at = Utc::now();
        for (call, class, seconds) in [("r", "read", 1), ("e", "edit", 5)] {
            db.conn
                .execute(
                    "INSERT INTO ledger_step(conversation_id,session_id,call_id,turn_index,started_at,class,tool_name,outcome,source_file)
                     VALUES ('codex:a','codex:a',?1,0,?2,?3,'x','ok','f')",
                    params![call, (at + Duration::seconds(seconds)).to_rfc3339(), class],
                )
                .unwrap();
        }
        let changed = |until| {
            db.may_have_changed_files("codex:a", at, at + Duration::seconds(until))
                .unwrap()
        };
        assert!(!changed(3), "reading changes nothing");
        assert!(changed(6));
    }

    #[test]
    fn a_subagent_works_for_the_chat_that_started_it() {
        let db = Database::open_in_memory().unwrap();
        for session in ["codex:busy", "codex:idle", "codex:helper"] {
            message(&db, session, session, ChatRole::User);
        }
        db.conn
            .execute_batch(
                "UPDATE session SET state='tool' WHERE id IN ('codex:busy','codex:helper');
                 UPDATE session SET parent_session_id='codex:busy' WHERE id='codex:helper';",
            )
            .unwrap();
        assert_eq!(db.working_chats().unwrap(), ["codex:busy"]);
        db.conn
            .execute_batch("UPDATE session SET state='idle' WHERE id='codex:busy'")
            .unwrap();
        assert!(db.working_chats().unwrap().is_empty());
        assert_eq!(db.chats_with_work().unwrap(), ["codex:busy"]);
    }
}
