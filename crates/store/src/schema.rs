//! Schema migrations.

use super::*;

/// The number of the newest migration below. Every change of tables, columns or stored rows that
/// is not repeated at each start takes the next number, and this constant moves with it: it is
/// how Noyce knows to keep a copy of the database first (see `copies`).
pub const SCHEMA_VERSION: i64 = 36;

impl Database {
    pub(crate) fn migrate(&mut self) -> Result<(), Error> {
        self.migrate_after(|| Ok(()))?;
        self.load_price_list()
    }

    /// Runs all migrations as one transaction, so that a stop at any point leaves the database as
    /// it was. `keep` runs before they count, if they changed the layout of an existing database.
    ///
    /// A step below must not begin a transaction of its own; it can use a savepoint.
    pub(crate) fn migrate_after(
        &mut self,
        keep: impl FnOnce() -> Result<(), Error>,
    ) -> Result<(), Error> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        let done = self.migrate_and_keep(keep).and_then(|first_antigravity| {
            self.conn.execute_batch("COMMIT")?;
            Ok(first_antigravity)
        });
        if done.is_err() {
            // SQLite may have rolled back already, such as on a full drive.
            let _ = self.conn.execute_batch("ROLLBACK");
        }
        let first_antigravity = done?;
        if first_antigravity {
            let _ = self.reconcile_antigravity_projects();
        }
        Ok(())
    }

    fn migrate_and_keep(
        &mut self,
        keep: impl FnOnce() -> Result<(), Error>,
    ) -> Result<bool, Error> {
        let new = crate::copies::is_empty(&self.conn)?;
        let layout = |conn: &Connection| -> Result<i64, Error> {
            Ok(conn.query_row("PRAGMA schema_version", [], |row| row.get(0))?)
        };
        let before = layout(&self.conn)?;
        let first_antigravity = self.run_migrations()?;
        self.forget_logins()?;
        if !new && layout(&self.conn)? != before {
            keep()?;
        }
        Ok(first_antigravity)
    }

    /// Returns whether v6 ran, after which Antigravity's projects are read again.
    fn run_migrations(&mut self) -> Result<bool, Error> {
        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS project (
                id TEXT PRIMARY KEY,
                canonical_key TEXT NOT NULL UNIQUE,
                repo_root TEXT NOT NULL,
                name TEXT NOT NULL,
                git_branch TEXT
            );

            CREATE TABLE IF NOT EXISTS session (
                id TEXT PRIMARY KEY,
                agent TEXT NOT NULL,
                surface TEXT NOT NULL,
                project_id TEXT NOT NULL REFERENCES project(id),
                parent_session_id TEXT,
                model TEXT,
                title TEXT,
                state TEXT NOT NULL,
                pid INTEGER,
                started_at TEXT NOT NULL,
                last_event_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_session_project ON session(project_id);
            CREATE INDEX IF NOT EXISTS idx_session_last_event ON session(last_event_at);

            CREATE TABLE IF NOT EXISTS usage_record (
                dedup_key TEXT PRIMARY KEY,
                session_id TEXT NOT NULL REFERENCES session(id),
                timestamp TEXT NOT NULL,
                model TEXT NOT NULL,
                input_tokens INTEGER NOT NULL,
                output_tokens INTEGER NOT NULL,
                reasoning_tokens INTEGER NOT NULL,
                cache_read_tokens INTEGER NOT NULL,
                cache_write_5m_tokens INTEGER NOT NULL,
                cache_write_1h_tokens INTEGER NOT NULL,
                context_tokens INTEGER NOT NULL,
                context_window INTEGER,
                cost_usd REAL NOT NULL,
                cache_savings_usd REAL NOT NULL,
                cost_basis TEXT NOT NULL,
                pricing_version TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_usage_session ON usage_record(session_id);
            CREATE INDEX IF NOT EXISTS idx_usage_timestamp ON usage_record(timestamp);

            CREATE TABLE IF NOT EXISTS activity_event (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                session_id TEXT NOT NULL REFERENCES session(id),
                timestamp TEXT NOT NULL,
                kind TEXT NOT NULL,
                tool_name TEXT,
                summary_redacted TEXT,
                duration_ms INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_activity_session ON activity_event(session_id);
            CREATE INDEX IF NOT EXISTS idx_activity_timestamp ON activity_event(timestamp);

            CREATE TABLE IF NOT EXISTS quota_snapshot (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                provider TEXT NOT NULL,
                limit_id TEXT NOT NULL,
                window TEXT NOT NULL,
                used_pct REAL NOT NULL,
                resets_at TEXT,
                plan TEXT,
                basis TEXT NOT NULL,
                observed_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_quota_lookup ON quota_snapshot(provider, limit_id, window, observed_at);

            CREATE TABLE IF NOT EXISTS quota_pool_member (
                provider TEXT NOT NULL,
                limit_id TEXT NOT NULL,
                member TEXT NOT NULL,
                PRIMARY KEY (provider, limit_id, member)
            );

            CREATE TABLE IF NOT EXISTS source_file (
                file_path TEXT PRIMARY KEY,
                last_read_offset INTEGER NOT NULL,
                file_size INTEGER NOT NULL,
                fingerprint TEXT NOT NULL,
                last_ingested_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS user_profile (
                id TEXT PRIMARY KEY,
                username TEXT NOT NULL,
                display_name TEXT NOT NULL,
                openai_plan_usd REAL NOT NULL DEFAULT 20.0,
                claude_plan_usd REAL NOT NULL DEFAULT 20.0,
                google_plan_usd REAL NOT NULL DEFAULT 0.0,
                other_plan_usd REAL NOT NULL DEFAULT 0.0,
                updated_at TEXT NOT NULL
            );

            INSERT OR IGNORE INTO user_profile (id, username, display_name, openai_plan_usd, claude_plan_usd, google_plan_usd, other_plan_usd, updated_at)
            VALUES ('local_user', 'developer', 'Local Developer', 20.0, 20.0, 0.0, 0.0, datetime('now'));

            CREATE TABLE IF NOT EXISTS price_list (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                json TEXT NOT NULL,
                checked_at TEXT
            );
            CREATE TABLE IF NOT EXISTS custom_model_pricing (
                model_pattern TEXT PRIMARY KEY,
                input_per_mtok_usd REAL NOT NULL,
                output_per_mtok_usd REAL NOT NULL,
                cache_read_per_mtok_usd REAL NOT NULL,
                updated_at TEXT NOT NULL
            );
            "#,
        )?;

        // The folder a session itself ran in; projects can merge folders, so it is stored per session.
        if !self
            .conn
            .prepare("SELECT 1 FROM pragma_table_info('session') WHERE name = 'cwd'")?
            .exists([])?
        {
            self.conn
                .execute("ALTER TABLE session ADD COLUMN cwd TEXT", [])?;
        }

        let has_v5: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM schema_migrations WHERE version = 5",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);

        if !has_v5 {
            self.conn.execute_batch(
                r#"
                DELETE FROM source_file;
                DELETE FROM activity_event;
                INSERT INTO schema_migrations (version, applied_at) VALUES (5, datetime('now'));
                "#,
            )?;
        }

        let has_v6: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM schema_migrations WHERE version = 6",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);

        if !has_v6 {
            self.conn.execute_batch(
                r#"
                UPDATE usage_record SET model = 'unknown' WHERE model LIKE '%PLACEHOLDER%';
                UPDATE session SET model = NULL WHERE model LIKE '%PLACEHOLDER%';
                DELETE FROM quota_snapshot WHERE limit_id LIKE '%placeholder%';
                INSERT INTO schema_migrations (version, applied_at) VALUES (6, datetime('now'));
                "#,
            )?;
        }

        self.conn.execute_batch(
            r#"
            CREATE TABLE IF NOT EXISTS rule (
                id TEXT PRIMARY KEY,
                payload TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS alert (
                session_id TEXT NOT NULL,
                rule_id TEXT NOT NULL,
                action TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (session_id, rule_id)
            );
            CREATE TABLE IF NOT EXISTS resume_queue (
                session_id TEXT PRIMARY KEY,
                agent TEXT NOT NULL,
                cwd TEXT NOT NULL,
                resume_prompt TEXT NOT NULL,
                max_runs INTEGER NOT NULL,
                runs_completed INTEGER NOT NULL,
                eligible_after TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS context_relay (
                id TEXT PRIMARY KEY,
                session_id TEXT NOT NULL,
                source_agent TEXT NOT NULL,
                target_agent TEXT NOT NULL,
                project_name TEXT NOT NULL,
                cwd TEXT NOT NULL,
                fill_pct INTEGER NOT NULL,
                status TEXT NOT NULL,
                created_at TEXT NOT NULL,
                executed_at TEXT
            );
            CREATE TABLE IF NOT EXISTS context_relay_config (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                policy TEXT NOT NULL DEFAULT 'ask_first',
                strategy TEXT NOT NULL DEFAULT 'same_agent',
                threshold_pct INTEGER NOT NULL DEFAULT 90,
                updated_at TEXT NOT NULL
            );
            "#,
        )?;

        let has_v7: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM schema_migrations WHERE version = 7",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);

        if !has_v7 {
            self.conn.execute_batch(
                r#"
                UPDATE usage_record
                SET context_tokens = input_tokens + cache_read_tokens
                WHERE cache_read_tokens > 0 AND context_tokens < (input_tokens + cache_read_tokens);
                INSERT INTO schema_migrations (version, applied_at) VALUES (7, datetime('now'));
                "#,
            )?;
        }

        let has_v8: bool = self
            .conn
            .query_row(
                "SELECT 1 FROM schema_migrations WHERE version = 8",
                [],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);

        if !has_v8 {
            self.conn.execute_batch(
                r#"
                CREATE TABLE IF NOT EXISTS chat_event (
                    event_id TEXT PRIMARY KEY,
                    session_id TEXT NOT NULL REFERENCES session(id) ON DELETE CASCADE,
                    turn_index INTEGER NOT NULL,
                    role TEXT NOT NULL,
                    content TEXT NOT NULL,
                    tool_name TEXT,
                    status TEXT,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_chat_event_session ON chat_event(session_id, turn_index);
                INSERT INTO schema_migrations (version, applied_at) VALUES (8, datetime('now'));
                "#,
            )?;
        }

        self.conn.execute_batch(r#"
            CREATE TABLE IF NOT EXISTS conversation_member (
                host_id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                native_id TEXT UNIQUE,
                position INTEGER NOT NULL,
                needs_context INTEGER NOT NULL DEFAULT 0,
                agent TEXT, repo TEXT, requested_model TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_conversation_member ON conversation_member(conversation_id, position);
            INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (9, datetime('now'));
        "#)?;
        self.conn.execute_batch(r#"
            CREATE TABLE IF NOT EXISTS deleted_chat_event (event_id BLOB PRIMARY KEY);
            INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (10, datetime('now'));
        "#)?;
        self.conn.execute_batch(r#"
            CREATE TABLE IF NOT EXISTS scheduled_message (
                id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, text TEXT NOT NULL,
                due_at INTEGER NOT NULL, status TEXT NOT NULL, created_at INTEGER NOT NULL, attempted_at INTEGER, finished_at INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_scheduled_due ON scheduled_message(status,due_at);
            CREATE TABLE IF NOT EXISTS automation_notice (
                id TEXT PRIMARY KEY, conversation_id TEXT NOT NULL, message TEXT NOT NULL,
                created_at INTEGER NOT NULL, notified INTEGER NOT NULL DEFAULT 0
            );
            INSERT OR IGNORE INTO schema_migrations(version,applied_at) VALUES (12,datetime('now'));
        "#)?;
        let push_column_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=14)",
            [],
            |row| row.get(0),
        )?;
        if !push_column_exists {
            self.conn.execute_batch("ALTER TABLE automation_notice ADD COLUMN pushed INTEGER NOT NULL DEFAULT 0; INSERT INTO schema_migrations(version,applied_at) VALUES (14,datetime('now'));")?;
        }
        let v15_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=15)",
            [],
            |row| row.get(0),
        )?;
        if !v15_exists {
            self.conn.execute_batch(
                r#"CREATE TABLE IF NOT EXISTS notification_settings (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    approval_waiting INTEGER NOT NULL DEFAULT 1,
                    turn_finished INTEGER NOT NULL DEFAULT 1,
                    turn_finished_min_minutes INTEGER NOT NULL DEFAULT 2,
                    limit_low INTEGER NOT NULL DEFAULT 1,
                    limit_reset INTEGER NOT NULL DEFAULT 1,
                    updated_at TEXT NOT NULL
                );
                ALTER TABLE automation_notice ADD COLUMN push_payload TEXT;
                INSERT INTO schema_migrations(version,applied_at) VALUES (15,datetime('now'));"#,
            )?;
        }
        let v16_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=16)",
            [],
            |row| row.get(0),
        )?;
        if !v16_exists {
            // Antigravity titles drifted to the latest prompt; restore the first user prompt.
            self.conn.execute_batch(
                r#"UPDATE session SET title = (
                    SELECT substr(trim(CASE WHEN instr(t.c, char(10)) > 0
                        THEN substr(t.c, 1, instr(t.c, char(10)) - 1) ELSE t.c END), 1, 80)
                    FROM (SELECT ltrim(content, char(9,10,13,32)) AS c FROM chat_event
                        WHERE session_id = session.id AND role = 'user'
                          AND trim(content) <> '' AND content NOT LIKE '<%'
                        ORDER BY turn_index LIMIT 1) t)
                WHERE agent = 'antigravity' AND parent_session_id IS NULL
                  AND EXISTS (SELECT 1 FROM chat_event e WHERE e.session_id = session.id
                      AND e.role = 'user' AND trim(e.content) <> '' AND e.content NOT LIKE '<%');
                INSERT INTO schema_migrations(version,applied_at) VALUES (16,datetime('now'));"#,
            )?;
        }
        let v17_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=17)",
            [],
            |row| row.get(0),
        )?;
        if !v17_exists {
            // Quota readings are per signed-in account; `origin` separates host from WSL distros.
            let has_origin: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM pragma_table_info('quota_snapshot') WHERE name='origin')",
                [],
                |row| row.get(0),
            )?;
            let alter = if has_origin {
                ""
            } else {
                "ALTER TABLE quota_snapshot ADD COLUMN origin TEXT NOT NULL DEFAULT '';"
            };
            self.conn.execute_batch(&format!(
                "{alter} INSERT INTO schema_migrations(version,applied_at) VALUES (17,datetime('now'));"
            ))?;
        }
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS desktop_preferences (key TEXT PRIMARY KEY, value TEXT NOT NULL);")?;
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS browser_visit (
                id TEXT PRIMARY KEY, url TEXT NOT NULL, title TEXT NOT NULL,
                favicon TEXT NOT NULL, time INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS browser_visit_time ON browser_visit(time);
            CREATE TABLE IF NOT EXISTS browser_bookmark (
                url TEXT PRIMARY KEY, title TEXT NOT NULL, favicon TEXT NOT NULL, time INTEGER NOT NULL
            );",
        )?;
        // Projects the user archived (hidden from lists; their usage still counts).
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS archived_project (project_id TEXT PRIMARY KEY, archived_at TEXT NOT NULL);")?;
        // Older builds dated Antigravity turns with no recorded time at the Unix epoch, which
        // showed "All Time" as starting in 1970. Date them by their session instead. Safe to
        // repeat: it only touches rows still at the epoch.
        self.conn.execute_batch(
            "UPDATE usage_record SET timestamp = (SELECT COALESCE(s.last_event_at, s.started_at) FROM session s WHERE s.id = usage_record.session_id)
             WHERE timestamp < '1971-01-01' AND EXISTS (SELECT 1 FROM session s WHERE s.id = usage_record.session_id);",
        )?;
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_presentation (
                id TEXT PRIMARY KEY, title TEXT, archived INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS effort_history (
                seq INTEGER PRIMARY KEY AUTOINCREMENT, conversation TEXT NOT NULL, at TEXT NOT NULL, change TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS effort_history_chat ON effort_history(conversation,seq);
            CREATE TABLE IF NOT EXISTS conversation_effort (
                id TEXT PRIMARY KEY, agent TEXT NOT NULL, model TEXT NOT NULL, effort TEXT NOT NULL
            );",
        )?;
        // Conversations the person deleted from Noyce. The agent keeps its own history, so
        // this marker is what stops a re-read of that history from listing them again.
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS hidden_conversation (id TEXT PRIMARY KEY, hidden_at INTEGER NOT NULL);")?;
        // Activity feed items the person dismissed. Feed items are built from events, sessions
        // and live approvals, so they are keyed by feed item id plus the item time they had.
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS activity_dismissal (
                item_id TEXT PRIMARY KEY, item_timestamp TEXT NOT NULL,
                batch TEXT NOT NULL, dismissed_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_activity_dismissal_batch ON activity_dismissal(batch);",
        )?;
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS queued_message (id TEXT PRIMARY KEY, session_id TEXT NOT NULL, text TEXT NOT NULL, created_at TEXT NOT NULL);")?;
        self.conn.execute_batch(r#"
            DELETE FROM usage_record
            WHERE session_id IN (
                SELECT id FROM session
                WHERE agent = 'codex'
                  AND (id LIKE 'codex:ctc_%' OR id LIKE 'codex:fc_%' OR id LIKE 'codex:ctco_%' OR id LIKE 'codex:call_%' OR id LIKE 'codex:rs_%' OR id LIKE 'codex:msg_%')
            );
            DELETE FROM activity_event
            WHERE session_id IN (
                SELECT id FROM session
                WHERE agent = 'codex'
                  AND (id LIKE 'codex:ctc_%' OR id LIKE 'codex:fc_%' OR id LIKE 'codex:ctco_%' OR id LIKE 'codex:call_%' OR id LIKE 'codex:rs_%' OR id LIKE 'codex:msg_%')
            );
            DELETE FROM chat_event
            WHERE session_id IN (
                SELECT id FROM session
                WHERE agent = 'codex'
                  AND (id LIKE 'codex:ctc_%' OR id LIKE 'codex:fc_%' OR id LIKE 'codex:ctco_%' OR id LIKE 'codex:call_%' OR id LIKE 'codex:rs_%' OR id LIKE 'codex:msg_%')
            );
            DELETE FROM session
            WHERE agent = 'codex'
              AND (id LIKE 'codex:ctc_%' OR id LIKE 'codex:fc_%' OR id LIKE 'codex:ctco_%' OR id LIKE 'codex:call_%' OR id LIKE 'codex:rs_%' OR id LIKE 'codex:msg_%');

            -- Clean up self-referencing subagents where background tasks set parent to self
            UPDATE session SET parent_session_id = NULL WHERE parent_session_id = id;
            UPDATE session SET title = NULL WHERE title = 'Subagent' AND parent_session_id IS NULL;
        "#)?;
        let v18_exists: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=18)",
            [],
            |row| row.get(0),
        )?;
        if !v18_exists {
            self.conn.execute_batch(
                r#"
                CREATE VIRTUAL TABLE IF NOT EXISTS chat_event_fts USING fts5(
                    content,
                    tokenize='unicode61'
                );
                CREATE TABLE IF NOT EXISTS chat_fts_backfill (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    cursor_rowid INTEGER NOT NULL DEFAULT 0,
                    target_rowid INTEGER NOT NULL DEFAULT 0,
                    done INTEGER NOT NULL DEFAULT 0
                );
                INSERT OR IGNORE INTO chat_fts_backfill(id, cursor_rowid, target_rowid, done)
                SELECT 1, 0, COALESCE(MAX(rowid), 0), CASE WHEN MAX(rowid) IS NULL THEN 1 ELSE 0 END
                FROM chat_event;
                CREATE TRIGGER IF NOT EXISTS chat_event_fts_ai AFTER INSERT ON chat_event BEGIN
                    DELETE FROM chat_event_fts WHERE rowid = new.rowid;
                    INSERT INTO chat_event_fts(rowid, content) VALUES (new.rowid, new.content);
                END;
                CREATE TRIGGER IF NOT EXISTS chat_event_fts_ad AFTER DELETE ON chat_event BEGIN
                    DELETE FROM chat_event_fts WHERE rowid = old.rowid;
                END;
                CREATE TRIGGER IF NOT EXISTS chat_event_fts_au AFTER UPDATE OF content ON chat_event BEGIN
                    DELETE FROM chat_event_fts WHERE rowid = old.rowid;
                    INSERT INTO chat_event_fts(rowid, content) VALUES (new.rowid, new.content);
                END;
                INSERT INTO schema_migrations(version, applied_at) VALUES (18, datetime('now'));
                "#,
            )?;
        }
        // Later native sessions of one conversation (an agent that starts a new session id on a
        // later turn): they resolve to the conversation, so it stays one chat with a stable id.
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversation_native_alias (
                native_id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_conversation_native_alias ON conversation_native_alias(conversation_id);",
        )?;
        // The latest reading per limit and account is read several times a second (the
        // automation loop, the limits cards). Without `origin` in an index every read grouped
        // the whole snapshot history in a temporary B-tree. Building it over 100k readings
        // takes well under a second, once.
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_quota_latest ON quota_snapshot(provider, limit_id, window, origin, observed_at);",
        )?;
        // Recent rate-limit, approval and error events are read every second (automation
        // routing, the Antigravity limit cross-check); without this each read walked every
        // activity row.
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_activity_kind ON activity_event(kind, timestamp);",
        )?;
        // The chat list, read about once a second while an agent writes, looks up each chat's
        // subagents, its last prompt and its latest activity. Without these each read sorted
        // every message and activity row of every listed chat.
        self.conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_session_parent ON session(parent_session_id);
             CREATE INDEX IF NOT EXISTS idx_chat_event_role ON chat_event(session_id, role, turn_index, created_at);
             CREATE INDEX IF NOT EXISTS idx_activity_latest ON activity_event(session_id, julianday(timestamp), id);
             -- Every number the chat list adds up for a chat, so it reads no usage row.
             CREATE INDEX IF NOT EXISTS idx_usage_session_totals ON usage_record(session_id, input_tokens, output_tokens, cost_usd, cost_basis, cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens, context_window);",
        )?;
        crate::profiles::migrate_v19(&mut self.conn)?;
        crate::profiles::migrate_v20(&mut self.conn)?;
        migrate_v21(&mut self.conn)?;
        migrate_v22(&mut self.conn)?;
        migrate_v23(&mut self.conn)?;
        crate::ledger::migrate_v24(&mut self.conn)?;
        crate::jake::migrate_v25(&mut self.conn)?;
        crate::jake_chat::migrate_v26(&mut self.conn)?;
        crate::jake_chat::migrate_v27(&mut self.conn)?;
        crate::jake::migrate_v28(&mut self.conn)?;
        crate::automation::migrate_v29(&mut self.conn)?;
        crate::jake::migrate_v30(&mut self.conn)?;
        crate::tidy::migrate_v31(&mut self.conn)?;
        crate::receipt::migrate_v32(&mut self.conn)?;
        crate::turn_files::migrate_v33(&mut self.conn)?;
        crate::jake_move::migrate_v34(&self.conn)?;
        crate::guest::migrate_v35(&self.conn)?;
        crate::jake::migrate_v36(&mut self.conn)?;
        // Chats Noyce hosted before their Codex threads were read as terminal sessions were
        // stored as IDE chats and asked to be resumed: put back every one Noyce owns.
        self.conn.execute_batch(
            "UPDATE session SET surface='cli' WHERE surface='ide' AND id IN (
                SELECT native_id FROM conversation_member WHERE native_id IS NOT NULL
                UNION SELECT native_id FROM conversation_native_alias
            );",
        )?;
        Ok(!has_v6)
    }
}

/// Applies schema v23: when a chat's model was last picked (`conversation_member.requested_at`)
/// and when its transcript's model last changed (`session.model_changed_at`), so a chat shows
/// whichever is newer.
pub(crate) fn migrate_v23(conn: &mut Connection) -> Result<(), Error> {
    let has = |table: &str, column: &str| -> Result<bool, Error> {
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info(?1) WHERE name=?2)",
            [table, column],
            |row| row.get(0),
        )?)
    };
    let picked = has("conversation_member", "requested_at")?;
    let changed = has("session", "model_changed_at")?;
    let tx = conn.savepoint()?;
    if !picked {
        tx.execute_batch("ALTER TABLE conversation_member ADD COLUMN requested_at TEXT;")?;
    }
    if !changed {
        tx.execute_batch("ALTER TABLE session ADD COLUMN model_changed_at TEXT;")?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (23, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v22: partitions `browser_visit` and `browser_bookmark` by `profile_id` and
/// creates `browser_tab_state` for durable per-profile open-tab persistence.
pub(crate) fn migrate_v22(conn: &mut Connection) -> Result<(), Error> {
    let v22_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=22)",
        [],
        |row| row.get(0),
    )?;
    if v22_exists {
        return Ok(());
    }
    let has_visit_profile: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('browser_visit') WHERE name='profile_id')",
        [],
        |row| row.get(0),
    )?;
    let has_bookmark_profile: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('browser_bookmark') WHERE name='profile_id')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has_visit_profile {
        tx.execute_batch(
            "ALTER TABLE browser_visit ADD COLUMN profile_id TEXT NOT NULL DEFAULT 'default';",
        )?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS browser_visit_profile_time ON browser_visit(profile_id, time DESC);",
    )?;
    if !has_bookmark_profile {
        tx.execute_batch(
            "CREATE TABLE browser_bookmark_v22 (
                profile_id TEXT NOT NULL DEFAULT 'default',
                url TEXT NOT NULL,
                title TEXT NOT NULL,
                favicon TEXT NOT NULL,
                time INTEGER NOT NULL,
                PRIMARY KEY (profile_id, url)
            );
            INSERT INTO browser_bookmark_v22(profile_id, url, title, favicon, time)
            SELECT 'default', url, title, favicon, time FROM browser_bookmark;
            DROP TABLE browser_bookmark;
            ALTER TABLE browser_bookmark_v22 RENAME TO browser_bookmark;",
        )?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS browser_tab_state (
            scope_key TEXT NOT NULL,
            profile_id TEXT NOT NULL DEFAULT 'default',
            tabs_json TEXT NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (profile_id, scope_key)
        );",
    )?;
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (22, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v21: adds `remote_exposed` (default 0) to `conversation_presentation` so
/// desktop chats default to local-only until explicitly marked Remote.
pub(crate) fn migrate_v21(conn: &mut Connection) -> Result<(), Error> {
    let v21_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM schema_migrations WHERE version=21)",
        [],
        |row| row.get(0),
    )?;
    if v21_exists {
        return Ok(());
    }
    let has_remote_exposed: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversation_presentation') WHERE name='remote_exposed')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has_remote_exposed {
        tx.execute_batch(
            "ALTER TABLE conversation_presentation ADD COLUMN remote_exposed INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    tx.execute(
        "INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (21, datetime('now'))",
        [],
    )?;
    tx.commit()?;
    Ok(())
}

#[cfg(test)]
mod epoch_repair_tests {
    use crate::Database;

    /// Usage once stored at the Unix epoch made "All Time" start in January 1970.
    #[test]
    fn usage_stored_at_the_epoch_is_redated_by_its_session() {
        let mut db = Database::open_in_memory().expect("database");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                   VALUES ('antigravity:a','antigravity','cli','p','idle','2026-11-10T09:00:00+00:00','2026-11-10T10:00:00+00:00');
                 INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
                   VALUES ('old','antigravity:a','1970-01-01T00:00:00+00:00','m',1,1,0,0,0,0,0,0,0,'estimated','t'),
                          ('new','antigravity:a','2026-11-10T09:30:00+00:00','m',1,1,0,0,0,0,0,0,0,'estimated','t');",
            )
            .expect("seed");
        db.migrate().expect("migrate again");
        let dated = |key: &str| -> String {
            db.conn
                .query_row(
                    "SELECT timestamp FROM usage_record WHERE dedup_key=?1",
                    [key],
                    |row| row.get(0),
                )
                .expect("row")
        };
        assert_eq!(dated("old"), "2026-11-10T10:00:00+00:00");
        assert_eq!(
            dated("new"),
            "2026-11-10T09:30:00+00:00",
            "real times are untouched"
        );
    }
}
