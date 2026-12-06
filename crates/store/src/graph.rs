//! Reads for the agent graph: a conversation's agent sessions in order, the error, limit and
//! approval marks of a set of sessions, and a cheap change stamp so an open graph only rebuilds
//! when something was stored.

use super::*;

/// One agent session a conversation ran in, in the order the conversation used it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationMemberRow {
    /// The Noyce host the session ran in (the conversation id for its first host).
    pub host_id: String,
    /// The agent's own session id (`agent:id`), once observed.
    pub native_id: Option<String>,
    /// Order in the conversation, 0 first.
    pub position: i64,
}

/// A stored activity mark the graph shows on a turn: an error, a usage limit or an approval wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphMark {
    /// The session the mark belongs to.
    pub session_id: String,
    /// RFC 3339 time the agent's log recorded it.
    pub timestamp: String,
    /// `error`, `rate_limited` or `approval_wait`.
    pub kind: String,
    /// The tool involved, when the log names one.
    pub tool_name: Option<String>,
    /// Already redacted when stored.
    pub summary: Option<String>,
}

impl Database {
    /// The agent sessions behind any id a conversation goes by, in conversation order.
    /// A conversation that never switched has no rows.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn conversation_members(&self, id: &str) -> Result<Vec<ConversationMemberRow>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self.conn.prepare(
            "SELECT host_id, native_id, position FROM conversation_member
             WHERE conversation_id=?1 ORDER BY position, host_id",
        )?;
        let rows = statement
            .query_map([root], |row| {
                Ok(ConversationMemberRow {
                    host_id: row.get(0)?,
                    native_id: row.get(1)?,
                    position: row.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Error, usage limit and approval wait marks of `session_ids`, oldest first, at most
    /// `limit` (the newest are kept).
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn graph_marks(
        &self,
        session_ids: &[String],
        limit: usize,
    ) -> Result<Vec<GraphMark>, Error> {
        if session_ids.is_empty() {
            return Ok(Vec::new());
        }
        let marks = vec!["?"; session_ids.len()].join(",");
        let sql = format!(
            "SELECT session_id, timestamp, kind, tool_name, summary_redacted FROM (
                SELECT id, session_id, timestamp, kind, tool_name, summary_redacted FROM activity_event
                WHERE kind IN ('error','rate_limited','approval_wait') AND session_id IN ({marks})
                ORDER BY timestamp DESC, id DESC LIMIT {}
             ) ORDER BY timestamp, id",
            limit.clamp(1, 100_000)
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement
            .query_map(
                rusqlite::params_from_iter(session_ids.iter().map(String::as_str)),
                |row| {
                    Ok(GraphMark {
                        session_id: row.get(0)?,
                        timestamp: row.get(1)?,
                        kind: row.get(2)?,
                        tool_name: row.get(3)?,
                        summary: row.get(4)?,
                    })
                },
            )?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// Changes whenever a chat event, an activity mark, a busy session's state or a
    /// conversation's agent chain is stored. Cheap: index lookups only.
    ///
    /// # Errors
    /// Returns an error if the lookup fails.
    pub fn graph_stamp(&self) -> Result<String, Error> {
        let stamp: String = self.conn.query_row(
            "SELECT
                (SELECT COALESCE(MAX(rowid),0) FROM chat_event) || ':' ||
                (SELECT COUNT(*) FROM deleted_chat_event) || ':' ||
                (SELECT COALESCE(MAX(id),0) FROM activity_event) || ':' ||
                (SELECT COUNT(*) || '.' || COALESCE(MAX(position),0) FROM conversation_member) || ':' ||
                (SELECT COUNT(*) || '.' || COALESCE(MAX(updated_at),'') FROM proof_attachments) || ':' ||
                (SELECT COUNT(*) FROM usage_record) || ':' ||
                (SELECT COALESCE(group_concat(id || '=' || state, ','), '') FROM
                    (SELECT id, state FROM session WHERE state IN ('thinking','tool','awaiting_approval','error') ORDER BY id))",
            [],
            |row| row.get(0),
        )?;
        Ok(stamp)
    }
}

#[cfg(test)]
mod tests {
    use crate::Database;

    #[test]
    fn members_marks_and_stamp() {
        let db = Database::open_in_memory().expect("database");
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                   VALUES ('codex:b','codex','cli','p','idle','2026-11-10T09:00:00+00:00','2026-11-10T10:00:00+00:00');
                 INSERT INTO activity_event(session_id,timestamp,kind,tool_name,summary_redacted)
                   VALUES ('codex:b','2026-11-10T09:10:00+00:00','error',NULL,'API error'),
                          ('codex:b','2026-11-10T09:05:00+00:00','tool_start','Bash','ls'),
                          ('codex:b','2026-11-10T09:20:00+00:00','rate_limited',NULL,'limit');",
            )
            .expect("seed");
        db.bind_conversation_host("host-a", "claude-code:a")
            .expect("bind");
        db.continue_conversation("host-a", "host-b")
            .expect("switch");
        db.bind_conversation_host("host-b", "codex:b")
            .expect("bind b");
        let members = db.conversation_members("codex:b").expect("members");
        assert_eq!(
            members
                .iter()
                .map(|m| (m.host_id.as_str(), m.native_id.as_deref(), m.position))
                .collect::<Vec<_>>(),
            vec![
                ("host-a", Some("claude-code:a"), 0),
                ("host-b", Some("codex:b"), 1)
            ]
        );
        let marks = db.graph_marks(&["codex:b".to_owned()], 10).expect("marks");
        assert_eq!(
            marks.iter().map(|m| m.kind.as_str()).collect::<Vec<_>>(),
            vec!["error", "rate_limited"]
        );
        assert_eq!(
            db.graph_marks(&["codex:b".to_owned()], 1)
                .expect("cap")
                .len(),
            1
        );
        let before = db.graph_stamp().expect("stamp");
        assert_eq!(before, db.graph_stamp().expect("same"));
        db.conn
            .execute("UPDATE session SET state='tool' WHERE id='codex:b'", [])
            .expect("busy");
        assert_ne!(before, db.graph_stamp().expect("changed"));
    }
}
