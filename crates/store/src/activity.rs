//! Cross-worktree activity feed queries (`SPEC` Plan item 9, ADR 0060).

use super::*;

/// Raw activity event row joined with its session and project metadata.
#[derive(Debug, Clone)]
pub struct ActivityFeedRow {
    /// Unique row id from `activity_event`.
    pub id: i64,
    /// Owning session id.
    pub session_id: String,
    /// Agent slug (e.g. `claude-code`, `codex`, `antigravity`).
    pub agent: String,
    /// Human-readable session title, if set.
    pub session_title: Option<String>,
    /// Project display name.
    pub project_name: String,
    /// Project repository root path, if known.
    pub repo_root: Option<String>,
    /// Session state string (`running`, `waiting`, `idle`, `error`, etc.).
    pub session_state: String,
    /// ISO-8601 UTC timestamp of the event.
    pub timestamp: String,
    /// Raw activity kind (`tool_start`, `tool_end`, `turn_complete`, `error`, etc.).
    pub kind: String,
    /// Optional tool name associated with the event.
    pub tool_name: Option<String>,
    /// Redacted summary text, if present.
    pub summary_redacted: Option<String>,
}

/// Summary row for a session so the feed can emit session lifecycle items
/// (`started`, `input_waiting`, `finished`, `failed`) even when no `activity_event` row exists.
#[derive(Debug, Clone)]
pub struct ActivitySessionRow {
    /// Owning session id.
    pub session_id: String,
    /// Agent slug.
    pub agent: String,
    /// Human-readable session title, if set.
    pub session_title: Option<String>,
    /// Project display name.
    pub project_name: String,
    /// Project repository root path, if known.
    pub repo_root: Option<String>,
    /// Session state string.
    pub state: String,
    /// ISO-8601 UTC timestamp when the session started.
    pub started_at: String,
    /// ISO-8601 UTC timestamp of the last observed event.
    pub last_event_at: String,
}

impl Database {
    /// Deletes `activity_event` rows older than `days` days. Rows whose timestamp cannot be
    /// read are kept. Returns the number of rows deleted.
    ///
    /// # Errors
    /// Returns an error if the SQLite delete fails.
    pub fn purge_activity_events_older_than(&self, days: u32) -> Result<usize, Error> {
        Ok(self.conn.execute(
            "DELETE FROM activity_event
             WHERE julianday(timestamp) < julianday('now', '-' || ?1 || ' days')",
            [days],
        )?)
    }

    /// Lists recent `activity_event` rows joined with session and project metadata, newest first.
    ///
    /// # Errors
    /// Returns an error if the SQLite query fails.
    pub fn list_activity_feed_rows(
        &self,
        limit: usize,
        agent: Option<&str>,
    ) -> Result<Vec<ActivityFeedRow>, Error> {
        let cap = i64::try_from(limit.clamp(1, 500)).unwrap_or(500);
        let mut stmt = self.conn.prepare(
            "SELECT ae.id, ae.session_id, s.agent, s.title, p.name, p.repo_root,
                    s.state, ae.timestamp, ae.kind, ae.tool_name, ae.summary_redacted
             FROM activity_event ae
             JOIN session s ON s.id = ae.session_id
             JOIN project p ON p.id = s.project_id
             WHERE (?2 IS NULL OR s.agent = ?2)
               AND NOT EXISTS (SELECT 1 FROM hidden_conversation hc WHERE hc.id = s.id)
             ORDER BY ae.timestamp DESC, ae.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![cap, agent], |row| {
            Ok(ActivityFeedRow {
                id: row.get(0)?,
                session_id: row.get(1)?,
                agent: row.get(2)?,
                session_title: row.get(3)?,
                project_name: row.get(4)?,
                repo_root: row.get(5)?,
                session_state: row.get(6)?,
                timestamp: row.get(7)?,
                kind: row.get(8)?,
                tool_name: row.get(9)?,
                summary_redacted: row.get(10)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Records feed items as dismissed under one `batch` id, so they can be restored together.
    /// Each entry is `(item_id, item_timestamp)`; dismissing an item again replaces its record.
    /// Returns the number of items recorded.
    ///
    /// # Errors
    /// Returns an error if the SQLite write fails.
    pub fn dismiss_activity_items(
        &self,
        items: &[(String, String)],
        batch: &str,
    ) -> Result<usize, Error> {
        let now = Utc::now().to_rfc3339();
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT OR REPLACE INTO activity_dismissal (item_id, item_timestamp, batch, dismissed_at)
                 VALUES (?1, ?2, ?3, ?4)",
            )?;
            for (id, timestamp) in items {
                stmt.execute(params![id, timestamp, batch, now])?;
            }
        }
        tx.commit()?;
        Ok(items.len())
    }

    /// Restores every feed item dismissed under `batch`. Returns the number restored.
    ///
    /// # Errors
    /// Returns an error if the SQLite delete fails.
    pub fn undo_activity_dismissal(&self, batch: &str) -> Result<usize, Error> {
        Ok(self
            .conn
            .execute("DELETE FROM activity_dismissal WHERE batch = ?1", [batch])?)
    }

    /// Lists dismissed feed items as `(item_id, item_timestamp)` pairs.
    ///
    /// # Errors
    /// Returns an error if the SQLite query fails.
    pub fn list_activity_dismissals(&self) -> Result<Vec<(String, String)>, Error> {
        let mut stmt = self
            .conn
            .prepare("SELECT item_id, item_timestamp FROM activity_dismissal")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lists recent sessions joined with project metadata for lifecycle feed items, newest first.
    ///
    /// # Errors
    /// Returns an error if the SQLite query fails.
    pub fn list_activity_sessions(
        &self,
        limit: usize,
        agent: Option<&str>,
    ) -> Result<Vec<ActivitySessionRow>, Error> {
        let cap = i64::try_from(limit.clamp(1, 200)).unwrap_or(200);
        let mut stmt = self.conn.prepare(
            "SELECT s.id, s.agent, s.title, p.name, p.repo_root,
                    s.state, s.started_at, s.last_event_at
             FROM session s
             JOIN project p ON p.id = s.project_id
             WHERE (?2 IS NULL OR s.agent = ?2)
               AND NOT EXISTS (SELECT 1 FROM hidden_conversation hc WHERE hc.id = s.id)
             ORDER BY s.last_event_at DESC, s.id DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![cap, agent], |row| {
            Ok(ActivitySessionRow {
                session_id: row.get(0)?,
                agent: row.get(1)?,
                session_title: row.get(2)?,
                project_name: row.get(3)?,
                repo_root: row.get(4)?,
                state: row.get(5)?,
                started_at: row.get(6)?,
                last_event_at: row.get(7)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn feed_and_session_queries_run_against_the_schema() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project (id, canonical_key, repo_root, name) VALUES ('p', 'p', '/p', 'shop');
                 INSERT INTO session (id, agent, surface, project_id, state, started_at, last_event_at)
                 VALUES ('s', 'codex', 'cli', 'p', 'idle', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
                 INSERT INTO activity_event (session_id, timestamp, kind) VALUES ('s', '2026-01-01T00:00:00Z', 'finished');",
            )
            .expect("rows");
        assert_eq!(db.list_activity_feed_rows(10, None).expect("feed").len(), 1);
        assert_eq!(
            db.list_activity_sessions(10, None).expect("sessions").len(),
            1
        );
    }

    #[test]
    fn dismissals_undo_by_batch_and_survive_reopening_the_database() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("noyce.db");
        {
            let db = Database::open(&path).expect("db");
            let pair = |id: &str| (id.to_owned(), "2026-01-01T00:00:00Z".to_owned());
            assert_eq!(
                db.dismiss_activity_items(&[pair("evt-1"), pair("done-s")], "b1")
                    .expect("dismiss"),
                2
            );
            db.dismiss_activity_items(&[pair("start-s")], "b2")
                .expect("dismiss");
            assert_eq!(db.undo_activity_dismissal("b2").expect("undo"), 1);
        }
        let db = Database::open(&path).expect("reopen");
        let mut ids: Vec<String> = db
            .list_activity_dismissals()
            .expect("list")
            .into_iter()
            .map(|(id, _)| id)
            .collect();
        ids.sort();
        assert_eq!(ids, ["done-s", "evt-1"]);
    }

    #[test]
    fn purge_removes_only_activity_older_than_the_window() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project (id, canonical_key, repo_root, name) VALUES ('p', 'p', '/p', 'p');
                 INSERT INTO session (id, agent, surface, project_id, state, started_at, last_event_at)
                 VALUES ('s', 'codex', 'cli', 'p', 'idle', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');",
            )
            .expect("session");
        let now = Utc::now();
        for (kind, at) in [
            ("old", (now - chrono::Duration::days(31)).to_rfc3339()),
            ("recent", (now - chrono::Duration::days(29)).to_rfc3339()),
            ("unreadable", "not a time".to_owned()),
        ] {
            db.conn
                .execute(
                    "INSERT INTO activity_event (session_id, timestamp, kind) VALUES ('s', ?1, ?2)",
                    [at, kind.to_owned()],
                )
                .expect("activity");
        }
        assert_eq!(db.purge_activity_events_older_than(30).expect("purge"), 1);
        let mut kinds: Vec<String> = db
            .conn
            .prepare("SELECT kind FROM activity_event")
            .expect("query")
            .query_map([], |row| row.get(0))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("kinds");
        kinds.sort();
        assert_eq!(kinds, ["recent", "unreadable"]);
    }
}
