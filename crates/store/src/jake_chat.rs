//! What the person says to Jake, and the lists he keeps for them (schema v26).

use crate::{Database, Error};
use chrono::{DateTime, NaiveDateTime, Utc};
use noyce_core::jake::{Quote, Reaction, Repeat, Said, ThreadMessage};
use rusqlite::{Connection, OptionalExtension as _, params};

/// Applies schema v26: the person's messages to Jake, and their lists.
pub(crate) fn migrate_v26(conn: &mut Connection) -> Result<(), Error> {
    let tx = conn.savepoint()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS jake_message (
            id TEXT PRIMARY KEY,
            text TEXT NOT NULL,
            created_at TEXT NOT NULL,
            session_id TEXT,
            error TEXT,
            about TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_jake_message_at ON jake_message(created_at);
        CREATE TABLE IF NOT EXISTS jake_list_item (
            id INTEGER PRIMARY KEY,
            list TEXT NOT NULL,
            text TEXT NOT NULL,
            created_at TEXT NOT NULL,
            done_at TEXT
        );
        CREATE TABLE IF NOT EXISTS jake_reminder (
            id INTEGER PRIMARY KEY,
            text TEXT NOT NULL,
            first_local TEXT NOT NULL,
            repeat TEXT NOT NULL,
            act INTEGER NOT NULL,
            due_at TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (26, datetime('now'));",
    )?;
    tx.commit()?;
    Ok(())
}

/// Applies schema v27: what a message answers, and reactions.
pub(crate) fn migrate_v27(conn: &mut Connection) -> Result<(), Error> {
    let tx = conn.savepoint()?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS jake_reply (
            message_id TEXT PRIMARY KEY,
            to_id TEXT NOT NULL,
            to_mine INTEGER NOT NULL,
            quote TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS jake_reaction (
            message_id TEXT NOT NULL,
            mine INTEGER NOT NULL,
            emoji TEXT NOT NULL,
            created_at TEXT NOT NULL,
            PRIMARY KEY(message_id, mine)
        );
        CREATE TABLE IF NOT EXISTS jake_star (
            message_id TEXT PRIMARY KEY,
            created_at TEXT NOT NULL
        );
        INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (27, datetime('now'));",
    )?;
    tx.commit()?;
    Ok(())
}

fn mine(row: &rusqlite::Row<'_>) -> rusqlite::Result<ThreadMessage> {
    Ok(ThreadMessage {
        id: row.get(0)?,
        mine: row.get::<_, Option<String>>(4)?.is_none(),
        text: row.get(1)?,
        at: row.get(2)?,
        about: row.get(4)?,
        error: row.get(3)?,
        ..ThreadMessage::default()
    })
}

/// One thing on a list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ListItem {
    /// Row id.
    pub id: i64,
    /// Name of the list, in small letters.
    pub list: String,
    /// What it says.
    pub text: String,
    /// When it was ticked off.
    pub done_at: Option<DateTime<Utc>>,
}

/// Something to say or do later.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Reminder {
    /// Row id; 0 for a new one.
    pub id: i64,
    /// What to say, or what to do.
    pub text: String,
    /// The first time, as the person's clock shows it.
    pub first_local: NaiveDateTime,
    /// How often it comes back.
    pub repeat: Repeat,
    /// Whether Jake does something, instead of saying it.
    pub act: bool,
    /// The next time.
    pub due_at: DateTime<Utc>,
}

/// The agent session Jake talks through.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JakeChat {
    /// Its chat.
    pub session_id: String,
    /// The host it runs in now: another one each time it is reopened.
    pub host_id: String,
    /// The agent.
    pub agent: String,
    /// When it was started.
    pub started_at: DateTime<Utc>,
}

/// Where the turn of his agent stands ([`Database::jake_turn`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// State of the agent's session.
    pub state: Option<noyce_core::SessionState>,
    /// Whether a used-up limit is the last that happened.
    pub limited: bool,
    /// When the agent last did something.
    pub at: DateTime<Utc>,
    /// Why its last failed request failed, in its own words.
    pub failure: Option<String>,
    /// When it last used a tool.
    pub worked: Option<DateTime<Utc>>,
}

impl Database {
    /// Keeps a message of the person. False when `id` is there already: one that got no answer
    /// is tried again, and never added twice.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_add_message(&self, id: &str, text: &str, at: DateTime<Utc>) -> Result<bool, Error> {
        let added = self.conn.execute(
            "INSERT OR IGNORE INTO jake_message(id, text, created_at) VALUES (?1, ?2, ?3)",
            params![id, text, at],
        )?;
        self.conn
            .execute("UPDATE jake_message SET error = NULL WHERE id = ?1", [id])?;
        Ok(added == 1)
    }

    /// Notes which message another one answers.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_replies_to(&self, id: &str, to: &Quote) -> Result<(), Error> {
        self.conn.execute(
            "INSERT OR IGNORE INTO jake_reply(message_id, to_id, to_mine, quote)
             VALUES (?1, ?2, ?3, ?4)",
            params![id, to.id, to.mine, to.text],
        )?;
        Ok(())
    }

    /// Puts an emoji on a message for one side, or takes it off.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_react(
        &self,
        id: &str,
        mine: bool,
        emoji: Option<&str>,
        at: DateTime<Utc>,
    ) -> Result<(), Error> {
        match emoji {
            Some(emoji) => self.conn.execute(
                "INSERT OR REPLACE INTO jake_reaction(message_id, mine, emoji, created_at)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, mine, emoji, at],
            )?,
            None => self.conn.execute(
                "DELETE FROM jake_reaction WHERE message_id = ?1 AND mine = ?2",
                params![id, mine],
            )?,
        };
        Ok(())
    }

    /// Marks a message as important, or not any more.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_star(&self, id: &str, on: bool, at: DateTime<Utc>) -> Result<(), Error> {
        if on {
            self.conn.execute(
                "INSERT OR IGNORE INTO jake_star(message_id, created_at) VALUES (?1, ?2)",
                params![id, at],
            )?;
        } else {
            self.conn
                .execute("DELETE FROM jake_star WHERE message_id = ?1", [id])?;
        }
        Ok(())
    }

    /// Adds to messages what they answer, the reactions on them and whether they are important.
    ///
    /// # Errors
    /// Returns [`Error`] if a query fails.
    pub fn jake_marks(&self, messages: &mut [ThreadMessage]) -> Result<(), Error> {
        let mut reply = self
            .conn
            .prepare_cached("SELECT to_id, to_mine, quote FROM jake_reply WHERE message_id = ?1")?;
        let mut reactions = self.conn.prepare_cached(
            "SELECT mine, emoji, created_at FROM jake_reaction WHERE message_id = ?1
             ORDER BY mine DESC",
        )?;
        let mut star = self
            .conn
            .prepare_cached("SELECT 1 FROM jake_star WHERE message_id = ?1")?;
        for it in messages {
            it.starred = star.exists([&it.id])?;
            let quote = reply.query_row([&it.id], |row| {
                Ok(Quote {
                    id: row.get(0)?,
                    mine: row.get(1)?,
                    text: row.get(2)?,
                })
            });
            it.reply_to = quote.optional()?;
            let on = reactions.query_map([&it.id], |row| {
                Ok(Reaction {
                    mine: row.get(0)?,
                    emoji: row.get(1)?,
                    at: row.get(2)?,
                })
            })?;
            it.reactions = on.collect::<Result<_, _>>()?;
        }
        Ok(())
    }

    /// The person's messages no agent has yet, oldest first, without those that failed.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_unanswered(&self) -> Result<Vec<ThreadMessage>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, text, created_at, error, about FROM jake_message
             WHERE session_id IS NULL AND error IS NULL ORDER BY created_at, rowid",
        )?;
        let rows = query.query_map([], mine)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Notes which session got a message.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_message_given(&self, id: &str, session_id: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE jake_message SET session_id = ?2, error = NULL WHERE id = ?1",
            [id, session_id],
        )?;
        Ok(())
    }

    /// Notes why no agent got a message.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_message_failed(&self, id: &str, why: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE jake_message SET error = ?2, session_id = NULL WHERE id = ?1",
            [id, why],
        )?;
        Ok(())
    }

    /// Lets a message wait for an agent again.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_message_waits(&self, id: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE jake_message SET error = NULL, session_id = NULL WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// The messages a session got that were written after `after`, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_given_since(
        &self,
        session_id: &str,
        after: DateTime<Utc>,
    ) -> Result<Vec<String>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id FROM jake_message WHERE session_id = ?1 AND created_at > ?2
             ORDER BY created_at, rowid",
        )?;
        let rows = query.query_map(params![session_id, after], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// How many messages a session got, and when the last was written.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_messages_given(
        &self,
        session_id: &str,
    ) -> Result<(u32, Option<DateTime<Utc>>), Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT count(*), max(created_at) FROM jake_message WHERE session_id = ?1",
        )?;
        Ok(query.query_row([session_id], |row| Ok((row.get(0)?, row.get(1)?)))?)
    }

    /// When the conversation began.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_first_message(&self) -> Result<Option<DateTime<Utc>>, Error> {
        let mut query = self
            .conn
            .prepare_cached("SELECT min(created_at) FROM jake_message")?;
        Ok(query.query_row([], |row| row.get(0))?)
    }

    /// The person's messages since `from`, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_messages(&self, from: DateTime<Utc>) -> Result<Vec<ThreadMessage>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, text, created_at, error, about FROM jake_message WHERE created_at >= ?1
             ORDER BY created_at, rowid",
        )?;
        let rows = query.query_map([from], mine)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The session Jake talks through now: the newest one.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_chat(&self) -> Result<Option<JakeChat>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT run_id, agent, started_at, COALESCE((SELECT host_id FROM conversation_member
                WHERE conversation_id = run_id ORDER BY position DESC LIMIT 1), run_id)
             FROM jake_session WHERE kind = 'chat'
             ORDER BY started_at DESC, rowid DESC LIMIT 1",
        )?;
        let chat = query.query_row([], |row| {
            Ok(JakeChat {
                session_id: row.get(0)?,
                agent: row.get(1)?,
                started_at: row.get(2)?,
                host_id: row.get(3)?,
            })
        });
        Ok(chat.optional()?)
    }

    /// Every session he ever spoke in, by each id it is known by: chats of his, not of the person.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_chats(&self) -> Result<Vec<String>, Error> {
        let mut query = self.conn.prepare_cached(
            "WITH his(id) AS (SELECT run_id FROM jake_session WHERE kind = 'chat')
             SELECT id FROM his
             UNION SELECT host_id FROM conversation_member WHERE conversation_id IN his
             UNION SELECT native_id FROM conversation_member
                WHERE conversation_id IN his AND native_id IS NOT NULL",
        )?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every session of his: those he speaks in, and those of the agents that work on his tasks.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_sessions(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT run_id FROM jake_session
             UNION SELECT m.native_id FROM jake_session j JOIN conversation_member m
                ON j.run_id IN (m.conversation_id, m.host_id) WHERE m.native_id IS NOT NULL",
        )?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The chats that work for him now, by each id they are known by, with what they work on: the
    /// agents on his tasks, and the person's chats he waits for an answer from.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_working_chats(&self) -> Result<std::collections::HashMap<String, String>, Error> {
        let mut query = self.conn.prepare_cached(
            "WITH on_it(id, title) AS (
                SELECT j.run_id, t.title FROM jake_session j JOIN jake_task t ON t.id = j.task_id
                UNION SELECT substr(e.external_id, 6, CASE instr(e.external_id, '?on=')
                        WHEN 0 THEN length(e.external_id)
                        ELSE instr(e.external_id, '?on=') - 6 END), e.title FROM jake_brief_item b
                    JOIN jake_event e ON e.id = b.event_id
                    WHERE b.kind = 'working' AND b.dismissed_at IS NULL
                        AND e.external_id LIKE 'chat:%')
             SELECT id, title FROM on_it
             UNION SELECT m.host_id, title FROM on_it JOIN conversation_member m
                ON id IN (m.conversation_id, m.host_id, m.native_id)
             UNION SELECT m.native_id, title FROM on_it JOIN conversation_member m
                ON id IN (m.conversation_id, m.host_id, m.native_id) WHERE m.native_id IS NOT NULL",
        )?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Whether this session speaks as Jake now. One he spoke in before does not.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_speaks_in(&self, session_id: &str) -> Result<bool, Error> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM jake_session j
                LEFT JOIN conversation_member m ON m.conversation_id = j.run_id
             WHERE ?1 IN (j.run_id, m.host_id) AND j.run_id = (SELECT run_id FROM jake_session
                WHERE kind = 'chat' ORDER BY julianday(started_at) DESC, rowid DESC LIMIT 1))",
            [session_id],
            |row| row.get(0),
        )?)
    }

    /// What was said in Jake's sessions since `from`, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_said(&self, from: DateTime<Utc>) -> Result<Vec<Said>, Error> {
        let mut query = self.conn.prepare_cached(
            "WITH his(host, native) AS (
                SELECT m.host_id, m.native_id FROM jake_session j
                JOIN conversation_member m ON j.run_id IN (m.conversation_id, m.host_id)
                WHERE j.kind = 'chat')
             SELECT event_id, role = 'assistant', content, created_at FROM chat_event
             WHERE session_id IN (SELECT host FROM his UNION SELECT native FROM his)
                AND role IN ('user', 'assistant') AND coalesce(status, '') <> 'error'
                AND julianday(created_at) >= julianday(?1)
             ORDER BY julianday(created_at), turn_index, rowid",
        )?;
        let rows = query.query_map([from], |row| {
            Ok(Said {
                id: row.get(0)?,
                reply: row.get(1)?,
                text: row.get(2)?,
                at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Deletes what was said in the conversation before `before`. Important messages stay when
    /// `keep_important`, and so do those that no agent has got yet.
    ///
    /// # Errors
    /// Returns [`Error`] if the change fails.
    pub fn jake_clear_chat(
        &self,
        before: DateTime<Utc>,
        keep_important: bool,
    ) -> Result<(), Error> {
        const HIS: &str = "session_id IN (SELECT m.host_id FROM jake_session j
                JOIN conversation_member m ON j.run_id IN (m.conversation_id, m.host_id)
                WHERE j.kind = 'chat'
            UNION SELECT m.native_id FROM jake_session j
                JOIN conversation_member m ON j.run_id IN (m.conversation_id, m.host_id)
                WHERE j.kind = 'chat')";
        let old = "julianday(created_at) < julianday(?1)";
        let chats = self.jake_chats()?;
        let tx = self.conn.unchecked_transaction()?;
        if !keep_important {
            tx.execute(&format!("DELETE FROM jake_star WHERE {old}"), [before])?;
        }
        // An answer is found by what was asked before it. Kept alone, it is a row of its own.
        tx.execute(
            &format!(
                "INSERT OR IGNORE INTO jake_message(id, text, created_at, session_id, about)
                 SELECT event_id, content, created_at, '', ?2 FROM chat_event
                 WHERE {HIS} AND {old} AND event_id IN (SELECT message_id FROM jake_star)"
            ),
            params![before, noyce_core::jake::SAID],
        )?;
        crate::mark_deleted(
            &tx,
            &format!("SELECT event_id FROM chat_event WHERE {HIS} AND {old}"),
            [before],
        )?;
        tx.execute(
            &format!("DELETE FROM chat_event WHERE {HIS} AND {old}"),
            [before],
        )?;
        tx.execute(
            &format!(
                "DELETE FROM jake_message WHERE {old}
                 AND (session_id IS NOT NULL OR error IS NOT NULL)
                 AND id NOT IN (SELECT message_id FROM jake_star)"
            ),
            [before],
        )?;
        tx.execute_batch(
            "DELETE FROM jake_reply WHERE message_id NOT IN (SELECT id FROM jake_message);
             DELETE FROM jake_reaction WHERE message_id NOT LIKE 'news-%'
                AND message_id NOT IN (SELECT id FROM jake_message)
                AND message_id NOT IN (SELECT event_id FROM chat_event);",
        )?;
        // What he used on the way, for the sessions nothing is left of.
        for chat in chats {
            let left = "SELECT EXISTS(SELECT 1 FROM chat_event WHERE session_id = ?1)";
            if !tx.query_row(left, [&chat], |row| row.get::<_, bool>(0))? {
                crate::ledger::delete(&tx, &chat)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Where the turn of a chat of his stands: the state of its agent, when that last did
    /// something, and what that was.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_turn(&self, host: &str) -> Result<Option<Turn>, Error> {
        let mut last: Option<(String, DateTime<Utc>)> = None;
        for id in self.conversation_member_ids(host)? {
            let at = self
                .conn
                .query_row(
                    "SELECT last_event_at FROM session WHERE id = ?1",
                    [&id],
                    |row| row.get::<_, DateTime<Utc>>(0),
                )
                .optional()?;
            if let Some(at) = at.filter(|at| last.as_ref().is_none_or(|it| *at > it.1)) {
                last = Some((id, at));
            }
        }
        let Some((id, at)) = last else {
            return Ok(None);
        };
        let failure = self
            .conn
            .query_row(
                "SELECT content FROM chat_event WHERE session_id = ?1 AND status = 'error'
                    AND role = 'assistant' ORDER BY turn_index DESC LIMIT 1",
                [&id],
                |row| row.get(0),
            )
            .optional()?;
        let worked = self.conn.query_row(
            "SELECT max(created_at) FROM chat_event WHERE session_id = ?1 AND role = 'tool'",
            [&id],
            |row| row.get(0),
        )?;
        Ok(Some(Turn {
            state: self.session_state(&id)?,
            limited: self.live_inputs(&id)?.0.as_deref() == Some("rate_limited"),
            at,
            failure,
            worked,
        }))
    }

    /// What he said on another machine, as it was sent here.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_said_elsewhere(&self) -> Result<Vec<ThreadMessage>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, text, created_at, error, about FROM jake_message WHERE about = ?1",
        )?;
        let rows = query.query_map([noyce_core::jake::SAID], mine)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// When a message of the person was written.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_message_at(&self, id: &str) -> Result<Option<DateTime<Utc>>, Error> {
        let sql = "SELECT created_at FROM jake_message WHERE id = ?1";
        Ok(self
            .conn
            .query_row(sql, [id], |row| row.get(0))
            .optional()?)
    }

    /// Whether a message with this id is there.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_message_exists(&self, id: &str) -> Result<bool, Error> {
        let sql = "SELECT EXISTS(SELECT 1 FROM jake_message WHERE id = ?1)";
        Ok(self.conn.query_row(sql, [id], |row| row.get(0))?)
    }

    /// Adds something Jake himself writes in the thread: [`noyce_core::jake::REMINDER`], or
    /// [`noyce_core::jake::DUE`], which his agent still has to get.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_add_own(
        &self,
        id: &str,
        about: &str,
        text: &str,
        at: DateTime<Utc>,
    ) -> Result<(), Error> {
        let session = (about != noyce_core::jake::DUE).then_some("");
        self.conn.execute(
            "INSERT OR IGNORE INTO jake_message(id, text, created_at, session_id, about)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, text, at, session, about],
        )?;
        Ok(())
    }

    /// Adds a reminder, or replaces the one with its id. Gives its id.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_save_reminder(&self, it: &Reminder, now: DateTime<Utc>) -> Result<i64, Error> {
        let id = (it.id != 0).then_some(it.id);
        self.conn.execute(
            "INSERT INTO jake_reminder(id, text, first_local, repeat, act, due_at, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET
                text = excluded.text, first_local = excluded.first_local,
                repeat = excluded.repeat, act = excluded.act, due_at = excluded.due_at",
            params![
                id,
                it.text,
                it.first_local,
                it.repeat.to_string(),
                it.act,
                it.due_at,
                now
            ],
        )?;
        Ok(id.unwrap_or_else(|| self.conn.last_insert_rowid()))
    }

    /// All reminders, the next one first.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_reminders(&self) -> Result<Vec<Reminder>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, text, first_local, repeat, act, due_at FROM jake_reminder
             ORDER BY due_at, id",
        )?;
        let rows = query.query_map([], |row| {
            Ok(Reminder {
                id: row.get(0)?,
                text: row.get(1)?,
                first_local: row.get(2)?,
                repeat: Repeat::parse(&row.get::<_, String>(3)?).unwrap_or(Repeat::Never),
                act: row.get(4)?,
                due_at: row.get(5)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Takes a reminder away.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_remove_reminder(&self, id: i64) -> Result<bool, Error> {
        let gone = self
            .conn
            .execute("DELETE FROM jake_reminder WHERE id = ?1", [id])?;
        Ok(gone == 1)
    }

    /// Puts something on a list; the list is there once it has something on it. What is on it
    /// already and not done is not added twice.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_list_add(&self, list: &str, text: &str, at: DateTime<Utc>) -> Result<bool, Error> {
        let added = self.conn.execute(
            "INSERT INTO jake_list_item(list, text, created_at)
             SELECT lower(?1), ?2, ?3 WHERE NOT EXISTS(SELECT 1 FROM jake_list_item
                WHERE list = lower(?1) AND lower(text) = lower(?2) AND done_at IS NULL)",
            params![list, text, at],
        )?;
        Ok(added == 1)
    }

    /// Everything on the lists, or on one: open things first, in the order they were added.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn jake_lists(&self, list: Option<&str>) -> Result<Vec<ListItem>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, list, text, done_at FROM jake_list_item
             WHERE ?1 IS NULL OR list = lower(?1)
             ORDER BY list, done_at IS NOT NULL, done_at DESC, id",
        )?;
        let rows = query.query_map([list], |row| {
            Ok(ListItem {
                id: row.get(0)?,
                list: row.get(1)?,
                text: row.get(2)?,
                done_at: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ticks a thing off, or puts it back.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_list_done(&self, id: i64, at: Option<DateTime<Utc>>) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE jake_list_item SET done_at = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(changed == 1)
    }

    /// Takes a thing off its list.
    ///
    /// # Errors
    /// Returns [`Error`] if persistence fails.
    pub fn jake_list_remove(&self, id: i64) -> Result<bool, Error> {
        let gone = self
            .conn
            .execute("DELETE FROM jake_list_item WHERE id = ?1", [id])?;
        Ok(gone == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;

    fn at(minute: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 23, 9, minute, 0).unwrap()
    }

    #[test]
    fn a_database_from_before_the_chat_gets_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("noyce.db");
        Database::open(&path)
            .unwrap()
            .conn
            .execute_batch(
                "DROP TABLE jake_message; DROP TABLE jake_list_item; DROP TABLE jake_reminder;
                 DELETE FROM schema_migrations WHERE version=26;",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        assert!(db.jake_add_message("m1", "hi", at(1)).unwrap());
        assert!(!db.jake_add_message("m1", "hi", at(2)).unwrap(), "a retry");
        drop(db);
        let mine = Database::open(&path).unwrap().jake_messages(at(0)).unwrap();
        assert_eq!((mine.len(), mine[0].at), (1, at(1)));
    }

    #[test]
    fn a_message_keeps_what_it_answers_and_one_reaction_of_each_side() {
        let db = Database::open_in_memory().unwrap();
        db.jake_add_message("m1", "hi", at(1)).unwrap();
        db.jake_add_message("m2", "this one", at(2)).unwrap();
        let read = || {
            let mut all = db.jake_messages(at(0)).unwrap();
            db.jake_marks(&mut all).unwrap();
            all
        };
        let quote = Quote::of(&read()[0]);
        db.jake_replies_to("m2", &quote).unwrap();
        for (mine, emoji) in [(true, "a"), (true, "b"), (false, "c")] {
            db.jake_react("m1", mine, Some(emoji), at(3)).unwrap();
        }
        let all = read();
        assert_eq!(all[1].reply_to.as_ref(), Some(&quote));
        let on: Vec<_> = all[0]
            .reactions
            .iter()
            .map(|it| it.emoji.as_str())
            .collect();
        assert_eq!(on, ["b", "c"]);
        db.jake_react("m1", true, None, at(4)).unwrap();
        assert_eq!(read()[0].reactions.len(), 1);
        db.jake_star("m1", true, at(5)).unwrap();
        assert!(read()[0].starred && !read()[1].starred);
        db.jake_star("m1", false, at(6)).unwrap();
        assert!(!read()[0].starred);
    }

    #[test]
    fn a_message_waits_until_an_agent_has_it() {
        let db = Database::open_in_memory().unwrap();
        let waiting = || db.jake_unanswered().unwrap().len();
        db.jake_add_message("m1", "hi", at(1)).unwrap();
        db.jake_message_failed("m1", "No agent.").unwrap();
        assert_eq!(waiting(), 0);
        let said = db.jake_messages(at(0)).unwrap();
        assert_eq!(said[0].error.as_deref(), Some("No agent."));
        db.jake_add_message("m1", "hi", at(2)).unwrap();
        assert_eq!(waiting(), 1, "tried again");
        db.jake_message_given("m1", "h1").unwrap();
        assert_eq!(waiting(), 0);
        assert_eq!(db.jake_messages_given("h1").unwrap(), (1, Some(at(1))));
        assert_eq!(db.jake_messages_given("h2").unwrap(), (0, None));
    }

    #[test]
    fn lists_are_kept_by_name() {
        let db = Database::open_in_memory().unwrap();
        assert!(
            db.jake_list_add("Release", "Renew the certificate", at(1))
                .unwrap()
        );
        assert!(
            !db.jake_list_add("release", "renew the certificate", at(2))
                .unwrap()
        );
        db.jake_list_add("release", "Write the notes", at(3))
            .unwrap();
        db.jake_list_add("reading", "The Rust book", at(3)).unwrap();
        let of = |list| -> Vec<String> {
            let items = db.jake_lists(list).unwrap();
            items.into_iter().map(|it| it.text).collect()
        };
        let first = db.jake_lists(Some("Release")).unwrap()[0].id;
        assert!(db.jake_list_done(first, Some(at(4))).unwrap());
        assert_eq!(
            of(Some("release")),
            ["Write the notes", "Renew the certificate"]
        );
        assert!(
            db.jake_list_add("release", "Renew the certificate", at(5))
                .unwrap()
        );
        assert!(db.jake_list_remove(first).unwrap() && !db.jake_list_remove(first).unwrap());
        assert_eq!(of(None).len(), 3);
    }

    #[test]
    fn what_a_failed_request_says_is_no_answer_of_his() {
        let db = Database::open_in_memory().unwrap();
        db.jake_add_session("h1", None, "chat", "claude").unwrap();
        assert_eq!(db.jake_turn("h1").unwrap(), None);
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES('p','p','/p','p');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES
                    ('claude:a','claude-code','cli','p','error','2026-12-23T09:00:00Z','2026-12-23T09:03:00Z');
                 INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES
                    ('h1','h1','claude:a',0);
                 INSERT INTO activity_event(session_id,timestamp,kind) VALUES
                    ('claude:a','2026-12-23T09:03:00Z','error');
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,status,created_at) VALUES
                    ('1','claude:a',0,'user','hi',NULL,'2026-12-23T09:01:00Z'),
                    ('2','claude:a',1,'tool','ls',NULL,'2026-12-23T09:02:00Z'),
                    ('3','claude:a',2,'assistant','Login expired','error','2026-12-23T09:03:00Z');",
            )
            .unwrap();
        assert_eq!(db.jake_said(at(0)).unwrap().len(), 1, "only the question");
        let turn = db.jake_turn("h1").unwrap().unwrap();
        assert_eq!(turn.state, Some(noyce_core::SessionState::Error));
        assert_eq!(turn.failure.as_deref(), Some("Login expired"));
        assert_eq!((turn.at, turn.worked), (at(3), Some(at(2))));

        // Such a chat takes the next message. One at its limit waits for that.
        let all = db.list_active_sessions(10).unwrap();
        assert!(!db.held_by_limit(&all[0]).unwrap());
        assert!(!turn.limited);
        db.conn
            .execute(
                "INSERT INTO activity_event(session_id,timestamp,kind) VALUES ('claude:a','2026-12-23T09:04:00Z','rate_limited')",
                [],
            )
            .unwrap();
        assert!(db.held_by_limit(&all[0]).unwrap());
        assert!(db.jake_turn("h1").unwrap().unwrap().limited);
    }

    #[test]
    fn only_his_own_sessions_are_in_the_thread() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.jake_chat().unwrap(), None);
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES('p','p','/p','p');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES
                    ('codex:a','codex','cli','p','idle','2026-12-23T09:00:00Z','2026-12-23T09:00:00Z'),
                    ('codex:b','codex','cli','p','idle','2026-12-23T09:00:00Z','2026-12-23T09:00:00Z');
                 INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES
                    ('h1-again','h1','codex:a',0),('h2','h2','codex:b',0);
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at) VALUES
                    ('1','codex:a',0,'user','hi','2026-12-23T09:01:00Z'),
                    ('2','codex:a',1,'tool','ls','2026-12-23T09:02:00Z'),
                    ('3','codex:a',2,'assistant','Hey.','2026-12-23T09:03:00Z'),
                    ('4','codex:b',0,'assistant','Not Jake.','2026-12-23T09:03:00Z');",
            )
            .unwrap();
        db.jake_add_session("h1", None, "chat", "codex").unwrap();
        db.jake_add_session("h2", Some("t"), "step", "codex")
            .unwrap();
        let said = db.jake_said(at(0)).unwrap();
        let texts: Vec<_> = said.iter().map(|it| (it.reply, it.text.as_str())).collect();
        assert_eq!(texts, [(false, "hi"), (true, "Hey.")]);
        assert_eq!(db.jake_said(at(2)).unwrap().len(), 1);
        let chat = db.jake_chat().unwrap().unwrap();
        assert_eq!((&*chat.session_id, &*chat.host_id), ("h1", "h1-again"));
        assert!(db.jake_speaks_in("h1-again").unwrap());
        assert!(db.jake_speaks_in("h1").unwrap() && !db.jake_speaks_in("h2").unwrap());
    }

    #[test]
    fn a_cleared_chat_keeps_what_is_important_and_what_still_waits() {
        for keep in [true, false] {
            let db = Database::open_in_memory().unwrap();
            db.conn
                .execute_batch(
                    "INSERT INTO project(id,canonical_key,repo_root,name) VALUES('p','p','/p','p');
                     INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at) VALUES
                        ('codex:a','codex','cli','p','idle','2026-12-23T09:00:00Z','2026-12-23T09:00:00Z'),
                        ('codex:b','codex','cli','p','idle','2026-12-23T09:00:00Z','2026-12-23T09:00:00Z');
                     INSERT INTO conversation_member(host_id,conversation_id,native_id,position) VALUES
                        ('h1','h1','codex:a',0),('h2','h2','codex:b',0);
                     INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at) VALUES
                        ('1','codex:a',0,'user','one','2026-12-23T09:01:00Z'),
                        ('2','codex:a',1,'assistant','First.','2026-12-23T09:02:00Z'),
                        ('3','codex:a',2,'user','two','2026-12-23T09:03:00Z'),
                        ('4','codex:a',3,'assistant','Second.','2026-12-23T09:04:00Z'),
                        ('5','codex:a',4,'assistant','Later.','2026-12-23T11:00:00Z'),
                        ('6','codex:b',0,'assistant','Not Jake.','2026-12-23T09:03:00Z');",
                )
                .unwrap();
            db.jake_add_session("h1", None, "chat", "codex").unwrap();
            for (id, given) in [("m1", true), ("m2", true), ("m3", false)] {
                db.jake_add_message(id, id, at(1)).unwrap();
                if given {
                    db.jake_message_given(id, "h1").unwrap();
                }
            }
            for id in ["m2", "2", "4"] {
                db.jake_star(id, true, at(1)).unwrap();
            }
            db.jake_react("m1", true, Some("\u{1f44d}"), at(1)).unwrap();
            let before = "2026-12-23T10:00:00Z".parse().unwrap();
            db.jake_clear_chat(before, keep).unwrap();

            let all = |sql: &str| -> Vec<String> {
                let mut query = db.conn.prepare(sql).unwrap();
                let rows = query.query_map([], |row| row.get(0)).unwrap();
                rows.collect::<Result<_, _>>().unwrap()
            };
            let kept: &[&str] = if keep {
                &["2", "4", "m2", "m3"]
            } else {
                &["m3"]
            };
            assert_eq!(all("SELECT id FROM jake_message ORDER BY id"), kept);
            assert_eq!(
                all("SELECT event_id FROM chat_event ORDER BY event_id"),
                ["5", "6"]
            );
            assert!(all("SELECT message_id FROM jake_reaction").is_empty());
        }
    }
}
