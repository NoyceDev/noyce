//! Git branches seen per session, for cost per branch and pull request (SPEC 3.8).

use super::*;

/// Migration marker set once existing logs have been re-read for branches only.
const BRANCH_BACKFILL_VERSION: i64 = 17;

impl Database {
    /// Records the moments a session's branch changed; repeats are ignored. Events without a
    /// time are dropped because a turn could not be placed against them.
    ///
    /// # Errors
    /// Returns an error if the insert fails.
    pub fn record_session_branches(
        &self,
        events: &[(String, String, Option<chrono::DateTime<chrono::Utc>>)],
    ) -> Result<(), Error> {
        if events.is_empty() {
            return Ok(());
        }
        let tx = self.conn.unchecked_transaction()?;
        {
            let mut insert = tx.prepare_cached(
                "INSERT OR REPLACE INTO session_branch_event(session_id, at, git_branch) VALUES (?1, ?2, ?3)",
            )?;
            for (session, branch, at) in events {
                if let Some(at) = at
                    && branch.len() <= 255
                {
                    insert.execute(params![session, at.to_rfc3339(), branch])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Whether existing logs still need the one-time branches-only re-read.
    ///
    /// # Errors
    /// Returns an error if the check fails.
    pub fn session_branches_need_backfill(&self) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM schema_migrations WHERE version = ?1) AND EXISTS(SELECT 1 FROM session)",
            [BRANCH_BACKFILL_VERSION],
            |row| row.get(0),
        )?)
    }

    /// Marks the branches-only re-read complete.
    ///
    /// # Errors
    /// Returns an error if the marker cannot be written.
    pub fn finish_session_branch_backfill(&self) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (?1, datetime('now'))",
            [BRANCH_BACKFILL_VERSION],
        )?;
        Ok(())
    }

    /// Usage of one project since `from` (RFC 3339), one entry per session and branch. Each turn
    /// takes the branch of the session's latest branch change at or before it; turns before any
    /// recorded change have no branch (unassigned).
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn project_session_usage(
        &self,
        project_id: &str,
        from: &str,
    ) -> Result<Vec<gnomcode_core::branch_cost::SessionUsage>, Error> {
        let mut statement = self.conn.prepare(
            r#"
            WITH turns AS (
                SELECT s.id AS sid, s.agent, u.timestamp, u.cost_usd, u.cost_basis,
                    u.input_tokens + u.output_tokens + CASE WHEN s.agent IN ('codex', 'gemini-cli') THEN 0
                        ELSE u.cache_read_tokens + u.cache_write_5m_tokens + u.cache_write_1h_tokens END AS tokens,
                    (SELECT e.git_branch FROM session_branch_event e
                        WHERE e.session_id = s.id AND julianday(e.at) <= julianday(u.timestamp)
                        ORDER BY julianday(e.at) DESC LIMIT 1) AS branch
                FROM usage_record u JOIN session s ON s.id = u.session_id
                WHERE s.project_id = ?1 AND s.surface <> 'cloud' AND julianday(u.timestamp) >= julianday(?2)
            )
            SELECT sid, agent, COUNT(*), SUM(tokens),
                SUM(CASE WHEN cost_basis = 'unknown' THEN 0 ELSE cost_usd END),
                SUM(CASE WHEN cost_basis = 'unknown' THEN 1 ELSE 0 END),
                MAX(timestamp), branch
            FROM turns GROUP BY sid, branch
            LIMIT 20000
        "#,
        )?;
        let rows = statement.query_map(params![project_id, from], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, f64>(4)?,
                row.get::<_, i64>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (agent, turns, tokens, cost_usd, unpriced, last, branches) = row?;
            // A session with an unparseable time is skipped rather than failing the list.
            let Ok(last_at) = chrono::DateTime::parse_from_rfc3339(&last) else {
                continue;
            };
            let branches: Vec<String> = branches.into_iter().filter(|b| !b.is_empty()).collect();
            out.push(gnomcode_core::branch_cost::SessionUsage {
                agent,
                branches,
                turns: turns.max(0) as u64,
                tokens: tokens.max(0) as u64,
                cost_usd,
                unpriced: unpriced > 0,
                last_at: last_at.with_timezone(&chrono::Utc),
            });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_usage_carries_recorded_branches_and_backfill_runs_once() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/r','r');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES ('claude-code:s','claude-code','cli','p','idle','2026-11-28T09:00:00Z','2026-11-28T10:00:00Z');
                 INSERT INTO usage_record VALUES ('d1','claude-code:s','2026-11-28T10:00:00Z','m',10,5,0,0,0,0,10,NULL,1.5,0.0,'estimated','v');",
            )
            .expect("seed");
        assert!(db.session_branches_need_backfill().expect("check"));
        let t = |s: &str| {
            chrono::DateTime::parse_from_rfc3339(s)
                .ok()
                .map(|t| t.with_timezone(&chrono::Utc))
        };
        let seen = |branch: &str, at: &str| ("claude-code:s".to_owned(), branch.to_owned(), t(at));
        db.record_session_branches(&[seen("feat/x", "2026-11-28T09:00:00Z")])
            .expect("record");
        let usage = db
            .project_session_usage("p", "2026-11-01T00:00:00Z")
            .expect("usage");
        assert_eq!(
            usage[0].branches,
            ["feat/x"],
            "a session's only branch takes all turns"
        );
        // Back to main, then feat/y just before the 10:00 turn: the latest change wins.
        db.record_session_branches(&[
            seen("main", "2026-11-28T09:30:00Z"),
            seen("feat/y", "2026-11-28T09:59:00Z"),
        ])
        .expect("record");
        let usage = db
            .project_session_usage("p", "2026-11-01T00:00:00Z")
            .expect("usage");
        assert_eq!(usage.len(), 1);
        assert_eq!(usage[0].branches, ["feat/y"]);
        assert_eq!(usage[0].tokens, 15);
        db.finish_session_branch_backfill().expect("finish");
        assert!(!db.session_branches_need_backfill().expect("check"));
    }
}
