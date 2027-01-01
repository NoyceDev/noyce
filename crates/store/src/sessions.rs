//! Session listing, focus and metadata queries.

use super::*;

/// What an agent finished a turn with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinishedMessage {
    /// Its event in the chat.
    pub id: String,
    /// The agent that wrote it.
    pub agent: String,
    /// All of it.
    pub text: String,
    /// When.
    pub at: DateTime<Utc>,
}

/// What a session's model calls used in total.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionTokens {
    /// Usage rows, one per model call.
    pub calls: u32,
    /// Input tokens, those read from the cache included and those written to it not.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// The weakest label among the rows; unknown without any.
    pub trust: TrustLevel,
}

/// Enriched session item for UI list with project name and clean state.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SessionListItem {
    /// Priced invocation count.
    #[serde(default)]
    pub priced_turns: u64,
    /// Unpriced invocation count; cost is partial when nonzero.
    #[serde(default)]
    pub unpriced_turns: u64,
    /// Measured session tokens with cache counted once.
    #[serde(default)]
    pub total_tokens: Option<u64>,
    /// Latest context fill percentage, calculated in Rust.
    #[serde(default)]
    pub context_fill_pct: Option<f64>,
    /// Session ID.
    pub id: String,
    /// Agent name.
    pub agent: String,
    /// Surface.
    pub surface: String,
    /// Product name when the surface is a separate product (`Antigravity IDE`).
    #[serde(default)]
    pub surface_label: Option<String>,
    /// Project name.
    pub project_name: String,
    /// The project's id, so a console tells apart projects that share a name.
    #[serde(default)]
    pub project_id: String,
    /// Model name.
    pub model: String,
    /// State (tool, thinking, awaiting_approval, idle, ended).
    pub state: String,
    /// Rolled-up label while subagents run, for example `Working · 2 subagents running`.
    #[serde(default)]
    pub state_label: Option<String>,
    /// Whether execution or an approval wait is established by source observations.
    pub is_active: bool,
    /// Running, approval-waiting, or idle within the two-minute grace period.
    #[serde(default)]
    pub is_ongoing: bool,
    /// Source-independent presence classification.
    #[serde(default)]
    pub presence: noyce_core::presence::SessionPresence,
    /// Home board group derived from presence; absent in payloads from older daemons.
    #[serde(default)]
    pub home_group: Option<noyce_core::presence::HomeGroup>,
    /// Chat live state (Working, Waiting for you, Idle, Stopped) with trust and current step.
    #[serde(default)]
    pub live: Option<noyce_core::presence::LiveStatus>,
    /// When the current turn's user message was recorded, only while Working.
    #[serde(default)]
    pub turn_started_at: Option<String>,
    /// Started at timestamp.
    pub started_at: String,
    /// Last event timestamp.
    pub last_event_at: String,
    /// Total input tokens consumed.
    pub input_tokens: u64,
    /// Total output tokens generated.
    pub output_tokens: u64,
    /// Total cached input tokens read from Prompt Cache.
    #[serde(default)]
    pub cache_read_tokens: u64,
    /// Latest active context token load.
    #[serde(default)]
    pub context_tokens: u64,
    /// Model context window size in tokens if known.
    #[serde(default)]
    pub context_window: Option<u64>,
    /// Total API-equivalent cost USD.
    pub total_cost_usd: f64,
    /// Session topic or title if known.
    #[serde(default)]
    pub title: Option<String>,
    /// Parent session ID if this is a subagent session.
    #[serde(default)]
    pub parent_session_id: Option<String>,
    /// Originating device name (e.g. hostname or "local").
    #[serde(default)]
    pub device_name: Option<String>,
    /// The folder the session runs in: its own if it said one, else its project's.
    #[serde(default)]
    pub repo_path: Option<String>,
    /// Whether this session has a native usage source.
    pub usage_available: bool,
    /// Trust level of the API-equivalent cost; unknown when pricing or usage is missing.
    pub cost_basis: TrustLevel,
    /// Total subagent sessions linked to this session.
    #[serde(default)]
    pub subagent_count: usize,
    /// Linked subagents that are running, waiting for approval or briefly idle.
    #[serde(default)]
    pub subagents_ongoing: usize,
    /// Most recent linked subagents (capped), newest first.
    #[serde(default)]
    pub subagents: Vec<SubagentItem>,
}

/// Maximum nested subagents returned per session; the count still covers all of them.
pub const SUBAGENT_LIST_LIMIT: usize = 50;

/// Lean row for a subagent nested under its parent session.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SubagentItem {
    /// Live work inferred from the child's own source observations.
    #[serde(default)]
    pub live: Option<noyce_core::presence::LiveStatus>,
    /// Session ID.
    pub id: String,
    /// Its agent, which is not the chat's own after a switch.
    #[serde(default)]
    pub agent: String,
    /// Subagent title if known.
    pub title: Option<String>,
    /// Display name derived in Rust: the recorded description or `Subagent N`.
    #[serde(default)]
    pub name: String,
    /// Model name, or "Unspecified".
    pub model: String,
    /// Stored state, "unknown" when a stale open execution can no longer be trusted.
    pub state: String,
    /// Source-independent presence classification.
    pub presence: noyce_core::presence::SessionPresence,
    /// Whether execution or an approval wait is established by source observations.
    pub is_active: bool,
    /// Running, approval-waiting or recently idle.
    pub is_ongoing: bool,
    /// Home board group derived from presence.
    pub home_group: noyce_core::presence::HomeGroup,
    /// Started at timestamp.
    pub started_at: String,
    /// Last event timestamp.
    pub last_event_at: String,
}

/// Target process or repository path for session window focus (`SPEC §3.13`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionFocusTarget {
    /// Agent identifier for application targeting.
    pub agent: String,
    /// Recorded session surface; distinguishes desktop apps from terminals.
    pub surface: String,
    /// Agent OS process ID, if tracked.
    pub pid: Option<u32>,
    /// Associated repository root path, if known.
    pub repo_root: Option<String>,
}

/// Latest activity kind, latest tool name and latest user message time for a session.
pub type LiveInputs = (Option<String>, Option<String>, Option<String>);

// Jake's account rows can be cleared on sign-out while local launches and agent logs
// remain. Resolve every alias of those launches before counting or paging the sidebar.
const PRIVATE_CHATS: &str = "WITH roots(id) AS (
    SELECT run_id FROM jake_session WHERE kind = 'chat'
    UNION SELECT conversation_id FROM conversation_member WHERE conversation_id GLOB 'jake-[0-9]*'
        AND substr(conversation_id, 6) NOT GLOB '*[^0-9]*'
)
SELECT id FROM roots
UNION SELECT id FROM session WHERE EXISTS (SELECT 1 FROM roots) AND cwd IN (
    SELECT repo FROM conversation_member WHERE conversation_id IN roots
        AND replace(repo, char(92), '/') LIKE '%/attachments/jake'
)
UNION SELECT host_id FROM conversation_member WHERE conversation_id IN roots
UNION SELECT native_id FROM conversation_member WHERE conversation_id IN roots AND native_id IS NOT NULL";

impl Database {
    /// Session IDs reserved for internal conversations, including previous hosts.
    ///
    /// # Errors
    /// Returns an error if the membership query fails.
    pub fn private_chat_ids(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut query = self.conn.prepare_cached(PRIVATE_CHATS)?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Records the end of an existing generic CLI session and its activity atomically.
    ///
    /// # Errors
    /// Returns a storage error if the transaction fails.
    pub fn finish_generic_cli_session(
        &mut self,
        id: &str,
        ended_at: DateTime<Utc>,
        summary: &str,
        duration_ms: i64,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        let timestamp = ended_at.to_rfc3339();
        if tx.execute(
            "UPDATE session SET state='ended', last_event_at=?2, pid=NULL
             WHERE id=?1 AND agent='generic-cli' AND state<>'ended'",
            params![id, timestamp],
        )? != 0
        {
            tx.execute(
                "INSERT INTO activity_event (session_id,timestamp,kind,summary_redacted,duration_ms)
                 VALUES (?1,?2,'tool_end',?3,?4)",
                params![id, timestamp, summary, duration_ms],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The last thing the agent of a chat said after `since`, once that chat is idle. `id` is
    /// the chat's, or one of its sessions'.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn finished_answer(&self, id: &str, since: DateTime<Utc>) -> Result<Option<String>, Error> {
        Ok(self.finished_message(id, since)?.map(|it| it.text))
    }

    /// [`Self::finished_answer`] with what a phone needs to show it as the message it is.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn finished_message(
        &self,
        id: &str,
        since: DateTime<Utc>,
    ) -> Result<Option<FinishedMessage>, Error> {
        let root = self.conversation_id(id)?;
        let last: Option<(String, FinishedMessage)> = self
            .conn
            .query_row(
                "SELECT session_id, event_id, content, created_at,
                    (SELECT agent FROM session WHERE id=session_id) FROM chat_event
                 WHERE role='assistant' AND trim(content) <> '' AND session_id IN (
                    SELECT native_id FROM conversation_member WHERE conversation_id=?1
                    UNION SELECT ?2)
                 ORDER BY created_at DESC, turn_index DESC LIMIT 1",
                [root.as_str(), id],
                |row| {
                    let message = FinishedMessage {
                        id: row.get(1)?,
                        text: row.get(2)?,
                        at: row.get(3)?,
                        agent: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    };
                    Ok((row.get(0)?, message))
                },
            )
            .optional()?;
        let Some((session, message)) = last.filter(|(_, it)| it.at > since) else {
            return Ok(None);
        };
        // While it works, its newest message is only what it said on the way.
        let idle = self.session_state(&session)? == Some(SessionState::Idle);
        Ok(idle.then_some(message))
    }

    /// Reads the last observed activity for incremental parsing.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn session_state(&self, id: &str) -> Result<Option<SessionState>, Error> {
        let state: Option<String> = self
            .conn
            .query_row("SELECT state FROM session WHERE id=?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(state.and_then(|state| match state.as_str() {
            "idle" => Some(SessionState::Idle),
            "thinking" => Some(SessionState::Thinking),
            "tool" => Some(SessionState::Tool),
            "awaiting_approval" => Some(SessionState::AwaitingApproval),
            "error" => Some(SessionState::Error),
            "ended" => Some(SessionState::Ended),
            _ => None,
        }))
    }

    /// Whether a session waits for a limit to come back. Any other error (a refused sign-in, a
    /// server that failed) ended the turn, and the agent takes the next message.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn held_by_limit(&self, session: &Session) -> Result<bool, Error> {
        Ok(session.state == SessionState::Error
            && self.live_inputs(&session.id)?.0.as_deref() != Some("error")
            && !self.quota_reset_ready(&session.id, session.last_event_at)?)
    }

    /// Known API-equivalent spending for a session; missing prices remain unknown.
    /// This is an observed lower bound, suitable for stopping at a threshold, not a billing total.
    ///
    /// # Errors
    /// Returns an error when usage records cannot be read.
    pub fn observed_session_spend(&self, id: &str) -> Result<Option<f64>, Error> {
        Ok(self.conn.query_row(
            "SELECT SUM(cost_usd) FROM usage_record WHERE session_id=?1 AND cost_basis != 'unknown'",
            [id], |row| row.get(0),
        )?)
    }

    /// A session's API-equivalent cost with its trust label, judged as the session list does:
    /// estimated when every usage record has a price, otherwise unknown and no number.
    ///
    /// # Errors
    /// Returns an error when usage records cannot be read.
    pub fn session_cost(&self, id: &str) -> Result<(Option<f64>, TrustLevel), Error> {
        let (records, unpriced, total): (i64, i64, f64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(CASE WHEN cost_basis = 'unknown' THEN 1 ELSE 0 END), 0), COALESCE(SUM(CASE WHEN cost_basis = 'unknown' THEN 0 ELSE cost_usd END), 0.0) FROM usage_record WHERE session_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        Ok(if records == 0 || unpriced > 0 {
            (None, TrustLevel::Unknown)
        } else {
            (Some(total), TrustLevel::Estimated)
        })
    }

    /// The model calls of a session and their tokens. A row has one trust label, `cost_basis`.
    ///
    /// # Errors
    /// Returns an error when usage records cannot be read.
    pub fn session_token_totals(&self, id: &str) -> Result<SessionTokens, Error> {
        let (calls, input, output, weakest): (i64, i64, i64, i64) = self.conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(input_tokens + cache_read_tokens), 0), COALESCE(SUM(output_tokens), 0),
                COALESCE(MIN(CASE cost_basis WHEN 'exact' THEN 3 WHEN 'api' THEN 2 WHEN 'estimated' THEN 1 ELSE 0 END), 0)
             FROM usage_record WHERE session_id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
        Ok(SessionTokens {
            calls: u32::try_from(calls).unwrap_or(u32::MAX),
            input: u64::try_from(input).unwrap_or(0),
            output: u64::try_from(output).unwrap_or(0),
            trust: match weakest {
                3 => TrustLevel::Exact,
                2 => TrustLevel::Api,
                1 => TrustLevel::Estimated,
                _ => TrustLevel::Unknown,
            },
        })
    }

    /// Latest activity kind and tool name, plus the time of the latest user message, for the
    /// chat live state.
    ///
    /// # Errors
    /// Returns an error if the activity or chat tables cannot be read.
    pub fn live_inputs(&self, id: &str) -> Result<LiveInputs, Error> {
        let (kind, tool) = self
            .conn
            .query_row(
                "SELECT kind, tool_name FROM activity_event WHERE session_id=?1 ORDER BY julianday(timestamp) DESC, id DESC LIMIT 1",
                [id],
                |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
            )
            .optional()?
            .unwrap_or((None, None));
        let turn: Option<String> = self.conn.query_row(
            "SELECT MAX(created_at) FROM chat_event WHERE session_id=?1 AND role='user'",
            [id],
            |row| row.get(0),
        )?;
        Ok((kind, tool, turn))
    }

    /// Lists recorded sessions with source state, ordered by latest activity.
    /// Use the paginated ongoing projection for live presence and badge counts.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn list_active_sessions(&self, limit: usize) -> Result<Vec<Session>, Error> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, agent, surface, coalesce((SELECT p.project_id FROM session p WHERE p.id = session.parent_session_id), project_id), parent_session_id, model, title, state, pid, started_at, last_event_at
            FROM session
            WHERE surface <> 'cloud' AND id NOT GLOB 'codex:ctc_*' AND id NOT GLOB 'codex:ctco_*' AND id NOT GLOB 'codex:fc_*' AND id NOT GLOB 'codex:call_*' AND id NOT GLOB 'codex:rs_*' AND id NOT GLOB 'codex:msg_*'
            ORDER BY last_event_at DESC
            LIMIT ?1
            "#,
        )?;

        // `usize::MAX` means every session; a limit too big for SQLite must not shrink to a page.
        let limit_i64 = i64::try_from(limit).unwrap_or(i64::MAX);
        let rows = stmt.query_map(params![limit_i64], session_from_row)?;

        let mut out = Vec::new();
        for r in rows {
            out.extend(r?);
        }
        Ok(out)
    }

    /// The active sessions that could belong to a running Noyce host: the named ids, the hosts'
    /// child processes, and any session active since `since`. Binding a host to its native
    /// session only ever matches these, so a send reads a handful of rows instead of every chat
    /// ever recorded while it holds the database.
    pub fn list_binding_candidates(
        &self,
        ids: &[String],
        pids: &[u32],
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Session>, Error> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, agent, surface, coalesce((SELECT p.project_id FROM session p WHERE p.id = session.parent_session_id), project_id), parent_session_id, model, title, state, pid, started_at, last_event_at
            FROM session
            WHERE surface <> 'cloud' AND id NOT GLOB 'codex:ctc_*' AND id NOT GLOB 'codex:ctco_*' AND id NOT GLOB 'codex:fc_*' AND id NOT GLOB 'codex:call_*' AND id NOT GLOB 'codex:rs_*' AND id NOT GLOB 'codex:msg_*'
              AND (id IN (SELECT value FROM json_each(?1))
                   OR pid IN (SELECT value FROM json_each(?2))
                   OR (?3 IS NOT NULL AND last_event_at >= ?3))
            ORDER BY last_event_at DESC
            "#,
        )?;
        let ids = serde_json::to_string(ids).unwrap_or_else(|_| "[]".into());
        let pids = serde_json::to_string(pids).unwrap_or_else(|_| "[]".into());
        // Stored times are RFC 3339 text in UTC; a minute's margin covers their mixed spellings.
        let since = since.map(|at| (at - chrono::Duration::minutes(1)).to_rfc3339());
        let rows = stmt.query_map(params![ids, pids, since], session_from_row)?;
        let mut out = Vec::new();
        for r in rows {
            out.extend(r?);
        }
        Ok(out)
    }

    /// Records the folder a session itself ran in. Resume and launch use this, never a merged
    /// project's last observed folder.
    ///
    /// # Errors
    /// Returns [`Error`] if the update fails.
    pub fn record_session_cwd(&self, session_id: &str, cwd: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE session SET cwd = ?2 WHERE id = ?1 AND cwd IS NOT ?2",
            params![session_id, cwd],
        )?;
        Ok(())
    }

    /// The folder a session itself ran in, when it is known.
    ///
    /// # Errors
    /// Returns [`Error`] if the lookup fails.
    pub fn session_folder(&self, session_id: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .prepare_cached("SELECT cwd FROM session WHERE id = ?1")?
            .query_row([session_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

    /// Records `cwd` only for a session with no folder yet.
    ///
    /// # Errors
    /// Returns [`Error`] if the update fails.
    pub fn record_missing_session_cwd(&self, session_id: &str, cwd: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE session SET cwd = ?2 WHERE id = ?1 AND cwd IS NULL",
            params![session_id, cwd],
        )?;
        Ok(())
    }

    /// Records the folder seen in a session's log, unless it is a subfolder of the folder already
    /// recorded: an agent that runs `cd docs` is still working in the folder its chat started in,
    /// so the Files tab, links and resume stay rooted there.
    ///
    /// # Errors
    /// Returns [`Error`] if the lookup or update fails.
    pub fn record_observed_session_cwd(&self, session_id: &str, cwd: &str) -> Result<(), Error> {
        let current: Option<String> = self
            .conn
            .query_row(
                "SELECT cwd FROM session WHERE id = ?1",
                params![session_id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        if current.is_some_and(|current| folder_within(cwd, &current)) {
            return Ok(());
        }
        self.record_session_cwd(session_id, cwd)
    }

    /// Moves each Claude Code chat's folder back to the one it started in, from its transcript's
    /// `projects/<encoded>/` directory. Older builds recorded the folder the agent last `cd`-ed
    /// into, so `claude --resume` ran elsewhere and found no conversation. A folder with no match
    /// is taken from a subagent of the chat that does match, else left alone. The saved launch
    /// folder of a conversation Noyce already continued moves with it. Returns rows changed.
    ///
    /// # Errors
    /// Returns [`Error`] if a read or update fails.
    pub fn repair_claude_start_folders(&self) -> Result<usize, Error> {
        // Transcript directory by native id, for main (not subagent) Claude logs.
        let mut folders = std::collections::HashMap::new();
        let files: Vec<String> = self
            .conn
            .prepare(
                "SELECT file_path FROM source_file
                 WHERE file_path LIKE '%projects%.jsonl' AND file_path NOT LIKE '%subagents%'",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<Result<_, _>>()?;
        for file in &files {
            let parts: Vec<&str> = file.split(['/', '\\']).collect();
            if let (Some(at), Some(name)) = (
                parts.iter().rposition(|part| *part == "projects"),
                parts.last().and_then(|name| name.strip_suffix(".jsonl")),
            ) && let Some(dir) = parts.get(at + 1)
            {
                folders.insert(format!("claude-code:{name}"), (*dir).to_owned());
            }
        }
        let rows: Vec<(String, String)> = self
            .conn
            .prepare("SELECT id, cwd FROM session WHERE agent = 'claude-code' AND cwd IS NOT NULL")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let mut changed = 0;
        for (id, cwd) in rows {
            let Some(encoded) = folders.get(&id) else {
                continue;
            };
            let start = match noyce_core::claude_start_folder(&cwd, encoded) {
                Some(start) if start == cwd => continue,
                Some(start) => Some(start.to_owned()),
                None => self
                    .conn
                    .prepare(
                        "SELECT cwd FROM session WHERE parent_session_id = ?1 AND cwd IS NOT NULL",
                    )?
                    .query_map([&id], |r| r.get::<_, String>(0))?
                    .filter_map(Result::ok)
                    .find_map(|child| {
                        noyce_core::claude_start_folder(&child, encoded).map(str::to_owned)
                    }),
            };
            let Some(start) = start else { continue };
            self.record_session_cwd(&id, &start)?;
            self.conn.execute(
                "UPDATE conversation_member SET repo = ?3
                 WHERE conversation_id = ?1 AND agent = 'claude-code' AND repo = ?2",
                params![self.conversation_id(&id)?, cwd, start],
            )?;
            changed += 1;
        }
        Ok(changed)
    }

    /// Sessions that ran in exactly `folder` (separators and case ignored) and started at or
    /// after `since` (RFC 3339, UTC).
    ///
    /// # Errors
    /// Returns [`Error`] if the lookup fails.
    pub fn sessions_started_in_folder(
        &self,
        folder: &str,
        since: &str,
    ) -> Result<Vec<String>, Error> {
        let folder = folder
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_lowercase();
        let mut statement = self.conn.prepare(
            "SELECT id FROM session WHERE rtrim(lower(replace(cwd, '\\', '/')), '/') = ?1 AND started_at >= ?2 ORDER BY started_at",
        )?;
        let ids = statement
            .query_map(params![folder, since], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Gives sessions of `project_id` that have no recorded folder the project's folder. Only valid
    /// before the project is merged: an unmerged project is one folder, so it is each session's own.
    ///
    /// # Errors
    /// Returns [`Error`] if the update fails.
    pub fn backfill_session_cwd(&self, project_id: &str, cwd: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE session SET cwd = ?2 WHERE project_id = ?1 AND cwd IS NULL",
            params![project_id, cwd],
        )?;
        Ok(())
    }

    /// Queries the stored model name for a session if already known.
    #[must_use]
    pub fn get_session_model(&self, session_id: &str) -> Option<String> {
        self.conn
            .query_row(
                "SELECT model FROM session WHERE id = ?1",
                params![session_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .ok()
            .flatten()
            .filter(|m| !m.trim().is_empty())
    }

    /// Returns paginated session list with joined project names and dynamic active status.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn list_sessions_paginated(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        self.list_sessions_filtered(agent_filter, status_filter, None, offset, limit)
    }

    /// Lists sessions with an optional exact local project ID before pagination.
    ///
    /// # Errors
    /// Returns an error on SQLite failure.
    pub fn list_sessions_filtered(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        project_filter: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        self.list_sessions_filtered_with_hosts(
            agent_filter,
            status_filter,
            project_filter,
            &[],
            offset,
            limit,
        )
    }

    /// Lists sessions with optional filtering and live Noyce-hosted native session IDs.
    ///
    /// # Errors
    /// Returns an error on SQLite failure.
    pub fn list_sessions_paginated_with_hosts(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        live_hosted_ids: &[String],
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        self.list_sessions_filtered_with_hosts(
            agent_filter,
            status_filter,
            None,
            live_hosted_ids,
            offset,
            limit,
        )
    }

    /// Lists sessions with an optional exact local project ID and live hosted native session IDs.
    ///
    /// # Errors
    /// Returns an error on SQLite failure.
    pub fn list_sessions_filtered_with_hosts(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        project_filter: Option<&str>,
        live_hosted_ids: &[String],
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        self.list_sessions_filtered_at(
            agent_filter,
            status_filter,
            project_filter,
            live_hosted_ids,
            Utc::now(),
            offset,
            limit,
        )
    }

    /// Lists sessions at a caller-supplied timestamp `now` with live hosted native session IDs.
    ///
    /// # Errors
    /// Returns an error on SQLite failure.
    #[allow(clippy::too_many_arguments)]
    pub fn list_sessions_filtered_at(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        project_filter: Option<&str>,
        live_hosted_ids: &[String],
        now: DateTime<Utc>,
        offset: usize,
        limit: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        self.list_sessions_and_own(
            agent_filter,
            status_filter,
            project_filter,
            live_hosted_ids,
            now,
            offset,
            limit,
            0,
        )
    }

    /// Like [`Self::list_sessions_filtered_at`], and after that page every pinned chat and up to
    /// `own` more chats that were started in Noyce, newest first. Agents run elsewhere can add any
    /// number of sessions; without this they push the person's own chats off the end of the list.
    ///
    /// # Errors
    /// Returns an error on SQLite failure.
    #[allow(clippy::too_many_arguments)]
    pub fn list_sessions_and_own(
        &self,
        agent_filter: Option<&str>,
        status_filter: Option<&str>,
        project_filter: Option<&str>,
        live_hosted_ids: &[String],
        now: DateTime<Utc>,
        offset: usize,
        limit: usize,
        own: usize,
    ) -> Result<(Vec<SessionListItem>, usize), Error> {
        // Without a pinned chat the query is the plain one.
        let has_pins = own > 0
            && self
                .conn
                .prepare_cached(
                    "SELECT EXISTS(SELECT 1 FROM conversation_presentation WHERE pinned = 1)",
                )?
                .query_row([], |row| row.get(0))?;
        let cutoff = (now
            - chrono::Duration::milliseconds(noyce_core::presence::RECENT_ACTIVITY_GRACE_MS))
        .to_rfc3339();
        let stale_cutoff = (now
            - chrono::Duration::milliseconds(noyce_core::presence::APPROVAL_WAIT_LIMIT_MS))
        .to_rfc3339();
        // Open tool/model executions use the shorter limit so counts match presence classification.
        let execution_cutoff = (now
            - chrono::Duration::milliseconds(noyce_core::presence::OPEN_EXECUTION_LIMIT_MS))
        .to_rfc3339();
        let agent = agent_filter
            .filter(|value| !value.is_empty())
            .unwrap_or("all");
        let status = status_filter
            .filter(|value| !value.is_empty())
            .unwrap_or("all");
        // A parent with a live subagent is itself ongoing; this mirrors the child presence rules.
        let child_clause = |approval: &str, exec: &str| {
            format!(
                "(s.state <> 'ended' AND EXISTS (SELECT 1 FROM session c WHERE c.parent_session_id = s.id AND c.id <> s.id AND (c.state = 'awaiting_approval' AND julianday(c.last_event_at) >= julianday({approval}) OR (c.state IN ('thinking','tool') AND julianday(c.last_event_at) >= julianday({exec})))))"
            )
        };
        let hosted_tool_clause = |start_param: usize| {
            if live_hosted_ids.is_empty() {
                "0".to_owned()
            } else {
                let marks = (0..live_hosted_ids.len())
                    .map(|idx| format!("?{}", start_param + idx))
                    .collect::<Vec<_>>()
                    .join(",");
                format!(
                    "{} ({marks}))",
                    "(s.state = 'tool' AND (SELECT kind FROM activity_event ae WHERE ae.session_id = s.id ORDER BY julianday(ae.timestamp) DESC, ae.id DESC LIMIT 1) = 'tool_start' AND s.id IN"
                )
            }
        };
        let child_count = child_clause("?5", "?6");
        let child_page = child_clause("?7", "?8");
        let hosted_tool_count = hosted_tool_clause(7);
        let hosted_tool_page = hosted_tool_clause(9);
        let mut count_params: Vec<rusqlite::types::Value> = vec![
            agent.to_owned().into(),
            status.to_owned().into(),
            cutoff.clone().into(),
            project_filter.map(str::to_owned).into(),
            stale_cutoff.clone().into(),
            execution_cutoff.clone().into(),
        ];
        count_params.extend(live_hosted_ids.iter().cloned().map(Into::into));
        let total_count: i64 = self.conn.query_row(
            &format!(r#"SELECT COUNT(*) FROM session s
               WHERE (?4 IS NULL OR s.project_id = ?4) AND s.surface <> 'cloud' AND s.parent_session_id IS NULL AND s.id NOT IN ({PRIVATE_CHATS}) AND s.id NOT GLOB 'codex:ctc_*' AND s.id NOT GLOB 'codex:ctco_*' AND s.id NOT GLOB 'codex:fc_*' AND s.id NOT GLOB 'codex:call_*' AND s.id NOT GLOB 'codex:rs_*' AND s.id NOT GLOB 'codex:msg_*' AND NOT EXISTS (SELECT 1 FROM hidden_conversation hc WHERE hc.id = s.id) AND (?1 = 'all' OR s.agent = ?1)
                 AND (?2 = 'all'
                   OR (?2 = 'ended' AND s.state = 'ended')
                   OR (?2 = 'awaiting_approval' AND s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?5))
                   OR (?2 = 'ongoing' AND ({child_count} OR {hosted_tool_count} OR (s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?5) OR (s.state IN ('thinking','tool') AND julianday(s.last_event_at) >= julianday(?6))) OR (s.state = 'idle' AND julianday(s.last_event_at) >= julianday(?3))))
                   OR (?2 = 'active' AND ({child_count} OR {hosted_tool_count} OR s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?5) OR (s.state IN ('thinking','tool') AND julianday(s.last_event_at) >= julianday(?6))))
                   OR (?2 = 'idle' AND s.state = 'idle'))"#),
            rusqlite::params_from_iter(count_params),
            |row| row.get(0),
        )?;
        let matching = |from: &str| {
            format!(
                r#"
                SELECT s.*, p.name AS project_name,
                    CASE WHEN ({child_page} OR {hosted_tool_page} OR s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?7) OR (s.state IN ('thinking','tool') AND julianday(s.last_event_at) >= julianday(?8))) THEN 1 ELSE 0 END AS active_rank
                FROM {from} p ON s.project_id = p.id
                WHERE (?4 IS NULL OR s.project_id = ?4) AND s.surface <> 'cloud' AND s.parent_session_id IS NULL AND s.id NOT IN private_chats AND s.id NOT GLOB 'codex:ctc_*' AND s.id NOT GLOB 'codex:ctco_*' AND s.id NOT GLOB 'codex:fc_*' AND s.id NOT GLOB 'codex:call_*' AND s.id NOT GLOB 'codex:rs_*' AND s.id NOT GLOB 'codex:msg_*' AND NOT EXISTS (SELECT 1 FROM hidden_conversation hc WHERE hc.id = s.id) AND (?1 = 'all' OR s.agent = ?1)
                  AND (?2 = 'all'
                    OR (?2 = 'ended' AND s.state = 'ended')
                   OR (?2 = 'awaiting_approval' AND s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?7))
                   OR (?2 = 'ongoing' AND ({child_page} OR {hosted_tool_page} OR (s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?7) OR (s.state IN ('thinking','tool') AND julianday(s.last_event_at) >= julianday(?8))) OR (s.state = 'idle' AND julianday(s.last_event_at) >= julianday(?3))))
                   OR (?2 = 'active' AND ({child_page} OR {hosted_tool_page} OR s.state = 'awaiting_approval' AND julianday(s.last_event_at) >= julianday(?7) OR (s.state IN ('thinking','tool') AND julianday(s.last_event_at) >= julianday(?8))))
                    OR (?2 = 'idle' AND s.state = 'idle'))"#
            )
        };
        // Pinned chats are read by their ids, and left out of the person's own chats by the lookup
        // every row has there anyway, so they never cause another pass over all chats. CROSS JOIN
        // makes SQLite start from the pins; left to choose, it walks through every chat.
        let by_pin = matching("pinned k CROSS JOIN session s ON s.id = k.id CROSS JOIN project");
        let matching = matching("session s JOIN project");
        let (pinned, pinned_rows, or_pinned) = if has_pins {
            (
                format!("pinned AS MATERIALIZED ({}),", crate::tidy::PINNED_SESSIONS),
                format!("UNION ALL {by_pin} AND s.id NOT IN (SELECT id FROM newest)"),
                "UNION ALL SELECT id FROM pinned",
            )
        } else {
            (String::new(), String::new(), "")
        };
        let own_rows = if own == 0 {
            String::new()
        } else {
            format!(
                "UNION ALL SELECT * FROM (SELECT * FROM matching m WHERE m.id NOT IN (SELECT id FROM newest {or_pinned})
                    AND m.id IN (SELECT native_id FROM conversation_member WHERE agent IS NOT NULL AND repo IS NOT NULL
                        UNION ALL SELECT host_id FROM conversation_member WHERE agent IS NOT NULL AND repo IS NOT NULL)
                    ORDER BY m.last_event_at DESC LIMIT {own})"
            )
        };
        let mut stmt = self.conn.prepare(
            &format!(r#"
            WITH private_chats AS MATERIALIZED ({PRIVATE_CHATS}), matching AS MATERIALIZED (
                {matching}
            ), newest AS (
                SELECT * FROM matching ORDER BY active_rank DESC, last_event_at DESC LIMIT ?5 OFFSET ?6
            ), {pinned} page AS MATERIALIZED (
                SELECT * FROM newest {pinned_rows} {own_rows}
            ), sums AS (
                -- Added up before the join: grouping the joined rows sorts every wide chat row once per usage record.
                SELECT session_id, SUM(input_tokens) AS input_tokens, SUM(output_tokens) AS output_tokens,
                    SUM(CASE WHEN cost_basis = 'unknown' THEN 0 ELSE cost_usd END) AS cost_usd,
                    SUM(cache_read_tokens) AS cache_read, SUM(cache_write_5m_tokens + cache_write_1h_tokens) AS cache_write,
                    MAX(context_window) AS context_window, COUNT(*) AS records,
                    SUM(CASE WHEN cost_basis = 'unknown' THEN 1 ELSE 0 END) AS unpriced
                FROM usage_record WHERE session_id IN (SELECT id FROM page) GROUP BY session_id
            )
            SELECT
                s.id, s.agent, s.surface, s.project_name, s.model, s.state, s.started_at, s.last_event_at,
                COALESCE(u.input_tokens, 0),
                COALESCE(u.output_tokens, 0),
                COALESCE(u.cost_usd, 0.0),
                COALESCE(u.cache_read, 0),
                COALESCE(
                    -- Codex rows written before the adapter fix stored cumulative context here.
                    (SELECT CASE WHEN s.agent = 'codex' THEN u2.input_tokens + u2.output_tokens ELSE u2.context_tokens END
                     FROM usage_record u2 WHERE u2.session_id = s.id ORDER BY u2.rowid DESC LIMIT 1),
                    0
                ),
                COALESCE(
                    (SELECT u2.context_window FROM usage_record u2 WHERE u2.session_id = s.id ORDER BY u2.rowid DESC LIMIT 1),
                    u.context_window
                ),
                s.title,
                COALESCE(u.records, 0),
                u.unpriced,
                COALESCE(u.input_tokens + u.output_tokens + CASE WHEN s.agent IN ('codex', 'gemini-cli') THEN 0
                    ELSE u.cache_read + u.cache_write END, 0),
                (SELECT kind FROM activity_event ae WHERE ae.session_id = s.id ORDER BY julianday(ae.timestamp) DESC, ae.id DESC LIMIT 1),
                s.parent_session_id,
                (SELECT tool_name FROM activity_event ae WHERE ae.session_id = s.id ORDER BY julianday(ae.timestamp) DESC, ae.id DESC LIMIT 1),
                (SELECT MAX(ce.created_at) FROM chat_event ce WHERE ce.session_id = s.id AND ce.role = 'user'),
                s.project_id,
                (SELECT COALESCE(x.cwd, CASE WHEN p.canonical_key = '/unknown' OR p.canonical_key LIKE 'scratch/%' THEN NULL ELSE p.repo_root END)
                 FROM session x LEFT JOIN project p ON p.id = x.project_id WHERE x.id = s.id)
            FROM page s
            LEFT JOIN sums u ON s.id = u.session_id
            ORDER BY s.active_rank DESC, s.last_event_at DESC
            "#),
        )?;

        let mut page_params: Vec<rusqlite::types::Value> = vec![
            agent.to_owned().into(),
            status.to_owned().into(),
            cutoff.into(),
            project_filter.map(str::to_owned).into(),
            (limit as i64).into(),
            (offset as i64).into(),
            stale_cutoff.into(),
            execution_cutoff.into(),
        ];
        page_params.extend(live_hosted_ids.iter().cloned().map(Into::into));
        let rows = stmt.query_map(rusqlite::params_from_iter(page_params), |row| {
            let id: String = row.get(0)?;
            let agent: String = row.get(1)?;
            let surface: String = row.get(2)?;
            let project_name: String = row.get(3)?;
            let raw_model: Option<String> = row.get(4)?;
            let state_str: String = row.get(5)?;
            let started_at: String = row.get(6)?;
            let last_event_at_str: String = row.get(7)?;
            let input_tokens: i64 = row.get(8)?;
            let output_tokens: i64 = row.get(9)?;
            let total_cost_usd: f64 = row.get(10)?;
            let cache_read_tokens: i64 = row.get(11)?;
            let context_tokens: i64 = row.get(12)?;
            let context_window: Option<i64> = row.get(13)?;
            let title: Option<String> = row.get(14)?;
            let usage_count: i64 = row.get(15)?;
            let unknown_pricing: Option<i64> = row.get(16)?;

            let age = DateTime::parse_from_rfc3339(&last_event_at_str)
                .ok()
                .map(|date| (now - date.with_timezone(&Utc)).num_milliseconds());
            let latest_kind: Option<String> = row.get(18)?;
            let open_execution = matches!(
                (state_str.as_str(), latest_kind.as_deref()),
                ("thinking", Some("prompt")) | ("tool", Some("tool_start"))
            );
            let host_alive = live_hosted_ids.iter().any(|live_id| live_id == &id);
            let latest_tool: Option<String> = row.get(20)?;
            let turn_started_at: Option<String> = row.get(21)?;
            let presence = noyce_core::presence::classify_presence_with_host(
                &state_str,
                age,
                open_execution,
                host_alive,
            );
            let is_ongoing = presence.is_ongoing();
            let is_active = presence.is_active();
            let live = noyce_core::presence::live_status(
                presence,
                &state_str,
                host_alive,
                host_alive,
                latest_tool.as_deref(),
            );
            let state = if presence == noyce_core::presence::SessionPresence::Inactive
                && matches!(state_str.as_str(), "thinking" | "tool")
            {
                "unknown".to_owned()
            } else {
                state_str
            };

            let model = match raw_model {
                Some(ref m) if m.contains("MODEL_PLACEHOLDER") => "Unspecified".to_owned(),
                Some(m) if !m.trim().is_empty() => m,
                _ => "Unspecified".to_owned(),
            };

            Ok(SessionListItem {
                priced_turns: (usage_count - unknown_pricing.unwrap_or(0)).max(0) as u64,
                unpriced_turns: unknown_pricing.unwrap_or(0).max(0) as u64,
                total_tokens: if usage_count > 0 {
                    Some(row.get::<_, i64>(17)?.max(0) as u64)
                } else {
                    None
                },
                context_fill_pct: context_window
                    .filter(|window| *window > 0)
                    .filter(|_| usage_count > 0)
                    .map(|window| {
                        (context_tokens.max(0) as f64 / window as f64 * 100.0).clamp(0.0, 100.0)
                    }),
                surface_label: noyce_core::surface_label(&agent, &surface).map(str::to_owned),
                id,
                agent,
                surface: surface.clone(),
                project_name,
                project_id: row.get(22)?,
                model,
                state,
                state_label: None,
                is_active,
                is_ongoing,
                presence,
                home_group: Some(presence.home_group()),
                turn_started_at: (live.state == noyce_core::presence::LiveState::Working)
                    .then_some(turn_started_at)
                    .flatten(),
                live: Some(live),
                started_at,
                last_event_at: last_event_at_str,
                input_tokens: input_tokens.max(0) as u64,
                output_tokens: output_tokens.max(0) as u64,
                cache_read_tokens: cache_read_tokens.max(0) as u64,
                context_tokens: context_tokens.max(0) as u64,
                context_window: context_window.map(|w| w.max(0) as u64),
                total_cost_usd,
                title,
                parent_session_id: row.get(19)?,
                device_name: None,
                repo_path: row.get(23)?,
                usage_available: true,
                cost_basis: if usage_count == 0 || unknown_pricing.unwrap_or(0) > 0 {
                    TrustLevel::Unknown
                } else {
                    TrustLevel::Estimated
                },
                subagent_count: 0,
                subagents_ongoing: 0,
                subagents: Vec::new(),
            })
        })?;

        let mut filtered = Vec::new();
        for r in rows {
            filtered.push(r?);
        }
        self.attach_subagents(&mut filtered, now)?;
        Ok((filtered, total_count.max(0) as usize))
    }

    /// Nests each session's subagents and lifts a parent with a live subagent into the
    /// ongoing groups, since the parent's own log is quiet while a subagent works.
    pub(crate) fn attach_subagents(
        &self,
        items: &mut [SessionListItem],
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        use noyce_core::presence::{HomeGroup, SessionPresence, classify_presence};
        if items.is_empty() {
            return Ok(());
        }
        // A chat that went on with another agent or session keeps the subagents of the ones before:
        // each parent is mapped to the newest member listed here.
        let mut owners: std::collections::HashMap<String, String> = items
            .iter()
            .map(|item| (item.id.clone(), item.id.clone()))
            .collect();
        {
            let marks = (1..=items.len())
                .map(|n| format!("?{n}"))
                .collect::<Vec<_>>()
                .join(",");
            let mut stmt = self.conn.prepare(&format!(
                "SELECT o.native_id, m.native_id, m.position FROM conversation_member m
                    JOIN conversation_member o ON o.conversation_id = m.conversation_id
                    WHERE m.native_id IN ({marks}) AND o.native_id IS NOT NULL
                 UNION ALL
                 SELECT a.native_id, m.native_id, m.position FROM conversation_member m
                    JOIN conversation_native_alias a ON a.conversation_id = m.conversation_id
                    WHERE m.native_id IN ({marks})
                 ORDER BY 3"
            ))?;
            let members = stmt.query_map(
                rusqlite::params_from_iter(items.iter().map(|item| item.id.as_str())),
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            for member in members {
                let (parent, owner) = member?;
                owners.insert(parent, owner);
            }
        }
        let left = self.left_members()?;
        let marks = vec!["?"; owners.len()].join(",");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT s.parent_session_id, s.id, s.title, s.model, s.state, s.started_at, s.last_event_at,
                (SELECT kind FROM activity_event ae WHERE ae.session_id = s.id ORDER BY julianday(ae.timestamp) DESC, ae.id DESC LIMIT 1),
                s.agent
             FROM session s
             WHERE s.parent_session_id IN ({marks}) AND s.id <> s.parent_session_id
             ORDER BY julianday(s.last_event_at) DESC"
        ))?;
        let ended_parents: std::collections::HashSet<String> = items
            .iter()
            .filter(|item| item.state == "ended")
            .map(|item| item.id.clone())
            .collect();
        let rows = stmt.query_map(rusqlite::params_from_iter(owners.keys()), |row| {
            let parent: String = row.get(0)?;
            let agent: String = row.get(8)?;
            let owner = owners.get(&parent).unwrap_or(&parent).clone();
            let state: String = row.get(4)?;
            let last_event_at: String = row.get(6)?;
            let latest_kind: Option<String> = row.get(7)?;
            let age = DateTime::parse_from_rfc3339(&last_event_at)
                .ok()
                .map(|date| (now - date.with_timezone(&Utc)).num_milliseconds());
            let open_execution = matches!(
                (state.as_str(), latest_kind.as_deref()),
                ("thinking", Some("prompt")) | ("tool", Some("tool_start"))
            );
            let raw_presence = classify_presence(&state, age, open_execution);
            // Those of an agent the chat left ended with it.
            let parent_ended = ended_parents.contains(&owner) || left.contains(&parent);
            let presence = if parent_ended && raw_presence.is_ongoing() {
                SessionPresence::Inactive
            } else {
                raw_presence
            };
            let stale_open = presence == SessionPresence::Inactive
                && matches!(state.as_str(), "thinking" | "tool");
            let model: Option<String> = row.get(3)?;
            let live = if parent_ended && raw_presence.is_active() {
                noyce_core::presence::LiveStatus {
                    state: noyce_core::presence::LiveState::Stopped,
                    basis: noyce_core::TrustLevel::Estimated,
                    step: String::new(),
                }
            } else {
                noyce_core::presence::live_status(presence, &state, false, false, None)
            };
            Ok((
                owner,
                SubagentItem {
                    id: row.get(1)?,
                    agent,
                    title: row.get(2)?,
                    name: String::new(),
                    model: model
                        .filter(|m| !m.trim().is_empty() && !m.contains("MODEL_PLACEHOLDER"))
                        .unwrap_or_else(|| "Unspecified".to_owned()),
                    live: Some(live),
                    state: if stale_open {
                        "unknown".to_owned()
                    } else {
                        state
                    },
                    presence,
                    is_active: presence.is_active(),
                    is_ongoing: presence.is_ongoing(),
                    home_group: presence.home_group(),
                    started_at: row.get(5)?,
                    last_event_at,
                },
            ))
        })?;
        let mut running_children: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for row in rows {
            let (parent, child) = row?;
            let Some(item) = items.iter_mut().find(|item| item.id == parent) else {
                continue;
            };
            item.subagent_count += 1;
            item.subagents_ongoing += usize::from(child.is_ongoing);
            running_children
                .entry(item.id.clone())
                .and_modify(|count| *count += usize::from(child.is_active))
                .or_insert_with(|| usize::from(child.is_active));
            if item.subagents.len() < SUBAGENT_LIST_LIMIT {
                item.subagents.push(child);
            }
        }
        for item in items.iter_mut() {
            // Names count from the oldest sibling so `Subagent N` stays stable as new ones start.
            let mut order: Vec<usize> = (0..item.subagents.len()).collect();
            order.sort_by(|a, b| {
                item.subagents[*a]
                    .started_at
                    .cmp(&item.subagents[*b].started_at)
                    .then_with(|| item.subagents[*a].id.cmp(&item.subagents[*b].id))
            });
            for (ordinal, index) in order.into_iter().enumerate() {
                let child = &mut item.subagents[index];
                child.name =
                    noyce_core::subagent::subagent_name(child.title.as_deref(), ordinal + 1);
            }
            let running = running_children.get(&item.id).copied().unwrap_or(0);
            if running > 0 && item.state != "awaiting_approval" && item.state != "ended" {
                // An ended turn wins: the agent waits at its prompt while background subagents run.
                item.state_label = Some(if item.state == "idle" {
                    noyce_core::subagent::idle_label(running)
                } else {
                    noyce_core::subagent::working_label(running)
                });
            }
        }
        for item in items
            .iter_mut()
            .filter(|item| !item.is_active && item.state != "ended")
        {
            let children_live = running_children.get(&item.id).copied().unwrap_or(0) > 0;
            if children_live || item.subagents_ongoing > 0 {
                // Only a parent whose turn has not ended is working for its subagents.
                let live = children_live && item.state != "idle";
                item.presence = if live {
                    SessionPresence::Running
                } else {
                    SessionPresence::RecentlyIdle
                };
                item.is_ongoing = true;
                item.is_active = live;
                item.home_group = Some(HomeGroup::Running);
                if live {
                    // The parent's log is quiet while a subagent works: inferred, not observed.
                    item.live = Some(noyce_core::presence::LiveStatus {
                        state: noyce_core::presence::LiveState::Working,
                        basis: noyce_core::TrustLevel::Estimated,
                        step: "Running a subagent".to_owned(),
                    });
                }
                if item.state == "unknown" {
                    "idle".clone_into(&mut item.state);
                }
            }
        }
        Ok(())
    }

    /// Returns the session PID and project root path for focus dispatch (`SPEC §3.13`).
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn get_session_focus_target(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionFocusTarget>, Error> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT s.pid,
                COALESCE(s.cwd, CASE WHEN p.canonical_key = '/unknown' OR p.canonical_key LIKE 'scratch/%' THEN NULL ELSE p.repo_root END),
                s.agent, s.surface
            FROM session s
            LEFT JOIN project p ON s.project_id = p.id
            WHERE s.id = ?1
            LIMIT 1
            "#,
        )?;
        let row = stmt
            .query_row(params![session_id], |r| {
                let pid: Option<i64> = r.get(0)?;
                let repo_root: Option<String> = r.get(1)?;
                Ok(SessionFocusTarget {
                    agent: r.get(2)?,
                    surface: r.get(3)?,
                    pid: pid.map(|p| p as u32),
                    repo_root,
                })
            })
            .optional()?;
        Ok(row)
    }
}

/// One `session` row in the column order the session lists select; unknown agents read as none.
fn session_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Option<Session>> {
    let agent_str: String = row.get(1)?;
    // Rows from unknown or removed agents stay stored but are never relabeled.
    let Some(agent) = AgentId::parse(&agent_str) else {
        return Ok(None);
    };
    let surface_str: String = row.get(2)?;
    let surface = match surface_str.as_str() {
        "ide" => Surface::Ide,
        "desktop_app" => Surface::DesktopApp,
        _ => Surface::Cli,
    };
    let state_str: String = row.get(7)?;
    let raw_state = match state_str.as_str() {
        "thinking" => SessionState::Thinking,
        "tool" => SessionState::Tool,
        "awaiting_approval" => SessionState::AwaitingApproval,
        "error" => SessionState::Error,
        "ended" => SessionState::Ended,
        _ => SessionState::Idle,
    };
    let s_at_str: String = row.get(9)?;
    let l_at_str: String = row.get(10)?;
    let started_at = DateTime::parse_from_rfc3339(&s_at_str)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());
    let last_event_at = DateTime::parse_from_rfc3339(&l_at_str)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    let state = raw_state;
    let raw_model: Option<String> = row.get(5)?;
    let model = match raw_model {
        Some(ref model) if model.contains("MODEL_PLACEHOLDER") => None,
        other => other,
    };

    Ok(Some(Session {
        id: row.get(0)?,
        agent,
        surface,
        project_id: row.get(3)?,
        parent_session_id: row.get(4)?,
        model,
        title: row.get(6)?,
        state,
        pid: row.get(8)?,
        started_at,
        last_event_at,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::{Database, SourceCheckpoint};
    use chrono::Utc;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface, TrustLevel, UsageRecord};

    #[test]
    fn binding_candidates_are_named_owned_or_recent_sessions_only() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','/w','w');
                 INSERT INTO session(id,agent,surface,project_id,state,pid,started_at,last_event_at) VALUES
                   ('codex:named','codex','cli','p','idle',NULL,'2026-01-01T00:00:00+00:00','2026-01-01T00:00:00+00:00'),
                   ('codex:child','codex','cli','p','idle',4242,'2026-01-01T00:00:00+00:00','2026-01-01T00:00:00+00:00'),
                   ('codex:recent','codex','cli','p','idle',NULL,'2026-12-16T10:00:00+00:00','2026-12-16T10:00:05Z'),
                   ('codex:old','codex','cli','p','idle',7,'2026-01-01T00:00:00+00:00','2026-01-01T00:00:00+00:00');",
            )
            .expect("seed");
        let since = chrono::DateTime::parse_from_rfc3339("2026-12-16T10:00:00+00:00")
            .expect("time")
            .with_timezone(&Utc);
        let mut ids: Vec<String> = db
            .list_binding_candidates(&["codex:named".into()], &[4242], Some(since))
            .expect("candidates")
            .into_iter()
            .map(|session| session.id)
            .collect();
        ids.sort();
        assert_eq!(ids, ["codex:child", "codex:named", "codex:recent"]);
        // No live host: only the named sessions.
        let named = db
            .list_binding_candidates(&["codex:old".into()], &[], None)
            .expect("named");
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].id, "codex:old");
    }

    #[test]
    fn session_token_totals_sums_and_counts() {
        let db = Database::open_in_memory().expect("db");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','/w','w');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES
                   ('codex:a','codex','cli','p','idle','2026-12-16T10:00:00Z','2026-12-16T10:00:00Z'),
                   ('codex:b','codex','cli','p','idle','2026-12-16T10:00:00Z','2026-12-16T10:00:00Z');",
            )
            .expect("seed");
        let add = |key: &str, session: &str, input: i64, cached: i64, output: i64, basis: &str| {
            db.conn
                .execute(
                    "INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
                     VALUES (?1,?2,'2026-12-16T10:00:00Z','m',?3,?4,0,?5,7,0,0,0,0,?6,'v')",
                    params![key, session, input, output, cached, basis],
                )
                .expect("usage");
        };
        add("1", "codex:a", 100, 0, 10, "exact");
        add("2", "codex:a", 20, 100, 5, "estimated");
        add("3", "codex:a", 30, 120, 1, "api");
        add("4", "codex:b", 9, 9, 9, "unknown");
        let totals = |id| db.session_token_totals(id).expect("totals");
        assert_eq!(
            totals("codex:a"),
            SessionTokens {
                calls: 3,
                input: 370,
                output: 16,
                trust: TrustLevel::Estimated
            }
        );
        assert_eq!(totals("codex:b").trust, TrustLevel::Unknown);
        let none = totals("codex:missing");
        assert_eq!((none.calls, none.trust), (0, TrustLevel::Unknown));
    }

    #[test]
    fn unresolved_tool_step_is_running_only_within_ten_minutes() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        let session = |name: &str, age: chrono::Duration| Session {
            id: format!("antigravity:{name}"),
            agent: AgentId::Antigravity,
            surface: Surface::Ide,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Tool,
            pid: None,
            started_at: now - age,
            last_event_at: now - age,
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            &[
                session("recent", chrono::Duration::minutes(5)),
                session("stalled", chrono::Duration::minutes(60)),
                session("abandoned", chrono::Duration::hours(13)),
            ],
            &[],
            &[],
            &[],
            &SourceCheckpoint {
                file_path: "fixture".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: now,
            },
        )
        .expect("sessions");
        for (name, age) in [("recent", 5), ("stalled", 60), ("abandoned", 13 * 60)] {
            db.conn
                .execute(
                    "INSERT INTO activity_event(session_id,timestamp,kind) VALUES (?1,?2,'tool_start')",
                    rusqlite::params![
                        format!("antigravity:{name}"),
                        (now - chrono::Duration::minutes(age)).to_rfc3339()
                    ],
                )
                .expect("activity");
        }
        let (rows, count) = db
            .list_sessions_paginated(None, Some("ongoing"), 0, 10)
            .expect("ongoing");
        assert_eq!(
            count, 1,
            "count must match the presence rules the list uses"
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "antigravity:recent");
    }

    #[test]
    fn unbounded_active_session_list_returns_every_session() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        let sessions: Vec<Session> = (0..60)
            .map(|i| Session {
                id: format!("claude-code:s{i}"),
                agent: AgentId::ClaudeCode,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: None,
                state: SessionState::Idle,
                pid: None,
                started_at: now - chrono::Duration::minutes(i),
                last_event_at: now - chrono::Duration::minutes(i),
            })
            .collect();
        commit_sessions(&mut db, &project, &sessions);
        assert_eq!(db.list_active_sessions(usize::MAX).expect("all").len(), 60);
        assert_eq!(db.list_active_sessions(10).expect("page").len(), 10);
    }

    fn commit_sessions(db: &mut Database, project: &Project, sessions: &[Session]) {
        db.commit_batch(
            std::slice::from_ref(project),
            sessions,
            &[],
            &[],
            &[],
            &SourceCheckpoint {
                file_path: "fixture".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: Utc::now(),
            },
        )
        .expect("sessions");
    }

    #[test]
    fn live_subagent_makes_a_quiet_parent_ongoing_and_nests_under_it() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        let session = |id: &str, parent: Option<&str>, state: SessionState, minutes: i64| Session {
            id: format!("claude-code:{id}"),
            agent: AgentId::ClaudeCode,
            surface: Surface::DesktopApp,
            project_id: project.id.clone(),
            parent_session_id: parent.map(|p| format!("claude-code:{p}")),
            model: None,
            title: None,
            state,
            pid: None,
            started_at: now - chrono::Duration::minutes(minutes),
            last_event_at: now - chrono::Duration::minutes(minutes),
        };
        commit_sessions(
            &mut db,
            &project,
            &[
                // A foreground subagent: the parent's own tool call is open and its log is quiet.
                session("quiet", None, SessionState::Tool, 20),
                session("quiet-sub", Some("quiet"), SessionState::Tool, 1),
                session("done", None, SessionState::Idle, 45),
                session("done-sub", Some("done"), SessionState::Idle, 40),
            ],
        );
        db.conn
            .execute(
                "INSERT INTO activity_event(session_id,timestamp,kind) VALUES ('claude-code:quiet-sub',?1,'tool_start')",
                rusqlite::params![(now - chrono::Duration::minutes(1)).to_rfc3339()],
            )
            .expect("activity");
        let (rows, count) = db
            .list_sessions_paginated(None, Some("ongoing"), 0, 10)
            .expect("ongoing");
        assert_eq!(
            (count, rows.len()),
            (1, 1),
            "only the parent with a live subagent"
        );

        let other = Project::from_origin(None, "/other", None);
        commit_sessions(&mut db, &other, &[]);
        db.conn
            .execute(
                "UPDATE session SET project_id = ?1 WHERE id = 'claude-code:quiet-sub'",
                [&other.id],
            )
            .expect("set child project");
        let sessions = db.list_active_sessions(10).expect("sessions");
        let child = sessions
            .iter()
            .find(|s| s.id == "claude-code:quiet-sub")
            .expect("child");
        assert_eq!(
            child.parent_session_id.as_deref(),
            Some("claude-code:quiet")
        );
        assert_eq!(child.project_id, project.id);
        let quiet = &rows[0];
        assert_eq!(quiet.id, "claude-code:quiet");
        assert!(quiet.is_active && quiet.is_ongoing);
        assert_eq!(
            serde_json::to_value(&quiet.subagents[0]).expect("serialize")["live"]["state"],
            "working"
        );
        assert_eq!(
            quiet.home_group,
            Some(noyce_core::presence::HomeGroup::Running)
        );
        assert_eq!((quiet.subagent_count, quiet.subagents_ongoing), (1, 1));
        assert_eq!(quiet.subagents[0].id, "claude-code:quiet-sub");
        assert_eq!(quiet.subagents[0].name, "Subagent 1");
        assert_eq!(
            quiet.state_label.as_deref(),
            Some("Working · 1 subagent running"),
            "a parent quiet on a foreground subagent reflects its running child"
        );
        let (all, total) = db.list_sessions_paginated(None, None, 0, 10).expect("all");
        assert_eq!(total, 2, "subagents are nested, never top-level rows");
        let done = all
            .iter()
            .find(|row| row.id == "claude-code:done")
            .expect("done");
        assert!(!done.is_ongoing);
        assert_eq!(done.state_label, None, "no running child, no rollup");
        assert_eq!((done.subagent_count, done.subagents_ongoing), (1, 0));
    }

    /// Claude Code ends its turn and waits at its prompt while background subagents run
    /// ("Waiting for 4 background agents to finish"); Codex and Antigravity can do the same.
    /// The parent's own turn end wins: it is idle and takes messages, its children still show.
    #[test]
    fn a_parent_whose_turn_ended_stays_idle_while_background_subagents_run() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        for agent in [
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
        ] {
            let id = |name: &str| format!("{}:{name}", agent.as_str());
            let session = |name: &str, parent: Option<&str>, state: SessionState| Session {
                id: id(name),
                agent,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: parent.map(id),
                model: None,
                title: None,
                state,
                pid: None,
                started_at: now - chrono::Duration::minutes(2),
                last_event_at: now - chrono::Duration::minutes(1),
            };
            commit_sessions(
                &mut db,
                &project,
                &[
                    session("waiting", None, SessionState::Idle),
                    session("bg-1", Some("waiting"), SessionState::Tool),
                    session("bg-2", Some("waiting"), SessionState::Thinking),
                ],
            );
        }
        let (rows, _) = db.list_sessions_paginated(None, None, 0, 10).expect("rows");
        assert_eq!(rows.len(), 4);
        for parent in &rows {
            assert_eq!(parent.subagents_ongoing, 2, "{}", parent.id);
            assert!(
                parent.is_ongoing,
                "{}: background work keeps it listed",
                parent.id
            );
            assert!(!parent.is_active, "{}: its turn ended", parent.id);
            assert_eq!(
                parent.live.as_ref().map(|live| live.state),
                Some(noyce_core::presence::LiveState::Idle),
                "{}",
                parent.id
            );
            assert_eq!(
                parent.state_label.as_deref(),
                Some("Idle · 2 subagents running"),
                "{}",
                parent.id
            );
            assert_eq!(parent.state, "idle");
        }
    }

    #[test]
    fn stale_subagents_and_ended_parents_report_zero_ongoing_across_providers() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        let stale_at = now
            - chrono::Duration::milliseconds(noyce_core::presence::OPEN_EXECUTION_LIMIT_MS + 1_000);
        let fresh_at = now - chrono::Duration::minutes(1);
        for agent in [
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
        ] {
            let id = |name: &str| format!("{}:{name}", agent.as_str());
            let session =
                |name: &str,
                 parent: Option<&str>,
                 state: SessionState,
                 last_event_at: chrono::DateTime<Utc>| Session {
                    id: id(name),
                    agent,
                    surface: Surface::Cli,
                    project_id: project.id.clone(),
                    parent_session_id: parent.map(id),
                    model: None,
                    title: None,
                    state,
                    pid: None,
                    started_at: stale_at - chrono::Duration::minutes(5),
                    last_event_at,
                };
            commit_sessions(
                &mut db,
                &project,
                &[
                    session("idle-parent", None, SessionState::Idle, fresh_at),
                    session(
                        "stale-tool",
                        Some("idle-parent"),
                        SessionState::Tool,
                        stale_at,
                    ),
                    session(
                        "stale-thinking",
                        Some("idle-parent"),
                        SessionState::Thinking,
                        stale_at,
                    ),
                    session("ended-parent", None, SessionState::Ended, fresh_at),
                    session(
                        "dangling-child",
                        Some("ended-parent"),
                        SessionState::Tool,
                        fresh_at,
                    ),
                ],
            );
        }

        let (all, total) = db.list_sessions_paginated(None, None, 0, 20).expect("all");
        assert_eq!(total, 8);
        for parent in &all {
            assert_eq!(parent.subagents_ongoing, 0, "{}", parent.id);
            assert!(!parent.is_active, "{}", parent.id);
            assert!(parent.state_label.is_none(), "{}", parent.id);
            if parent.id.ends_with("ended-parent") {
                assert!(!parent.is_ongoing, "{}", parent.id);
                assert_eq!(parent.state, "ended", "{}", parent.id);
                assert_eq!(
                    parent.subagents[0].live.as_ref().map(|live| live.state),
                    Some(noyce_core::presence::LiveState::Stopped),
                    "{}",
                    parent.id
                );
            }
        }

        let (ongoing, ongoing_total) = db
            .list_sessions_paginated(None, Some("ongoing"), 0, 20)
            .expect("ongoing");
        assert!(
            ongoing.iter().all(|row| !row.id.ends_with("ended-parent")),
            "ended parents must not appear in ongoing"
        );
        assert!(
            ongoing_total <= 4,
            "only recently idle parents qualify, never ended parents or dead subagents"
        );
        let (_, active_total) = db
            .list_sessions_paginated(None, Some("active"), 0, 20)
            .expect("active");
        assert_eq!(active_total, 0);
    }

    #[test]
    fn a_later_chunk_without_a_host_marker_keeps_the_desktop_surface() {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/w", None);
        let now = Utc::now();
        let session = |surface: Surface| Session {
            id: "claude-code:s".into(),
            agent: AgentId::ClaudeCode,
            surface,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        commit_sessions(&mut db, &project, &[session(Surface::Cli)]);
        commit_sessions(&mut db, &project, &[session(Surface::DesktopApp)]);
        commit_sessions(&mut db, &project, &[session(Surface::Cli)]);
        let (rows, _) = db.list_sessions_paginated(None, None, 0, 10).expect("rows");
        assert_eq!(rows[0].surface, "desktop_app");
    }

    #[test]
    fn deleted_chats_leave_every_list_and_stay_gone_after_a_rescan() {
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "fixture", None);
        let now = Utc::now();
        let session = |id: &str| Session {
            id: id.to_owned(),
            agent: AgentId::ClaudeCode,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = SourceCheckpoint {
            file_path: "fixture".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".to_owned(),
            last_ingested_at: now,
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            &[session("claude:kept"), session("claude:gone")],
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("commit");
        db.hide_conversation("claude:gone").expect("delete");
        let listed = |db: &Database| {
            let (rows, total) = db
                .list_sessions_filtered_with_hosts(None, None, None, &[], 0, 10)
                .expect("list");
            (
                rows.into_iter().map(|row| row.id).collect::<Vec<_>>(),
                total,
            )
        };
        assert_eq!(listed(&db), (vec!["claude:kept".to_owned()], 1));
        // The agent's own history is read again (the next sweep, or a restart): still gone.
        db.commit_batch(
            std::slice::from_ref(&project),
            &[session("claude:gone")],
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("rescan");
        assert_eq!(listed(&db), (vec!["claude:kept".to_owned()], 1));
        let activity = db.list_activity_sessions(10, None).expect("activity");
        assert!(activity.iter().all(|row| row.session_id != "claude:gone"));
    }

    #[test]
    fn private_chat_aliases_stay_out_of_pages_after_sign_out() {
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "unknown", None);
        let sessions = ["codex:mine", "codex:his", "codex:unbound"].map(|id| Session {
            id: id.into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        });
        commit_sessions(&mut db, &project, &sessions);
        db.save_conversation_launch("jake-12345", "codex", "/attachments/jake", None)
            .unwrap();
        db.record_session_cwd("codex:unbound", "/attachments/jake")
            .unwrap();
        db.bind_conversation_host("jake-12345", "codex:his")
            .unwrap();
        db.jake_add_session("jake-12345", None, "chat", "codex")
            .unwrap();
        for forgotten in [false, true] {
            if forgotten {
                db.jake_forget_chats().unwrap();
            }
            let (rows, total) = db.list_sessions_paginated(None, None, 0, 1).unwrap();
            assert_eq!(total, 1);
            assert_eq!(rows[0].id, "codex:mine");
        }
    }

    #[test]
    fn retired_cloud_rows_stay_hidden_without_deleting_history() {
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, "fixture", None);
        let now = Utc::now();
        let session = Session {
            id: "codex:retired".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        db.commit_batch(
            &[project],
            &[session],
            &[],
            &[],
            &[],
            &SourceCheckpoint {
                file_path: "fixture".to_owned(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".to_owned(),
                last_ingested_at: now,
            },
        )
        .expect("commit");
        db.conn
            .execute(
                "UPDATE session SET surface='cloud' WHERE id='codex:retired'",
                [],
            )
            .expect("legacy row");
        db.conn.execute(
            "INSERT INTO usage_record VALUES ('retired:usage','codex:retired',?1,'fixture-model',1000,100,0,0,0,0,1000,10000,1.0,0.0,'estimated','fixture')",
            [now.to_rfc3339()],
        ).expect("retired usage");
        assert!(db.generate_usage_report().expect("report").is_empty());
        let timeline = db
            .generate_usage_report_timeline("all", None, None)
            .expect("timeline");
        assert!(timeline.daily.is_empty());
        assert_eq!(timeline.total_tokens, 0);
        assert!(
            db.generate_project_report("all", None, None)
                .expect("projects")
                .is_empty()
        );
        assert!(
            db.list_active_sessions(10)
                .expect("CLI sessions")
                .is_empty()
        );
        let (rows, total) = db
            .list_sessions_paginated(None, None, 0, 10)
            .expect("UI sessions");
        assert!(rows.is_empty());
        assert_eq!(total, 0);
        let count: i64 = db
            .conn
            .query_row("SELECT count(*) FROM session", [], |row| row.get(0))
            .expect("history");
        assert_eq!(count, 1);
    }

    #[test]
    fn codex_session_context_uses_latest_turn_for_previously_stored_rows() {
        let mut db = Database::open_in_memory().expect("in-memory db");
        let project = Project::from_origin(None, "/workspace/sample", None);
        let session = Session {
            id: "codex:synthetic".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::DesktopApp,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-6-luna".to_owned()),
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let usage = UsageRecord {
            dedup_key: "synthetic:1".to_owned(),
            session_id: session.id.clone(),
            timestamp: Utc::now(),
            model: "gpt-6-luna".to_owned(),
            input_tokens: 189_000,
            output_tokens: 1_000,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 313_700_000,
            context_window: Some(258_000),
            cost_usd: 0.0,
            cache_savings_usd: 0.0,
            cost_basis: TrustLevel::Exact,
            pricing_version: "test".to_owned(),
        };
        let checkpoint = SourceCheckpoint {
            file_path: "/synthetic/rollout.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "synthetic".to_owned(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            std::slice::from_ref(&session),
            std::slice::from_ref(&usage),
            &[],
            &[],
            &checkpoint,
        )
        .expect("commit synthetic Codex usage");
        db.conn
            .execute("UPDATE usage_record SET cache_read_tokens = 100000", [])
            .expect("cached Codex input");

        let (sessions, count) = db
            .list_sessions_paginated(None, None, 0, 10)
            .expect("query Codex session");
        assert_eq!(count, 1);
        assert_eq!(sessions[0].context_tokens, 190_000);
        assert_eq!(sessions[0].total_tokens, Some(190_000));
        assert_eq!(sessions[0].context_window, Some(258_000));

        // Every provider must use the latest context snapshot, even when it decreases.
        for agent in [
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
        ] {
            let mut provider_session = session.clone();
            provider_session.agent = agent;
            provider_session.id = format!("{}:compaction", agent.as_str());
            let mut before = usage.clone();
            before.session_id = provider_session.id.clone();
            before.dedup_key = format!("{}:before", provider_session.id);
            before.context_tokens = 190_000;
            let mut after = before.clone();
            after.dedup_key = format!("{}:after", provider_session.id);
            after.input_tokens = 19_000;
            after.output_tokens = 1_000;
            after.context_tokens = 20_000;
            db.commit_batch(
                std::slice::from_ref(&project),
                &[provider_session.clone()],
                &[before, after],
                &[],
                &[],
                &checkpoint,
            )
            .expect("store provider context snapshots");
            let (rows, _) = db
                .list_sessions_paginated(None, None, 0, 100)
                .expect("query snapshots");
            let row = rows
                .iter()
                .find(|row| row.id == provider_session.id)
                .expect("provider session");
            assert_eq!(
                row.context_tokens,
                20_000,
                "{} context must decrease",
                agent.as_str()
            );
        }
    }

    #[test]
    fn rows_from_removed_agents_stay_readable_and_never_crash_queries() {
        let mut db = Database::open_in_memory().expect("in-memory db");
        let project = Project::from_origin(None, "/workspace/legacy", None);
        let session = Session {
            id: "gemini-cli:legacy".to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gemini-2.5-pro".to_owned()),
            title: Some("Old chat".to_owned()),
            state: SessionState::Idle,
            pid: None,
            started_at: Utc::now(),
            last_event_at: Utc::now(),
        };
        let usage = UsageRecord {
            dedup_key: "legacy:1".to_owned(),
            session_id: session.id.clone(),
            timestamp: Utc::now(),
            model: "gemini-2.5-pro".to_owned(),
            input_tokens: 10,
            output_tokens: 5,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 15,
            context_window: None,
            cost_usd: 0.01,
            cache_savings_usd: 0.0,
            cost_basis: TrustLevel::Estimated,
            pricing_version: "test".to_owned(),
        };
        let checkpoint = SourceCheckpoint {
            file_path: "/legacy/session.json".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "legacy".to_owned(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(
            std::slice::from_ref(&project),
            std::slice::from_ref(&session),
            std::slice::from_ref(&usage),
            &[],
            &[],
            &checkpoint,
        )
        .expect("store session");
        assert_eq!(
            db.observed_session_spend(&session.id)
                .expect("known spending"),
            Some(0.01)
        );
        assert_eq!(
            db.observed_session_spend("missing")
                .expect("unknown spending"),
            None
        );
        // Simulate rows written by a removed agent before the 1.0 scope cut.
        db.conn
            .execute("UPDATE session SET agent = 'gemini-cli'", [])
            .expect("relabel as removed agent");

        assert!(AgentId::parse("gemini-cli").is_none());
        assert!(db.list_active_sessions(10).expect("active").is_empty());
        let (rows, count) = db
            .list_sessions_paginated(None, None, 0, 10)
            .expect("paginated");
        assert_eq!((rows.len(), count), (1, 1));
        db.generate_usage_report().expect("report");
        assert_eq!(
            noyce_core::pricing::format_agent_display("gemini-cli"),
            "Unsupported agent"
        );
        let remaining: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM session WHERE agent = 'gemini-cli'",
                [],
                |r| r.get(0),
            )
            .expect("count");
        assert_eq!(remaining, 1, "no user data is deleted");
    }

    #[test]
    fn sessions_in_a_folder_match_any_separator_and_case_after_a_time() {
        let db = heatmap_db(&["2026-11-10T10:00:00Z"]);
        let project = Project::from_origin(None, "/work/app", None);
        db.conn
            .execute(
                "INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,?4)",
                rusqlite::params![project.id, project.canonical_key, project.repo_root, project.name],
            )
            .expect("project");
        for (id, started, cwd) in [
            (
                "codex:run",
                "2026-11-11T00:00:10.5+00:00",
                "C:\\Home\\checkouts\\run-1\\repo",
            ),
            (
                "codex:before",
                "2026-11-10T23:00:00+00:00",
                "C:/Home/checkouts/run-1/repo",
            ),
            ("codex:chat", "2026-11-11T00:00:12+00:00", "C:/Home/repo"),
        ] {
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at,cwd) VALUES (?1,'codex','cli',?2,'idle',?3,?3,?4)",
                    rusqlite::params![id, project.id, started, cwd],
                )
                .expect("session");
        }
        let found = db
            .sessions_started_in_folder("c:/home/checkouts/run-1/repo/", "2026-11-11T00:00:05")
            .expect("lookup");
        assert_eq!(found, ["codex:run"]);
    }

    #[test]
    fn resume_folder_is_the_sessions_own_with_a_root_fallback_only_for_repositories() {
        let db = heatmap_db(&["2026-11-10T10:00:00Z"]);
        let add = |id: &str, project: &Project, cwd: Option<&str>| {
            db.conn
                .execute(
                    "INSERT OR IGNORE INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,?4)",
                    rusqlite::params![project.id, project.canonical_key, project.repo_root, project.name],
                )
                .expect("project");
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at,cwd) VALUES (?1,'codex','cli',?2,'idle','2026-11-11T00:00:00Z','2026-11-11T00:00:00Z',?3)",
                    rusqlite::params![id, project.id, cwd],
                )
                .expect("session");
        };
        let old = "C:\\Users\\W\\Documents\\Codex\\2026-10-14\\old";
        let repo = Project::from_origin(None, "/work/app", None);
        let chats = Project::from_origin(
            None,
            "C:\\Users\\W\\Documents\\Codex\\2026-10-21\\bas",
            None,
        );
        let none = Project::from_origin(None, "C:/", None);
        add("codex:own", &repo, Some("/work/app/crates/x"));
        add("codex:bare-repo", &repo, None);
        add("codex:chat-own", &chats, Some(old));
        add("codex:chat-bare", &chats, None);
        add("codex:unassigned", &none, None);
        let folder = |id: &str| {
            db.get_session_focus_target(id)
                .expect("target")
                .expect("session")
                .repo_root
        };
        assert_eq!(folder("codex:own").as_deref(), Some("/work/app/crates/x"));
        assert_eq!(folder("codex:bare-repo").as_deref(), Some("/work/app"));
        assert_eq!(folder("codex:chat-own").as_deref(), Some(old));
        assert_eq!(
            folder("codex:chat-bare"),
            None,
            "a shared bucket has no folder of its own"
        );
        assert_eq!(folder("codex:unassigned"), None);
    }

    #[test]
    fn hosted_alive_open_tool_stays_running_past_cutoff_and_counts_match() {
        let db = Database::open_in_memory().expect("in-memory db");
        let project = Project::from_origin(None, "/work/hosted-presence", None);
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,?4)",
                rusqlite::params![
                    project.id,
                    project.canonical_key,
                    project.repo_root,
                    project.name
                ],
            )
            .expect("project");
        let now = DateTime::parse_from_rfc3339("2026-11-13T12:00:00Z")
            .expect("now")
            .with_timezone(&Utc);
        let old = (now - chrono::Duration::minutes(25)).to_rfc3339();
        let insert_tool = |id: &str, kind: &str| {
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES (?1,'claude-code','cli',?2,'tool',?3,?3)",
                    rusqlite::params![id, project.id, old],
                )
                .expect("session");
            db.conn
                .execute(
                    "INSERT INTO activity_event(session_id,timestamp,kind) VALUES (?1,?2,?3)",
                    rusqlite::params![id, old, kind],
                )
                .expect("event");
        };
        insert_tool("hosted-alive", "tool_start");
        insert_tool("hosted-dead", "tool_start");
        insert_tool("non-hosted", "tool_start");

        db.bind_conversation_host("h-alive", "hosted-alive")
            .expect("bind");
        let live_hosted = db
            .native_ids_for_hosts(&["h-alive".to_owned()])
            .expect("live native ids");
        assert_eq!(live_hosted, vec!["hosted-alive".to_owned()]);

        let (all_rows, all_total) = db
            .list_sessions_filtered_at(None, None, None, &live_hosted, now, 0, 10)
            .expect("all");
        assert_eq!(all_total, 3);
        assert_eq!(all_rows.len(), 3);
        let by_id = |id: &str| all_rows.iter().find(|r| r.id == id).expect("row");
        assert_eq!(
            by_id("hosted-alive").presence,
            noyce_core::presence::SessionPresence::Running
        );
        assert!(by_id("hosted-alive").is_active);
        assert_eq!(
            by_id("hosted-dead").presence,
            noyce_core::presence::SessionPresence::Inactive
        );
        assert_eq!(by_id("hosted-dead").state, "unknown");
        assert_eq!(
            by_id("non-hosted").presence,
            noyce_core::presence::SessionPresence::Inactive
        );
        assert_eq!(by_id("non-hosted").state, "unknown");
        let live = |id: &str| by_id(id).live.clone().expect("live status");
        let alive = live("hosted-alive");
        assert_eq!(alive.state, noyce_core::presence::LiveState::Working);
        assert_eq!(alive.basis, noyce_core::TrustLevel::Exact);
        assert_eq!(alive.step, "Running a tool");
        let silent = live("non-hosted");
        assert_eq!(silent.state, noyce_core::presence::LiveState::Idle);
        assert_eq!(silent.basis, noyce_core::TrustLevel::Estimated);
        assert!(by_id("non-hosted").turn_started_at.is_none());

        for filter in ["active", "ongoing"] {
            let (rows, total) = db
                .list_sessions_filtered_at(None, Some(filter), None, &live_hosted, now, 0, 10)
                .expect("filtered");
            assert_eq!(total, 1, "filter {filter} count");
            assert_eq!(rows.len(), 1, "filter {filter} rows");
            assert_eq!(rows[0].id, "hosted-alive");
        }
    }
}

/// Whether `path` is `folder` or inside it (separators, trailing slashes and case ignored).
fn folder_within(path: &str, folder: &str) -> bool {
    let norm = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_lowercase();
    let (path, folder) = (norm(path), norm(folder));
    !folder.is_empty() && (path == folder || path.starts_with(&format!("{folder}/")))
}

#[cfg(test)]
mod observed_cwd_tests {
    use crate::Database;

    #[test]
    fn a_subfolder_seen_later_keeps_the_starting_folder() {
        let db = Database::open_in_memory().expect("db");
        let project = noyce_core::Project::from_origin(None, "C:/repo", None);
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,'repo')",
                rusqlite::params![project.id, project.canonical_key, project.repo_root],
            )
            .ok();
        db.conn
            .execute(
                "INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES ('s','claude-code','cli',?1,'idle','2026-11-11T00:00:00Z','2026-11-11T00:00:00Z')",
                rusqlite::params![project.id],
            )
            .expect("session");
        let cwd = |db: &Database| -> Option<String> {
            db.conn
                .query_row("SELECT cwd FROM session WHERE id='s'", [], |r| r.get(0))
                .expect("cwd")
        };
        db.record_observed_session_cwd("s", r"C:\repo")
            .expect("first");
        db.record_observed_session_cwd("s", r"C:\Repo\localdocs\sessions")
            .expect("cd");
        assert_eq!(cwd(&db).as_deref(), Some(r"C:\repo"));
        db.record_observed_session_cwd("s", r"D:\other")
            .expect("moved");
        assert_eq!(cwd(&db).as_deref(), Some(r"D:\other"));
        assert!(!super::folder_within("C:/repository", "C:/repo"));
    }

    #[test]
    fn claude_chats_move_back_to_the_folder_they_started_in() {
        let db = Database::open_in_memory().expect("db");
        let fytt = r"\\wsl.localhost\U\home\a\FYTT";
        let elsewhere = r"\\wsl.localhost\U\mnt\c\gnomcode";
        let project = noyce_core::Project::from_origin(None, fytt, None);
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES (?1,?2,?3,'p')",
                rusqlite::params![project.id, project.canonical_key, project.repo_root],
            )
            .ok();
        for (id, parent, cwd) in [
            ("claude-code:main", None, elsewhere),
            (
                "claude-code:agent-x",
                Some("claude-code:main"),
                r"\\wsl.localhost\U\home\a\FYTT\backend",
            ),
            (
                "claude-code:sub",
                None,
                r"\\wsl.localhost\U\home\a\FYTT\web\src",
            ),
        ] {
            db.conn
                .execute(
                    "INSERT INTO session(id,agent,surface,project_id,parent_session_id,state,started_at,last_event_at,cwd) VALUES (?1,'claude-code','cli',?2,?3,'idle','2026-11-11T00:00:00Z','2026-11-11T00:00:00Z',?4)",
                    rusqlite::params![id, project.id, parent, cwd],
                )
                .expect("session");
        }
        for name in ["main", "sub"] {
            db.conn
                .execute(
                    "INSERT INTO source_file(file_path,last_read_offset,file_size,fingerprint,last_ingested_at) VALUES (?1,0,0,'0:0','2026-11-11T00:00:00Z')",
                    [format!(r"\\wsl.localhost\U\home\a\.claude\projects\-home-a-FYTT\{name}.jsonl")],
                )
                .expect("source");
        }
        db.save_conversation_launch("claude-code:main", "claude-code", elsewhere, None)
            .expect("launch");

        assert_eq!(db.repair_claude_start_folders().expect("repair"), 2);
        let cwd = |id: &str| -> String {
            db.conn
                .query_row("SELECT cwd FROM session WHERE id=?1", [id], |r| r.get(0))
                .expect("cwd")
        };
        assert_eq!(cwd("claude-code:main"), fytt);
        assert_eq!(cwd("claude-code:sub"), fytt);
        assert_eq!(
            db.conversation_launch("claude-code:main")
                .expect("read")
                .expect("launch")
                .repo,
            fytt
        );
        assert_eq!(db.repair_claude_start_folders().expect("again"), 0);
    }
}
