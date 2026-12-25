//! Projects and project reports.

use super::*;

/// Local-only project usage rollup; repository identity is not published to cloud.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProjectUsage {
    /// Priced invocation count.
    #[serde(default)]
    pub priced_turns: u64,
    /// Unpriced invocation count; cost is partial when nonzero.
    #[serde(default)]
    pub unpriced_turns: u64,
    /// Stable canonical project ID.
    pub id: String,
    /// Local project display name.
    pub name: String,
    /// Measured tokens with cache counted once.
    pub total_tokens: u64,
    /// API-equivalent spend.
    pub cost_usd: f64,
    /// Pricing trust; unknown if any invocation is unpriced.
    pub cost_basis: TrustLevel,
    /// Number of sessions with recorded usage in the selected period.
    pub sessions: u64,
    /// Local folder of the project; empty for shared scratch buckets. Never synced to cloud.
    #[serde(default)]
    pub repo_root: String,
    /// Timestamp of the latest recorded usage in the selected period.
    #[serde(default)]
    pub last_active: Option<String>,
    /// Agent identifiers with recorded usage in the selected period.
    #[serde(default)]
    pub agents: Vec<String>,
    /// Hidden from project lists by the user; its usage still counts everywhere.
    #[serde(default)]
    pub archived: bool,
    /// Where the project's folder lives, so a new chat there runs in the same place. `None` for a
    /// row with no folder (shared scratch buckets).
    #[serde(default)]
    pub place: Option<noyce_core::place::Place>,
}

/// `(conversation id, name)` from one Antigravity summaries file. A WSL share cannot be locked
/// from Windows, so files there are opened as immutable.
fn antigravity_names(path: &std::path::Path) -> Result<Vec<(String, String)>, rusqlite::Error> {
    use rusqlite::OpenFlags;
    let text = path.to_string_lossy();
    let conn = if text.starts_with(r"\\") {
        let uri = text
            .replace('\\', "/")
            .replace('%', "%25")
            .replace('?', "%3f")
            .replace('#', "%23");
        rusqlite::Connection::open_with_flags(
            format!("file://{uri}?immutable=1"),
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
        )?
    } else {
        rusqlite::Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?
    };
    let mut statement = conn.prepare(
        "SELECT conversation_id, CASE WHEN trim(title)<>'' THEN title ELSE preview END
         FROM conversation_summaries
         WHERE trim(title)<>''
            OR (trim(preview)<>'' AND length(preview)<=80 AND parent_conversation_id='')",
    )?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

pub(crate) fn antigravity_workspace(root: &std::path::Path, conv_id: &str) -> Option<String> {
    ["antigravity-cli", "antigravity"]
        .iter()
        .find_map(|product| {
            let path = root.join(product).join("conversation_summaries.db");
            let conn = rusqlite::Connection::open_with_flags(
                path,
                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
            )
            .ok()?;
            let uris: String = conn
                .query_row(
                    "SELECT workspace_uris FROM conversation_summaries WHERE conversation_id = ?1",
                    params![conv_id],
                    |row| row.get(0),
                )
                .ok()?;
            let value: serde_json::Value = serde_json::from_str(&uris).ok()?;
            let uri = value
                .as_array()?
                .first()?
                .as_str()?
                .replace("%3A", ":")
                .replace("%3a", ":");
            let path = uri.strip_prefix("file://").unwrap_or(&uri);
            let path = if path.as_bytes().get(2) == Some(&b':') {
                path.strip_prefix('/').unwrap_or(path)
            } else {
                path
            };
            Some(path.to_owned())
        })
}

impl Database {
    /// Every folder a chat ran in or a project lives in, once each: project roots, the folder
    /// each session recorded, and folders chats were launched in. Empty values are skipped.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn known_workspace_folders(&self) -> Result<Vec<String>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT repo_root FROM project WHERE TRIM(repo_root) <> ''
             UNION SELECT cwd FROM session WHERE cwd IS NOT NULL AND TRIM(cwd) <> ''
             UNION SELECT repo FROM conversation_member WHERE repo IS NOT NULL AND TRIM(repo) <> ''
             ORDER BY 1",
        )?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Lists a project before a chat ran in it. One that is known already stays as it is.
    ///
    /// # Errors
    /// Returns [`Error`] if the write fails.
    pub fn remember_project(&self, project: &noyce_core::Project) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO project(id, canonical_key, repo_root, name, git_branch)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                project.id,
                project.canonical_key,
                project.repo_root,
                project.name,
                project.git_branch
            ],
        )?;
        Ok(())
    }

    /// Takes the user names, passwords and tokens out of the project keys that older versions
    /// stored. The ids stay. Runs whenever the database is opened, and mostly finds nothing.
    pub(crate) fn forget_logins(&self) -> Result<(), Error> {
        let mut statement = self.conn.prepare(
            "SELECT id, canonical_key, name FROM project
             WHERE instr(canonical_key, '@') > 0 AND id NOT LIKE 'cloud:%'",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut clean = Vec::new();
        for row in rows {
            let (id, old, name) = row?;
            if let Some(key) = noyce_core::origin::key_without_login(&id, &old) {
                clean.push((id, old, key, name));
            }
        }
        if clean.is_empty() {
            return Ok(());
        }
        // What is replaced is overwritten in the file, not only given free.
        self.conn.pragma_update(None, "secure_delete", "ON")?;
        for (id, old, key, name) in clean {
            // Without an owner and a repository the host was the name, with the login.
            let host = old.rsplit('/').next() == Some(&*name) && name.contains('@');
            let name = if host {
                name.rsplit('@').next().unwrap_or_default().to_owned()
            } else {
                name
            };
            self.conn.execute(
                "UPDATE project SET canonical_key = ?2, name = ?3 WHERE id = ?1",
                params![id, key, name],
            )?;
        }
        self.conn.pragma_update(None, "secure_delete", "OFF")?;
        Ok(())
    }

    /// Every stored project, so derived identity can be recomputed.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn list_projects(&self) -> Result<Vec<noyce_core::Project>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT id, canonical_key, repo_root, name, git_branch FROM project")?;
        let rows = statement.query_map([], |row| {
            Ok(noyce_core::Project {
                id: row.get(0)?,
                canonical_key: row.get(1)?,
                repo_root: row.get(2)?,
                name: row.get(3)?,
                git_branch: row.get(4)?,
            })
        })?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// The projects agents worked in last, newest first: the id of each and when that was.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn recent_projects(
        &self,
        most: usize,
    ) -> Result<Vec<(String, chrono::DateTime<chrono::Utc>)>, Error> {
        let mut statement = self.conn.prepare(
            "SELECT project_id, MAX(last_event_at) FROM session WHERE surface <> 'cloud'
             GROUP BY project_id ORDER BY 2 DESC LIMIT ?1",
        )?;
        let most = i64::try_from(most).unwrap_or(i64::MAX);
        let rows = statement.query_map([most], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Moves every session of project `old_id` to `project`, merging into an existing row with
    /// the same canonical key. Only derived project fields change; sessions, usage and chat are kept.
    ///
    /// # Errors
    /// Returns [`Error`] if the transaction fails.
    pub fn reassign_project(
        &mut self,
        old_id: &str,
        project: &noyce_core::Project,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        let target: Option<String> = tx
            .query_row(
                "SELECT id FROM project WHERE canonical_key = ?1",
                params![project.canonical_key],
                |row| row.get(0),
            )
            .optional()?;
        let new_id = target.as_deref().unwrap_or(&project.id);
        if new_id != old_id {
            // Jake's tasks, and what he was told about the project.
            tx.execute(
                "UPDATE jake_task SET project_id = ?1 WHERE project_id = ?2",
                params![new_id, old_id],
            )?;
            tx.execute(
                "UPDATE desktop_preferences SET value = replace(value, json_quote(?2), json_quote(?1)) WHERE key = ?3",
                params![new_id, old_id, crate::jake::SETTINGS_KEY],
            )?;
        }
        match target {
            Some(id) if id == old_id => {
                tx.execute(
                    "UPDATE project SET name = ?2, repo_root = ?3 WHERE id = ?1",
                    params![old_id, project.name, project.repo_root],
                )?;
            }
            Some(id) => {
                tx.execute(
                    "UPDATE session SET project_id = ?1 WHERE project_id = ?2",
                    params![id, old_id],
                )?;
                tx.execute("DELETE FROM project WHERE id = ?1", params![old_id])?;
            }
            None => {
                tx.execute(
                    "INSERT INTO project (id, canonical_key, repo_root, name, git_branch) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        project.id,
                        project.canonical_key,
                        project.repo_root,
                        project.name,
                        project.git_branch
                    ],
                )?;
                tx.execute(
                    "UPDATE session SET project_id = ?1 WHERE project_id = ?2",
                    params![project.id, old_id],
                )?;
                tx.execute("DELETE FROM project WHERE id = ?1", params![old_id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Names stored Antigravity sessions as Antigravity does, from the `conversation_summaries.db`
    /// of each of its apps under `gemini` (`~/.gemini`). It keeps the name in `title` or, mostly
    /// for the CLI, only in `preview`, where a long text is the prompt and not a name. A missing
    /// or unreadable file is skipped.
    ///
    /// # Errors
    /// Returns [`Error`] if the local SQLite store cannot be updated.
    pub fn import_antigravity_titles(&self, gemini: &std::path::Path) -> Result<(), Error> {
        let mut names = std::collections::BTreeMap::new();
        for product in ["antigravity", "antigravity-cli", "antigravity-ide"] {
            let path = gemini.join(product).join("conversation_summaries.db");
            if path.is_file() {
                for (id, name) in antigravity_names(&path).unwrap_or_default() {
                    names.entry(id).or_insert(name);
                }
            }
        }
        for (id, name) in names {
            self.update_native_session_title(&format!("antigravity:{id}"), &name)?;
        }
        Ok(())
    }

    /// Reconciles Antigravity session projects by querying the local Antigravity
    /// metadata SQLite database (`~/.gemini/antigravity/conversation_summaries.db`).
    ///
    /// # Errors
    /// Returns [`Error`] if querying or updating the local SQLite store fails.
    pub fn reconcile_antigravity_projects(&mut self) -> Result<usize, Error> {
        let gemini_base = noyce_core::env::user_dir("GEMINI_HOME")
            .unwrap_or_else(|| noyce_core::env::home_dir().join(".gemini"));

        let agy_db_path = gemini_base
            .join("antigravity")
            .join("conversation_summaries.db");

        if !agy_db_path.exists() {
            return Ok(0);
        }

        let agy_conn = match rusqlite::Connection::open_with_flags(
            &agy_db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_URI,
        ) {
            Ok(c) => c,
            Err(_) => return Ok(0),
        };

        // Antigravity's own summaries are authoritative for subagent links; repair any drift.
        if let Ok(mut links) = agy_conn
            .prepare("SELECT conversation_id, parent_conversation_id FROM conversation_summaries")
        {
            let rows: Vec<(String, String)> = links
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .filter_map(Result::ok)
                .collect();
            for (conversation, parent) in rows {
                let parent = (!parent.trim().is_empty()).then(|| format!("antigravity:{parent}"));
                self.conn.execute(
                    "UPDATE session SET parent_session_id = ?1 WHERE id = ?2 AND parent_session_id IS NOT ?1",
                    params![parent, format!("antigravity:{conversation}")],
                )?;
            }
        }

        let mut stmt = self.conn.prepare(
            r#"
            SELECT s.id, p.name
            FROM session s
            LEFT JOIN project p ON s.project_id = p.id
            WHERE s.agent = 'antigravity'
            "#,
        )?;

        let sessions: Vec<(String, Option<String>)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(Result::ok)
            .collect();

        let mut updated = 0;
        let mut agy_stmt = match agy_conn
            .prepare("SELECT workspace_uris FROM conversation_summaries WHERE conversation_id = ?1")
        {
            Ok(s) => s,
            Err(_) => return Ok(0),
        };

        for (sid, current_project) in sessions {
            let conv_id = sid.strip_prefix("antigravity:").unwrap_or(&sid);
            if let Ok(mut rows) = agy_stmt.query(params![conv_id])
                && let Ok(Some(row)) = rows.next()
            {
                let uris_json: Option<String> = row.get(0).ok();
                let mut detected_ws = None;
                if let Some(raw_uris) = uris_json
                    && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw_uris)
                    && let Some(arr) = val.as_array()
                    && let Some(first) = arr.first().and_then(|v| v.as_str())
                {
                    let unquoted = first.replace("%3A", ":").replace("%3a", ":");
                    let clean = unquoted
                        .strip_prefix("file:///")
                        .or_else(|| unquoted.strip_prefix("file://"))
                        .unwrap_or(&unquoted);
                    detected_ws = Some(clean.to_owned());
                }

                // A session that already has a project keeps it; ingest resolves it to the repo root.
                let unassigned = current_project
                    .as_deref()
                    .is_none_or(|name| name == "unknown");
                if let Some(ws) = detected_ws.filter(|_| unassigned) {
                    let project = noyce_core::Project::from_origin(None, &ws, None);
                    let _ = self.conn.execute(
                        r#"
                            INSERT INTO project (id, canonical_key, repo_root, name, git_branch)
                            VALUES (?1, ?2, ?3, ?4, ?5)
                            ON CONFLICT(canonical_key) DO UPDATE SET
                                name = excluded.name,
                                repo_root = excluded.repo_root,
                                git_branch = coalesce(excluded.git_branch, project.git_branch)
                            "#,
                        params![
                            project.id,
                            project.canonical_key,
                            project.repo_root,
                            project.name,
                            project.git_branch
                        ],
                    );

                    let proj_id: String = self
                        .conn
                        .query_row(
                            "SELECT id FROM project WHERE canonical_key = ?1",
                            params![project.canonical_key],
                            |r| r.get(0),
                        )
                        .unwrap_or(project.id);

                    let _ = self.conn.execute(
                        "UPDATE session SET project_id = ?1 WHERE id = ?2",
                        params![proj_id, sid],
                    );
                    updated += 1;
                }
            }
        }

        Ok(updated)
    }

    /// Queries the workspace path for a specific Antigravity conversation from
    /// the IDE and CLI summary databases under `GEMINI_HOME` (default `~/.gemini`).
    #[must_use]
    pub fn find_antigravity_workspace(&self, conv_id: &str) -> Option<String> {
        let root = noyce_core::env::user_dir("GEMINI_HOME")
            .unwrap_or_else(|| noyce_core::env::home_dir().join(".gemini"));
        antigravity_workspace(&root, conv_id)
    }

    /// When a chat last did something in each project, by project id.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn projects_last_used(&self) -> Result<std::collections::HashMap<String, String>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT project_id, MAX(last_event_at) FROM session GROUP BY project_id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Ids of projects the user archived.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn archived_projects(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut statement = self
            .conn
            .prepare("SELECT project_id FROM archived_project")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Archives or restores a project. Archiving only hides it from lists: sessions, chats
    /// and usage stay, so totals never change.
    ///
    /// # Errors
    /// Returns an error if the write fails.
    pub fn set_project_archived(&self, project_id: &str, archived: bool) -> Result<(), Error> {
        if archived {
            self.conn.execute(
                "INSERT OR IGNORE INTO archived_project(project_id, archived_at) VALUES (?1, datetime('now'))",
                [project_id],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM archived_project WHERE project_id = ?1",
                [project_id],
            )?;
        }
        Ok(())
    }

    /// Returns local project rollups using the same time bounds as the timeline report.
    ///
    /// # Errors
    /// Returns an error if timeline or project query execution fails.
    pub fn generate_project_report(
        &self,
        range: &str,
        from: Option<&str>,
        to: Option<&str>,
    ) -> Result<Vec<ProjectUsage>, Error> {
        // Only the first and last usage time of the range are needed here, not the whole
        // timeline report (its grouping and daily series cost two more scans of all usage).
        let Some((earliest_at, latest_at)) = self.usage_report_bounds(range, from, to)? else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare(r#"
            SELECT p.id, p.name,
                SUM(u.input_tokens + u.output_tokens + CASE WHEN s.agent IN ('codex', 'gemini-cli') THEN 0
                    ELSE u.cache_read_tokens + u.cache_write_5m_tokens + u.cache_write_1h_tokens END),
                SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0 ELSE u.cost_usd END), COUNT(DISTINCT s.id), SUM(CASE WHEN u.cost_basis = 'unknown' THEN 1 ELSE 0 END), COUNT(*),
                CASE WHEN p.canonical_key LIKE 'scratch/%' THEN '' ELSE p.repo_root END, MAX(u.timestamp), GROUP_CONCAT(DISTINCT s.agent)
            FROM usage_record u JOIN session s ON s.id = u.session_id JOIN project p ON p.id = s.project_id
            WHERE s.surface <> 'cloud' AND p.canonical_key <> '/unknown' AND julianday(u.timestamp) >= julianday(?1) AND julianday(u.timestamp) <= julianday(?2)
            GROUP BY p.id ORDER BY SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0 ELSE u.cost_usd END) DESC, p.id
        "#)?;
        let rows = statement.query_map(params![earliest_at, latest_at], |row| {
            let tokens: i64 = row.get(2)?;
            let sessions: i64 = row.get(4)?;
            let unpriced: i64 = row.get(5)?;
            let agents: Option<String> = row.get(9)?;
            Ok(ProjectUsage {
                repo_root: row.get(7)?,
                last_active: row.get(8)?,
                agents: agents
                    .iter()
                    .flat_map(|list| list.split(','))
                    .map(str::to_owned)
                    .collect(),
                priced_turns: (row.get::<_, i64>(6)? - unpriced).max(0) as u64,
                unpriced_turns: unpriced.max(0) as u64,
                id: row.get(0)?,
                name: row.get(1)?,
                total_tokens: tokens.max(0) as u64,
                cost_usd: row.get(3)?,
                sessions: sessions.max(0) as u64,
                cost_basis: if unpriced > 0 {
                    TrustLevel::Unknown
                } else {
                    TrustLevel::Estimated
                },
                archived: false,
                place: None,
            })
        })?;
        let mut rows = rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)?;
        // A custom price prices its models here too, as it does in the timeline's totals.
        let custom = self.get_custom_model_pricings().unwrap_or_default();
        if !custom.is_empty() {
            let mut by_model = self.conn.prepare(&format!(r#"
                SELECT p.id, u.model, SUM({}), SUM(u.output_tokens), SUM(u.cache_read_tokens),
                    SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0 ELSE u.cost_usd END), SUM(CASE WHEN u.cost_basis = 'unknown' THEN 1 ELSE 0 END)
                FROM usage_record u JOIN session s ON s.id = u.session_id JOIN project p ON p.id = s.project_id
                WHERE s.surface <> 'cloud' AND p.canonical_key <> '/unknown' AND julianday(u.timestamp) >= julianday(?1) AND julianday(u.timestamp) <= julianday(?2)
                GROUP BY p.id, u.model
            "#, crate::pricing::CUSTOM_INPUT))?;
            let models = by_model.query_map(params![earliest_at, latest_at], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    [row.get::<_, i64>(2)?, row.get(3)?, row.get(4)?].map(|n| n.max(0) as f64),
                    row.get::<_, f64>(5)?,
                    row.get::<_, i64>(6)?.max(0) as u64,
                ))
            })?;
            for model in models {
                let (project, model, [input, output, read], catalog, unpriced) = model?;
                let Some(price) = CustomModelPricing::find(&custom, &model) else {
                    continue;
                };
                let Some(row) = rows.iter_mut().find(|row| row.id == project) else {
                    continue;
                };
                row.cost_usd += price.cost(input, output, read).0 - catalog;
                row.priced_turns += unpriced;
                row.unpriced_turns = row.unpriced_turns.saturating_sub(unpriced);
                if row.unpriced_turns == 0 {
                    row.cost_basis = TrustLevel::Estimated;
                }
            }
            rows.sort_by(|a, b| {
                b.cost_usd
                    .total_cmp(&a.cost_usd)
                    .then_with(|| a.id.cmp(&b.id))
            });
        }
        let archived = self.archived_projects()?;
        for row in &mut rows {
            row.archived = archived.contains(&row.id);
            row.place = (!row.repo_root.trim().is_empty())
                .then(|| noyce_core::place::Place::of_folder(&row.repo_root));
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn archiving_a_project_keeps_its_usage_and_restores() {
        let db = crate::Database::open_in_memory().expect("db");
        db.set_project_archived("abc", true).expect("archive");
        db.set_project_archived("abc", true).expect("archive twice");
        assert!(db.archived_projects().expect("list").contains("abc"));
        db.set_project_archived("abc", false).expect("restore");
        assert!(db.archived_projects().expect("list").is_empty());
    }

    use super::*;
    use noyce_core::Project;

    #[test]
    fn antigravity_chats_take_the_name_antigravity_shows() {
        let dir = tempfile::tempdir().expect("dir");
        let summaries = |product: &str, rows: &str| {
            std::fs::create_dir_all(dir.path().join(product)).expect("product");
            rusqlite::Connection::open(dir.path().join(product).join("conversation_summaries.db"))
                .and_then(|conn| {
                    conn.execute_batch(&format!(
                        "CREATE TABLE conversation_summaries(conversation_id TEXT, title TEXT NOT NULL DEFAULT '', preview TEXT NOT NULL DEFAULT '', parent_conversation_id TEXT NOT NULL DEFAULT '');
                         INSERT INTO conversation_summaries VALUES {rows};"
                    ))
                })
                .expect("summaries");
        };
        let long = "do this ".repeat(20);
        summaries("antigravity", "('both','App name','x','')");
        summaries(
            "antigravity-cli",
            &format!(
                "('both','','CLI name',''),('cli','','Sync The Repository',''),('long','','{long}',''),('child','','Child preview','both')"
            ),
        );
        let db = crate::Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/w/a','a');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at,title)
                 SELECT 'antigravity:'||column1,'antigravity','cli','p','idle','2026-12-22T00:00:00Z','2026-12-22T00:00:00Z','the prompt'
                 FROM (VALUES ('both'),('cli'),('long'),('child'));",
            )
            .expect("sessions");
        db.import_antigravity_titles(dir.path()).expect("import");
        db.import_antigravity_titles(&dir.path().join("none"))
            .expect("nothing there");
        let title = |id: &str| {
            db.conversation_title(&format!("antigravity:{id}"))
                .expect("title")
                .expect("named")
        };
        assert_eq!(title("both"), "App name");
        assert_eq!(title("cli"), "Sync The Repository");
        assert_eq!(title("long"), "the prompt");
        assert_eq!(title("child"), "the prompt");
    }

    #[test]
    fn known_workspace_folders_cover_projects_sessions_and_launches_once() {
        let db = crate::Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/w/a','a');
                 INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('q','q','  ','q');",
            )
            .expect("projects");
        db.save_conversation_launch("host-1", "claude", "/w/b", None)
            .expect("launch");
        db.save_conversation_launch("host-2", "claude", "/w/a", None)
            .expect("launch");
        assert_eq!(
            db.known_workspace_folders().expect("folders"),
            ["/w/a", "/w/b"]
        );
    }

    #[test]
    fn recent_projects_are_by_their_last_chat_here() {
        let db = crate::Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES
                     ('a','a','/a','a'), ('b','b','/b','b'), ('c','c','/c','c'), ('d','d','/d','d');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES
                     ('1','codex','cli','a','idle','2026-12-01T00:00:00Z','2026-12-20T00:00:00Z'),
                     ('2','codex','cli','a','idle','2026-12-01T00:00:00Z','2026-12-02T00:00:00Z'),
                     ('3','codex','cli','b','idle','2026-12-01T00:00:00Z','2026-12-21T00:00:00Z'),
                     ('4','codex','cloud','c','idle','2026-12-01T00:00:00Z','2026-12-22T00:00:00Z');",
            )
            .expect("sessions");
        let ids = |most| {
            let recent = db.recent_projects(most).expect("recent");
            recent.into_iter().map(|it| it.0).collect::<Vec<_>>()
        };
        assert_eq!(
            ids(20),
            ["b", "a"],
            "not in the cloud, and not without a chat"
        );
        assert_eq!(ids(1), ["b"]);
    }

    #[test]
    fn antigravity_workspace_lookup_includes_cli_and_preserves_ide() {
        let root = tempfile::tempdir().expect("gemini home");
        for (product, id) in [("antigravity", "ide-test"), ("antigravity-cli", "cli-test")] {
            let directory = root.path().join(product);
            std::fs::create_dir_all(&directory).expect("directory");
            let db = rusqlite::Connection::open(directory.join("conversation_summaries.db"))
                .expect("summary db");
            db.execute_batch(
                "CREATE TABLE conversation_summaries(conversation_id TEXT, workspace_uris TEXT);",
            )
            .expect("schema");
            db.execute(
                "INSERT INTO conversation_summaries VALUES (?1, ?2)",
                rusqlite::params![id, r#"["file:///C:/test-workspace"]"#],
            )
            .expect("summary");
        }
        for id in ["ide-test", "cli-test"] {
            assert_eq!(
                super::antigravity_workspace(root.path(), id).as_deref(),
                Some("C:/test-workspace")
            );
        }
        assert_eq!(super::antigravity_workspace(root.path(), "missing"), None);
    }

    #[test]
    fn project_report_lists_folder_agents_and_last_activity_but_not_unassigned_sessions() {
        let mut db = heatmap_db(&["2026-11-10T10:00:00Z", "2026-11-11T12:00:00Z"]);
        let unassigned = Project::from_origin(None, "C:/", None);
        assert!(unassigned.is_unassigned());
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,?4)",
                rusqlite::params![
                    unassigned.id,
                    unassigned.canonical_key,
                    unassigned.repo_root,
                    unassigned.name
                ],
            )
            .expect("unassigned project");
        db.conn
            .execute(
                "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES ('codex:none','codex','cli',?1,'idle','2026-11-11T00:00:00Z','2026-11-11T00:00:00Z')",
                rusqlite::params![unassigned.id],
            )
            .expect("unassigned session");
        db.conn
            .execute(
                "INSERT INTO usage_record VALUES ('none:1','codex:none','2026-11-11T00:00:00Z','gpt',5,5,0,0,0,0,10,NULL,1.0,0.0,'exact','v')",
                [],
            )
            .expect("unassigned usage");
        let projects = db
            .generate_project_report("all", None, None)
            .expect("project rollups");
        assert_eq!(
            projects.len(),
            1,
            "sessions without a folder are not a project"
        );
        assert_eq!(projects[0].repo_root, "/workspace/noyce");
        assert_eq!(projects[0].agents, ["antigravity"]);
        assert!(
            projects[0]
                .last_active
                .as_deref()
                .is_some_and(|stamp| stamp.starts_with("2026-11-11T12:00:00"))
        );
        // A custom price prices a project's unpriced model, as it does in the totals.
        db.conn
            .execute(
                "UPDATE usage_record SET cost_basis = 'unknown', cost_usd = 0 WHERE session_id <> 'codex:none'",
                [],
            )
            .expect("unpriced");
        let unpriced = &db.generate_project_report("all", None, None).expect("rows")[0];
        assert_eq!((unpriced.priced_turns, unpriced.unpriced_turns), (0, 2));
        assert_eq!(unpriced.cost_basis, TrustLevel::Unknown);
        db.set_custom_model_pricing(&crate::CustomModelPricing {
            model_pattern: "gemini-2.5".to_owned(),
            input_per_mtok_usd: 10_000.0,
            output_per_mtok_usd: 0.0,
            cache_read_per_mtok_usd: 0.0,
            updated_at: "2026-11-11T00:00:00Z".to_owned(),
        })
        .expect("custom price");
        let priced = &db.generate_project_report("all", None, None).expect("rows")[0];
        assert_eq!((priced.priced_turns, priced.unpriced_turns), (2, 0));
        assert_eq!(priced.cost_basis, TrustLevel::Estimated);
        assert!((priced.cost_usd - 2.0).abs() < 1e-9, "{}", priced.cost_usd);
    }

    #[test]
    fn project_report_rows_carry_the_place_of_their_folder() {
        use noyce_core::place::Place;
        let db = crate::Database::open_in_memory().expect("db");
        for (id, root) in [
            ("win", r"C:\work\shop"),
            ("wsl", r"\\wsl.localhost\Ubuntu-22.04\home\a\shop"),
            ("wsl-dollar", r"\\wsl$\Debian\home\a\api"),
            ("linux", "/home/a/site"),
            ("scratch", ""),
        ] {
            db.conn
                .execute(
                    "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?1,?2,?1)",
                    rusqlite::params![id, root],
                )
                .expect("project");
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'codex','cli',?1,'idle','2026-11-11T00:00:00Z','2026-11-11T00:00:00Z')",
                    rusqlite::params![id],
                )
                .expect("session");
            db.conn
                .execute(
                    "INSERT INTO usage_record VALUES (?1,?1,'2026-11-11T00:00:00Z','gpt',5,5,0,0,0,0,10,NULL,1.0,0.0,'exact','v')",
                    rusqlite::params![id],
                )
                .expect("usage");
        }
        let rows = db
            .generate_project_report("all", None, None)
            .expect("project rollups");
        let place = |id: &str| rows.iter().find(|r| r.id == id).expect(id).place.clone();
        let wsl = |distro: &str| {
            Some(Place::Wsl {
                distro: distro.into(),
            })
        };
        assert_eq!(place("win"), Some(Place::Local));
        assert_eq!(place("wsl"), wsl("Ubuntu-22.04"));
        assert_eq!(place("wsl-dollar"), wsl("Debian"));
        assert_eq!(place("linux"), Some(Place::Local));
        assert_eq!(place("scratch"), None);
    }

    #[test]
    fn a_login_in_a_stored_address_is_taken_out_and_both_clones_go_on() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("state.db");
        let of = |remote| Project::from_origin(Some(remote), "/code/shop", None);
        let clean = of("https://github.com/acme/shop.git");
        let secret = of("https://me:tok-SECRET@github.com/acme/shop.git");
        let host = of("https://tok-SECRET@git.example.com");
        {
            let db = Database::open(&file).expect("db");
            // As older versions stored them.
            for (id, key, name) in [
                (&*clean.id, "github.com/acme/shop", "shop"),
                (&*secret.id, "me/tok-secret@github.com/acme/shop", "my shop"),
                (
                    &*host.id,
                    "tok-secret@git.example.com",
                    "tok-secret@git.example.com",
                ),
                ("folder", "/home/me/@acme/shop", "shop"),
                ("cloud:1", "cloud/a@b", "a@b"),
            ] {
                db.conn
                    .execute(
                        "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,'/code/shop',?3)",
                        rusqlite::params![id, key, name],
                    )
                    .expect("row");
            }
        }
        let mut db = Database::open(&file).expect("again");
        let stored = |db: &Database| {
            let all = db.list_projects().expect("projects");
            let mut all: Vec<_> = all
                .into_iter()
                .map(|it| (it.id, it.canonical_key, it.name))
                .collect();
            all.sort();
            all
        };
        let row =
            |id: &str, key: &str, name: &str| (id.to_owned(), key.to_owned(), name.to_owned());
        let mut wanted = vec![
            row(&clean.id, "github.com/acme/shop", "shop"),
            row(&secret.id, &secret.canonical_key, "my shop"),
            row(&host.id, &host.canonical_key, "git.example.com"),
            row("folder", "/home/me/@acme/shop", "shop"),
            row("cloud:1", "cloud/a@b", "a@b"),
        ];
        wanted.sort();
        assert_eq!(stored(&db), wanted);

        // New chats in both clones are stored, each with its project.
        let session = |project: &Project| noyce_core::Session {
            id: format!("codex:{}", project.id),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now(),
        };
        let checkpoint = crate::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: chrono::Utc::now(),
        };
        let both = [clean.clone(), secret.clone()];
        let sessions = [session(&clean), session(&secret)];
        db.commit_batch(&both, &sessions, &[], &[], &[], &checkpoint)
            .expect("both are stored");
        assert_eq!(db.recent_projects(9).expect("recent").len(), 2);
        assert_eq!(stored(&db), wanted);
        drop(db);
        drop(Database::open(&file).expect("a third time"));
        for entry in std::fs::read_dir(dir.path()).expect("files").flatten() {
            if let Ok(bytes) = std::fs::read(entry.path()) {
                let found = bytes
                    .windows(10)
                    .any(|it| it.eq_ignore_ascii_case(b"tok-secret"));
                assert!(!found, "{:?} still has it", entry.path());
            }
        }
    }

    #[test]
    fn jake_follows_a_project_to_its_new_id() {
        let mut db = Database::open_in_memory().expect("db");
        let old = noyce_core::Project::from_origin(None, "/code/shop", None);
        let new = noyce_core::Project::from_origin(Some("github.com/a/shop"), "/code/shop", None);
        db.conn
            .execute_batch(&format!(
                "INSERT INTO project(id, canonical_key, repo_root, name) VALUES ('{0}', '{1}', '/code/shop', 'shop');
                 INSERT INTO jake_task(id, source, external_id, project_id, ticket_key, title, body_redacted, template, status, created_at, updated_at)
                 VALUES ('t', 'linear', 'x', '{0}', 'A-1', 'Cart', '', 'fix', 'queued', '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z');",
                old.id, old.canonical_key
            ))
            .expect("rows");
        let settings = noyce_core::jake::JakeSettings {
            templates: [(old.id.clone(), noyce_core::jake::Template::Fix)].into(),
            ..Default::default()
        };
        db.jake_set_settings(&settings).expect("settings");
        db.reassign_project(&old.id, &new).expect("move");
        let task = db.jake_task("t").expect("read").expect("task");
        assert_eq!(task.project_id, new.id);
        let settings = db.jake_settings().expect("settings");
        assert!(settings.templates.contains_key(&new.id), "{settings:?}");
    }

    #[test]
    fn reassigning_a_project_merges_sessions_and_keeps_them() {
        let mut db = heatmap_db(&["2026-11-10T10:00:00Z"]);
        let old = db.list_projects().expect("projects").remove(0);
        let renamed = Project::from_origin(None, "/workspace/renamed", None);
        db.reassign_project(&old.id, &renamed).expect("move");
        let projects = db.list_projects().expect("projects");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].name, "renamed");
        let (rows, total) = db
            .list_sessions_filtered(None, None, Some(&renamed.id), 0, 10)
            .expect("sessions");
        assert_eq!((total, rows[0].project_name.as_str()), (1, "renamed"));
        db.reassign_project(&renamed.id, &renamed)
            .expect("same key");
        assert_eq!(db.list_projects().expect("projects").len(), 1);
    }
}
