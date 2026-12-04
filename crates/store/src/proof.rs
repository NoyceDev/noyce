//! Proof attachment metadata and review state storage.

use super::*;
use serde::{Deserialize, Serialize};

/// Category of proof evidence attached to a session or diff review.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofKind {
    /// Visual screenshot (PNG, JPEG, WebP, GIF).
    Screenshot,
    /// Test runner output.
    Test,
    /// Application or build log output.
    Log,
    /// Execution or diagnostic trace.
    Trace,
}

impl ProofKind {
    /// Returns the canonical lowercase string for storage and APIs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Screenshot => "screenshot",
            Self::Test => "test",
            Self::Log => "log",
            Self::Trace => "trace",
        }
    }

    /// Parses a proof kind from a case-insensitive string.
    #[must_use]
    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "screenshot" | "image" => Some(Self::Screenshot),
            "test" | "tests" => Some(Self::Test),
            "log" | "logs" => Some(Self::Log),
            "trace" | "traces" => Some(Self::Trace),
            _ => None,
        }
    }
}

/// Origin of a proof attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofSource {
    /// Written or attached by an AI agent (CLI or MCP).
    Agent,
    /// Captured from a session terminal.
    Terminal,
    /// Added manually by the user.
    User,
}

impl ProofSource {
    /// Returns the canonical lowercase string for storage and APIs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Terminal => "terminal",
            Self::User => "user",
        }
    }

    /// Parses a proof source from a case-insensitive string.
    #[must_use]
    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "agent" => Some(Self::Agent),
            "terminal" => Some(Self::Terminal),
            "user" => Some(Self::User),
            _ => None,
        }
    }
}

/// Human review state for a single proof attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProofReviewState {
    /// Not yet reviewed.
    Unreviewed,
    /// Verified and acceptable.
    LooksGood,
    /// Needs follow-up work (typically paired with a review note).
    NeedsWork,
}

impl ProofReviewState {
    /// Returns the canonical lowercase string for storage and APIs.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unreviewed => "unreviewed",
            Self::LooksGood => "looks_good",
            Self::NeedsWork => "needs_work",
        }
    }

    /// Parses a review state from a case-insensitive string.
    #[must_use]
    pub fn parse_str(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "unreviewed" => Some(Self::Unreviewed),
            "looks_good" | "looks-good" | "approved" => Some(Self::LooksGood),
            "needs_work" | "needs-work" | "changes_requested" => Some(Self::NeedsWork),
            _ => None,
        }
    }
}

/// Stored metadata for a proof attachment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofAttachment {
    /// Unique identifier for this proof item.
    pub id: String,
    /// Owning session or conversation identifier.
    pub session_id: String,
    /// Evidence kind (`screenshot`, `test`, `log`, `trace`).
    pub kind: ProofKind,
    /// Human-readable title or filename.
    pub title: String,
    /// Path relative to the Noyce proof root (`<safe-session-id>/<file>`).
    pub relative_path: String,
    /// MIME type of the stored artifact.
    pub mime_type: String,
    /// File size in bytes.
    pub byte_size: u64,
    /// Origin of the attachment (`agent`, `terminal`, `user`).
    pub source: ProofSource,
    /// Current review state.
    pub review_state: ProofReviewState,
    /// Optional redacted review note.
    pub review_note: Option<String>,
    /// RFC 3339 UTC creation timestamp.
    pub created_at: String,
    /// RFC 3339 UTC last-updated timestamp.
    pub updated_at: String,
}

/// Parameters for inserting a new proof attachment.
#[derive(Debug, Clone)]
pub struct NewProofAttachment {
    /// Unique identifier for this proof item.
    pub id: String,
    /// Owning session or conversation identifier.
    pub session_id: String,
    /// Evidence kind.
    pub kind: ProofKind,
    /// Human-readable title.
    pub title: String,
    /// Path relative to the Noyce proof root.
    pub relative_path: String,
    /// MIME type.
    pub mime_type: String,
    /// File size in bytes.
    pub byte_size: u64,
    /// Origin of the attachment.
    pub source: ProofSource,
    /// Optional initial note (redacted before storage).
    pub note: Option<String>,
}

/// Aggregate review counts for a session's proof attachments.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofSummary {
    /// Total proof attachments for the session.
    pub total: usize,
    /// Items still awaiting review.
    pub unreviewed: usize,
    /// Items marked as looking good.
    pub looks_good: usize,
    /// Items marked as needing work.
    pub needs_work: usize,
}

fn row_to_proof(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProofAttachment> {
    let kind_str: String = row.get(2)?;
    let source_str: String = row.get(7)?;
    let state_str: String = row.get(8)?;
    let byte_size: i64 = row.get(6)?;
    Ok(ProofAttachment {
        id: row.get(0)?,
        session_id: row.get(1)?,
        kind: ProofKind::parse_str(&kind_str).unwrap_or(ProofKind::Log),
        title: row.get(3)?,
        relative_path: row.get(4)?,
        mime_type: row.get(5)?,
        byte_size: u64::try_from(byte_size).unwrap_or(0),
        source: ProofSource::parse_str(&source_str).unwrap_or(ProofSource::Agent),
        review_state: ProofReviewState::parse_str(&state_str)
            .unwrap_or(ProofReviewState::Unreviewed),
        review_note: row.get(9)?,
        created_at: row.get(10)?,
        updated_at: row.get(11)?,
    })
}

fn clean_note(note: Option<&str>) -> Option<String> {
    let raw = note?.trim();
    if raw.is_empty() {
        return None;
    }
    Some(noyce_core::redact::redact_chat_content(raw))
}

impl Database {
    /// Inserts a new proof attachment record with default `unreviewed` state.
    ///
    /// # Errors
    /// Returns [`Error`] if the SQLite insert fails.
    pub fn insert_proof(&self, item: &NewProofAttachment) -> Result<ProofAttachment, Error> {
        let now = Utc::now().to_rfc3339();
        let title = noyce_core::redact::redact_chat_content(item.title.trim());
        let review_note = clean_note(item.note.as_deref());
        let byte_size = i64::try_from(item.byte_size).unwrap_or(i64::MAX);
        self.conn.execute(
            "INSERT INTO proof_attachments (
                id, session_id, kind, title, relative_path, mime_type,
                byte_size, source, review_state, review_note, created_at, updated_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                item.id,
                item.session_id,
                item.kind.as_str(),
                title,
                item.relative_path,
                item.mime_type,
                byte_size,
                item.source.as_str(),
                ProofReviewState::Unreviewed.as_str(),
                review_note,
                now,
                now,
            ],
        )?;
        Ok(ProofAttachment {
            id: item.id.clone(),
            session_id: item.session_id.clone(),
            kind: item.kind,
            title,
            relative_path: item.relative_path.clone(),
            mime_type: item.mime_type.clone(),
            byte_size: item.byte_size,
            source: item.source,
            review_state: ProofReviewState::Unreviewed,
            review_note,
            created_at: now.clone(),
            updated_at: now,
        })
    }

    /// Lists all proof attachments for a chat ordered newest first: proof filed under any ID the
    /// chat goes by (its Noyce hosts and native sessions), so proof an agent attached before its
    /// history was recorded still shows once the chat is listed by its native session.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn list_proof(&self, session_id: &str) -> Result<Vec<ProofAttachment>, Error> {
        let ids = self.conversation_member_ids(session_id)?;
        let marks = vec!["?"; ids.len()].join(",");
        let mut stmt = self.conn.prepare(&format!(
            "SELECT id, session_id, kind, title, relative_path, mime_type,
                    byte_size, source, review_state, review_note, created_at, updated_at
             FROM proof_attachments
             WHERE session_id IN ({marks})
             ORDER BY created_at DESC, id DESC"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), row_to_proof)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    /// Whether proof filed under `item_session` belongs to the chat `chat` (the same ID, or
    /// another host or native session of the same conversation).
    ///
    /// # Errors
    /// Returns [`Error`] if the conversation lookup fails.
    pub fn proof_in_chat(&self, item_session: &str, chat: &str) -> Result<bool, Error> {
        Ok(item_session == chat
            || self
                .conversation_member_ids(chat)?
                .iter()
                .any(|id| id == item_session))
    }

    /// Fetches a single proof attachment by ID.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn get_proof(&self, id: &str) -> Result<Option<ProofAttachment>, Error> {
        self.conn
            .query_row(
                "SELECT id, session_id, kind, title, relative_path, mime_type,
                        byte_size, source, review_state, review_note, created_at, updated_at
                 FROM proof_attachments
                 WHERE id = ?1",
                [id],
                row_to_proof,
            )
            .optional()
            .map_err(Error::from)
    }

    /// Updates the review state and optional note of a proof attachment.
    ///
    /// # Errors
    /// Returns [`Error`] if the update fails.
    pub fn update_proof_review(
        &self,
        id: &str,
        state: ProofReviewState,
        note: Option<&str>,
    ) -> Result<Option<ProofAttachment>, Error> {
        let now = Utc::now().to_rfc3339();
        let redacted_note = clean_note(note);
        let changed = self.conn.execute(
            "UPDATE proof_attachments
             SET review_state = ?2, review_note = ?3, updated_at = ?4
             WHERE id = ?1",
            params![id, state.as_str(), redacted_note, now],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.get_proof(id)
    }

    /// Deletes a proof attachment by ID and returns the removed record if it existed.
    ///
    /// # Errors
    /// Returns [`Error`] if the delete fails.
    pub fn delete_proof(&self, id: &str) -> Result<Option<ProofAttachment>, Error> {
        let existing = self.get_proof(id)?;
        if existing.is_some() {
            self.conn
                .execute("DELETE FROM proof_attachments WHERE id = ?1", [id])?;
        }
        Ok(existing)
    }

    /// Computes aggregate review state counts for a session's proof attachments.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn proof_summary(&self, session_id: &str) -> Result<ProofSummary, Error> {
        let items = self.list_proof(session_id)?;
        let mut summary = ProofSummary {
            total: items.len(),
            ..ProofSummary::default()
        };
        for item in items {
            match item.review_state {
                ProofReviewState::Unreviewed => summary.unreviewed += 1,
                ProofReviewState::LooksGood => summary.looks_good += 1,
                ProofReviewState::NeedsWork => summary.needs_work += 1,
            }
        }
        Ok(summary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_item(id: &str, session_id: &str, kind: ProofKind) -> NewProofAttachment {
        NewProofAttachment {
            id: id.to_string(),
            session_id: session_id.to_string(),
            kind,
            title: format!("{id}.txt"),
            relative_path: format!("s1/{id}.txt"),
            mime_type: if kind == ProofKind::Screenshot {
                "image/png".to_string()
            } else {
                "text/plain".to_string()
            },
            byte_size: 128,
            source: ProofSource::Agent,
            note: None,
        }
    }

    #[test]
    fn proof_kind_and_review_state_parsing() {
        assert_eq!(
            ProofKind::parse_str("screenshot"),
            Some(ProofKind::Screenshot)
        );
        assert_eq!(ProofKind::parse_str("TEST"), Some(ProofKind::Test));
        assert_eq!(ProofKind::parse_str("log"), Some(ProofKind::Log));
        assert_eq!(ProofKind::parse_str("trace"), Some(ProofKind::Trace));
        assert_eq!(ProofKind::parse_str("unknown"), None);

        assert_eq!(
            ProofReviewState::parse_str("unreviewed"),
            Some(ProofReviewState::Unreviewed)
        );
        assert_eq!(
            ProofReviewState::parse_str("looks_good"),
            Some(ProofReviewState::LooksGood)
        );
        assert_eq!(
            ProofReviewState::parse_str("needs_work"),
            Some(ProofReviewState::NeedsWork)
        );
        assert_eq!(ProofReviewState::parse_str("invalid"), None);
    }

    #[test]
    fn insert_list_review_transitions_summary_and_delete() {
        let db = Database::open_in_memory().expect("db");

        let p1 = db
            .insert_proof(&sample_item("p1", "sess-1", ProofKind::Screenshot))
            .expect("insert p1");
        assert_eq!(p1.review_state, ProofReviewState::Unreviewed);
        assert_eq!(p1.kind, ProofKind::Screenshot);

        let p2 = db
            .insert_proof(&sample_item("p2", "sess-1", ProofKind::Test))
            .expect("insert p2");
        assert_eq!(p2.kind, ProofKind::Test);

        let p3 = db
            .insert_proof(&sample_item("p3", "sess-1", ProofKind::Trace))
            .expect("insert p3");
        assert_eq!(p3.kind, ProofKind::Trace);

        // Transition p1 -> needs_work with note, p2 -> looks_good
        let updated = db
            .update_proof_review(
                "p1",
                ProofReviewState::NeedsWork,
                Some("Button misaligned on 390px"),
            )
            .expect("update p1")
            .expect("exists");
        assert_eq!(updated.review_state, ProofReviewState::NeedsWork);
        assert_eq!(
            updated.review_note.as_deref(),
            Some("Button misaligned on 390px")
        );

        let updated2 = db
            .update_proof_review("p2", ProofReviewState::LooksGood, None)
            .expect("update p2")
            .expect("exists");
        assert_eq!(updated2.review_state, ProofReviewState::LooksGood);
        assert_eq!(updated2.review_note, None);

        let summary = db.proof_summary("sess-1").expect("summary");
        assert_eq!(
            summary,
            ProofSummary {
                total: 3,
                unreviewed: 1,
                looks_good: 1,
                needs_work: 1,
            }
        );

        // Transition p1 back to unreviewed clears note
        let reset = db
            .update_proof_review("p1", ProofReviewState::Unreviewed, None)
            .expect("reset p1")
            .expect("exists");
        assert_eq!(reset.review_state, ProofReviewState::Unreviewed);
        assert_eq!(reset.review_note, None);

        // Delete p3
        let deleted = db.delete_proof("p3").expect("delete p3");
        assert!(deleted.is_some());
        assert_eq!(db.list_proof("sess-1").expect("list").len(), 2);
        assert!(
            db.delete_proof("missing")
                .expect("delete missing")
                .is_none()
        );
    }

    #[test]
    fn proof_filed_under_a_host_shows_on_its_native_chat() {
        let db = Database::open_in_memory().expect("db");
        db.insert_proof(&sample_item("early", "host-1", ProofKind::Test))
            .expect("host proof");
        db.insert_proof(&sample_item("late", "claude-code:n1", ProofKind::Log))
            .expect("native proof");
        db.insert_proof(&sample_item("other", "host-2", ProofKind::Log))
            .expect("other proof");
        assert_eq!(db.list_proof("claude-code:n1").expect("list").len(), 1);
        assert!(!db.proof_in_chat("host-1", "claude-code:n1").expect("check"));

        db.bind_conversation_host("host-1", "claude-code:n1")
            .expect("bind");
        for chat in ["claude-code:n1", "host-1"] {
            let ids: Vec<String> = db
                .list_proof(chat)
                .expect("list")
                .into_iter()
                .map(|item| item.id)
                .collect();
            assert_eq!(ids.len(), 2, "{chat}");
            assert!(ids.contains(&"early".to_owned()) && ids.contains(&"late".to_owned()));
            assert_eq!(db.proof_summary(chat).expect("summary").total, 2);
        }
        assert!(db.proof_in_chat("host-1", "claude-code:n1").expect("check"));
        assert!(!db.proof_in_chat("host-2", "claude-code:n1").expect("check"));
    }
}
