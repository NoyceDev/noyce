//! Chat event storage, repair, retrieval and deletion.

use super::*;

pub(crate) fn chat_event_with_seq_from_row(
    row: &rusqlite::Row<'_>,
) -> rusqlite::Result<(i64, ChatEvent)> {
    let event = chat_event_from_row(row)?;
    let seq: i64 = row.get(8)?;
    Ok((seq, event))
}

pub(crate) fn chat_event_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChatEvent> {
    let event_id: String = row.get(0)?;
    let session_id: String = row.get(1)?;
    let turn_index: i64 = row.get(2)?;
    let role_str: String = row.get(3)?;
    let content: String = row.get(4)?;
    let tool_name: Option<String> = row.get(5)?;
    let status: Option<String> = row.get(6)?;
    let created_at_str: String = row.get(7)?;

    let mut role = ChatRole::parse_role(&role_str).unwrap_or(ChatRole::System);
    let mut status = status;
    let mut content = content;
    // Rows stored before harness entries were classified are reclassified on read.
    if role == ChatRole::User {
        match noyce_core::chat_meta::classify_user_entry(&content, false, false) {
            noyce_core::chat_meta::UserEntry::User(text) => content = text,
            noyce_core::chat_meta::UserEntry::System {
                subtype,
                summary,
                detail,
            } => {
                role = ChatRole::System;
                status = Some(subtype.to_owned());
                content = if detail.is_empty() {
                    summary
                } else {
                    format!("{summary}\n\n{detail}")
                };
            }
        }
    }
    let created_at = DateTime::parse_from_rfc3339(&created_at_str)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(ChatEvent {
        event_id,
        session_id,
        turn_index,
        role,
        content,
        created_at,
        tool_name,
        status,
    })
}

/// Filters and pagination for full-text chat message search.
#[derive(Debug, Clone, Default)]
pub struct ChatSearchFilters {
    /// Optional project id or name filter.
    pub project: Option<String>,
    /// Optional agent name filter (e.g., `claude`, `codex`, `antigravity`).
    pub agent: Option<String>,
    /// Optional inclusive lower bound on `created_at` (ISO-8601 / RFC 3339).
    pub from: Option<String>,
    /// Optional inclusive upper bound on `created_at` (ISO-8601 / RFC 3339).
    pub to: Option<String>,
    /// Maximum hits to return (clamped to `1..=100`, default 30).
    pub limit: usize,
    /// Zero-based pagination offset.
    pub offset: usize,
    /// Only chats shared with Remote (a subagent follows its parent chat).
    pub remote_exposed_only: bool,
}

/// A single full-text search hit across chat messages.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatSearchHit {
    /// Matching chat event identifier.
    pub event_id: String,
    /// Conversation / session identifier.
    pub chat_id: String,
    /// Display title of the chat (empty if untitled).
    pub title: String,
    /// Project identifier.
    pub project_id: String,
    /// Project display name.
    pub project: String,
    /// Agent identifier (`claude`, `codex`, `antigravity`).
    pub agent: String,
    /// Message role (`user`, `assistant`, `tool`).
    pub role: String,
    /// Event timestamp in RFC 3339 UTC.
    pub timestamp: String,
    /// Short redacted snippet with `<mark>...</mark>` around matched terms.
    pub snippet: String,
}

/// Paginated full-text search response.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChatSearchPage {
    /// Matching message hits for the requested page.
    pub hits: Vec<ChatSearchHit>,
    /// Total matching rows across all pages.
    pub total: usize,
    /// Whether more hits exist beyond `offset + hits.len()`.
    pub has_more: bool,
    /// True while historical rows are still being backfilled into FTS5.
    pub indexing: bool,
}

/// Escapes a user-entered search string into a safe FTS5 `MATCH` expression.
///
/// Each whitespace-separated token containing at least one alphanumeric
/// character is quoted and given a prefix wildcard (`"term"*`) so special
/// FTS5 operators (`"`, `*`, `-`, `:`, `(`, `)`, `AND`, `OR`, `NOT`, `NEAR`)
/// never trigger syntax errors. Returns `None` if no searchable terms remain.
#[must_use]
pub fn escape_fts_query(query: &str) -> Option<String> {
    let mut terms = Vec::new();
    for raw in query.split_whitespace() {
        if !raw.chars().any(char::is_alphanumeric) {
            continue;
        }
        let escaped = raw.replace('"', "\"\"");
        terms.push(format!("\"{escaped}\"*"));
    }
    if terms.is_empty() {
        None
    } else {
        Some(terms.join(" "))
    }
}

fn format_fts_snippet(raw: &str) -> String {
    // Redact the plain text first. If anything was redacted, drop the highlight
    // markers entirely rather than let them hide a token-shaped secret.
    let plain: String = raw
        .chars()
        .filter(|c| *c != '\x02' && *c != '\x03')
        .collect();
    let redacted = noyce_core::redact::redact_chat_content(&plain);
    let source = if redacted == plain {
        raw
    } else {
        redacted.as_str()
    };
    let mut out = String::with_capacity(source.len() + 16);
    for ch in source.chars() {
        match ch {
            '\x02' => out.push_str("<mark>"),
            '\x03' => out.push_str("</mark>"),
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Matches counted past this are reported as the cap, so a broad query never scans all history.
const SEARCH_COUNT_CAP: usize = 1001;

impl Database {
    /// Returns `true` once historical `chat_event` rows have been backfilled into FTS5.
    ///
    /// # Errors
    /// Returns [`Error`] if the backfill metadata table cannot be queried.
    pub fn chat_fts_backfill_done(&self) -> Result<bool, Error> {
        let done: i64 = self
            .conn
            .query_row(
                "SELECT done FROM chat_fts_backfill WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?
            .unwrap_or(1);
        Ok(done != 0)
    }

    /// Indexes up to `batch_size` pre-existing `chat_event` rows into `chat_event_fts`.
    ///
    /// Returns the number of rows indexed in this batch. Returns `0` when backfill is
    /// complete. Safe to call repeatedly from a background task without blocking startup.
    ///
    /// # Errors
    /// Returns [`Error`] if the batch transaction fails.
    pub fn backfill_chat_fts_batch(&self, batch_size: usize) -> Result<usize, Error> {
        let batch_size = batch_size.clamp(1, 5000);
        let state: Option<(i64, i64, i64)> = self
            .conn
            .query_row(
                "SELECT cursor_rowid, target_rowid, done FROM chat_fts_backfill WHERE id = 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((cursor, target, done)) = state else {
            return Ok(0);
        };
        if done != 0 || cursor >= target {
            if done == 0 {
                self.conn
                    .execute("UPDATE chat_fts_backfill SET done = 1 WHERE id = 1", [])?;
            }
            return Ok(0);
        }

        let tx = self.conn.unchecked_transaction()?;
        let rows: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT rowid, content FROM chat_event \
                 WHERE rowid > ?1 AND rowid <= ?2 \
                 ORDER BY rowid ASC LIMIT ?3",
            )?;
            let mapped = stmt.query_map(params![cursor, target, batch_size as i64], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
            let mut buf = Vec::new();
            for item in mapped {
                buf.push(item?);
            }
            buf
        };

        if rows.is_empty() {
            tx.execute(
                "UPDATE chat_fts_backfill SET cursor_rowid = target_rowid, done = 1 WHERE id = 1",
                [],
            )?;
            tx.commit()?;
            return Ok(0);
        }

        let mut last_rowid = cursor;
        let mut inserted = 0usize;
        {
            let mut del = tx.prepare("DELETE FROM chat_event_fts WHERE rowid = ?1")?;
            let mut ins =
                tx.prepare("INSERT INTO chat_event_fts(rowid, content) VALUES (?1, ?2)")?;
            for (rowid, content) in &rows {
                del.execute(params![rowid])?;
                ins.execute(params![rowid, content])?;
                last_rowid = *rowid;
                inserted += 1;
            }
        }
        let is_done = i64::from(last_rowid >= target || rows.len() < batch_size);
        tx.execute(
            "UPDATE chat_fts_backfill SET cursor_rowid = ?1, done = ?2 WHERE id = 1",
            params![last_rowid, is_done],
        )?;
        tx.commit()?;
        Ok(inserted)
    }

    /// Where the stored chats end now, for [`Database::conversation_chat_after_seq`].
    ///
    /// # Errors
    /// Returns an error if history cannot be read.
    pub fn last_chat_seq(&self) -> Result<i64, Error> {
        let last = "SELECT COALESCE(MAX(rowid), 0) FROM chat_event";
        Ok(self.conn.query_row(last, [], |row| row.get(0))?)
    }

    /// Full-text searches chat messages (user prompts, agent replies, and tool output summaries)
    /// across all non-deleted chats using the SQLite FTS5 index.
    ///
    /// # Errors
    /// Returns [`Error`] if the FTS5 query fails.
    pub fn search_chat_messages(
        &self,
        query: &str,
        filters: &ChatSearchFilters,
    ) -> Result<ChatSearchPage, Error> {
        let indexing = !self.chat_fts_backfill_done()?;
        let Some(fts_query) = escape_fts_query(query) else {
            return Ok(ChatSearchPage {
                hits: Vec::new(),
                total: 0,
                has_more: false,
                indexing,
            });
        };

        let limit = if filters.limit == 0 {
            30
        } else {
            filters.limit.clamp(1, 100)
        };
        let offset = filters.offset;

        let mut where_clauses = vec![
            "chat_event_fts MATCH ?1".to_owned(),
            "ce.role IN ('user', 'assistant', 'tool')".to_owned(),
            "coalesce(ce.status, '') <> 'thinking'".to_owned(),
            "NOT EXISTS (SELECT 1 FROM hidden_conversation hc WHERE hc.id = s.id)".to_owned(),
            crate::chat_cut::NOT_REPEATED.to_owned(),
        ];
        let mut bind_values: Vec<rusqlite::types::Value> = vec![fts_query.into()];

        if let Some(project) = filters
            .project
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = bind_values.len() + 1;
            where_clauses.push(format!("(p.id = ?{idx} OR LOWER(p.name) = LOWER(?{idx}))"));
            bind_values.push(project.to_owned().into());
        }
        if let Some(agent) = filters
            .agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = bind_values.len() + 1;
            where_clauses.push(format!("LOWER(s.agent) = LOWER(?{idx})"));
            bind_values.push(agent.to_owned().into());
        }
        if let Some(from) = filters
            .from
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = bind_values.len() + 1;
            where_clauses.push(format!("ce.created_at >= ?{idx}"));
            bind_values.push(from.to_owned().into());
        }
        if let Some(to) = filters
            .to
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let idx = bind_values.len() + 1;
            where_clauses.push(format!("ce.created_at <= ?{idx}"));
            bind_values.push(to.to_owned().into());
        }

        if filters.remote_exposed_only {
            let (clause, listed) = self
                .remote_exposed_conversations()?
                .condition(bind_values.len() + 1);
            where_clauses.push(clause);
            bind_values.push(listed.into());
        }

        let where_sql = where_clauses.join(" AND ");
        let from_join = "FROM chat_event_fts \
            JOIN chat_event ce ON ce.rowid = chat_event_fts.rowid \
            JOIN session s ON s.id = ce.session_id \
            JOIN project p ON p.id = s.project_id \
            LEFT JOIN conversation_presentation cp ON cp.id = s.id";

        let count_sql = format!(
            "SELECT COUNT(*) FROM (SELECT 1 {from_join} WHERE {where_sql} LIMIT {SEARCH_COUNT_CAP})"
        );
        let total: i64 = self.conn.query_row(
            &count_sql,
            rusqlite::params_from_iter(bind_values.iter()),
            |row| row.get(0),
        )?;
        let total = usize::try_from(total).unwrap_or(0);

        let limit_idx = bind_values.len() + 1;
        let offset_idx = bind_values.len() + 2;
        let select_sql = format!(
            "SELECT ce.event_id, ce.session_id, COALESCE(cp.title, s.title, ''), \
                    p.id, p.name, s.agent, ce.role, ce.created_at, \
                    snippet(chat_event_fts, 0, char(2), char(3), '...', 24) \
             {from_join} \
             WHERE {where_sql} \
             ORDER BY ce.created_at DESC, ce.rowid DESC \
             LIMIT ?{limit_idx} OFFSET ?{offset_idx}"
        );
        bind_values.push((limit as i64).into());
        bind_values.push((offset as i64).into());

        let mut stmt = self.conn.prepare(&select_sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bind_values.iter()), |row| {
            let raw_snippet: String = row.get(8)?;
            Ok(ChatSearchHit {
                event_id: row.get(0)?,
                chat_id: row.get(1)?,
                title: row.get(2)?,
                project_id: row.get(3)?,
                project: row.get(4)?,
                agent: row.get(5)?,
                role: row.get(6)?,
                timestamp: row.get(7)?,
                snippet: format_fts_snippet(&raw_snippet),
            })
        })?;
        let mut hits = Vec::new();
        for row in rows {
            hits.push(row?);
        }
        let has_more = offset.saturating_add(hits.len()) < total;
        Ok(ChatSearchPage {
            hits,
            total,
            has_more,
            indexing,
        })
    }

    /// Where a chat event sits in its agent's log: the event's session id and byte offset.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn chat_event_location(&self, event_id: &str) -> Result<Option<(String, i64)>, Error> {
        self.conn
            .query_row(
                "SELECT session_id, turn_index FROM chat_event WHERE event_id = ?1",
                params![event_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(Into::into)
    }

    /// Checks whether chat needs the one-time source repair (marker 1001: also adds the thoughts and
    /// tool steps that older ingestion did not keep; marker 1002: also adds prompts typed while an
    /// agent worked, which older ingestion dropped).
    ///
    /// # Errors
    /// Returns [`Error`] if the maintenance marker cannot be read.
    pub fn chat_format_needs_repair(&self) -> Result<bool, Error> {
        Ok(self.conn.query_row("SELECT NOT EXISTS(SELECT 1 FROM schema_migrations WHERE version=1002) AND EXISTS(SELECT 1 FROM session)", [], |row| row.get(0))?)
    }

    /// Repairs existing session metadata from native logs without replaying usage or deleted chats.
    ///
    /// # Errors
    /// Returns an error if metadata cannot be updated atomically.
    pub fn repair_session_metadata(
        &self,
        projects: &[Project],
        sessions: &[Session],
    ) -> Result<(), Error> {
        let tx = self.conn.unchecked_transaction()?;
        for project in projects {
            tx.execute("INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name,git_branch) VALUES (?1,?2,?3,?4,?5)",params![project.id,project.canonical_key,project.repo_root,project.name,project.git_branch])?;
        }
        for session in sessions {
            tx.execute("UPDATE session SET project_id=?2,parent_session_id=coalesce(?3,parent_session_id),surface=?4 WHERE id=?1",params![session.id,session.project_id,session.parent_session_id,session.surface.as_str()])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Finds chats whose messages contain `query` (case-insensitive), the best match per chat,
    /// newest first. Only what the user and the agent said is searched, never tool steps or
    /// thoughts. Returns `(session_id, snippet, created_at)`.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn search_chat_content(
        &self,
        query: &str,
        limit: usize,
    ) -> Result<Vec<(String, String, String)>, Error> {
        let needle = query.trim();
        if needle.chars().count() < 2 {
            return Ok(Vec::new());
        }
        let pattern = format!(
            "%{}%",
            needle
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        let mut statement = self.conn.prepare(
            "SELECT session_id, content, created_at FROM chat_event \
             WHERE role IN ('user','assistant') AND coalesce(status,'')<>'thinking' \
             AND content LIKE ?1 ESCAPE '\\' ORDER BY created_at DESC LIMIT 2000",
        )?;
        let rows = statement.query_map([pattern], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut seen = std::collections::HashSet::new();
        let mut hits = Vec::new();
        for row in rows {
            let (session, content, at) = row?;
            if !seen.insert(session.clone()) {
                continue;
            }
            if let Some(snippet) = noyce_core::chat_meta::search_snippet(&content, needle, 60) {
                hits.push((session, snippet, at));
                if hits.len() >= limit {
                    break;
                }
            }
        }
        Ok(hits)
    }

    /// Restores content for an existing event without inserting deleted history.
    ///
    /// # Errors
    /// Returns [`Error`] if the existing row cannot be updated.
    pub fn repair_chat_contents(&self, events: &[ChatEvent]) -> Result<(), Error> {
        let transaction = self.conn.unchecked_transaction()?;
        {
            let mut previous = transaction.prepare(
                "SELECT content,role FROM chat_event WHERE event_id=?1 AND session_id=?2",
            )?;
            let mut statement = transaction
                .prepare("UPDATE chat_event SET content=?1 WHERE event_id=?2 AND session_id=?3")?;
            let mut activity = transaction.prepare(
                "INSERT OR IGNORE INTO chat_event (event_id, session_id, turn_index, role, content, tool_name, status, created_at)                  SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8                  WHERE EXISTS (SELECT 1 FROM chat_event WHERE session_id=?2 AND role IN ('user','assistant'))                  AND NOT EXISTS (SELECT 1 FROM deleted_chat_event WHERE event_id=?9)",
            )?;
            // A prompt older ingestion dropped: never into a deleted chat, in place of a deleted
            // message, or older than the chat's oldest kept message (retention removed those).
            let mut prompt = transaction.prepare(
                "INSERT OR IGNORE INTO chat_event (event_id, session_id, turn_index, role, content, tool_name, status, created_at) \
                 SELECT ?1, ?2, ?3, 'user', ?4, NULL, NULL, ?5 \
                 WHERE ?5 >= (SELECT MIN(created_at) FROM chat_event WHERE session_id=?2 AND role IN ('user','assistant')) \
                 AND NOT EXISTS (SELECT 1 FROM deleted_chat_event WHERE event_id=?6)",
            )?;
            for event in events {
                let stored: Option<(String, String)> = previous
                    .query_row(params![event.event_id, event.session_id], |row| {
                        Ok((row.get(0)?, row.get(1)?))
                    })
                    .optional()?;
                let Some((old, role)) = stored else {
                    // Thoughts, tool steps and screenshots were not kept before, so history
                    // lacks them. Add them to a chat that still has messages, never to one that
                    // was deleted (no messages left) and never in place of a deleted message.
                    if event.role == ChatRole::User {
                        prompt.execute(params![
                            event.event_id,
                            event.session_id,
                            event.turn_index,
                            event.content,
                            event.created_at.to_rfc3339(),
                            event_marker(&event.event_id),
                        ])?;
                    } else if is_activity(event) {
                        activity.execute(params![
                            event.event_id,
                            event.session_id,
                            event.turn_index,
                            event.role.as_str(),
                            event.content,
                            event
                                .tool_name
                                .as_deref()
                                .map(noyce_core::redact::redact_chat_content),
                            event
                                .status
                                .as_deref()
                                .map(noyce_core::redact::redact_chat_content),
                            event.created_at.to_rfc3339(),
                            event_marker(&event.event_id),
                        ])?;
                    }
                    continue;
                };
                if role != event.role.as_str() {
                    continue;
                }
                let content = noyce_core::redact::redact_chat_content(&event.content);
                let old = if event.role == ChatRole::User {
                    noyce_core::redact::clean_user_message(&old)
                } else {
                    old
                };
                let old = noyce_core::redact::redact_chat_content(&old);
                if !old.split_whitespace().eq(content.split_whitespace()) {
                    continue;
                }
                statement.execute(params![event.content, event.event_id, event.session_id])?;
            }
        }
        transaction.commit()?;
        Ok(())
    }

    /// Records completion of the idempotent local chat-format repair.
    ///
    /// # Errors
    /// Returns [`Error`] if the maintenance marker cannot be saved.
    pub fn finish_chat_format_repair(&self) -> Result<(), Error> {
        self.conn.execute("INSERT OR IGNORE INTO schema_migrations(version,applied_at) VALUES (11,datetime('now')),(13,datetime('now')),(1001,datetime('now')),(1002,datetime('now'))", [])?;
        Ok(())
    }

    /// First user prompt of each session (redacted local chat), keyed by session id. Used to
    /// name subagents by the task they were given.
    ///
    /// # Errors
    /// Returns an error if the query fails.
    pub fn first_user_prompts(
        &self,
        ids: &[String],
    ) -> Result<std::collections::HashMap<String, String>, Error> {
        let mut out = std::collections::HashMap::new();
        let mut statement = self.conn.prepare_cached(
            "SELECT content FROM chat_event WHERE session_id = ?1 AND role = 'user' AND trim(content) <> '' ORDER BY turn_index LIMIT 1",
        )?;
        for id in ids {
            if let Some(content) = statement
                .query_row([id], |row| row.get::<_, String>(0))
                .optional()?
            {
                out.insert(
                    id.clone(),
                    noyce_core::redact::redact_chat_content(&content),
                );
            }
        }
        Ok(out)
    }

    /// Inserts a local structured chat event.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite insert failure.
    pub fn insert_chat_event(&self, event: &ChatEvent) -> Result<(), Error> {
        let created_at = event.created_at.to_rfc3339();
        self.conn.execute(
            r#"
            INSERT INTO chat_event (event_id, session_id, turn_index, role, content, tool_name, status, created_at)
            SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8
            WHERE NOT EXISTS (SELECT 1 FROM deleted_chat_event WHERE event_id=?9)
            ON CONFLICT(event_id) DO UPDATE SET
                content = excluded.content,
                tool_name = excluded.tool_name,
                status = excluded.status
            "#,
            params![
                event.event_id,
                event.session_id,
                event.turn_index,
                event.role.as_str(),
                event.content,
                event.tool_name.as_deref().map(noyce_core::redact::redact_chat_content),
                event.status.as_deref().map(noyce_core::redact::redact_chat_content),
                created_at,
                event_marker(&event.event_id),
            ],
        )?;
        Ok(())
    }

    /// Possible names for a chat its first agent gave none ([`Self::first_agent_title`]), best
    /// first: the opening messages, else a label from an agent the chat was switched to later, so
    /// a switch never renames it.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn conversation_title_candidates(&self, session_id: &str) -> Result<Vec<String>, Error> {
        let mut titles: Vec<String> = Vec::new();
        let mut statement = self.conn.prepare_cached("SELECT substr(content, 1, 8192) FROM chat_event WHERE session_id = ?1 AND role = 'user' ORDER BY turn_index, created_at, event_id LIMIT 16")?;
        let rows = statement.query_map(params![session_id], |row| row.get(0))?;
        for row in rows {
            let prompt: String = row?;
            if let Some(title) = noyce_core::chat_title::title_from_prompt(&prompt) {
                // The list of chats asks this for every unnamed chat: stop at the first usable one.
                let usable = !matches!(
                    title.to_ascii_lowercase().as_str(),
                    "unknown" | "untitled session"
                );
                titles.push(title);
                if usable {
                    break;
                }
            }
        }
        if titles.is_empty() {
            titles.extend(self.conversation_title(session_id)?);
        }
        Ok(titles
            .into_iter()
            .map(|title| noyce_core::redact::redact_chat_content(&title))
            .collect())
    }

    /// Gives a session the redacted name its agent made up, unless it already has one.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot update existing session metadata.
    pub fn name_untitled_session(&self, session_id: &str, title: &str) -> Result<(), Error> {
        let untitled = self
            .conn
            .query_row(
                "SELECT 1 FROM session WHERE id=?1 AND trim(coalesce(title,''))=''",
                [session_id],
                |_| Ok(()),
            )
            .optional()?;
        match untitled {
            Some(()) => self.update_native_session_title(session_id, title),
            None => Ok(()),
        }
    }

    /// Updates a native app's redacted label without changing activity timestamps.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot update existing session metadata.
    pub fn update_native_session_title(&self, session_id: &str, title: &str) -> Result<(), Error> {
        let title: String = noyce_core::redact::redact_chat_content(title)
            .trim()
            .chars()
            .take(256)
            .collect();
        if !title.is_empty() {
            self.conn.execute(
                "UPDATE session SET title=?2 WHERE id=?1 AND title IS NOT ?2",
                params![session_id, title],
            )?;
        }
        Ok(())
    }

    /// Retrieves the most recent structured chat events for a session in turn order.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_session_chat(
        &self,
        session_id: &str,
        limit: Option<usize>,
    ) -> Result<Vec<ChatEvent>, Error> {
        self.get_session_chat_before(session_id, limit, None)
    }

    /// Reads a persisted handoff notice by its target host identity.
    ///
    /// # Errors
    /// Returns [`Error`] if SQLite cannot read the notice.
    pub fn handoff_notice(&self, host: &str) -> Result<Option<ChatEvent>, Error> {
        let id = format!("handoff:{host}:source");
        let sql =
            "SELECT event_id, session_id, turn_index, role, content, tool_name, status, created_at
             FROM chat_event WHERE event_id=?1";
        let notice = self.conn.query_row(sql, params![id], chat_event_from_row);
        notice.optional().map_err(Error::from)
    }

    /// Retrieves one page of a session's chat before an event ID along with persistent `rowid`
    /// sequence numbers, oldest-to-newest.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_session_chat_with_seq(
        &self,
        session_id: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let limit = limit.unwrap_or(1000).min(5000);
        let mut stmt = self.conn.prepare(
            r#"
            SELECT event_id, session_id, turn_index, role, content, tool_name, status, created_at, rowid
            FROM chat_event
            WHERE session_id = ?1
              AND (?3 IS NULL OR (turn_index, created_at, event_id) < (
                SELECT turn_index, created_at, event_id FROM chat_event
                WHERE session_id = ?1 AND event_id = ?3
              ))
            ORDER BY turn_index DESC, created_at DESC, event_id DESC
            LIMIT ?2
            "#,
        )?;

        let rows = stmt.query_map(
            params![session_id, limit as i64, before],
            chat_event_with_seq_from_row,
        )?;

        let mut events = rows.collect::<Result<Vec<_>, _>>()?;
        events.reverse();
        Ok(events)
    }

    /// Retrieves session events whose persistent `rowid` sequence is strictly greater than `after_seq`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_session_chat_after_seq(
        &self,
        session_id: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT event_id, session_id, turn_index, role, content, tool_name, status, created_at, rowid
            FROM chat_event
            WHERE session_id = ?1 AND rowid > ?2
            ORDER BY rowid ASC
            LIMIT ?3
            "#,
        )?;
        let rows = stmt.query_map(
            params![session_id, after_seq, limit.min(5000) as i64],
            chat_event_with_seq_from_row,
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Error::from)
    }

    /// Retrieves one page of a session's chat before an event ID, newest page first.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn get_session_chat_before(
        &self,
        session_id: &str,
        limit: Option<usize>,
        before: Option<&str>,
    ) -> Result<Vec<ChatEvent>, Error> {
        Ok(self
            .get_session_chat_with_seq(session_id, limit, before)?
            .into_iter()
            .map(|(_, event)| event)
            .collect())
    }

    /// Builds a handoff packet from a known session and its latest chat events.
    ///
    /// # Errors
    /// Returns [`Error`] when the session or its history cannot be queried.
    pub fn prepare_handoff(
        &self,
        session_id: &str,
        target_model: &str,
        touched_files: Vec<String>,
    ) -> Result<Option<noyce_core::HandoffPacket>, Error> {
        let source: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT model,title FROM session WHERE id = ?1",
                params![session_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((source_model, title)) = source else {
            return Ok(None);
        };
        let mut events = self.get_session_chat(session_id, Some(50))?;
        if let Some(first) = self.conversation_first_user_event(session_id)?
            && !events.iter().any(|event| event.event_id == first.event_id)
        {
            events.insert(0, first);
        }
        let title = self.conversation_title(session_id)?.or(title);
        Ok(Some(noyce_core::HandoffPacket {
            session_id: session_id.to_owned(),
            source_model: source_model.unwrap_or_else(|| "unknown".to_owned()),
            target_model: target_model.to_owned(),
            prompt_summary: noyce_core::handoff_summary_with_title(&events, title.as_deref()),
            touched_files,
            turn_count: u32::try_from(events.len()).unwrap_or(u32::MAX),
            created_at: Utc::now(),
        }))
    }

    /// Hard-deletes all stored conversation events for a session.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite deletion failure.
    pub fn delete_session_chat(&self, session_id: &str) -> Result<usize, Error> {
        self.cancel_conversation_schedules(session_id)?;
        let tx = self.conn.unchecked_transaction()?;
        mark_deleted(
            &tx,
            "SELECT event_id FROM chat_event WHERE session_id=?1",
            [session_id],
        )?;
        let deleted = tx.execute("DELETE FROM chat_event WHERE session_id=?1", [session_id])?;
        tx.execute(
            "DELETE FROM queued_message WHERE session_id=?1",
            [session_id],
        )?;
        tx.execute(
            "DELETE FROM desktop_preferences WHERE key='review_drafts:' || ?1",
            [session_id],
        )?;
        crate::ledger::delete(&tx, session_id)?;
        tx.commit()?;
        Ok(deleted)
    }

    /// Deletes a conversation and its owned handoff notices atomically.
    ///
    /// # Errors
    /// Returns [`Error`] if SQLite cannot delete both identities.
    pub fn delete_session_chat_with_host(
        &self,
        session_id: &str,
        host_id: &str,
    ) -> Result<usize, Error> {
        if self.conversation_target(host_id)?.is_some() {
            return self.delete_conversation_chat(host_id);
        }
        self.cancel_conversation_schedules(session_id)?;
        self.cancel_conversation_schedules(host_id)?;
        let tx = self.conn.unchecked_transaction()?;
        let notice = format!("handoff:{host_id}:source");
        mark_deleted(
            &tx,
            "SELECT event_id FROM chat_event WHERE session_id IN (?1, ?2) OR event_id=?3",
            params![session_id, host_id, notice],
        )?;
        let deleted = tx.execute(
            "DELETE FROM chat_event WHERE session_id IN (?1, ?2) OR event_id=?3",
            params![session_id, host_id, notice],
        )?;
        tx.execute(
            "DELETE FROM queued_message WHERE session_id IN (?1, ?2)",
            params![session_id, host_id],
        )?;
        tx.execute("DELETE FROM desktop_preferences WHERE key IN ('review_drafts:' || ?1, 'review_drafts:' || ?2)", params![session_id, host_id])?;
        crate::ledger::delete(&tx, session_id)?;
        crate::ledger::delete(&tx, host_id)?;
        tx.commit()?;
        Ok(deleted)
    }

    /// Prunes chat events older than the specified retention window in days.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite deletion failure.
    pub fn purge_chat_events_older_than(&self, days: u32) -> Result<usize, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let cutoff: f64 = tx.query_row(
            "SELECT julianday('now', '-' || ?1 || ' days')",
            [days],
            |row| row.get(0),
        )?;
        mark_deleted(
            &tx,
            "SELECT event_id FROM chat_event WHERE julianday(created_at) < ?1",
            [cutoff],
        )?;
        let deleted = tx.execute(
            "DELETE FROM chat_event WHERE julianday(created_at) < ?1",
            [cutoff],
        )?;
        tx.execute(
            "DELETE FROM queued_message WHERE julianday(created_at) < ?1",
            [cutoff],
        )?;
        crate::ledger::purge(&tx, cutoff)?;
        tx.commit()?;
        Ok(deleted)
    }
}

/// A step the agent took rather than something said: a thought, a tool call or a screenshot.
fn is_activity(event: &ChatEvent) -> bool {
    event.role == ChatRole::Tool || event.status.as_deref() == Some("thinking")
}

/// A user prompt queued while a session turn is running, persisted for cross-device visibility.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueuedMessage {
    /// Unique message identifier.
    pub id: String,
    /// Session that owns this queued prompt.
    pub session_id: String,
    /// Prompt text.
    pub text: String,
    /// UTC creation timestamp (RFC3339).
    pub created_at: String,
}

impl crate::Database {
    /// Lists queued messages for a session in FIFO order.
    pub fn list_queued_messages(&self, session_id: &str) -> Result<Vec<QueuedMessage>, Error> {
        let mut stmt = self.conn.prepare(
            "SELECT id, session_id, text, created_at FROM queued_message WHERE session_id = ?1 ORDER BY created_at ASC, rowid ASC",
        )?;
        let rows = stmt.query_map([session_id], |row| {
            Ok(QueuedMessage {
                id: row.get(0)?,
                session_id: row.get(1)?,
                text: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Inserts or replaces a queued message for a session.
    pub fn enqueue_message(&self, msg: &QueuedMessage) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR REPLACE INTO queued_message (id, session_id, text, created_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![msg.id, msg.session_id, msg.text, msg.created_at],
        )?;
        Ok(())
    }

    /// Updates the text of a queued message.
    pub fn update_queued_message(&self, id: &str, text: &str) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE queued_message SET text = ?2 WHERE id = ?1",
            rusqlite::params![id, text],
        )?;
        Ok(changed > 0)
    }

    /// The chat a queued message belongs to, if it exists.
    ///
    /// # Errors
    /// Returns an error if the queue cannot be read.
    pub fn queued_message_session(&self, id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT session_id FROM queued_message WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Deletes a queued message by id.
    pub fn delete_queued_message(&self, id: &str) -> Result<bool, Error> {
        let changed = self
            .conn
            .execute("DELETE FROM queued_message WHERE id = ?1", [id])?;
        Ok(changed > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, SourceCheckpoint};

    #[test]
    fn legacy_queued_prompt_copies_follow_deletion_and_retention() {
        let db = Database::open_in_memory().expect("db");
        for session in ["plain", "native", "host", "expired"] {
            db.enqueue_message(&super::QueuedMessage {
                id: session.into(),
                session_id: session.into(),
                text: "private draft".into(),
                created_at: "2000-01-01T00:00:00Z".into(),
            })
            .expect("seed");
        }
        db.delete_session_chat("plain").expect("delete");
        assert!(db.list_queued_messages("plain").expect("list").is_empty());
        db.delete_session_chat_with_host("native", "host")
            .expect("delete identities");
        assert!(db.list_queued_messages("native").expect("list").is_empty());
        assert!(db.list_queued_messages("host").expect("list").is_empty());
        db.purge_chat_events_older_than(30).expect("prune");
        assert!(db.list_queued_messages("expired").expect("list").is_empty());
    }
    use chrono::Utc;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};

    #[test]
    fn format_repair_updates_existing_chat_without_resurrecting_deleted_rows() {
        let mut db = super::Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/fixture", None);
        let session = noyce_core::Session {
            id: "codex:format".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = super::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 10,
            file_size: 10,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("metadata");
        let mut event = noyce_core::ChatEvent {
            event_id: "format-event".into(),
            session_id: "codex:format".into(),
            turn_index: 1,
            role: noyce_core::ChatRole::Assistant,
            content: "# Heading body".into(),
            tool_name: None,
            status: None,
            created_at: now,
        };
        db.insert_chat_event(&event).expect("old chat");
        let old_secret = "**sk-ant-api03-1234567890abcdefghijklmnopqrstuvwxyz**\n\nbody";
        db.conn
            .execute(
                "UPDATE chat_event SET content=?1 WHERE event_id=?2",
                rusqlite::params![old_secret, event.event_id],
            )
            .expect("legacy fixture");
        assert_eq!(
            db.get_session_chat("codex:format", None)
                .expect("legacy read")[0]
                .content,
            old_secret
        );
        assert_eq!(
            db.conversation_chat("codex:format", None, None)
                .expect("continuous legacy read")[0]
                .content,
            old_secret
        );
        db.conn
            .execute(
                "UPDATE chat_event SET content=?1 WHERE event_id=?2",
                rusqlite::params![event.content, event.event_id],
            )
            .expect("restore fixture");
        assert!(db.chat_format_needs_repair().expect("repair status"));
        let mut different = event.clone();
        different.content = "Different text at a reused source offset".into();
        db.repair_chat_contents(&[different])
            .expect("ignore changed native content");
        assert_eq!(
            db.get_session_chat("codex:format", None)
                .expect("original chat")[0]
                .content,
            event.content
        );
        event.content = "# Heading\n\nbody".into();
        db.repair_chat_contents(std::slice::from_ref(&event))
            .expect("repair");
        assert_eq!(
            db.get_session_chat("codex:format", None).expect("chat")[0].content,
            event.content
        );
        let step = noyce_core::ChatEvent {
            event_id: "codex:format:step".into(),
            role: noyce_core::ChatRole::Tool,
            content: "cargo test".into(),
            tool_name: Some("shell".into()),
            ..event.clone()
        };
        let thought = noyce_core::ChatEvent {
            event_id: "codex:format:thought".into(),
            role: noyce_core::ChatRole::System,
            status: Some("thinking".into()),
            content: "Checking".into(),
            ..event.clone()
        };
        db.repair_chat_contents(&[step.clone(), thought.clone()])
            .expect("backfill steps");
        let shown = db.get_session_chat("codex:format", None).expect("chat");
        assert_eq!(
            shown.len(),
            3,
            "steps and thoughts are added to a live chat"
        );
        let typed = noyce_core::ChatEvent {
            event_id: "codex:format:typed".into(),
            role: noyce_core::ChatRole::User,
            content: "also do this".into(),
            created_at: event.created_at + chrono::Duration::seconds(5),
            ..event.clone()
        };
        let pruned = noyce_core::ChatEvent {
            event_id: "codex:format:pruned".into(),
            created_at: event.created_at - chrono::Duration::days(400),
            ..typed.clone()
        };
        db.repair_chat_contents(&[typed, pruned])
            .expect("backfill prompts");
        let shown = db.get_session_chat("codex:format", None).expect("chat");
        assert_eq!(
            shown.len(),
            4,
            "a dropped prompt returns; a pruned one does not"
        );
        assert!(shown.iter().any(|m| m.content == "also do this"));
        db.delete_session_chat("codex:format").expect("delete");
        db.repair_chat_contents(std::slice::from_ref(&event))
            .expect("do not resurrect");
        db.repair_chat_contents(&[step, thought])
            .expect("no steps in a deleted chat");
        assert!(
            db.get_session_chat("codex:format", None)
                .expect("deleted chat")
                .is_empty()
        );
        assert_eq!(
            db.get_checkpoint("fixture")
                .expect("checkpoint")
                .expect("source")
                .last_read_offset,
            10
        );
        db.finish_chat_format_repair().expect("finish");
        assert!(!db.chat_format_needs_repair().expect("finished"));
    }

    #[test]
    fn format_repair_run_twice_or_beside_normal_ingest_adds_each_event_once() {
        let mut db = super::Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/fixture", None);
        let session = noyce_core::Session {
            id: "claude-code:twice".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = super::SourceCheckpoint {
            file_path: "twice".into(),
            last_read_offset: 10,
            file_size: 10,
            fingerprint: "twice".into(),
            last_ingested_at: now,
        };
        let event = |id: &str, role, content: &str, seconds| noyce_core::ChatEvent {
            event_id: format!("claude-code:twice:{id}"),
            session_id: "claude-code:twice".into(),
            turn_index: seconds,
            role,
            content: content.into(),
            tool_name: None,
            status: None,
            created_at: now + chrono::Duration::seconds(seconds),
        };
        let reply = event("reply", noyce_core::ChatRole::Assistant, "Done.", 0);
        db.commit_batch_with_chat(
            std::slice::from_ref(&project),
            std::slice::from_ref(&session),
            &[],
            &[],
            &[],
            &checkpoint,
            std::slice::from_ref(&reply),
        )
        .expect("older ingest kept the reply only");
        // What the repair re-reads from the native log; event ids come from the log itself.
        let source = vec![
            reply,
            event("typed", noyce_core::ChatRole::User, "also this", 5),
            noyce_core::ChatEvent {
                tool_name: Some("shell".into()),
                ..event("step", noyce_core::ChatRole::Tool, "cargo test", 6)
            },
            noyce_core::ChatEvent {
                status: Some("thinking".into()),
                ..event("thought", noyce_core::ChatRole::System, "Checking", 7)
            },
        ];
        let count = |db: &super::Database| {
            db.get_session_chat("claude-code:twice", None)
                .expect("chat")
                .len()
        };
        db.repair_chat_contents(&source).expect("first repair");
        assert_eq!(count(&db), 4);
        db.repair_chat_contents(&source).expect("repair again");
        assert_eq!(count(&db), 4, "a second repair adds nothing");
        // Normal ingest of the same lines, before and after another repair, adds nothing either.
        db.commit_batch_with_chat(&[project], &[session], &[], &[], &[], &checkpoint, &source)
            .expect("normal ingest");
        db.repair_chat_contents(&source)
            .expect("repair after ingest");
        assert_eq!(count(&db), 4, "repair and ingest share event ids");
    }

    #[test]
    fn search_finds_messages_per_chat_and_skips_steps_and_wildcards() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','r','p')",
                [],
            )
            .expect("project");
        for id in ["s1", "s2"] {
            db.conn.execute("INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'codex','cli','p','idle','2026-11-01T00:00:00Z','2026-11-01T00:00:00Z')", [id]).expect("session");
        }
        let add = |id: &str,
                   session: &str,
                   role: &str,
                   content: &str,
                   status: Option<&str>,
                   at: &str| {
            db.conn.execute("INSERT INTO chat_event(event_id,session_id,turn_index,role,content,status,created_at) VALUES (?1,?2,1,?3,?4,?5,?6)", rusqlite::params![id, session, role, content, status, at]).expect("event");
        };
        add(
            "a",
            "s1",
            "user",
            "fix the Retry loop",
            None,
            "2026-11-01T00:00:01Z",
        );
        add(
            "b",
            "s1",
            "assistant",
            "the retry loop was fixed",
            None,
            "2026-11-01T00:00:02Z",
        );
        add(
            "c",
            "s2",
            "system",
            "retry in a thought",
            Some("thinking"),
            "2026-11-01T00:00:03Z",
        );
        add(
            "d",
            "s2",
            "tool",
            "retry as a step",
            None,
            "2026-11-01T00:00:04Z",
        );
        add("e", "s2", "user", "100% sure", None, "2026-11-01T00:00:05Z");
        let hits = db.search_chat_content("RETRY", 10).expect("search");
        assert_eq!(
            hits.len(),
            1,
            "one best hit per chat, steps and thoughts skipped: {hits:?}"
        );
        assert_eq!(hits[0].0, "s1");
        assert!(hits[0].1.contains("retry loop"));
        assert_eq!(
            db.search_chat_content("100%", 10)
                .expect("literal percent")
                .len(),
            1
        );
        assert_eq!(db.search_chat_content("%", 10).expect("too short").len(), 0);
        assert_eq!(
            db.search_chat_content("a%b", 10)
                .expect("no wildcard")
                .len(),
            0
        );
    }

    #[test]
    fn chat_event_storage_retrieval_and_hard_deletion() {
        use noyce_core::{ChatEvent, ChatRole};
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "C:\\repo", None);
        let session = Session {
            id: "chat-sess-1".to_owned(),
            agent: AgentId::ClaudeCode,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("claude-3-5-sonnet".to_owned()),
            title: Some("Chat Test".to_owned()),
            state: SessionState::Idle,
            pid: Some(1234),
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };

        let cp = SourceCheckpoint {
            file_path: "/path/to/chat.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "chat-fp".to_owned(),
            last_ingested_at: Utc::now(),
        };

        db.commit_batch(&[project], &[session], &[], &[], &[], &cp)
            .expect("commit base session");

        let evt1 = ChatEvent {
            event_id: "evt-1".to_owned(),
            session_id: "chat-sess-1".to_owned(),
            turn_index: 1,
            role: ChatRole::User,
            content: "Fix compile error token=secret-value".to_owned(),
            tool_name: None,
            status: None,
            created_at: Utc::now(),
        };

        let evt2 = ChatEvent {
            event_id: "evt-2".to_owned(),
            session_id: "chat-sess-1".to_owned(),
            turn_index: 2,
            role: ChatRole::Tool,
            content: "cargo test token=secret-value".to_owned(),
            tool_name: Some("Bash".to_owned()),
            status: Some("success".to_owned()),
            created_at: Utc::now(),
        };

        db.insert_chat_event(&evt1).expect("insert evt1");
        db.insert_chat_event(&evt2).expect("insert evt2");
        let invalid = ChatEvent {
            event_id: "invalid".into(),
            session_id: "missing-session".into(),
            ..evt1.clone()
        };
        let mut failed_checkpoint = cp.clone();
        failed_checkpoint.last_read_offset = 999;
        assert!(
            db.commit_batch_with_chat(&[], &[], &[], &[], &[], &failed_checkpoint, &[invalid])
                .is_err()
        );
        assert_eq!(
            db.get_checkpoint(&cp.file_path)
                .expect("checkpoint")
                .expect("existing")
                .last_read_offset,
            cp.last_read_offset
        );
        db.commit_batch_with_chat(&[], &[], &[], &[], &[], &cp, &[evt1.clone(), evt2.clone()])
            .expect("replay chat");
        let recent = db
            .get_session_chat(&evt1.session_id, Some(1))
            .expect("recent");
        assert_eq!(recent[0].event_id, evt2.event_id);
        let older = db
            .get_session_chat_before(&evt1.session_id, Some(1), Some(&evt2.event_id))
            .expect("older page");
        assert_eq!(older[0].event_id, evt1.event_id);
        assert!(
            db.get_session_chat_before(&evt1.session_id, Some(1), Some(&evt1.event_id))
                .expect("end of history")
                .is_empty()
        );

        let events = db
            .get_session_chat("chat-sess-1", None)
            .expect("fetch chat");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].event_id, "evt-1");
        assert_eq!(events[0].role, ChatRole::User);
        assert!(events[0].content.contains("secret-value"));
        assert_eq!(events[1].event_id, "evt-2");
        assert_eq!(events[1].tool_name.as_deref(), Some("Bash"));
        assert!(events[1].content.contains("cargo test"));
        assert!(events[1].content.contains("secret-value"));
        let packet = db
            .prepare_handoff("chat-sess-1", "o3", vec!["src/main.rs".into()])
            .expect("handoff")
            .expect("session");
        assert_eq!(packet.source_model, "claude-3-5-sonnet");
        assert_eq!(packet.target_model, "o3");
        assert!(packet.prompt_summary.contains("Fix compile error"));
        assert!(!packet.prompt_summary.contains("secret-value"));
        assert_eq!(packet.touched_files, ["src/main.rs"]);
        assert!(
            db.prepare_handoff("missing", "o3", vec![])
                .expect("query")
                .is_none()
        );

        // Hard deletion
        let deleted = db.delete_session_chat("chat-sess-1").expect("hard delete");
        assert_eq!(deleted, 2);

        let after = db
            .get_session_chat("chat-sess-1", None)
            .expect("fetch empty");
        assert!(after.is_empty());
    }

    #[test]
    fn remote_search_and_queue_lookup_stay_inside_shared_chats() {
        use crate::{ChatSearchFilters, QueuedMessage};
        let db = Database::open_in_memory().expect("in-memory db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p1','k1','/repo/alpha','Alpha');
                 INSERT INTO session(id,agent,surface,project_id,parent_session_id,title,state,started_at,last_event_at) VALUES
                    ('shared','claude','cli','p1',NULL,'Shared','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z'),
                    ('private','claude','cli','p1',NULL,'Private','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z'),
                    ('helper','claude','cli','p1','shared','Sub','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z');
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,status,created_at) VALUES
                    ('e1','shared',1,'user','deploy the widget',NULL,'2026-11-01T10:01:00Z'),
                    ('e2','private',1,'user','deploy the secret widget',NULL,'2026-11-01T10:02:00Z'),
                    ('e3','helper',1,'assistant','deploy step from the helper',NULL,'2026-11-01T10:03:00Z');",
            )
            .expect("seed");
        db.set_conversation_remote_exposed("shared", true)
            .expect("share");
        assert!(db.is_conversation_remote_exposed("helper").expect("sub"));
        assert!(
            !db.is_conversation_remote_exposed("private")
                .expect("private")
        );

        let every = db
            .search_chat_messages("deploy", &ChatSearchFilters::default())
            .expect("all");
        assert_eq!(every.total, 3);
        let shared = db
            .search_chat_messages(
                "deploy",
                &ChatSearchFilters {
                    remote_exposed_only: true,
                    ..Default::default()
                },
            )
            .expect("shared");
        assert_eq!(shared.total, 2);
        assert!(shared.hits.iter().all(|hit| hit.chat_id != "private"));

        // Every chat shared: new and old ones, but none turned off by hand and never Jake's own.
        let open = |id: &str| db.is_conversation_remote_exposed(id).expect("open");
        let found = || {
            let only = ChatSearchFilters {
                remote_exposed_only: true,
                ..Default::default()
            };
            db.search_chat_messages("deploy", &only)
                .expect("found")
                .total
        };
        db.set_remote_shares_all(true).expect("all");
        assert!(open("private") && open("helper") && open("not-seen-yet"));
        assert_eq!(found(), 3);
        db.set_conversation_remote_exposed("shared", false)
            .expect("off");
        assert!(!open("shared") && !open("helper") && open("private"));
        assert_eq!(found(), 1);
        db.conn
            .execute_batch("INSERT INTO jake_session(run_id,kind,agent,started_at) VALUES ('private','chat','claude-code','2026-11-01T10:00:00Z');")
            .expect("his");
        assert!(!open("private"));
        assert_eq!(found(), 0);
        db.set_remote_shares_all(false).expect("picked");
        assert!(!open("private") && !open("not-seen-yet"));
        db.set_conversation_remote_exposed("shared", true)
            .expect("on");

        db.enqueue_message(&QueuedMessage {
            id: "q1".into(),
            session_id: "private".into(),
            text: "later".into(),
            created_at: "2026-11-01T10:00:00Z".into(),
        })
        .expect("queue");
        assert_eq!(
            db.queued_message_session("q1").expect("lookup").as_deref(),
            Some("private")
        );
        assert_eq!(db.queued_message_session("nope").expect("lookup"), None);
    }

    #[test]
    fn fts_search_indexes_updates_deletes_and_filters() {
        use crate::ChatSearchFilters;
        let db = Database::open_in_memory().expect("in-memory db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES
                    ('p1','k1','/repo/alpha','Alpha'),
                    ('p2','k2','/repo/beta','Beta');
                 INSERT INTO session(id,agent,surface,project_id,title,state,started_at,last_event_at) VALUES
                    ('s1','claude','cli','p1','Auth refactor','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z'),
                    ('s2','codex','cli','p2','Build pipeline','idle','2026-11-05T12:00:00Z','2026-11-05T12:10:00Z'),
                    ('s3','antigravity','cli','p1','Deleted chat','idle','2026-11-06T12:00:00Z','2026-11-06T12:10:00Z');",
            )
            .expect("seed");

        db.conn
            .execute_batch(
                "INSERT INTO chat_event(event_id,session_id,turn_index,role,content,status,created_at) VALUES
                    ('e1','s1',1,'user','Fix OAuth callback timeout in auth middleware',NULL,'2026-11-01T10:01:00Z'),
                    ('e2','s1',2,'assistant','Updated OAuth middleware to refresh tokens cleanly',NULL,'2026-11-01T10:02:00Z'),
                    ('e3','s1',3,'assistant','Internal OAuth thinking note','thinking','2026-11-01T10:03:00Z'),
                    ('e4','s2',1,'tool','cargo test oauth_integration passed in 1.2s','success','2026-11-05T12:05:00Z'),
                    ('e5','s3',1,'user','OAuth secret in deleted chat',NULL,'2026-11-06T12:05:00Z');",
            )
            .expect("seed events");

        // Hide s3 to simulate a deleted conversation.
        db.conn
            .execute(
                "INSERT INTO hidden_conversation(id, hidden_at) VALUES ('s3', 1700000000)",
                [],
            )
            .expect("hide s3");

        // Basic search: excludes thinking and hidden_conversation, includes user, assistant, tool.
        let page = db
            .search_chat_messages("oauth", &ChatSearchFilters::default())
            .expect("search");
        assert_eq!(page.total, 3);
        assert_eq!(page.hits.len(), 3);
        assert!(!page.has_more);
        assert!(!page.indexing);
        assert_eq!(page.hits[0].event_id, "e4");
        assert_eq!(page.hits[0].agent, "codex");
        assert_eq!(page.hits[0].project, "Beta");
        assert!(page.hits[0].snippet.contains("<mark>"));
        assert!(page.hits.iter().all(|h| h.chat_id != "s3"));
        assert!(page.hits.iter().all(|h| h.event_id != "e3"));

        // Filter by project, agent, and date range.
        let filtered = db
            .search_chat_messages(
                "oauth",
                &ChatSearchFilters {
                    project: Some("Alpha".to_owned()),
                    agent: Some("claude".to_owned()),
                    from: Some("2026-11-01T10:01:30Z".to_owned()),
                    to: Some("2026-11-01T10:05:00Z".to_owned()),
                    limit: 10,
                    offset: 0,
                    remote_exposed_only: false,
                },
            )
            .expect("filtered");
        assert_eq!(filtered.total, 1);
        assert_eq!(filtered.hits[0].event_id, "e2");

        // Pagination.
        let page1 = db
            .search_chat_messages(
                "oauth",
                &ChatSearchFilters {
                    limit: 2,
                    offset: 0,
                    ..Default::default()
                },
            )
            .expect("page1");
        assert_eq!(page1.hits.len(), 2);
        assert!(page1.has_more);
        let page2 = db
            .search_chat_messages(
                "oauth",
                &ChatSearchFilters {
                    limit: 2,
                    offset: 2,
                    ..Default::default()
                },
            )
            .expect("page2");
        assert_eq!(page2.hits.len(), 1);
        assert!(!page2.has_more);

        // Update trigger keeps FTS in sync.
        db.conn
            .execute(
                "UPDATE chat_event SET content = 'Completely rewritten database migration' WHERE event_id = 'e1'",
                [],
            )
            .expect("update e1");
        let after_update = db
            .search_chat_messages("oauth", &ChatSearchFilters::default())
            .expect("after update");
        assert_eq!(after_update.total, 2);
        let new_term = db
            .search_chat_messages("migration", &ChatSearchFilters::default())
            .expect("new term");
        assert_eq!(new_term.total, 1);
        assert_eq!(new_term.hits[0].event_id, "e1");

        // Delete trigger removes from FTS.
        db.delete_session_chat("s2").expect("delete s2");
        let after_delete = db
            .search_chat_messages("oauth", &ChatSearchFilters::default())
            .expect("after delete");
        assert_eq!(after_delete.total, 1);
        assert_eq!(after_delete.hits[0].event_id, "e2");
    }

    #[test]
    fn fts_query_escaping_handles_special_characters() {
        use crate::ChatSearchFilters;
        let db = Database::open_in_memory().expect("in-memory db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p1','k1','/repo','Repo');
                 INSERT INTO session(id,agent,surface,project_id,title,state,started_at,last_event_at) VALUES
                    ('s1','claude','cli','p1','Special chars','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z');
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at) VALUES
                    ('e1','s1',1,'user','Error: \"foo-bar\" (baz) OR NOT NEAR/5 <script>alert(1)</script>','2026-11-01T10:01:00Z');",
            )
            .expect("seed");

        for weird in [
            "\"foo-bar\"",
            "foo-bar",
            "(baz)",
            "OR NOT NEAR",
            "foo:bar*",
            "---",
            "\"\"\"",
            "   ",
            "<script>",
        ] {
            let res = db
                .search_chat_messages(weird, &ChatSearchFilters::default())
                .expect("special-character query should not fail");
            if weird == "foo-bar" || weird == "\"foo-bar\"" {
                assert_eq!(res.total, 1, "expected hit for {weird:?}");
            }
            if weird == "<script>" {
                assert_eq!(res.total, 1);
                assert!(
                    !res.hits[0].snippet.contains("<script>"),
                    "snippet must escape raw HTML"
                );
            }
        }
    }

    #[test]
    fn fts_backfill_indexes_existing_rows_in_batches() {
        use crate::ChatSearchFilters;
        let db = Database::open_in_memory().expect("in-memory db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p1','k1','/repo','Repo');
                 INSERT INTO session(id,agent,surface,project_id,title,state,started_at,last_event_at) VALUES
                    ('s1','claude','cli','p1','Backfill','idle','2026-11-01T10:00:00Z','2026-11-01T10:05:00Z');
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at) VALUES
                    ('e1','s1',1,'user','backfill needle one','2026-11-01T10:01:00Z'),
                    ('e2','s1',2,'user','backfill needle two','2026-11-01T10:02:00Z'),
                    ('e3','s1',3,'user','backfill needle three','2026-11-01T10:03:00Z');
                 -- Simulate pre-migration state: empty FTS table and pending backfill cursor.
                 DELETE FROM chat_event_fts;
                 UPDATE chat_fts_backfill SET cursor_rowid = 0, target_rowid = (SELECT MAX(rowid) FROM chat_event), done = 0 WHERE id = 1;",
            )
            .expect("setup pre-backfill");

        assert!(!db.chat_fts_backfill_done().expect("not done"));
        let before = db
            .search_chat_messages("needle", &ChatSearchFilters::default())
            .expect("before");
        assert_eq!(before.total, 0);
        assert!(before.indexing);

        let b1 = db.backfill_chat_fts_batch(2).expect("batch 1");
        assert_eq!(b1, 2);
        assert!(!db.chat_fts_backfill_done().expect("still pending"));

        let b2 = db.backfill_chat_fts_batch(2).expect("batch 2");
        assert_eq!(b2, 1);
        assert!(db.chat_fts_backfill_done().expect("done"));

        let b3 = db.backfill_chat_fts_batch(2).expect("batch 3");
        assert_eq!(b3, 0);

        let after = db
            .search_chat_messages("needle", &ChatSearchFilters::default())
            .expect("after");
        assert_eq!(after.total, 3);
        assert!(!after.indexing);
    }

    #[test]
    fn snippet_highlights_but_never_leaks_secret_shaped_matches() {
        let key = "sk-ant-api03-1234567890abcdefghijklmnopqrstuvwxyz";
        let out = super::format_fts_snippet(&format!("use \x02{key}\x03 now"));
        assert!(!out.contains("sk-ant"), "secret leaked: {out}");
        assert_eq!(
            super::format_fts_snippet("a \x02retry\x03 <b>"),
            "a <mark>retry</mark> &lt;b&gt;"
        );
    }
}

#[cfg(test)]
mod local_content_tests {
    use super::*;
    #[test]
    fn local_chat_round_trips_url_key() {
        let mut db = Database::open_in_memory().expect("db");
        let event = ChatEvent {
            event_id: "local-key".into(),
            session_id: "local-session".into(),
            turn_index: 0,
            role: ChatRole::Assistant,
            content: "https://example.test/?key=private-value".into(),
            tool_name: None,
            status: None,
            created_at: Utc::now(),
        };
        let project = noyce_core::Project::from_origin(None, "/fixture", None);
        let session = noyce_core::Session {
            id: event.session_id.clone(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: event.created_at,
            last_event_at: event.created_at,
        };
        let checkpoint = SourceCheckpoint {
            file_path: "local".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "local".into(),
            last_ingested_at: event.created_at,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("metadata");
        db.insert_chat_event(&event).expect("insert");
        let rows = db.get_session_chat("local-session", None).expect("read");
        assert_eq!(rows[0].content, event.content);
    }
}
