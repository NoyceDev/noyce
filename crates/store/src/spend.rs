//! What one chat has cost so far, from the usage its agents reported.

use super::*;

/// The cost of a chat, as far as its usage records say.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ChatSpend {
    /// The sum of every record that has a price, an estimate from the price list. `None` when
    /// none has.
    pub usd: Option<f64>,
    /// Whether that is everything known to have been used: there are records, and each has a
    /// price.
    pub complete: bool,
}

impl Database {
    /// Adds up a chat over every agent session it ran in, with the subagents those started.
    /// `chat` is any ID it goes by.
    ///
    /// # Errors
    /// Returns [`Error`] if the usage records cannot be read.
    pub fn chat_spend(&self, chat: &str) -> Result<ChatSpend, Error> {
        let root = self.conversation_id(chat)?;
        let (records, unpriced, total): (i64, i64, f64) = self
            .conn
            .prepare_cached(
                "WITH RECURSIVE ran(id) AS (
                    SELECT ?1 UNION SELECT ?2
                    UNION SELECT native_id FROM conversation_member
                        WHERE conversation_id = ?2 AND native_id IS NOT NULL
                    UNION SELECT native_id FROM conversation_native_alias WHERE conversation_id = ?2
                    UNION SELECT s.id FROM session s JOIN ran ON s.parent_session_id = ran.id)
                 SELECT COUNT(u.dedup_key), COALESCE(SUM(u.cost_basis = 'unknown'), 0),
                    COALESCE(SUM(CASE WHEN u.cost_basis = 'unknown' THEN 0.0 ELSE u.cost_usd END), 0.0)
                 FROM ran JOIN usage_record u ON u.session_id = ran.id",
            )?
            .query_row(params![chat, root], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?;
        Ok(ChatSpend {
            usd: (records > unpriced).then_some(total),
            complete: records > 0 && unpriced == 0,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chat_costs_what_its_sessions_and_their_subagents_cost() {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES
                    ('host-1','host-1','codex:a',0), ('host-2','host-1','claude-code:b',1);
                 INSERT INTO session(id,agent,surface,project_id,parent_session_id,state,started_at,last_event_at) VALUES
                    ('codex:a','codex','cli','p',NULL,'idle','2026-12-25T01:00:00Z','2026-12-25T01:00:00Z'),
                    ('codex:sub','codex','cli','p','codex:a','idle','2026-12-25T01:00:00Z','2026-12-25T01:00:00Z'),
                    ('codex:other','codex','cli','p',NULL,'idle','2026-12-25T01:00:00Z','2026-12-25T01:00:00Z');",
            )
            .unwrap();
        let used = |key: &str, session: &str, usd: f64, basis: &str| {
            db.conn
                .execute(
                    "INSERT INTO usage_record VALUES (?1,?2,'2026-12-25T01:00:00Z','m',1,1,0,0,0,0,1,NULL,?3,0,?4,'t')",
                    params![key, session, usd, basis],
                )
                .unwrap();
        };
        // Nothing reported is not zero.
        assert_eq!(db.chat_spend("host-1").unwrap(), ChatSpend::default());
        used("1", "codex:a", 1.0, "estimated");
        used("2", "codex:sub", 0.5, "estimated");
        used("3", "claude-code:b", 0.25, "estimated");
        used("4", "codex:other", 9.0, "estimated");
        let all = ChatSpend {
            usd: Some(1.75),
            complete: true,
        };
        for id in ["host-1", "host-2", "codex:a"] {
            assert_eq!(db.chat_spend(id).unwrap(), all, "{id}");
        }
        // One without a price leaves the rest a lower bound.
        used("5", "codex:a", 0.0, "unknown");
        let part = ChatSpend {
            usd: Some(1.75),
            complete: false,
        };
        assert_eq!(db.chat_spend("host-1").unwrap(), part);
    }
}
