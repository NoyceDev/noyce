//! The chat ledger's tables: what agents did in each chat, written as their logs are read.
//!
//! `ledger_step` is the evidence, one row per tool call; `ledger_mark` holds what a person or an
//! agent put on record on purpose (a decision, a closed request, a topic). Everything else, such
//! as which tests fail, is worked out from these when it is read. Rows belong to a conversation,
//! not to a session, so a chat keeps one record across agents, and a subagent's work counts for
//! the chat that started it.

use super::*;
use noyce_core::ledger::{
    Mark, MarkKind, Origin, StepClass, StepOutcome, ToolStep, bounded_redacted,
};

/// `ledger_meta` row that holds when this database began to record.
const EVERY_CONVERSATION: &str = "";

/// Longest text kept for a mark, in characters.
const MAX_MARK: usize = 300;

/// Most levels of subagents looked through for the chat that started them.
const MAX_PARENTS: usize = 8;

/// Applies schema v24: the chat ledger. Nothing is filled in for older chats: calls made before
/// this moment are never recorded.
pub(crate) fn migrate_v24(conn: &mut Connection) -> Result<(), Error> {
    let tx = conn.transaction()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS ledger_step (
            id INTEGER PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            session_id TEXT NOT NULL,
            call_id TEXT NOT NULL,
            turn_index INTEGER NOT NULL,
            started_at TEXT NOT NULL,
            ended_at TEXT,
            class TEXT NOT NULL,
            tool_name TEXT NOT NULL,
            paths_json TEXT,
            command_redacted TEXT,
            query_redacted TEXT,
            outcome TEXT NOT NULL,
            exit_code INTEGER,
            test_json TEXT,
            error_line_redacted TEXT,
            todos_json TEXT,
            handle TEXT,
            source_file TEXT NOT NULL,
            UNIQUE(session_id, call_id)
        );
        CREATE INDEX IF NOT EXISTS idx_ledger_step_conversation ON ledger_step(conversation_id, started_at);
        CREATE INDEX IF NOT EXISTS idx_ledger_step_call ON ledger_step(call_id);
        CREATE INDEX IF NOT EXISTS idx_ledger_step_open ON ledger_step(source_file) WHERE ended_at IS NULL;
        CREATE TABLE IF NOT EXISTS ledger_mark (
            id INTEGER PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            key TEXT NOT NULL,
            text_redacted TEXT NOT NULL,
            status TEXT,
            origin TEXT NOT NULL,
            detail_json TEXT,
            at TEXT NOT NULL,
            UNIQUE(conversation_id, kind, key)
        );
        CREATE TABLE IF NOT EXISTS ledger_meta (
            conversation_id TEXT PRIMARY KEY,
            started_at TEXT NOT NULL
        );",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO ledger_meta(conversation_id, started_at) VALUES (?1, ?2)",
        params![EVERY_CONVERSATION, Utc::now().to_rfc3339()],
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (24, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// The conversation a session's work counts for: its own, else that of the chat whose agent
/// started it as a subagent.
fn conversation_of(conn: &Connection, session_id: &str) -> Result<String, Error> {
    let mut member = conn.prepare_cached(
        "SELECT conversation_id FROM conversation_member
             WHERE host_id=?1 OR native_id=?1 OR conversation_id=?1
         UNION ALL SELECT conversation_id FROM conversation_native_alias WHERE native_id=?1 LIMIT 1",
    )?;
    let mut parent = conn.prepare_cached("SELECT parent_session_id FROM session WHERE id=?1")?;
    let mut current = session_id.to_owned();
    for _ in 0..MAX_PARENTS {
        if let Some(root) = member.query_row([&current], |r| r.get(0)).optional()? {
            return Ok(root);
        }
        match parent
            .query_row([&current], |r| r.get::<_, Option<String>>(0))
            .optional()?
            .flatten()
        {
            Some(next) => current = next,
            None => break,
        }
    }
    Ok(current)
}

/// Writes the tool calls of one parsed chunk. Safe to repeat: a call is stored once, and changes
/// only while it has no result.
pub(crate) fn write_steps(
    tx: &Connection,
    sessions: &[Session],
    steps: &[ToolStep],
    source_file: &str,
) -> Result<(), Error> {
    // A session may be read before the log line that names its parent, or its parent's own log.
    for session in sessions.iter().filter(|s| s.parent_session_id.is_some()) {
        attach(tx, &session.id)?;
    }
    if steps.is_empty() {
        return Ok(());
    }
    let mut floor = tx.prepare_cached(
        "SELECT MAX(started_at) FROM ledger_meta WHERE conversation_id IN (?1, ?2, ?3)",
    )?;
    let mut insert = tx.prepare_cached(
        "INSERT INTO ledger_step(conversation_id, session_id, call_id, turn_index, started_at,
            ended_at, class, tool_name, paths_json, command_redacted, query_redacted, outcome,
            exit_code, test_json, error_line_redacted, todos_json, handle, source_file)
         SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18
         -- A forked session's log repeats its parent's calls.
         WHERE NOT EXISTS (SELECT 1 FROM ledger_step
                           WHERE call_id=?3 AND conversation_id=?1 AND session_id<>?2)
         ON CONFLICT(session_id, call_id) DO UPDATE SET
            ended_at=excluded.ended_at, outcome=excluded.outcome,
            source_file=excluded.source_file, exit_code=excluded.exit_code,
            test_json=excluded.test_json, todos_json=excluded.todos_json,
            error_line_redacted=excluded.error_line_redacted, handle=excluded.handle
         WHERE ledger_step.ended_at IS NULL",
    )?;
    let mut known: std::collections::HashMap<&str, (String, String)> =
        std::collections::HashMap::new();
    for step in steps {
        if !known.contains_key(step.session_id.as_str()) {
            let conversation = conversation_of(tx, &step.session_id)?;
            let from: Option<String> = floor
                .query_row([EVERY_CONVERSATION, &conversation, &step.session_id], |r| {
                    r.get(0)
                })?;
            known.insert(&step.session_id, (conversation, from.unwrap_or_default()));
        }
        let Some((conversation, from)) = known.get(step.session_id.as_str()) else {
            continue;
        };
        let started = step.started_at.to_rfc3339();
        if started < *from {
            continue;
        }
        insert.execute(params![
            conversation,
            step.session_id,
            step.call_id,
            step.turn_index,
            started,
            step.ended_at.map(|at| at.to_rfc3339()),
            step.class.as_str(),
            step.tool_name,
            (!step.paths.is_empty()).then(|| json(&step.paths)),
            step.command,
            step.query,
            step.outcome.as_str(),
            step.exit_code,
            step.test.as_ref().map(json),
            step.error_line,
            step.todos.as_ref().map(json),
            step.handle,
            // Only needed to hand an unfinished call back to the next read of its log.
            if step.ended_at.is_none() {
                source_file
            } else {
                ""
            },
        ])?;
    }
    Ok(())
}

/// Moves what was recorded under a session's own id to the conversation it turned out to belong
/// to. Where both know the same thing, the conversation's own entry stays.
pub(crate) fn attach(conn: &Connection, session_id: &str) -> Result<(), Error> {
    let conversation = conversation_of(conn, session_id)?;
    if conversation == session_id {
        return Ok(());
    }
    for sql in [
        // A fork's log repeats its parent's calls.
        "DELETE FROM ledger_step WHERE conversation_id=?1 AND call_id IN
            (SELECT call_id FROM ledger_step WHERE conversation_id=?2)",
        "UPDATE ledger_step SET conversation_id=?2 WHERE conversation_id=?1",
        "UPDATE OR IGNORE ledger_mark SET conversation_id=?2 WHERE conversation_id=?1",
        "DELETE FROM ledger_mark WHERE conversation_id=?1 AND ?2<>?1",
    ] {
        conn.prepare_cached(sql)?
            .execute([session_id, conversation.as_str()])?;
    }
    Ok(())
}

/// Forgets a conversation's record. Its earlier calls stay forgotten when a log is read again.
pub(crate) fn delete(conn: &Connection, conversation: &str) -> Result<(), Error> {
    for table in ["ledger_mark", "ledger_step"] {
        conn.execute(
            &format!("DELETE FROM {table} WHERE conversation_id=?1"),
            [conversation],
        )?;
    }
    // Its later native sessions stop pointing at it, so each needs the mark too.
    conn.execute(
        "INSERT INTO ledger_meta(conversation_id, started_at)
         SELECT ?1, ?2 UNION SELECT native_id, ?2 FROM conversation_native_alias WHERE conversation_id=?1
         ON CONFLICT(conversation_id) DO UPDATE SET started_at=excluded.started_at",
        params![conversation, Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

/// Removes entries last seen before `cutoff` (a Julian day), with the chat text they came from.
pub(crate) fn purge(conn: &Connection, cutoff: f64) -> Result<(), Error> {
    for sql in [
        "DELETE FROM ledger_step WHERE julianday(started_at) < ?1",
        "DELETE FROM ledger_mark WHERE julianday(at) < ?1",
    ] {
        conn.execute(sql, [cutoff])?;
    }
    Ok(())
}

fn json<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

const STEP_COLUMNS: &str = "session_id, call_id, turn_index, started_at, ended_at, class,
    tool_name, paths_json, command_redacted, query_redacted, outcome, exit_code, test_json,
    error_line_redacted, todos_json, handle";

fn time(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw).map_or(DateTime::UNIX_EPOCH, |at| at.to_utc())
}

fn step_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ToolStep> {
    fn parsed<T: serde::de::DeserializeOwned>(raw: Option<String>) -> Option<T> {
        raw.and_then(|raw| serde_json::from_str(&raw).ok())
    }
    Ok(ToolStep {
        session_id: row.get(0)?,
        call_id: row.get(1)?,
        turn_index: row.get(2)?,
        started_at: time(&row.get::<_, String>(3)?),
        ended_at: row.get::<_, Option<String>>(4)?.as_deref().map(time),
        class: StepClass::parse(&row.get::<_, String>(5)?).unwrap_or(StepClass::Other),
        tool_name: row.get(6)?,
        paths: parsed(row.get(7)?).unwrap_or_default(),
        command: row.get(8)?,
        query: row.get(9)?,
        outcome: StepOutcome::parse(&row.get::<_, String>(10)?).unwrap_or(StepOutcome::Unknown),
        exit_code: row.get(11)?,
        test: parsed(row.get(12)?),
        error_line: row.get(13)?,
        todos: parsed(row.get(14)?),
        handle: row.get(15)?,
    })
}

impl Database {
    /// The conversation a session's work is recorded under: its own, or for a subagent that of
    /// the chat that started it.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_conversation_for_session(&self, session_id: &str) -> Result<String, Error> {
        conversation_of(&self.conn, session_id)
    }

    /// Records nothing before `at` for a conversation, unless a start is already set.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn ledger_start(&self, conversation_id: &str, at: DateTime<Utc>) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO ledger_meta(conversation_id, started_at) VALUES (?1, ?2)",
            params![conversation_id, at.to_rfc3339()],
        )?;
        Ok(())
    }

    /// Every tool call recorded for a conversation, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_steps(&self, conversation_id: &str) -> Result<Vec<ToolStep>, Error> {
        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM ledger_step WHERE conversation_id=?1 ORDER BY started_at, id"
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        let rows = statement.query_map([conversation_id], step_from_row)?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// The latest calls that say which checkout a chat's own agent works in, newest first, each
    /// with the folder its session ran in: files it changed, worktrees it added, commits it made.
    /// Subagents are left out: one may have a worktree of its own.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_checkout_steps(
        &self,
        conversation_id: &str,
    ) -> Result<Vec<(ToolStep, Option<String>)>, Error> {
        let sql = format!(
            "SELECT {STEP_COLUMNS}, (SELECT cwd FROM session WHERE id=session_id)
             FROM ledger_step WHERE conversation_id=?1 AND outcome<>'failed'
               AND (class IN ('edit','write','delete') AND paths_json IS NOT NULL
                    OR class='shell' AND (command_redacted LIKE '%git%worktree add %'
                                          OR command_redacted LIKE '%git% commit%'))
               AND NOT EXISTS (SELECT 1 FROM session
                               WHERE id=session_id AND parent_session_id IS NOT NULL)
             ORDER BY started_at DESC, ledger_step.id DESC LIMIT 50"
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        let rows = statement.query_map([conversation_id], |row| {
            Ok((step_from_row(row)?, row.get(16)?))
        })?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// What people and agents put on record for a conversation, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_marks(&self, conversation_id: &str) -> Result<Vec<Mark>, Error> {
        let mut statement = self.conn.prepare_cached(
            "SELECT kind, key, text_redacted, status, origin, detail_json, at
             FROM ledger_mark WHERE conversation_id=?1 ORDER BY at, id",
        )?;
        let rows = statement.query_map([conversation_id], |row| {
            let (kind, origin): (String, String) = (row.get(0)?, row.get(4)?);
            let files: Option<String> = row.get(5)?;
            // A kind written by a newer version is left alone.
            let (Some(kind), Some(origin)) = (MarkKind::parse(&kind), Origin::parse(&origin))
            else {
                return Ok(None);
            };
            Ok(Some(Mark {
                kind,
                key: row.get(1)?,
                text: row.get(2)?,
                status: row.get(3)?,
                origin,
                files: files
                    .and_then(|files| serde_json::from_str(&files).ok())
                    .unwrap_or_default(),
                at: time(&row.get::<_, String>(6)?),
            }))
        })?;
        rows.filter_map(Result::transpose)
            .collect::<Result<_, _>>()
            .map_err(Error::from)
    }

    /// Puts something on record for a conversation, in place of an earlier mark of the same kind
    /// and key. Its text is redacted and shortened here.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn ledger_put_mark(&self, conversation_id: &str, mark: &Mark) -> Result<(), Error> {
        let files: Vec<String> = mark
            .files
            .iter()
            .take(20)
            .map(|file| bounded_redacted(file, 400))
            .collect();
        // The latest mark wins, so one made after the computer's clock was set back must not look
        // older than what is on record.
        let last: Option<String> = self
            .conn
            .query_row(
                "SELECT at FROM ledger_mark WHERE conversation_id=?1 ORDER BY at DESC LIMIT 1",
                [conversation_id],
                |row| row.get(0),
            )
            .optional()?;
        let after = last.map(|last| time(&last) + chrono::Duration::milliseconds(1));
        let at = after.map_or(mark.at, |after| mark.at.max(after));
        self.conn.execute(
            "INSERT INTO ledger_mark(conversation_id, kind, key, text_redacted, status, origin,
                detail_json, at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(conversation_id, kind, key) DO UPDATE SET
                text_redacted=excluded.text_redacted, status=excluded.status,
                origin=excluded.origin, detail_json=excluded.detail_json, at=excluded.at",
            params![
                conversation_id,
                mark.kind.as_str(),
                mark.key,
                bounded_redacted(&mark.text, MAX_MARK),
                mark.status,
                mark.origin.as_str(),
                (!files.is_empty()).then(|| json(&files)),
                at.to_rfc3339(),
            ],
        )?;
        Ok(())
    }

    /// Takes a mark off the record. Gives whether there was one.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn ledger_remove_mark(
        &self,
        conversation_id: &str,
        kind: MarkKind,
        key: &str,
    ) -> Result<bool, Error> {
        let removed = self.conn.execute(
            "DELETE FROM ledger_mark WHERE conversation_id=?1 AND kind=?2 AND key=?3",
            params![conversation_id, kind.as_str(), key],
        )?;
        Ok(removed > 0)
    }

    /// When tool calls of a conversation began to be recorded.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_recorded_since(
        &self,
        conversation_id: &str,
    ) -> Result<Option<DateTime<Utc>>, Error> {
        self.conn
            .query_row(
                "SELECT MAX(started_at) FROM ledger_meta WHERE conversation_id IN (?1, ?2)",
                [EVERY_CONVERSATION, conversation_id],
                |row| Ok(row.get::<_, Option<String>>(0)?.as_deref().map(time)),
            )
            .map_err(Error::from)
    }

    /// The subagent sessions among those with recorded calls in a conversation.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_subagents(
        &self,
        conversation_id: &str,
    ) -> Result<std::collections::HashSet<String>, Error> {
        let mut statement = self.conn.prepare_cached(
            "SELECT id FROM session WHERE parent_session_id IS NOT NULL
             AND id IN (SELECT session_id FROM ledger_step WHERE conversation_id=?1)",
        )?;
        let rows = statement.query_map([conversation_id], |row| row.get(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Calls read from a log file whose result was not in it yet, newest last.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn ledger_open_steps(&self, source_file: &str) -> Result<Vec<ToolStep>, Error> {
        let sql = format!(
            "SELECT {STEP_COLUMNS} FROM ledger_step
             WHERE source_file=?1 AND ended_at IS NULL ORDER BY started_at, id"
        );
        let mut statement = self.conn.prepare_cached(&sql)?;
        let rows = statement.query_map([source_file], step_from_row)?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("2026-12-22T09:{minute:02}:00Z"))
            .unwrap()
            .to_utc()
    }

    fn step(session: &str, call: &str, minute: u32) -> ToolStep {
        ToolStep {
            session_id: session.into(),
            call_id: call.into(),
            turn_index: i64::from(minute),
            started_at: at(minute),
            ended_at: Some(at(minute)),
            class: StepClass::Shell,
            tool_name: "Bash".into(),
            paths: vec![],
            command: Some("ls".into()),
            query: None,
            outcome: StepOutcome::Ok,
            exit_code: Some(0),
            test: None,
            error_line: None,
            todos: None,
            handle: None,
        }
    }

    /// A database that has been recording since before the test's steps.
    fn recording() -> Database {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute(
                "UPDATE ledger_meta SET started_at='2026-12-22T00:00:00+00:00'",
                [],
            )
            .unwrap();
        db
    }

    fn commit(db: &mut Database, sessions: &[(&str, Option<&str>)], steps: &[ToolStep]) {
        let project = Project::from_origin(None, "/w", None);
        let sessions: Vec<Session> = sessions
            .iter()
            .map(|(id, parent)| Session {
                id: (*id).into(),
                agent: AgentId::ClaudeCode,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: parent.map(str::to_owned),
                model: None,
                title: None,
                state: SessionState::Idle,
                pid: None,
                started_at: at(0),
                last_event_at: at(1),
            })
            .collect();
        let checkpoint = SourceCheckpoint {
            file_path: "/log.jsonl".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "f".into(),
            last_ingested_at: at(1),
        };
        db.commit_batch_with_ledger(
            &[project],
            &sessions,
            &[],
            &[],
            &[],
            &checkpoint,
            &[],
            steps,
        )
        .unwrap();
    }

    fn calls(db: &Database, conversation: &str) -> Vec<String> {
        let steps = db.ledger_steps(conversation).unwrap();
        steps.into_iter().map(|s| s.call_id).collect()
    }

    #[test]
    fn v24_migration_upgrades_a_v23_database() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v23.sqlite");
        {
            let mut db = Database::open(&path).unwrap();
            commit(&mut db, &[("claude-code:a", None)], &[]);
            db.conn
                .execute_batch(
                    "DROP TABLE ledger_step; DROP TABLE ledger_mark;
                     DROP TABLE ledger_meta; DELETE FROM schema_migrations WHERE version=24;",
                )
                .unwrap();
        }
        let mut db = Database::open(&path).unwrap();
        // A call from before the upgrade is not recorded, one after it is.
        let mut new = step("claude-code:a", "new", 0);
        new.started_at = Utc::now() + chrono::Duration::minutes(1);
        commit(&mut db, &[], &[step("claude-code:a", "old", 1), new]);
        assert_eq!(calls(&db, "claude-code:a"), ["new"]);
        // Opening again keeps the time recording began.
        let began = |db: &Database| -> String {
            db.conn
                .query_row("SELECT started_at FROM ledger_meta", [], |r| r.get(0))
                .unwrap()
        };
        let first = began(&db);
        drop(db);
        assert_eq!(began(&Database::open(&path).unwrap()), first);
    }

    #[test]
    fn replayed_steps_are_not_duplicated() {
        let mut db = recording();
        let mut open = step("claude-code:a", "t1", 1);
        open.ended_at = None;
        open.outcome = StepOutcome::Unknown;
        commit(&mut db, &[("claude-code:a", None)], &[open.clone()]);
        assert_eq!(db.ledger_open_steps("/log.jsonl").unwrap(), [open.clone()]);
        let mut done = step("claude-code:a", "t1", 1);
        // The result may complete the task the call made: its number comes from there.
        done.todos = Some(vec![noyce_core::ledger::TodoItem {
            text: "#1 Parse".into(),
            status: noyce_core::ledger::TodoStatus::Open,
        }]);
        commit(&mut db, &[], std::slice::from_ref(&done));
        // The log read again from the start: neither version of the call comes back.
        commit(&mut db, &[], &[open]);
        commit(&mut db, &[], std::slice::from_ref(&done));
        assert_eq!(db.ledger_steps("claude-code:a").unwrap(), [done]);
        assert!(db.ledger_open_steps("/log.jsonl").unwrap().is_empty());
    }

    #[test]
    fn subagent_steps_attach_to_parent_conversation() {
        let mut db = recording();
        db.bind_conversation_host("host", "claude-code:a").unwrap();
        commit(
            &mut db,
            &[
                ("claude-code:a", None),
                ("claude-code:b", Some("claude-code:a")),
                ("claude-code:c", Some("claude-code:b")),
            ],
            &[
                step("claude-code:a", "t1", 1),
                step("claude-code:b", "t2", 2),
                step("claude-code:c", "t3", 3),
            ],
        );
        assert_eq!(calls(&db, "host"), ["t1", "t2", "t3"]);
        assert_eq!(
            db.ledger_steps("host").unwrap()[2].session_id,
            "claude-code:c"
        );
        // A forked log repeats its parent's calls.
        commit(&mut db, &[], &[step("claude-code:b", "t1", 1)]);
        assert_eq!(calls(&db, "host"), ["t1", "t2", "t3"]);
        // A subagent whose parent is only learned later.
        commit(
            &mut db,
            &[("claude-code:d", None)],
            &[step("claude-code:d", "t4", 4)],
        );
        assert_eq!(calls(&db, "claude-code:d"), ["t4"]);
        commit(&mut db, &[("claude-code:d", Some("claude-code:a"))], &[]);
        assert_eq!(calls(&db, "host"), ["t1", "t2", "t3", "t4"]);
    }

    #[test]
    fn late_bound_steps_attach_on_bind() {
        let mut db = recording();
        commit(
            &mut db,
            &[("claude-code:a", None)],
            &[step("claude-code:a", "t1", 1)],
        );
        assert_eq!(calls(&db, "claude-code:a"), ["t1"]);
        db.bind_conversation_host("host", "claude-code:a").unwrap();
        assert_eq!(calls(&db, "host"), ["t1"]);
        // The agent started another native session for the same chat.
        commit(
            &mut db,
            &[("claude-code:b", None)],
            &[step("claude-code:b", "t2", 2)],
        );
        db.bind_conversation_host("host", "claude-code:b").unwrap();
        assert_eq!(calls(&db, "host"), ["t1", "t2"]);
        // A switch to another agent keeps one record for the chat.
        db.continue_conversation("host", "second").unwrap();
        db.bind_conversation_host("second", "codex:x").unwrap();
        commit(&mut db, &[], &[step("codex:x", "t3", 3)]);
        assert_eq!(calls(&db, "host"), ["t1", "t2", "t3"]);
    }

    #[test]
    fn a_host_bound_before_it_joins_a_chat_brings_its_steps() {
        let mut db = recording();
        commit(
            &mut db,
            &[("claude-code:a", None)],
            &[step("claude-code:a", "t1", 1)],
        );
        // Registered as a chat of its own before it is known to continue another one.
        db.save_conversation_launch("second", "codex", "/w", None)
            .unwrap();
        db.ledger_start("second", at(0)).unwrap();
        commit(&mut db, &[], &[step("second", "t2", 2)]);
        db.continue_conversation("claude-code:a", "second").unwrap();
        assert_eq!(calls(&db, "claude-code:a"), ["t1", "t2"]);
    }

    #[test]
    fn steps_before_start_are_skipped() {
        let mut db = recording();
        db.ledger_start("claude-code:a", at(5)).unwrap();
        db.ledger_start("claude-code:a", at(1)).unwrap();
        commit(
            &mut db,
            &[("claude-code:a", None)],
            &[
                step("claude-code:a", "t1", 4),
                step("claude-code:a", "t2", 5),
            ],
        );
        assert_eq!(calls(&db, "claude-code:a"), ["t2"]);
    }

    #[test]
    fn deleting_conversation_deletes_ledger() {
        let mut db = recording();
        db.bind_conversation_host("host", "claude-code:a").unwrap();
        db.bind_conversation_host("host", "claude-code:b").unwrap();
        let steps = [
            step("claude-code:a", "t1", 1),
            step("claude-code:b", "t2", 2),
        ];
        commit(
            &mut db,
            &[("claude-code:a", None), ("claude-code:b", None)],
            &steps,
        );
        assert_eq!(calls(&db, "host"), ["t1", "t2"]);
        db.delete_conversation_chat("host").unwrap();
        assert!(calls(&db, "host").is_empty());
        // Reading its log again does not bring it back.
        commit(&mut db, &[], &steps);
        assert!(calls(&db, "host").is_empty() && calls(&db, "claude-code:b").is_empty());
        // A chat Noyce does not host.
        commit(
            &mut db,
            &[("claude-code:z", None)],
            &[step("claude-code:z", "t9", 1)],
        );
        db.delete_session_chat("claude-code:z").unwrap();
        assert!(calls(&db, "claude-code:z").is_empty());
    }

    #[test]
    fn chat_retention_covers_the_ledger() {
        let mut db = recording();
        let mut fresh = step("claude-code:a", "new", 1);
        fresh.started_at = Utc::now();
        db.conn
            .execute(
                "UPDATE ledger_meta SET started_at='2000-01-01T00:00:00+00:00'",
                [],
            )
            .unwrap();
        let mut old = step("claude-code:a", "old", 1);
        old.started_at = Utc::now() - chrono::Duration::days(40);
        commit(&mut db, &[("claude-code:a", None)], &[old, fresh]);
        db.purge_chat_events_older_than(30).unwrap();
        assert_eq!(calls(&db, "claude-code:a"), ["new"]);
    }

    #[test]
    fn a_fork_attached_late_does_not_repeat_its_parents_calls() {
        let mut db = recording();
        commit(
            &mut db,
            &[("codex:p", None), ("codex:f", None)],
            &[
                step("codex:p", "c1", 1),
                step("codex:f", "c1", 1),
                step("codex:f", "c2", 2),
            ],
        );
        commit(&mut db, &[("codex:f", Some("codex:p"))], &[]);
        assert_eq!(calls(&db, "codex:p"), ["c1", "c2"]);
    }

    #[test]
    fn every_unfinished_call_is_handed_back() {
        let mut db = recording();
        let steps: Vec<ToolStep> = (0..201)
            .map(|n| ToolStep {
                ended_at: None,
                ..step("codex:a", &format!("c{n}"), 1)
            })
            .collect();
        commit(&mut db, &[("codex:a", None)], &steps);
        assert_eq!(db.ledger_open_steps("/log.jsonl").unwrap().len(), 201);
    }

    #[test]
    fn the_last_mark_stands_when_the_clock_steps_back() {
        let db = recording();
        let mark = |kind, minute| Mark {
            kind,
            key: "r1".into(),
            text: String::new(),
            status: None,
            origin: Origin::UserPinned,
            files: Vec::new(),
            at: at(minute),
        };
        db.ledger_put_mark("c", &mark(MarkKind::Request, 5))
            .unwrap();
        db.ledger_put_mark("c", &mark(MarkKind::RequestStatus, 3))
            .unwrap();
        let marks = db.ledger_marks("c").unwrap();
        assert_eq!(marks[1].kind, MarkKind::RequestStatus);
        assert!(marks[1].at > marks[0].at);
    }

    #[test]
    fn marks_are_redacted_replaced_and_removed() {
        let db = recording();
        let mark = |minute, text: &str| Mark {
            kind: MarkKind::Decision,
            key: "d1".into(),
            text: text.into(),
            status: None,
            origin: Origin::AgentDeclared,
            files: vec!["src/lock.rs".into()],
            at: at(minute),
        };
        db.ledger_put_mark("c", &mark(1, "Use Redis with password=hunter2hunter2"))
            .unwrap();
        let first = db.ledger_marks("c").unwrap();
        assert!(!first[0].text.contains("hunter2"), "{}", first[0].text);
        db.ledger_put_mark("c", &mark(2, "Use Postgres")).unwrap();
        assert_eq!(db.ledger_marks("c").unwrap(), [mark(2, "Use Postgres")]);
        assert!(db.ledger_marks("other").unwrap().is_empty());
        // Written by a newer version: skipped, and still there.
        db.conn
            .execute(
                "INSERT INTO ledger_mark(conversation_id, kind, key, text_redacted, origin, at)
                 VALUES ('c', 'from_the_future', 'x', 'x', 'observed', '2026-12-22T09:00:00Z')",
                [],
            )
            .unwrap();
        assert_eq!(db.ledger_marks("c").unwrap().len(), 1);
        assert!(
            db.ledger_remove_mark("c", MarkKind::Decision, "d1")
                .unwrap()
        );
        assert!(
            !db.ledger_remove_mark("c", MarkKind::Decision, "d1")
                .unwrap()
        );
    }

    #[test]
    fn a_conversation_knows_its_subagents_and_when_its_record_began() {
        let mut db = recording();
        commit(
            &mut db,
            &[
                ("claude-code:a", None),
                ("claude-code:s", Some("claude-code:a")),
            ],
            &[
                step("claude-code:a", "t1", 1),
                step("claude-code:s", "t2", 2),
            ],
        );
        let subagents = db.ledger_subagents("claude-code:a").unwrap();
        assert_eq!(subagents.into_iter().collect::<Vec<_>>(), ["claude-code:s"]);
        let since = db.ledger_recorded_since("claude-code:a").unwrap().unwrap();
        assert!(since < at(0));
        db.ledger_start("claude-code:a", at(5)).unwrap();
        assert_eq!(
            db.ledger_recorded_since("claude-code:a").unwrap(),
            Some(at(5))
        );
    }
}
