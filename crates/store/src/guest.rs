//! People the owner lets see chosen chats, and what they suggested.
//!
//! Nothing here opens a room: of an invitation's secret only the hash is kept, and the key of
//! this computer lies in a private file.

use super::*;
use noyce_core::guest::{Level, MAX_GUESTS, MAX_WAITING, clean_name};
use rusqlite::{OptionalExtension, Row};

/// How long an ended guest and their suggestions are still listed, in seconds.
const KEPT: i64 = 30 * 24 * 3600;

/// Where a guest is on the way in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuestState {
    /// The link was made and nobody used it.
    Invited,
    /// Somebody used it and waits for the owner to compare the code.
    Asking,
    /// The owner let them in.
    In,
    /// Taken back, refused or run out.
    Ended,
}

impl GuestState {
    /// The word it is stored and sent as.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Invited => "invited",
            Self::Asking => "asking",
            Self::In => "in",
            Self::Ended => "ended",
        }
    }

    /// An unknown word lets nobody in.
    fn parse(word: &str) -> Self {
        match word {
            "invited" => Self::Invited,
            "asking" => Self::Asking,
            "in" => Self::In,
            _ => Self::Ended,
        }
    }
}

/// One guest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    /// Names them on this computer.
    pub id: String,
    /// Their own room at the relay.
    pub room: String,
    /// The name they gave; empty until they used the link.
    pub name: String,
    /// What they may do.
    pub level: Level,
    /// Where they are.
    pub state: GuestState,
    /// The key of their browser, from the first use of the link on.
    pub peer_key: Option<String>,
    /// When the link was made, in seconds since 1970.
    pub created_at: i64,
    /// When their access ends.
    pub ends_at: i64,
    /// The chats they may see.
    pub chats: Vec<String>,
}

impl Guest {
    /// Whether they may read `chat` at `now`. Asked anew for every request.
    #[must_use]
    pub fn sees(&self, chat: &str, now: i64) -> bool {
        self.is_in(now) && self.chats.iter().any(|it| it == chat)
    }

    /// Whether the owner let them in and their time is not over.
    #[must_use]
    pub fn is_in(&self, now: i64) -> bool {
        self.state == GuestState::In && now < self.ends_at
    }
}

/// What became of a suggestion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionState {
    /// The owner has not answered.
    Waiting,
    /// The owner said yes, and it is on its way to the agent.
    Sending,
    /// The agent has it.
    Sent,
    /// The owner said no.
    Declined,
    /// The guest took it back.
    TakenBack,
}

impl SuggestionState {
    /// The word it is stored and sent as.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Declined => "declined",
            Self::TakenBack => "taken_back",
        }
    }

    /// An unknown word is never one that can still be sent.
    fn parse(word: &str) -> Self {
        match word {
            "waiting" => Self::Waiting,
            "sending" => Self::Sending,
            "sent" => Self::Sent,
            "taken_back" => Self::TakenBack,
            _ => Self::Declined,
        }
    }
}

/// A prompt a guest wrote for the owner to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Names it; the message sent to the agent carries it too, so it is never sent twice.
    pub id: String,
    /// Who wrote it.
    pub guest: String,
    /// Their name.
    pub name: String,
    /// The chat it is for.
    pub chat: String,
    /// All of it.
    pub text: String,
    /// What became of it.
    pub state: SuggestionState,
    /// When it was written, in seconds since 1970.
    pub created_at: i64,
}

/// Why a suggestion was not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// They may not suggest in this chat, or no longer.
    NoAccess,
    /// [`MAX_WAITING`] of theirs wait already.
    TooMany,
}

const GUEST: &str = "SELECT id, room, name, level, state, peer_key, created_at, ends_at FROM guest";
const SUGGESTION: &str = "SELECT s.id, s.guest_id, g.name, s.conversation_id, s.text, s.state, \
     s.created_at FROM guest_suggestion s JOIN guest g ON g.id=s.guest_id";

fn suggestion(row: &Row<'_>) -> rusqlite::Result<Suggestion> {
    Ok(Suggestion {
        id: row.get(0)?,
        guest: row.get(1)?,
        name: row.get(2)?,
        chat: row.get(3)?,
        text: row.get(4)?,
        state: SuggestionState::parse(&row.get::<_, String>(5)?),
        created_at: row.get(6)?,
    })
}

/// Applies schema v35: guests, the chats each may see, and their suggestions.
pub(crate) fn migrate_v35(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS guest (
            id TEXT PRIMARY KEY,
            room TEXT NOT NULL UNIQUE,
            secret_hash TEXT NOT NULL,
            name TEXT NOT NULL DEFAULT '',
            level TEXT NOT NULL,
            state TEXT NOT NULL,
            peer_key TEXT,
            created_at INTEGER NOT NULL,
            ends_at INTEGER NOT NULL,
            ended_at INTEGER
        );
        CREATE TABLE IF NOT EXISTS guest_chat (
            guest_id TEXT NOT NULL REFERENCES guest(id) ON DELETE CASCADE,
            conversation_id TEXT NOT NULL,
            PRIMARY KEY (guest_id, conversation_id)
        );
        CREATE TABLE IF NOT EXISTS guest_suggestion (
            id TEXT PRIMARY KEY,
            guest_id TEXT NOT NULL REFERENCES guest(id) ON DELETE CASCADE,
            conversation_id TEXT NOT NULL,
            text TEXT NOT NULL,
            state TEXT NOT NULL,
            created_at INTEGER NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_guest_suggestion_chat
            ON guest_suggestion(conversation_id, state);
        INSERT OR IGNORE INTO schema_migrations(version, applied_at)
            VALUES (35, datetime('now'));",
    )?;
    Ok(())
}

/// Takes a deleted chat away from every guest. One who sees no other chat has nothing left here.
pub(crate) fn delete_chat(conn: &Connection, conversation: &str) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM guest_suggestion WHERE conversation_id=?1",
        [conversation],
    )?;
    let seen = conn.execute(
        "DELETE FROM guest_chat WHERE conversation_id=?1",
        [conversation],
    )?;
    if seen > 0 {
        conn.execute(
            "UPDATE guest SET state='ended', ended_at=CAST(strftime('%s','now') AS INTEGER)
             WHERE state<>'ended' AND id NOT IN (SELECT guest_id FROM guest_chat)",
            [],
        )?;
    }
    Ok(())
}

impl Database {
    /// Keeps an invitation to `chats`. `false` when [`MAX_GUESTS`] have access already.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn invite_guest(&self, guest: &Guest, secret_hash: &str) -> Result<bool, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let now = guest.created_at;
        tx.execute(
            "UPDATE guest SET state='ended', ended_at=ends_at WHERE state<>'ended' AND ends_at<=?1",
            [now],
        )?;
        // By hand: whether a connection follows the references depends on a setting of it.
        for of in [
            "DELETE FROM guest_suggestion WHERE guest_id IN",
            "DELETE FROM guest_chat WHERE guest_id IN",
            "DELETE FROM guest WHERE id IN",
        ] {
            tx.execute(
                &format!("{of} (SELECT id FROM guest WHERE state='ended' AND ended_at<?1)"),
                [now - KEPT],
            )?;
        }
        let have: i64 = tx.query_row(
            "SELECT COUNT(*) FROM guest WHERE state<>'ended'",
            [],
            |row| row.get(0),
        )?;
        if usize::try_from(have).unwrap_or(usize::MAX) >= MAX_GUESTS || guest.chats.is_empty() {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO guest(id, room, secret_hash, level, state, created_at, ends_at)
             VALUES (?1, ?2, ?3, ?4, 'invited', ?5, ?6)",
            params![
                guest.id,
                guest.room,
                secret_hash,
                guest.level.word(),
                now,
                guest.ends_at
            ],
        )?;
        for chat in &guest.chats {
            tx.execute(
                "INSERT OR IGNORE INTO guest_chat(guest_id, conversation_id) VALUES (?1, ?2)",
                [&guest.id, chat],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    fn guests_where(&self, filter: &str, value: &str) -> Result<Vec<Guest>, Error> {
        let mut query = self
            .conn
            .prepare_cached(&format!("{GUEST} {filter} ORDER BY created_at, id"))?;
        let rows = query
            .query_map([value], |row| {
                Ok((
                    Guest {
                        id: row.get(0)?,
                        room: row.get(1)?,
                        name: row.get(2)?,
                        level: Level::View,
                        state: GuestState::parse(&row.get::<_, String>(4)?),
                        peer_key: row.get(5)?,
                        created_at: row.get(6)?,
                        ends_at: row.get(7)?,
                        chats: Vec::new(),
                    },
                    row.get::<_, String>(3)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut chats = self.conn.prepare_cached(
            "SELECT conversation_id FROM guest_chat WHERE guest_id=?1 ORDER BY conversation_id",
        )?;
        rows.into_iter()
            .map(|(mut guest, level)| {
                // A level a newer Noyce knows is none this one may guess at.
                match Level::parse(&level) {
                    Some(level) => guest.level = level,
                    None => guest.state = GuestState::Ended,
                }
                guest.chats = chats
                    .query_map([&guest.id], |row| row.get(0))?
                    .collect::<Result<_, _>>()?;
                Ok(guest)
            })
            .collect()
    }

    /// Every guest, the ended ones of the last 30 days too, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn guests(&self) -> Result<Vec<Guest>, Error> {
        self.guests_where("WHERE id<>?1", "")
    }

    /// One guest as they are now.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn guest(&self, id: &str) -> Result<Option<Guest>, Error> {
        Ok(self.guests_where("WHERE id=?1", id)?.pop())
    }

    /// Uses the link of guest `id`: once, with the right secret, before it runs out. The browser
    /// with `peer_key` then waits for the owner. `false` for anything else, without saying why.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn join_guest(
        &self,
        id: &str,
        secret_hash: &str,
        peer_key: &str,
        name: &str,
        now: i64,
    ) -> Result<bool, Error> {
        let Some(name) = clean_name(name).filter(|_| !peer_key.is_empty()) else {
            return Ok(false);
        };
        let used = self.conn.execute(
            "UPDATE guest SET state='asking', peer_key=?3, name=?4
             WHERE id=?1 AND secret_hash=?2 AND state='invited' AND ends_at>?5",
            params![id, secret_hash, peer_key, name, now],
        )?;
        Ok(used == 1)
    }

    /// The owner compared the code of the browser with `peer_key` and lets it in.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn admit_guest(&self, id: &str, peer_key: &str, now: i64) -> Result<bool, Error> {
        let admitted = self.conn.execute(
            "UPDATE guest SET state='in' WHERE id=?1 AND peer_key=?2 AND state='asking' AND ends_at>?3",
            params![id, peer_key, now],
        )?;
        Ok(admitted == 1)
    }

    /// Changes what a guest may do. It counts from their next request on.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn set_guest_level(&self, id: &str, level: Level) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE guest SET level=?2 WHERE id=?1 AND state<>'ended'",
            [id, level.word()],
        )?;
        Ok(changed == 1)
    }

    /// Ends a guest's access, for good. What they suggested and nobody answered goes with it.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn end_guest(&self, id: &str, now: i64) -> Result<bool, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let ended = tx.execute(
            "UPDATE guest SET state='ended', ended_at=?2 WHERE id=?1 AND state<>'ended'",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE guest_suggestion SET state='declined' WHERE guest_id=?1 AND state='waiting'",
            [id],
        )?;
        tx.commit()?;
        Ok(ended == 1)
    }

    /// Keeps what guest `guest` suggests for `chat`, if they may at `now`. The same `id` again
    /// (a retry after a lost answer) keeps one.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn suggest(
        &self,
        guest: &str,
        chat: &str,
        id: &str,
        text: &str,
        now: i64,
    ) -> Result<Result<(), Refused>, Error> {
        let tx = self.conn.unchecked_transaction()?;
        let may = self
            .guest(guest)?
            .is_some_and(|it| it.level == Level::Suggest && it.sees(chat, now));
        if !may {
            return Ok(Err(Refused::NoAccess));
        }
        let owner: Option<String> = tx
            .query_row(
                "SELECT guest_id FROM guest_suggestion WHERE id=?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(owner) = owner {
            return Ok(if owner == guest {
                Ok(())
            } else {
                Err(Refused::NoAccess)
            });
        }
        let waiting: i64 = tx.query_row(
            "SELECT COUNT(*) FROM guest_suggestion WHERE guest_id=?1 AND state='waiting'",
            [guest],
            |row| row.get(0),
        )?;
        if usize::try_from(waiting).unwrap_or(usize::MAX) >= MAX_WAITING {
            return Ok(Err(Refused::TooMany));
        }
        tx.execute(
            "INSERT INTO guest_suggestion(id, guest_id, conversation_id, text, state, created_at)
             VALUES (?1, ?2, ?3, ?4, 'waiting', ?5)",
            params![id, guest, chat, text, now],
        )?;
        // Answered ones are only a list to look back at.
        tx.execute(
            "DELETE FROM guest_suggestion WHERE guest_id=?1 AND state NOT IN ('waiting','sending')
             AND id NOT IN (SELECT id FROM guest_suggestion WHERE guest_id=?1
                            ORDER BY created_at DESC, id DESC LIMIT 100)",
            [guest],
        )?;
        tx.commit()?;
        Ok(Ok(()))
    }

    /// A guest's own suggestions for `chat`, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn suggestions_of(&self, guest: &str, chat: &str) -> Result<Vec<Suggestion>, Error> {
        let mut query = self.conn.prepare_cached(&format!(
            "{SUGGESTION} WHERE s.guest_id=?1 AND s.conversation_id=?2 ORDER BY s.created_at, s.id"
        ))?;
        let rows = query.query_map([guest, chat], suggestion)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// What waits for the owner's answer, from guests who still have access, oldest first.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn waiting_suggestions(&self, now: i64) -> Result<Vec<Suggestion>, Error> {
        let mut query = self.conn.prepare_cached(&format!(
            "{SUGGESTION} WHERE s.state IN ('waiting','sending') AND g.state='in' AND g.ends_at>?1
             ORDER BY s.created_at, s.id"
        ))?;
        let rows = query.query_map([now], suggestion)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Takes back a suggestion of `guest` that still waits.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn take_back_suggestion(&self, guest: &str, id: &str) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE guest_suggestion SET state='taken_back'
             WHERE id=?1 AND guest_id=?2 AND state='waiting'",
            [id, guest],
        )?;
        Ok(changed == 1)
    }

    /// The owner says no.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn decline_suggestion(&self, id: &str) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "UPDATE guest_suggestion SET state='declined' WHERE id=?1 AND state='waiting'",
            [id],
        )?;
        Ok(changed == 1)
    }

    /// The owner says yes to exactly `text`: gives it to the one caller who sends it. `None` when
    /// it no longer waits, reads otherwise than what the owner saw, or its guest has no access.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn claim_suggestion(
        &self,
        id: &str,
        text: &str,
        now: i64,
    ) -> Result<Option<Suggestion>, Error> {
        let claimed = self.conn.execute(
            "UPDATE guest_suggestion SET state='sending' WHERE id=?1 AND text=?2 AND state='waiting'
             AND guest_id IN (SELECT id FROM guest WHERE state='in' AND ends_at>?3)",
            params![id, text, now],
        )?;
        if claimed != 1 {
            return Ok(None);
        }
        Ok(self
            .conn
            .query_row(&format!("{SUGGESTION} WHERE s.id=?1"), [id], suggestion)
            .optional()?)
    }

    /// Says whether a claimed suggestion reached the agent. One that did not waits again.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn finish_suggestion(&self, id: &str, sent: bool) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE guest_suggestion SET state=?2 WHERE id=?1 AND state='sending'",
            [id, if sent { "sent" } else { "waiting" }],
        )?;
        Ok(())
    }

    /// At start: what a stop cut off while it was sent waits for the owner again.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn recover_suggestions(&self) -> Result<usize, Error> {
        Ok(self.conn.execute(
            "UPDATE guest_suggestion SET state='waiting' WHERE state='sending'",
            [],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    fn invite(db: &Database, id: &str, level: Level, chats: &[&str]) -> bool {
        let guest = Guest {
            id: id.into(),
            room: format!("room-{id}"),
            name: String::new(),
            level,
            state: GuestState::Invited,
            peer_key: None,
            created_at: NOW,
            ends_at: NOW + 3600,
            chats: chats.iter().map(|it| (*it).to_owned()).collect(),
        };
        db.invite_guest(&guest, &format!("hash-{id}"))
            .expect("invite")
    }

    fn inside(db: &Database, id: &str, level: Level, chats: &[&str]) {
        assert!(invite(db, id, level, chats));
        let hash = format!("hash-{id}");
        assert!(db.join_guest(id, &hash, "key", "Mia", NOW).expect("join"));
        assert!(db.admit_guest(id, "key", NOW).expect("admit"));
    }

    fn db() -> Database {
        Database::open_in_memory().expect("database")
    }

    #[test]
    fn a_link_works_once_with_its_secret_and_only_until_it_runs_out() {
        let db = db();
        assert!(invite(&db, "g", Level::View, &["chat"]));
        let join = |hash: &str, key: &str, name: &str, now: i64| {
            db.join_guest("g", hash, key, name, now).expect("join")
        };
        assert!(!join("hash-other", "key", "Mia", NOW));
        assert!(!join("hash-g", "key", "Mia", NOW + 3600), "run out");
        assert!(!join("hash-g", "key", " \u{200b} ", NOW), "no name");
        assert!(!join("hash-g", "", "Mia", NOW), "no key");
        assert_eq!(db.guest("g").unwrap().unwrap().state, GuestState::Invited);
        assert!(join("hash-g", "key", "Mia", NOW));
        assert!(!join("hash-g", "thief", "Eve", NOW), "used");
        let guest = db.guest("g").expect("read").expect("guest");
        assert_eq!(
            (guest.name.as_str(), guest.peer_key.as_deref(), guest.state),
            ("Mia", Some("key"), GuestState::Asking)
        );
    }

    #[test]
    fn nobody_sees_anything_before_the_owner_lets_that_browser_in() {
        let db = db();
        assert!(invite(&db, "g", Level::View, &["chat"]));
        let sees = |chat: &str, now: i64| db.guest("g").unwrap().unwrap().sees(chat, now);
        assert!(!sees("chat", NOW));
        assert!(!db.admit_guest("g", "key", NOW).unwrap(), "nobody came");
        assert!(db.join_guest("g", "hash-g", "key", "Mia", NOW).unwrap());
        assert!(!sees("chat", NOW));
        assert!(!db.admit_guest("g", "other", NOW).unwrap(), "another key");
        assert!(db.admit_guest("g", "key", NOW).unwrap());
        assert!(sees("chat", NOW));
        assert!(!sees("another", NOW));
        assert!(!sees("chat", NOW + 3600), "run out");
        assert!(db.end_guest("g", NOW).unwrap());
        assert!(!sees("chat", NOW));
        // Ended is for good.
        assert!(!db.join_guest("g", "hash-g", "key", "Mia", NOW).unwrap());
        assert!(!db.admit_guest("g", "key", NOW).unwrap());
        assert!(!db.set_guest_level("g", Level::Suggest).unwrap());
        assert!(!db.end_guest("g", NOW).unwrap());
    }

    #[test]
    fn only_so_many_have_access_and_ended_ones_make_room() {
        let db = db();
        assert!(!invite(&db, "none", Level::View, &[]), "no chat");
        for number in 0..MAX_GUESTS {
            assert!(invite(&db, &format!("g{number}"), Level::View, &["chat"]));
        }
        assert!(!invite(&db, "more", Level::View, &["chat"]));
        assert_eq!(db.guests().unwrap().len(), MAX_GUESTS);
        assert!(db.end_guest("g0", NOW - KEPT - 1).unwrap());
        assert!(invite(&db, "more", Level::View, &["chat"]));
        assert!(db.guest("g0").unwrap().is_none(), "long ended");
        let chats: i64 = db
            .conn
            .query_row(
                "SELECT COUNT(*) FROM guest_chat WHERE guest_id='g0'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(chats, 0);
    }

    #[test]
    fn a_level_this_noyce_does_not_know_lets_nobody_in() {
        let db = db();
        inside(&db, "g", Level::Suggest, &["chat"]);
        db.conn
            .execute("UPDATE guest SET level='work'", [])
            .unwrap();
        let guest = db.guest("g").unwrap().unwrap();
        assert!(!guest.is_in(NOW));
        assert_eq!(
            db.suggest("g", "chat", "s", "x", NOW).unwrap(),
            Err(Refused::NoAccess)
        );
    }

    #[test]
    fn who_may_suggest_does_so_in_their_chats_and_as_long_as_they_may() {
        let db = db();
        inside(&db, "view", Level::View, &["chat"]);
        inside(&db, "g", Level::Suggest, &["chat"]);
        let suggest = |guest: &str, chat: &str, id: &str, now: i64| {
            db.suggest(guest, chat, id, "Run the tests", now).unwrap()
        };
        assert_eq!(suggest("view", "chat", "s", NOW), Err(Refused::NoAccess));
        assert_eq!(suggest("nobody", "chat", "s", NOW), Err(Refused::NoAccess));
        assert_eq!(suggest("g", "secret", "s", NOW), Err(Refused::NoAccess));
        assert_eq!(
            suggest("g", "chat", "s", NOW + 3600),
            Err(Refused::NoAccess)
        );
        assert_eq!(suggest("g", "chat", "s", NOW), Ok(()));
        assert_eq!(suggest("g", "chat", "s", NOW), Ok(()), "a retry");
        assert_eq!(db.suggestions_of("g", "chat").unwrap().len(), 1);
        // Less access counts at once.
        assert!(db.set_guest_level("g", Level::View).unwrap());
        assert_eq!(suggest("g", "chat", "s2", NOW), Err(Refused::NoAccess));
        // Another guest cannot take, see or take back this one.
        assert!(db.set_guest_level("view", Level::Suggest).unwrap());
        assert_eq!(suggest("view", "chat", "s", NOW), Err(Refused::NoAccess));
        assert!(db.suggestions_of("view", "chat").unwrap().is_empty());
        assert!(!db.take_back_suggestion("view", "s").unwrap());
        assert!(db.take_back_suggestion("g", "s").unwrap());
        assert!(!db.take_back_suggestion("g", "s").unwrap());
        assert!(
            db.claim_suggestion("s", "Run the tests", NOW)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn only_so_many_suggestions_wait() {
        let db = db();
        inside(&db, "g", Level::Suggest, &["chat"]);
        for number in 0..MAX_WAITING {
            let id = format!("s{number}");
            assert_eq!(db.suggest("g", "chat", &id, "x", NOW).unwrap(), Ok(()));
        }
        assert_eq!(
            db.suggest("g", "chat", "more", "x", NOW).unwrap(),
            Err(Refused::TooMany)
        );
        assert!(db.decline_suggestion("s0").unwrap());
        assert_eq!(db.suggest("g", "chat", "more", "x", NOW).unwrap(), Ok(()));
    }

    #[test]
    fn a_yes_sends_once_what_the_owner_read() {
        let db = db();
        inside(&db, "g", Level::Suggest, &["chat"]);
        db.suggest("g", "chat", "s", "Run the tests", NOW)
            .unwrap()
            .unwrap();
        assert_eq!(db.waiting_suggestions(NOW).unwrap()[0].name, "Mia");
        let claim = |text: &str, now: i64| db.claim_suggestion("s", text, now).unwrap();
        assert!(claim("Delete the tests", NOW).is_none());
        assert!(claim("Run the tests", NOW + 3600).is_none(), "run out");
        let claimed = claim("Run the tests", NOW).expect("claimed");
        assert_eq!(
            (claimed.chat.as_str(), claimed.state),
            ("chat", SuggestionState::Sending)
        );
        assert!(claim("Run the tests", NOW).is_none(), "a second yes");
        assert!(!db.decline_suggestion("s").unwrap(), "too late for a no");
        // The agent did not get it: it waits again, also after a stop in between.
        db.finish_suggestion("s", false).unwrap();
        assert!(claim("Run the tests", NOW).is_some());
        assert_eq!(db.recover_suggestions().unwrap(), 1);
        assert!(claim("Run the tests", NOW).is_some());
        db.finish_suggestion("s", true).unwrap();
        assert!(claim("Run the tests", NOW).is_none());
        assert_eq!(db.recover_suggestions().unwrap(), 0);
        assert!(db.waiting_suggestions(NOW).unwrap().is_empty());
        let state = db.suggestions_of("g", "chat").unwrap()[0].state;
        assert_eq!(state, SuggestionState::Sent);
    }

    #[test]
    fn what_an_ended_guest_suggested_is_not_offered() {
        let db = db();
        inside(&db, "g", Level::Suggest, &["chat"]);
        db.suggest("g", "chat", "s", "x", NOW).unwrap().unwrap();
        assert!(db.waiting_suggestions(NOW + 3600).unwrap().is_empty());
        assert!(db.end_guest("g", NOW).unwrap());
        assert!(db.waiting_suggestions(NOW).unwrap().is_empty());
        assert!(db.claim_suggestion("s", "x", NOW).unwrap().is_none());
    }

    #[test]
    fn a_deleted_chat_leaves_its_guests() {
        let db = db();
        inside(&db, "one", Level::Suggest, &["chat"]);
        inside(&db, "two", Level::Suggest, &["chat", "other"]);
        db.suggest("two", "chat", "s", "x", NOW).unwrap().unwrap();
        db.delete_conversation_chat("chat").expect("delete");
        assert_eq!(db.guest("one").unwrap().unwrap().state, GuestState::Ended);
        let two = db.guest("two").unwrap().unwrap();
        assert_eq!(
            (two.state, two.chats),
            (GuestState::In, vec!["other".to_owned()])
        );
        assert!(db.suggestions_of("two", "chat").unwrap().is_empty());
    }
}
