//! What Jake saw, what he works on and what waits for approval.

use super::*;
use noyce_core::jake::{
    BriefKind, EventKind, EventSource, JakeEvent, JakeSettings, JakeState, OutboxState, StepKind,
    StepState, TaskRef, TaskStatus, Template, TrustedAction, WaitReason, Wanted,
};
use rusqlite::Row;

/// Preference that holds [`JakeSettings`].
pub(crate) const SETTINGS_KEY: &str = "jake_settings";

/// Where watching a source left off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JakeCursor {
    /// The source.
    pub source: EventSource,
    /// What it showed last time, as JSON.
    pub cursor: Option<String>,
    /// When it last had news.
    pub last_change_at: Option<DateTime<Utc>>,
    /// Not to be asked before this.
    pub backoff_until: Option<DateTime<Utc>>,
}

/// A task made from one ticket.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JakeTask {
    /// Task id.
    pub id: String,
    /// Where the ticket is.
    pub source: EventSource,
    /// The source's id for the ticket.
    pub external_id: String,
    /// Noyce project.
    pub project_id: String,
    /// `owner/repo`, when known.
    pub repo: Option<String>,
    /// Key people use, such as `NOY-42`.
    pub ticket_key: String,
    /// Redacted title.
    pub title: String,
    /// Redacted text of the ticket. Untrusted.
    pub body: String,
    /// Page of the ticket.
    pub url: Option<String>,
    /// What is done with it.
    pub template: Template,
    /// Where it stands.
    pub status: TaskStatus,
    /// Why it waits, while it does.
    pub wait: Option<WaitReason>,
    /// Branch the work is on.
    pub branch: Option<String>,
    /// Who does it, when the person said so. Another agent still checks a change.
    pub wanted: Option<Wanted>,
    /// When a rule started it without asking.
    pub auto_started_at: Option<DateTime<Utc>>,
    /// When a rule or the person last said go.
    pub started_at: Option<DateTime<Utc>>,
    /// When it was made.
    pub created_at: DateTime<Utc>,
    /// When it last changed.
    pub updated_at: DateTime<Utc>,
}

impl JakeTask {
    /// What the person calls it.
    #[must_use]
    pub fn name(&self) -> String {
        if self.source == EventSource::Local {
            return self.title.clone();
        }
        format!("{}: {}", self.ticket_key, self.title)
    }
}

/// One step of a task.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct JakeStepRow {
    /// Step id.
    pub id: String,
    /// Its task.
    pub task_id: String,
    /// What it does.
    pub kind: StepKind,
    /// Order within the task, retries included.
    pub seq: u32,
    /// Agent that does it.
    pub agent: Option<String>,
    /// Its model.
    pub model: Option<String>,
    /// The unattended run it is.
    pub run_id: Option<String>,
    /// Computer it runs on.
    pub machine_id: Option<String>,
    /// When it started.
    pub started_at: DateTime<Utc>,
    /// When it ended.
    pub finished_at: Option<DateTime<Utc>>,
    /// How it ended, in words for the person.
    pub verdict: Option<String>,
    /// Its place in the person's list, from one. None in a task without a list.
    pub place: Option<u32>,
    /// Which time it is, after a check sent it back.
    pub round: u32,
    /// Where it is.
    pub state: StepState,
    /// What its agent handed in, redacted.
    pub report: Option<String>,
    /// The chat it is, on its computer.
    pub chat: Option<String>,
    /// What the folder with the work is filed under, on the computer Jake is on.
    pub tree: Option<String>,
    /// What it used on another computer. What it used on this one is in the usage records.
    pub used: Option<StepUse>,
}

/// What a step used on another computer, by the records there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StepUse {
    /// Input tokens, cached ones included.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Millionths of a dollar at API prices. None when a price is not known.
    pub micros: Option<u64>,
}

/// Something others will see, held until it is approved.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct OutboxRow {
    /// Item id.
    pub id: String,
    /// Its task.
    pub task_id: String,
    /// Order in which the task's items are sent.
    pub seq: u32,
    /// What it does.
    pub kind: TrustedAction,
    /// Issue, pull request or channel it goes to.
    pub target: String,
    /// Redacted text.
    pub body: String,
    /// Where it stands.
    pub state: OutboxState,
    /// The commit that was written up: what is sent has to be the same.
    pub commit: Option<String>,
    /// What the service calls the result, once sent.
    pub external_ref: Option<String>,
    /// Why it could not be sent.
    pub error: Option<String>,
    /// When it was written.
    pub created_at: DateTime<Utc>,
    /// When it was approved.
    pub approved_at: Option<DateTime<Utc>>,
    /// When it was sent.
    pub published_at: Option<DateTime<Utc>>,
}

/// Tokens the agents Jake started used, their subagents included.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct JakeUsage {
    /// Input tokens, cached ones included.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Estimated cost. `None` when any of it has no known price.
    pub cost_usd: Option<f64>,
    /// Input and output tokens of each agent.
    pub by_agent: std::collections::BTreeMap<String, (u64, u64)>,
}

/// Something in the brief.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BriefItemRow {
    /// Item id.
    pub id: i64,
    /// Why it is there.
    pub kind: BriefKind,
    /// The event behind it.
    pub event: JakeEvent,
    /// The task it is about.
    pub task_id: Option<String>,
    /// When it was added.
    pub created_at: DateTime<Utc>,
    /// When the person put it away.
    pub dismissed_at: Option<DateTime<Utc>>,
    /// Known to him and not said: the person does not want to be written to about it.
    pub quiet: bool,
}

/// Applies schema v25: Jake's events, tasks, steps and outbox.
pub(crate) fn migrate_v25(conn: &mut Connection) -> Result<(), Error> {
    let tx = conn.savepoint()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS jake_event (
            id INTEGER PRIMARY KEY,
            source TEXT NOT NULL,
            kind TEXT NOT NULL,
            external_id TEXT NOT NULL,
            repo TEXT,
            project_key TEXT,
            title TEXT NOT NULL,
            url TEXT,
            labels_json TEXT NOT NULL,
            payload_redacted TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            seen_at TEXT NOT NULL,
            UNIQUE(source, external_id, kind, updated_at)
        );
        CREATE INDEX IF NOT EXISTS idx_jake_event_seen ON jake_event(seen_at);
        CREATE TABLE IF NOT EXISTS jake_cursor (
            source TEXT PRIMARY KEY,
            cursor TEXT,
            last_change_at TEXT,
            backoff_until TEXT
        );
        CREATE TABLE IF NOT EXISTS jake_brief_item (
            id INTEGER PRIMARY KEY,
            event_id INTEGER NOT NULL,
            kind TEXT NOT NULL,
            task_id TEXT,
            created_at TEXT NOT NULL,
            dismissed_at TEXT
        );
        CREATE TABLE IF NOT EXISTS jake_task (
            id TEXT PRIMARY KEY,
            source TEXT NOT NULL,
            external_id TEXT NOT NULL,
            project_id TEXT NOT NULL,
            repo TEXT,
            ticket_key TEXT NOT NULL,
            title TEXT NOT NULL,
            body_redacted TEXT NOT NULL,
            url TEXT,
            template TEXT NOT NULL,
            status TEXT NOT NULL,
            wait_json TEXT,
            branch TEXT,
            auto_started_at TEXT,
            started_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            UNIQUE(source, external_id)
        );
        CREATE TABLE IF NOT EXISTS jake_step (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            seq INTEGER NOT NULL,
            agent TEXT,
            model TEXT,
            run_id TEXT,
            machine_id TEXT,
            started_at TEXT NOT NULL,
            finished_at TEXT,
            verdict TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_jake_step_task ON jake_step(task_id, seq);
        CREATE TABLE IF NOT EXISTS jake_session (
            run_id TEXT PRIMARY KEY,
            task_id TEXT,
            kind TEXT NOT NULL,
            agent TEXT NOT NULL,
            machine_id TEXT,
            started_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS jake_outbox (
            id TEXT PRIMARY KEY,
            task_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            kind TEXT NOT NULL,
            target TEXT NOT NULL,
            body_redacted TEXT NOT NULL,
            state TEXT NOT NULL,
            commit_sha TEXT,
            external_ref TEXT,
            error TEXT,
            created_at TEXT NOT NULL,
            approved_at TEXT,
            published_at TEXT,
            UNIQUE(task_id, seq)
        );
        INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (25, datetime('now'));",
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v28: who the person wants for a task.
pub(crate) fn migrate_v28(conn: &mut Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jake_task') WHERE name='wanted_json')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has {
        tx.execute_batch("ALTER TABLE jake_task ADD COLUMN wanted_json TEXT;")?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (28, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// What a step in a list of the person's has. None is required: a row can come from a machine
/// that does not have them.
pub(crate) fn migrate_v30(conn: &mut Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jake_step') WHERE name='place')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has {
        tx.execute_batch(
            "ALTER TABLE jake_step ADD COLUMN place INTEGER;
             ALTER TABLE jake_step ADD COLUMN round INTEGER;
             ALTER TABLE jake_step ADD COLUMN state TEXT;
             ALTER TABLE jake_step ADD COLUMN report TEXT;
             ALTER TABLE jake_step ADD COLUMN chat TEXT;
             ALTER TABLE jake_step ADD COLUMN tree TEXT;
             ALTER TABLE jake_step ADD COLUMN used TEXT;",
        )?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (30, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v36: news he keeps to himself. Not required: a row can come from a machine that
/// does not have it.
pub(crate) fn migrate_v36(conn: &mut Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('jake_brief_item') WHERE name='quiet')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has {
        tx.execute_batch("ALTER TABLE jake_brief_item ADD COLUMN quiet INTEGER;")?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (36, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Forgets events seen before `cutoff`, and their place in the brief. Tasks stay.
pub(crate) fn expire(conn: &Connection, cutoff: DateTime<Utc>) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM jake_brief_item WHERE event_id IN
            (SELECT id FROM jake_event WHERE seen_at < ?1)",
        [cutoff],
    )?;
    conn.execute("DELETE FROM jake_event WHERE seen_at < ?1", [cutoff])?;
    Ok(())
}

/// Reads a stored word in column `index`.
fn word<T>(row: &Row<'_>, index: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let raw: String = row.get(index)?;
    parse(&raw).ok_or(rusqlite::Error::InvalidColumnType(
        index,
        raw,
        rusqlite::types::Type::Text,
    ))
}

/// Reads JSON in column `index`.
fn json<T: serde::de::DeserializeOwned>(row: &Row<'_>, index: usize) -> rusqlite::Result<T> {
    let raw: String = row.get(index)?;
    serde_json::from_str(&raw).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

const TASK_COLUMNS: &str = "id, source, external_id, project_id, repo, ticket_key, title, \
    body_redacted, url, template, status, wait_json, branch, auto_started_at, started_at, \
    created_at, updated_at, wanted_json";

fn task_row(row: &Row<'_>) -> rusqlite::Result<JakeTask> {
    let has =
        |at| Ok::<_, rusqlite::Error>(row.get_ref(at)?.data_type() != rusqlite::types::Type::Null);
    Ok(JakeTask {
        id: row.get(0)?,
        source: word(row, 1, EventSource::parse)?,
        external_id: row.get(2)?,
        project_id: row.get(3)?,
        repo: row.get(4)?,
        ticket_key: row.get(5)?,
        title: row.get(6)?,
        body: row.get(7)?,
        url: row.get(8)?,
        template: word(row, 9, Template::parse)?,
        status: word(row, 10, TaskStatus::parse)?,
        wait: if has(11)? { Some(json(row, 11)?) } else { None },
        branch: row.get(12)?,
        auto_started_at: row.get(13)?,
        started_at: row.get(14)?,
        created_at: row.get(15)?,
        updated_at: row.get(16)?,
        wanted: if has(17)? { Some(json(row, 17)?) } else { None },
    })
}

impl Database {
    /// Runs `work` so that all of it is saved or none, also when Noyce stops in between.
    ///
    /// # Errors
    /// Returns the error of `work`, or [`Error`] if the result cannot be saved.
    pub fn atomically<T, E: From<Error>>(
        &self,
        work: impl FnOnce(&Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let tx = self.conn.unchecked_transaction().map_err(Error::from)?;
        let done = work(self)?;
        tx.commit().map_err(Error::from)?;
        Ok(done)
    }

    /// Jake's settings; the defaults, with him off, when none are saved or they cannot be read.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_settings(&self) -> Result<JakeSettings, Error> {
        let saved = self.conn_query_pref(SETTINGS_KEY)?;
        Ok(saved
            .and_then(|raw| serde_json::from_str::<JakeSettings>(&raw).ok())
            .unwrap_or_default()
            .clamped())
    }

    /// Saves Jake's settings.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_set_settings(&self, settings: &JakeSettings) -> Result<(), Error> {
        let raw = serde_json::to_string(&settings.clone().clamped())?;
        self.conn_execute_pref(SETTINGS_KEY, &raw)
    }

    /// Stores an event and returns its id, or `None` when it is already known.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_insert_event(&self, event: &JakeEvent) -> Result<Option<i64>, Error> {
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO jake_event(source, kind, external_id, repo, project_key, title,
                url, labels_json, payload_redacted, updated_at, seen_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                event.source.as_str(),
                event.kind.as_str(),
                event.external_id,
                event.repo,
                event.project_key,
                event.title,
                event.url,
                serde_json::to_string(&event.labels)?,
                event.payload_redacted,
                event.updated_at,
                event.seen_at,
            ],
        )?;
        Ok((added > 0).then(|| self.conn.last_insert_rowid()))
    }

    /// Where watching `source` left off.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_cursor(&self, source: EventSource) -> Result<Option<JakeCursor>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT cursor, last_change_at, backoff_until
                 FROM jake_cursor WHERE source = ?1",
                [source.as_str()],
                |row| {
                    Ok(JakeCursor {
                        source,
                        cursor: row.get(0)?,
                        last_change_at: row.get(1)?,
                        backoff_until: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Keeps where watching a source left off.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_save_cursor(&self, cursor: &JakeCursor) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR REPLACE INTO jake_cursor(source, cursor, last_change_at, backoff_until)
             VALUES (?1,?2,?3,?4)",
            params![
                cursor.source.as_str(),
                cursor.cursor,
                cursor.last_change_at,
                cursor.backoff_until,
            ],
        )?;
        Ok(())
    }

    /// Adds an event to the brief.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_add_brief_item(
        &self,
        event_id: i64,
        kind: BriefKind,
        task_id: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<i64, Error> {
        self.conn.execute(
            "INSERT INTO jake_brief_item(event_id, kind, task_id, created_at) VALUES (?1,?2,?3,?4)",
            params![event_id, kind.as_str(), task_id, at],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Keeps a brief item to himself: he knows it, and does not write to the person about it.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_hush(&self, id: i64) -> Result<(), Error> {
        self.conn
            .execute("UPDATE jake_brief_item SET quiet = 1 WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Puts a brief item away.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_dismiss_brief_item(&self, id: i64, at: DateTime<Utc>) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE jake_brief_item SET dismissed_at = ?2 WHERE id = ?1 AND dismissed_at IS NULL",
            params![id, at],
        )?;
        Ok(())
    }

    /// The brief's items, newest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_brief_items(&self, include_dismissed: bool) -> Result<Vec<BriefItemRow>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT b.id, b.kind, b.task_id, b.created_at, b.dismissed_at,
                    e.id, e.source, e.kind, e.external_id, e.repo, e.project_key, e.title, e.url,
                    e.labels_json, e.payload_redacted, e.updated_at, e.seen_at, b.quiet
             FROM jake_brief_item b JOIN jake_event e ON e.id = b.event_id
             WHERE ?1 OR b.dismissed_at IS NULL
             ORDER BY b.created_at DESC, b.id DESC",
        )?;
        let rows = stmt.query_map([include_dismissed], |row| {
            Ok(BriefItemRow {
                id: row.get(0)?,
                kind: word(row, 1, BriefKind::parse)?,
                task_id: row.get(2)?,
                created_at: row.get(3)?,
                dismissed_at: row.get(4)?,
                quiet: row.get::<_, Option<bool>>(17)?.unwrap_or_default(),
                event: JakeEvent {
                    id: row.get(5)?,
                    source: word(row, 6, EventSource::parse)?,
                    kind: word(row, 7, EventKind::parse)?,
                    external_id: row.get(8)?,
                    repo: row.get(9)?,
                    project_key: row.get(10)?,
                    title: row.get(11)?,
                    url: row.get(12)?,
                    labels: json(row, 13)?,
                    payload_redacted: row.get(14)?,
                    updated_at: row.get(15)?,
                    seen_at: row.get(16)?,
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Adds a task or replaces it by id.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails, also when its ticket already has another task.
    pub fn jake_save_task(&self, task: &JakeTask) -> Result<(), Error> {
        let wait = task.wait.as_ref().map(serde_json::to_string).transpose()?;
        let wanted = task
            .wanted
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        self.conn.execute(
            "INSERT INTO jake_task(id, source, external_id, project_id, repo, ticket_key, title,
                body_redacted, url, template, status, wait_json, branch, auto_started_at,
                started_at, created_at, updated_at, wanted_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)
             ON CONFLICT(id) DO UPDATE SET source=excluded.source,
                external_id=excluded.external_id, project_id=excluded.project_id,
                repo=excluded.repo, ticket_key=excluded.ticket_key, title=excluded.title,
                body_redacted=excluded.body_redacted, url=excluded.url, template=excluded.template, status=excluded.status, wait_json=excluded.wait_json,
                branch=excluded.branch, auto_started_at=excluded.auto_started_at,
                started_at=excluded.started_at, updated_at=excluded.updated_at,
                wanted_json=excluded.wanted_json",
            params![
                task.id,
                task.source.as_str(),
                task.external_id,
                task.project_id,
                task.repo,
                task.ticket_key,
                task.title,
                task.body,
                task.url,
                task.template.as_str(),
                task.status.as_str(),
                wait,
                task.branch,
                task.auto_started_at,
                task.started_at,
                task.created_at,
                task.updated_at,
                wanted,
            ],
        )?;
        Ok(())
    }

    /// One task.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_task(&self, id: &str) -> Result<Option<JakeTask>, Error> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM jake_task WHERE id = ?1");
        Ok(self.conn.query_row(&sql, [id], task_row).optional()?)
    }

    /// The task made from a ticket.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_task_for_source(
        &self,
        source: EventSource,
        external_id: &str,
    ) -> Result<Option<JakeTask>, Error> {
        let sql =
            format!("SELECT {TASK_COLUMNS} FROM jake_task WHERE source = ?1 AND external_id = ?2");
        let found = self
            .conn
            .query_row(&sql, [source.as_str(), external_id], task_row);
        Ok(found.optional()?)
    }

    /// Every task, or those something can still happen to, newest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_tasks(&self, active_only: bool) -> Result<Vec<JakeTask>, Error> {
        let sql = format!("SELECT {TASK_COLUMNS} FROM jake_task ORDER BY created_at DESC, id");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut tasks: Vec<JakeTask> = stmt.query_map([], task_row)?.collect::<Result<_, _>>()?;
        tasks.retain(|task| !active_only || task.status.is_active());
        Ok(tasks)
    }

    /// Adds a step or replaces it by id.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_save_step(&self, step: &JakeStepRow) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR REPLACE INTO jake_step(id, task_id, kind, seq, agent, model, run_id,
                machine_id, started_at, finished_at, verdict, place, round, state, report, chat,
                tree, used)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18)",
            params![
                step.id,
                step.task_id,
                step.kind.as_str(),
                step.seq,
                step.agent,
                step.model,
                step.run_id,
                step.machine_id,
                step.started_at,
                step.finished_at,
                step.verdict,
                step.place,
                step.round,
                step.state.as_str(),
                step.report,
                step.chat,
                step.tree,
                step.used.as_ref().map(serde_json::to_string).transpose()?,
            ],
        )?;
        Ok(())
    }

    /// Counts a session as Jake's. `kind` says what for: `step`, `chat` or `summary`.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_add_session(
        &self,
        session_id: &str,
        task_id: Option<&str>,
        kind: &str,
        agent: &str,
    ) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO jake_session(run_id, task_id, kind, agent, started_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![session_id, task_id, kind, agent, Utc::now()],
        )?;
        Ok(())
    }

    /// The chats of the agents Jake started for a task. The person can open each of them.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_runs(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut query = self
            .conn
            .prepare_cached("SELECT run_id FROM jake_session WHERE kind = 'step'")?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// What Jake's sessions used since `from`: those of one task, or all of them.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_usage(
        &self,
        task_id: Option<&str>,
        from: DateTime<Utc>,
    ) -> Result<JakeUsage, Error> {
        let mut stmt = self.conn.prepare_cached(
            "WITH RECURSIVE his(id, agent) AS (
                SELECT m.native_id, j.agent FROM jake_session j
                    -- Reopened, a chat has another host.
                    JOIN conversation_member m
                        ON j.run_id IN (m.conversation_id, m.host_id)
                    WHERE m.native_id IS NOT NULL AND (?1 IS NULL OR j.task_id = ?1)
                UNION SELECT s.id, his.agent FROM session s
                    JOIN his ON s.parent_session_id = his.id)
             SELECT his.agent,
                SUM(u.input_tokens + u.cache_read_tokens + u.cache_write_5m_tokens
                    + u.cache_write_1h_tokens),
                SUM(u.output_tokens),
                CASE WHEN SUM(u.cost_basis = 'unknown') = 0 THEN SUM(u.cost_usd) END
             FROM his JOIN usage_record u ON u.session_id = his.id
             WHERE julianday(u.timestamp) >= julianday(?2)
             GROUP BY his.agent",
        )?;
        let rows = stmt.query_map(params![task_id, from], |row| {
            let count = |at| Ok::<_, rusqlite::Error>(row.get::<_, i64>(at)?.unsigned_abs());
            Ok((
                row.get::<_, String>(0)?,
                (count(1)?, count(2)?),
                row.get::<_, Option<f64>>(3)?,
            ))
        })?;
        let mut usage = JakeUsage::default();
        let mut cost = Some(0.0);
        for row in rows {
            let (agent, (input, output), priced) = row?;
            usage.input_tokens += input;
            usage.output_tokens += output;
            cost = cost.zip(priced).map(|(all, one)| all + one);
            usage.by_agent.insert(agent, (input, output));
        }
        // What his steps used on other computers, as those said.
        let mut stmt = self.conn.prepare_cached(
            "SELECT coalesce(agent, ''), used FROM jake_step
             WHERE used IS NOT NULL AND (?1 IS NULL OR task_id = ?1)
                AND julianday(started_at) >= julianday(?2)
                -- One that ran here is counted above.
                AND NOT EXISTS (SELECT 1 FROM jake_session j WHERE j.run_id = jake_step.chat)",
        )?;
        let rows = stmt.query_map(params![task_id, from], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (agent, used) = row?;
            let used: StepUse = serde_json::from_str(&used)?;
            #[allow(clippy::cast_precision_loss)] // Money of one step.
            let priced = used.micros.map(|it| it as f64 / 1_000_000.0);
            usage.input_tokens += used.input;
            usage.output_tokens += used.output;
            cost = cost.zip(priced).map(|(all, one)| all + one);
            let sum = usage.by_agent.entry(agent).or_default();
            *sum = (sum.0 + used.input, sum.1 + used.output);
        }
        if !usage.by_agent.is_empty() {
            usage.cost_usd = cost;
        }
        Ok(usage)
    }

    /// Forgets a task's steps and what it held for approval, so that it starts over.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_clear_steps(&self, task_id: &str) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM jake_step WHERE task_id = ?1", [task_id])?;
        self.jake_clear_outbox(task_id)
    }

    /// Forgets what a task held for approval.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_clear_outbox(&self, task_id: &str) -> Result<(), Error> {
        self.conn
            .execute("DELETE FROM jake_outbox WHERE task_id = ?1", [task_id])?;
        Ok(())
    }

    /// Agents whose newest step, on any task, ended with `verdict` after `since`.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_agents_ended_with(
        &self,
        verdict: &str,
        since: DateTime<Utc>,
    ) -> Result<Vec<String>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT agent FROM jake_step s WHERE verdict = ?1 AND finished_at > ?2
                AND NOT EXISTS (SELECT 1 FROM jake_step later WHERE later.agent = s.agent
                    AND later.finished_at > s.finished_at)",
        )?;
        let rows = stmt.query_map(params![verdict, since], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A task's steps, in order.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_steps(&self, task_id: &str) -> Result<Vec<JakeStepRow>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, kind, seq, agent, model, run_id, machine_id, started_at,
                finished_at, verdict, place, coalesce(round, 1),
                coalesce(state, iif(finished_at IS NULL, 'running', 'done')), report, chat, tree, used
             FROM jake_step WHERE task_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([task_id], |row| {
            Ok(JakeStepRow {
                id: row.get(0)?,
                task_id: row.get(1)?,
                kind: word(row, 2, StepKind::parse)?,
                seq: row.get(3)?,
                agent: row.get(4)?,
                model: row.get(5)?,
                run_id: row.get(6)?,
                machine_id: row.get(7)?,
                started_at: row.get(8)?,
                finished_at: row.get(9)?,
                verdict: row.get(10)?,
                place: row.get(11)?,
                round: row.get(12)?,
                state: word(row, 13, StepState::parse)?,
                report: row.get(14)?,
                chat: row.get(15)?,
                tree: row.get(16)?,
                used: row
                    .get::<_, Option<String>>(17)?
                    .and_then(|it| serde_json::from_str(&it).ok()),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Holds an action for approval.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails, also when the task already holds one in that place.
    pub fn jake_add_outbox(&self, item: &OutboxRow) -> Result<(), Error> {
        self.conn.execute(
            "INSERT INTO jake_outbox(id, task_id, seq, kind, target, body_redacted, state,
                commit_sha, external_ref, error, created_at, approved_at, published_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                item.id,
                item.task_id,
                item.seq,
                item.kind.as_str(),
                item.target,
                item.body,
                item.state.as_str(),
                item.commit,
                item.external_ref,
                item.error,
                item.created_at,
                item.approved_at,
                item.published_at,
            ],
        )?;
        Ok(())
    }

    /// A task's held actions, in the order they are sent.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_outbox(&self, task_id: &str) -> Result<Vec<OutboxRow>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT id, task_id, seq, kind, target, body_redacted, state, commit_sha,
                external_ref, error, created_at, approved_at, published_at
             FROM jake_outbox WHERE task_id = ?1 ORDER BY seq",
        )?;
        let rows = stmt.query_map([task_id], |row| {
            Ok(OutboxRow {
                id: row.get(0)?,
                task_id: row.get(1)?,
                seq: row.get(2)?,
                kind: word(row, 3, TrustedAction::parse)?,
                target: row.get(4)?,
                body: row.get(5)?,
                state: word(row, 6, OutboxState::parse)?,
                commit: row.get(7)?,
                external_ref: row.get(8)?,
                error: row.get(9)?,
                created_at: row.get(10)?,
                approved_at: row.get(11)?,
                published_at: row.get(12)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Moves a held action on, only if it still is where the caller thinks. `false` means
    /// somebody else moved it first, so the caller must not act on it.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_transition_outbox(
        &self,
        id: &str,
        from: OutboxState,
        to: OutboxState,
        at: DateTime<Utc>,
    ) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE jake_outbox SET state = ?3,
                approved_at = CASE WHEN ?3 = 'approved' THEN ?4 ELSE approved_at END,
                published_at = CASE WHEN ?3 = 'published' THEN ?4 ELSE published_at END
             WHERE id = ?1 AND state = ?2",
            params![id, from.as_str(), to.as_str(), at],
        )?;
        Ok(changed == 1)
    }

    /// Notes what became of a held action: what the service calls the result, or why it could
    /// not be sent. A result that is known stays.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_note_outbox(
        &self,
        id: &str,
        external_ref: Option<&str>,
        error: Option<&str>,
    ) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE jake_outbox SET external_ref = COALESCE(?2, external_ref), error = ?3
             WHERE id = ?1",
            params![id, external_ref, error],
        )?;
        Ok(())
    }

    /// Changes what a draft says. False when it is no longer a draft.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_edit_outbox(&self, id: &str, body: &str) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE jake_outbox SET body_redacted = ?2 WHERE id = ?1 AND state = 'draft'",
            [id, body],
        )?;
        Ok(changed == 1)
    }

    /// What the rules need to know, with today's input tokens as the caller counted them.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_state(
        &self,
        today_start: DateTime<Utc>,
        day_input_tokens: u64,
    ) -> Result<JakeState, Error> {
        let mut state = JakeState {
            day_input_tokens,
            ..JakeState::default()
        };
        for task in self.jake_tasks(false)? {
            if task.auto_started_at.is_some_and(|at| at >= today_start) {
                state.auto_starts_today += 1;
            }
            state.tasks_by_source.insert(
                (task.source, task.external_id),
                TaskRef {
                    id: task.id,
                    status: task.status,
                    project_id: task.project_id,
                },
            );
        }
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: u32) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(&format!("2026-12-22T03:{minute:02}:00Z"))
            .unwrap()
            .to_utc()
    }

    fn event(external_id: &str, minute: u32) -> JakeEvent {
        JakeEvent {
            id: 0,
            source: EventSource::Linear,
            kind: EventKind::Updated,
            external_id: external_id.into(),
            repo: None,
            project_key: Some("NOY".into()),
            title: "Fix export crash".into(),
            url: Some("https://linear.app/x".into()),
            labels: vec!["jake".into(), "bug".into()],
            payload_redacted: "It crashes.".into(),
            updated_at: at(minute),
            seen_at: at(minute + 1),
        }
    }

    fn task(id: &str, external_id: &str) -> JakeTask {
        JakeTask {
            id: id.into(),
            source: EventSource::Linear,
            external_id: external_id.into(),
            project_id: "p".into(),
            repo: Some("acme/shop".into()),
            ticket_key: "NOY-42".into(),
            title: "Fix export crash".into(),
            body: "It crashes.".into(),
            url: None,
            template: Template::Fix,
            status: TaskStatus::Queued,
            wait: None,
            branch: Some("jake/noy-42".into()),
            auto_started_at: None,
            started_at: None,
            wanted: None,
            created_at: at(5),
            updated_at: at(5),
        }
    }

    fn draft(id: &str, seq: u32) -> OutboxRow {
        OutboxRow {
            id: id.into(),
            task_id: "t1".into(),
            seq,
            kind: TrustedAction::PrReady,
            target: "acme/shop#88".into(),
            body: "Ready.".into(),
            state: OutboxState::Draft,
            commit: None,
            external_ref: None,
            error: None,
            created_at: at(6),
            approved_at: None,
            published_at: None,
        }
    }

    #[test]
    fn v25_upgrades_a_v24_database() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v24.sqlite");
        drop(Database::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "DROP TABLE jake_event; DROP TABLE jake_cursor; DROP TABLE jake_brief_item;
                 DROP TABLE jake_task; DROP TABLE jake_step; DROP TABLE jake_session;
                 DROP TABLE jake_outbox; DELETE FROM schema_migrations WHERE version=25;",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        db.jake_save_task(&task("t1", "lin-1")).unwrap();
        let version: i64 = db
            .conn
            .query_row("SELECT max(version) FROM schema_migrations", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(version, crate::schema::SCHEMA_VERSION);
        drop(db);
        // What he works on is still there after a restart.
        let again = Database::open(&path).unwrap();
        assert_eq!(again.jake_task("t1").unwrap(), Some(task("t1", "lin-1")));
    }

    #[test]
    fn v28_upgrades_a_v27_database_and_keeps_its_tasks() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v27.sqlite");
        let db = Database::open(&path).unwrap();
        db.jake_save_task(&task("t1", "lin-1")).unwrap();
        drop(db);
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE jake_task DROP COLUMN wanted_json;
                 DELETE FROM schema_migrations WHERE version=28;",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        assert_eq!(db.jake_task("t1").unwrap(), Some(task("t1", "lin-1")));
        db.jake_save_task(&task("t2", "lin-2")).unwrap();
    }

    #[test]
    fn v36_upgrades_a_v35_database_and_keeps_its_news() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v35.sqlite");
        drop(Database::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE jake_brief_item DROP COLUMN quiet;
                 DELETE FROM schema_migrations WHERE version=36;
                 INSERT INTO jake_event(id, source, kind, external_id, title, labels_json, payload_redacted, updated_at, seen_at)
                 VALUES (1, 'ci', 'checks_failed', 'a/b#1', 'Fix', '[]', '', '2026-12-30T03:00:00Z', '2026-12-30T03:00:00Z');
                 INSERT INTO jake_brief_item(id, event_id, kind, created_at)
                 VALUES (1, 1, 'ci_red', '2026-12-30T03:00:00Z');",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        assert!(!db.jake_brief_items(false).unwrap()[0].quiet, "it was said");
        db.jake_hush(1).unwrap();
        assert!(db.jake_brief_items(false).unwrap()[0].quiet);
    }

    #[test]
    fn v30_upgrades_a_v29_database_and_keeps_its_steps() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v29.sqlite");
        drop(Database::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "ALTER TABLE jake_step DROP COLUMN place; ALTER TABLE jake_step DROP COLUMN round;
                 ALTER TABLE jake_step DROP COLUMN state; ALTER TABLE jake_step DROP COLUMN report;
                 ALTER TABLE jake_step DROP COLUMN chat; ALTER TABLE jake_step DROP COLUMN tree;
                 ALTER TABLE jake_step DROP COLUMN used;
                 DELETE FROM schema_migrations WHERE version=30;
                 INSERT INTO jake_step(id, task_id, kind, seq, started_at)
                 VALUES ('open', 't1', 'implement', 1, '2026-12-22T03:00:00Z');
                 INSERT INTO jake_step(id, task_id, kind, seq, started_at, finished_at)
                 VALUES ('over', 't1', 'verify', 2, '2026-12-22T03:00:00Z', '2026-12-22T04:00:00Z');",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        let steps = db.jake_steps("t1").unwrap();
        let states: Vec<_> = steps.iter().map(|it| (it.place, it.state)).collect();
        assert_eq!(
            states,
            [(None, StepState::Running), (None, StepState::Done)]
        );
    }

    #[test]
    fn a_step_of_a_list_is_kept_whole_and_moves_with_him() {
        let db = Database::open_in_memory().unwrap();
        let step = JakeStepRow {
            id: "t1/1/3".into(),
            task_id: "t1".into(),
            seq: 3,
            machine_id: Some("mini".into()),
            started_at: at(1),
            place: Some(2),
            round: 2,
            state: StepState::Sending,
            report: Some("Built.".into()),
            chat: Some("run-3".into()),
            tree: Some("run-1".into()),
            used: Some(StepUse {
                input: 900,
                output: 40,
                micros: Some(1_500),
            }),
            ..JakeStepRow::default()
        };
        db.jake_save_step(&step).unwrap();
        assert_eq!(db.jake_steps("t1").unwrap(), std::slice::from_ref(&step));
        // The caps count what was used on every computer.
        let used = db.jake_usage(Some("t1"), at(0)).unwrap();
        assert_eq!((used.input_tokens, used.output_tokens), (900, 40));
        assert_eq!(used.cost_usd, Some(0.0015));
        assert_eq!(db.jake_usage(None, at(0)).unwrap().input_tokens, 900);
        assert_eq!(db.jake_usage(None, at(2)).unwrap().input_tokens, 0);
        db.jake_add_session("run-3", Some("t1"), "step", "codex")
            .unwrap();
        let used = db.jake_usage(Some("t1"), at(0)).unwrap();
        assert_eq!(used.input_tokens, 0, "its own records count it");
        let there = Database::open_in_memory().unwrap();
        for (key, row) in db.jake_rows().unwrap() {
            there.jake_put_row(&key, row.as_object().unwrap()).unwrap();
        }
        assert_eq!(there.jake_steps("t1").unwrap(), [step]);
    }

    #[test]
    fn asking_a_source_again_adds_nothing_twice() {
        let db = Database::open_in_memory().unwrap();
        let id = db.jake_insert_event(&event("lin-1", 1)).unwrap().unwrap();
        assert_eq!(db.jake_insert_event(&event("lin-1", 1)).unwrap(), None);
        assert!(db.jake_insert_event(&event("lin-1", 2)).unwrap().is_some());

        let item = db
            .jake_add_brief_item(id, BriefKind::TaskProposed, Some("t1"), at(3))
            .unwrap();
        let items = db.jake_brief_items(false).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(
            items[0].event,
            JakeEvent {
                id,
                ..event("lin-1", 1)
            }
        );
        assert_eq!(items[0].task_id.as_deref(), Some("t1"));
        db.jake_dismiss_brief_item(item, at(4)).unwrap();
        assert!(db.jake_brief_items(false).unwrap().is_empty());
        assert_eq!(
            db.jake_brief_items(true).unwrap()[0].dismissed_at,
            Some(at(4))
        );
    }

    #[test]
    fn half_done_work_leaves_nothing_behind() {
        let db = Database::open_in_memory().unwrap();
        let failed: Result<(), Error> = db.atomically(|db| {
            db.jake_insert_event(&event("lin-1", 1))?;
            db.jake_save_task(&task("t1", "lin-1"))?;
            db.jake_save_task(&task("t2", "lin-1"))
        });
        assert!(failed.is_err());
        assert!(db.jake_task("t1").unwrap().is_none());
        assert!(db.jake_insert_event(&event("lin-1", 1)).unwrap().is_some());
    }

    #[test]
    fn a_ticket_has_one_task_that_can_be_changed() {
        let db = Database::open_in_memory().unwrap();
        db.jake_save_task(&task("t1", "lin-1")).unwrap();
        assert!(db.jake_save_task(&task("t2", "lin-1")).is_err());
        let waiting = JakeTask {
            status: TaskStatus::Waiting,
            wait: Some(WaitReason::Quota {
                resumes_at: Some(at(30)),
            }),
            updated_at: at(9),
            ..task("t1", "lin-1")
        };
        db.jake_save_task(&waiting).unwrap();
        let found = db
            .jake_task_for_source(EventSource::Linear, "lin-1")
            .unwrap();
        assert_eq!(found, Some(waiting));
        assert_eq!(
            db.jake_task_for_source(EventSource::Jira, "lin-1").unwrap(),
            None
        );

        db.jake_save_task(&JakeTask {
            status: TaskStatus::Published,
            ..task("t3", "lin-3")
        })
        .unwrap();
        let ids = |active| -> Vec<String> {
            db.jake_tasks(active)
                .unwrap()
                .into_iter()
                .map(|it| it.id)
                .collect()
        };
        assert_eq!(ids(true), ["t1"]);
        assert_eq!(ids(false).len(), 2);
    }

    #[test]
    fn steps_come_back_in_order() {
        let db = Database::open_in_memory().unwrap();
        let step = |id: &str, seq, kind| JakeStepRow {
            id: id.into(),
            task_id: "t1".into(),
            kind,
            seq,
            agent: Some("codex".into()),
            model: None,
            run_id: Some(format!("run-{id}")),
            machine_id: None,
            started_at: at(seq),
            ..JakeStepRow::default()
        };
        db.jake_save_step(&step("b", 2, StepKind::Verify)).unwrap();
        db.jake_save_step(&step("a", 1, StepKind::Implement))
            .unwrap();
        let done = JakeStepRow {
            finished_at: Some(at(8)),
            verdict: Some("done".into()),
            ..step("a", 1, StepKind::Implement)
        };
        db.jake_save_step(&done).unwrap();
        assert_eq!(
            db.jake_steps("t1").unwrap(),
            [done, step("b", 2, StepKind::Verify)]
        );
        assert!(db.jake_steps("other").unwrap().is_empty());
    }

    #[test]
    fn only_one_of_two_approvals_goes_through() {
        let db = Database::open_in_memory().unwrap();
        db.jake_add_outbox(&draft("two", 2)).unwrap();
        db.jake_add_outbox(&draft("one", 1)).unwrap();
        assert!(db.jake_add_outbox(&draft("again", 1)).is_err(), "held once");
        let step = |from, to| db.jake_transition_outbox("one", from, to, at(7)).unwrap();
        assert!(step(OutboxState::Draft, OutboxState::Approved));
        assert!(!step(OutboxState::Draft, OutboxState::Approved));
        assert!(step(OutboxState::Approved, OutboxState::Publishing));
        assert!(step(OutboxState::Publishing, OutboxState::Published));
        let sent = OutboxRow {
            state: OutboxState::Published,
            approved_at: Some(at(7)),
            published_at: Some(at(7)),
            ..draft("one", 1)
        };
        assert_eq!(db.jake_outbox("t1").unwrap(), [sent, draft("two", 2)]);
    }

    #[test]
    fn the_rules_see_every_task_and_todays_own_starts() {
        let db = Database::open_in_memory().unwrap();
        let auto = |id: &str, day: i64| JakeTask {
            auto_started_at: Some(at(5) - chrono::Duration::days(day)),
            started_at: Some(at(6)),
            ..task(id, id)
        };
        for it in [
            task("asked", "asked"),
            auto("today", 0),
            auto("yesterday", 1),
        ] {
            db.jake_save_task(&it).unwrap();
        }
        let state = db.jake_state(at(0), 77).unwrap();
        assert_eq!(state.auto_starts_today, 1);
        assert_eq!(state.day_input_tokens, 77);
        let key = (EventSource::Linear, "yesterday".to_owned());
        assert_eq!(state.tasks_by_source.len(), 3);
        assert_eq!(state.tasks_by_source[&key].status, TaskStatus::Queued);
    }

    #[test]
    fn his_usage_counts_subagents_and_nobody_elses() {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES('p','p','/p','p');
                 INSERT INTO session(id,agent,surface,project_id,parent_session_id,state,started_at,last_event_at) VALUES
                    ('codex:a','codex','cli','p',NULL,'idle','2026-12-22T03:00:00Z','2026-12-22T03:00:00Z'),
                    ('codex:sub','codex','cli','p','codex:a','idle','2026-12-22T03:00:00Z','2026-12-22T03:00:00Z'),
                    ('claude-code:b','claude-code','cli','p',NULL,'idle','2026-12-22T03:00:00Z','2026-12-22T03:00:00Z'),
                    ('codex:mine','codex','cli','p',NULL,'idle','2026-12-22T03:00:00Z','2026-12-22T03:00:00Z');
                 INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES
                    ('resume-1','run-1','codex:a',0),('run-2','run-2','claude-code:b',0),('run-9','run-9','codex:mine',0);",
            )
            .unwrap();
        let used = |key: &str, session: &str, minute: u32, basis: &str| {
            db.conn
                .execute(
                    "INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
                     VALUES(?1,?2,?3,'m',10,5,0,80,7,3,0,0.5,0,?4,'1')",
                    params![key, session, at(minute).to_rfc3339(), basis],
                )
                .unwrap();
        };
        used("1", "codex:a", 1, "estimated");
        used("2", "codex:sub", 2, "estimated");
        used("3", "claude-code:b", 3, "estimated");
        used("4", "codex:mine", 3, "estimated");
        db.jake_add_session("run-1", Some("t1"), "step", "codex")
            .unwrap();
        db.jake_add_session("run-2", Some("t2"), "step", "claude-code")
            .unwrap();
        let task = db.jake_usage(Some("t1"), at(0)).unwrap();
        assert_eq!(
            (task.input_tokens, task.output_tokens),
            (200, 10),
            "cached input counts"
        );
        assert_eq!(task.cost_usd, Some(1.0));
        let all = db.jake_usage(None, at(0)).unwrap();
        assert_eq!(all.input_tokens, 300);
        assert_eq!(all.by_agent["codex"], (200, 10));
        assert_eq!(db.jake_usage(None, at(3)).unwrap().input_tokens, 100);
        used("5", "claude-code:b", 4, "unknown");
        let all = db.jake_usage(None, at(0)).unwrap();
        assert_eq!(
            (all.input_tokens, all.cost_usd),
            (400, None),
            "no price is not zero"
        );
        assert_eq!(
            db.jake_usage(Some("t9"), at(0)).unwrap(),
            JakeUsage::default()
        );
    }

    #[test]
    fn cursors_and_settings_are_kept() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.jake_cursor(EventSource::Github).unwrap(), None);
        let mut cursor = JakeCursor {
            source: EventSource::Github,
            cursor: Some("2026-12-22T03:00:00Z".into()),
            last_change_at: Some(at(1)),
            backoff_until: None,
        };
        db.jake_save_cursor(&cursor).unwrap();
        cursor.backoff_until = Some(at(9));
        db.jake_save_cursor(&cursor).unwrap();
        assert_eq!(db.jake_cursor(EventSource::Github).unwrap(), Some(cursor));

        assert_eq!(db.jake_settings().unwrap(), JakeSettings::default());
        let on = JakeSettings {
            enabled: true,
            concurrency: 9,
            ..JakeSettings::default()
        };
        db.jake_set_settings(&on).unwrap();
        assert_eq!(db.jake_settings().unwrap(), on.clamped());
        db.conn_execute_pref(SETTINGS_KEY, "not json").unwrap();
        assert_eq!(
            db.jake_settings().unwrap(),
            JakeSettings::default(),
            "unreadable means off"
        );
    }

    #[test]
    fn old_events_leave_with_their_brief_items_and_tasks_stay() {
        let db = Database::open_in_memory().unwrap();
        db.jake_save_task(&task("t1", "lin-1")).unwrap();
        for (ticket, days) in [("old", 31), ("new", 29)] {
            let seen_at = Utc::now() - chrono::Duration::days(days);
            let event = JakeEvent {
                seen_at,
                ..event(ticket, 1)
            };
            let id = db.jake_insert_event(&event).unwrap().unwrap();
            db.jake_add_brief_item(id, BriefKind::TaskProposed, None, seen_at)
                .unwrap();
        }
        db.expire_automation_records().unwrap();
        let left: Vec<String> = db
            .jake_brief_items(true)
            .unwrap()
            .into_iter()
            .map(|item| item.event.external_id)
            .collect();
        assert_eq!(left, ["new"]);
        let count = |table: &str| -> i64 {
            db.conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((count("jake_event"), count("jake_brief_item")), (1, 1));
        assert!(db.jake_task("t1").unwrap().is_some());
    }
}
