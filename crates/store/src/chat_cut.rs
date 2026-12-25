//! Places where a person went back in a chat and went on from before one of their messages.
//!
//! Nothing is deleted: a row here only says which messages the chat no longer shows. They stay
//! readable as an earlier version of it. A chat's messages come in the order (segment, place in
//! the agent's log, time, id), so one place in that order and the segment the chat went on in are
//! enough, also for messages stored later.

use super::*;

macro_rules! hidden {
    () => {
        "c.conversation_id=?1 AND (
            (segment < c.goes_on AND (segment,turn_index,created_at,event_id)
                >= (c.cut_segment,c.cut_turn,c.cut_at,c.cut_event))
            OR (segment = c.goes_on AND turn_index < c.skip))"
    };
}

/// The condition that keeps the messages a chat shows, in a query whose `?1` is the chat and
/// whose rows have `segment` and the columns of `chat_event`.
pub(crate) const SHOWN: &str = concat!(
    "NOT EXISTS (SELECT 1 FROM chat_cut c WHERE ",
    hidden!(),
    ")"
);

/// The condition that leaves out what an agent's own copy of a session only repeats, in a query
/// over the rows `ce` of `chat_event`, whichever chat they are in.
pub(crate) const NOT_REPEATED: &str = "NOT EXISTS (SELECT 1 FROM chat_cut c
    JOIN conversation_member m ON m.conversation_id=c.conversation_id AND m.position=c.goes_on
    WHERE m.native_id=ce.session_id AND ce.turn_index<c.skip)";

/// The messages of one earlier version: what the cut `?2` took out and none before it had.
const VERSION: &str = concat!(
    "segment < (SELECT goes_on FROM chat_cut WHERE id=?2)
     AND EXISTS (SELECT 1 FROM chat_cut c WHERE c.id=?2 AND ",
    hidden!(),
    ") AND NOT EXISTS (SELECT 1 FROM chat_cut c
        WHERE c.goes_on < (SELECT goes_on FROM chat_cut WHERE id=?2) AND ",
    hidden!(),
    ")"
);

/// What a person and an agent said, without thoughts and steps.
const SAID: &str = "role IN ('user','assistant') AND coalesce(status,'')<>'thinking'";

const EVENTS: &str = "WITH members AS (
        SELECT native_id, host_id, position FROM conversation_member WHERE conversation_id=?1
        UNION ALL SELECT a.native_id, a.native_id, (SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1)
            FROM conversation_native_alias a WHERE a.conversation_id=?1
    ), events AS (
        SELECT e.rowid AS seq, e.*, m.position AS segment
        FROM chat_event e JOIN members m ON e.session_id=m.native_id OR e.session_id=m.host_id
    )";

/// How a chat goes on from before one of its messages.
#[derive(Debug, Clone, Copy)]
pub struct GoBack<'a> {
    /// The chat, by any of its ids.
    pub chat: &'a str,
    /// The person's message it goes back to before.
    pub event_id: &'a str,
    /// The host the chat goes on in. It need not run yet: the next message starts it.
    pub host: &'a str,
    /// The agent's own copy of the talk up to there and the session it was made from. Without
    /// one the chat goes on in a new session.
    pub copy: Option<(&'a str, &'a str)>,
    /// Bytes of the copy's log that repeat what the chat already shows.
    pub skip: i64,
    /// The first message has to bring the talk so far.
    pub needs_context: bool,
    /// The agent, folder and model it goes on with.
    pub launch: &'a ConversationLaunch,
}

/// From when until when.
pub type Span = (DateTime<Utc>, DateTime<Utc>);

/// One of the person's messages that a chat shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownMessage {
    /// The agent session or host it was sent in.
    pub session: String,
    /// Its place in the agent's log.
    pub at: i64,
    /// When it was sent.
    pub said_at: DateTime<Utc>,
    /// Nothing was said in the chat before it.
    pub first: bool,
}

/// An earlier version of a chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatCut {
    /// Names the version.
    pub id: String,
    /// When the person went back.
    pub at: DateTime<Utc>,
    /// The last message the chat still shows before that place; `None` at its start.
    pub after_event: Option<String>,
    /// How much was said in the version after that place.
    pub messages: u32,
    /// The change that put files back with it, while that can be undone.
    pub undo: Option<String>,
}

/// Part of schema v33: the places a person went back to.
pub(crate) fn create(conn: &Connection) -> Result<(), Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_cut (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            cut_segment INTEGER NOT NULL,
            cut_turn INTEGER NOT NULL,
            cut_at TEXT NOT NULL,
            cut_event TEXT NOT NULL,
            goes_on INTEGER NOT NULL,
            skip INTEGER NOT NULL,
            last_seq INTEGER NOT NULL,
            made_at TEXT NOT NULL,
            undo TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_chat_cut ON chat_cut(conversation_id, goes_on);",
    )?;
    Ok(())
}

pub(crate) fn delete(conn: &Connection, conversation: &str) -> Result<(), Error> {
    conn.execute(
        "DELETE FROM chat_cut WHERE conversation_id=?1",
        [conversation],
    )?;
    Ok(())
}

impl Database {
    /// Lets a chat go on from before one of the person's messages, in a new part of it. Gives the
    /// id of the earlier version, or `None` when the chat does not show that message.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written; then nothing changed.
    pub fn go_back(&self, to: &GoBack<'_>) -> Result<Option<String>, Error> {
        let root = self.conversation_id(to.chat)?;
        let tx = self.conn.unchecked_transaction()?;
        // Sessions the agent began by itself count as the newest part, whichever that is. Their
        // place has to stay when a new part comes after them.
        tx.execute(
            "INSERT OR IGNORE INTO conversation_member(host_id,conversation_id,native_id,position)
             SELECT native_id, ?1, native_id,
                (SELECT MAX(position) FROM conversation_member WHERE conversation_id=?1)
                    + ROW_NUMBER() OVER (ORDER BY rowid)
             FROM conversation_native_alias WHERE conversation_id=?1",
            [&root],
        )?;
        tx.execute(
            "DELETE FROM conversation_native_alias WHERE conversation_id=?1",
            [&root],
        )?;
        let place: Option<(i64, i64, String)> = tx
            .query_row(
                &format!(
                    "{EVENTS} SELECT segment, turn_index, created_at FROM events
                     WHERE event_id=?2 AND role='user' AND {SHOWN}"
                ),
                [root.as_str(), to.event_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((segment, turn, said_at)) = place else {
            return Ok(None);
        };
        if let Some((copy, from)) = to.copy {
            // The copy's log is read later; the next message needs to know the session now.
            tx.execute(
                "INSERT OR IGNORE INTO session(id,agent,surface,project_id,model,title,state,started_at,last_event_at,cwd,profile_id)
                 SELECT ?1,agent,surface,project_id,model,title,'idle',?3,?3,cwd,profile_id FROM session WHERE id=?2",
                params![copy, from, Utc::now()],
            )?;
        }
        let goes_on: i64 = tx.query_row(
            "SELECT MAX(position)+1 FROM conversation_member WHERE conversation_id=?1",
            [&root],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO conversation_member(host_id,conversation_id,native_id,position,needs_context,agent,repo,requested_model)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                to.host,
                root,
                to.copy.map(|(copy, _)| copy),
                goes_on,
                to.needs_context,
                to.launch.agent,
                to.launch.repo,
                to.launch.model,
            ],
        )?;
        tx.execute(
            "INSERT INTO chat_cut(id,conversation_id,cut_segment,cut_turn,cut_at,cut_event,goes_on,skip,last_seq,made_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,(SELECT COALESCE(MAX(rowid),0) FROM chat_event),?9)",
            params![
                to.host,
                root,
                segment,
                turn,
                said_at,
                to.event_id,
                goes_on,
                to.skip,
                Utc::now()
            ],
        )?;
        if let Some((copy, _)) = to.copy {
            crate::ledger::attach(&tx, copy)?;
        }
        tx.commit()?;
        Ok(Some(to.host.to_owned()))
    }

    /// Finds one of the person's messages in a chat, `None` when the chat does not show it.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn shown_message(&self, chat: &str, event: &str) -> Result<Option<ShownMessage>, Error> {
        let root = self.conversation_id(chat)?;
        Ok(self
            .conn
            .query_row(
                &format!(
                    "{EVENTS} SELECT session_id, turn_index, created_at, NOT EXISTS (
                         SELECT 1 FROM events WHERE {SHOWN} AND {SAID}
                           AND (segment,turn_index,created_at,event_id) <
                               (SELECT segment,turn_index,created_at,event_id FROM events WHERE event_id=?2))
                     FROM events WHERE event_id=?2 AND role='user' AND {SHOWN}"
                ),
                [root.as_str(), event],
                |row| {
                    Ok(ShownMessage {
                        session: row.get(0)?,
                        at: row.get(1)?,
                        said_at: row.get(2)?,
                        first: row.get(3)?,
                    })
                },
            )
            .optional()?)
    }

    /// The earlier versions of a chat, oldest first. One that is inside another is left out.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn chat_cuts(&self, id: &str) -> Result<Vec<ChatCut>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self.conn.prepare_cached(
            "SELECT o.id, o.made_at, o.undo FROM chat_cut o WHERE o.conversation_id=?1
               AND NOT EXISTS (SELECT 1 FROM chat_cut c WHERE c.conversation_id=?1 AND c.goes_on > o.goes_on
                   AND (o.cut_segment,o.cut_turn,o.cut_at,o.cut_event)
                       >= (c.cut_segment,c.cut_turn,c.cut_at,c.cut_event))
             ORDER BY o.goes_on",
        )?;
        let cuts = statement
            .query_map([&root], |row| {
                Ok(ChatCut {
                    id: row.get(0)?,
                    at: row.get(1)?,
                    undo: row.get(2)?,
                    after_event: None,
                    messages: 0,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        cuts.into_iter()
            .map(|cut| {
                let after_event = self
                    .conn
                    .query_row(
                        &format!(
                            "{EVENTS} SELECT event_id FROM events WHERE {SHOWN} AND {SAID}
                             AND (segment,turn_index,created_at,event_id) <
                                (SELECT cut_segment,cut_turn,cut_at,cut_event FROM chat_cut WHERE id=?2)
                             ORDER BY segment DESC,turn_index DESC,created_at DESC,event_id DESC LIMIT 1"
                        ),
                        [&root, &cut.id],
                        |row| row.get(0),
                    )
                    .optional()?;
                let messages = self.conn.query_row(
                    &format!("{EVENTS} SELECT count(*) FROM events WHERE {VERSION} AND {SAID}"),
                    [&root, &cut.id],
                    |row| row.get(0),
                )?;
                Ok(ChatCut {
                    after_event,
                    messages,
                    ..cut
                })
            })
            .collect()
    }

    /// The newest `limit` messages of an earlier version that the chat no longer shows, or those
    /// before the message `before`.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn chat_version(
        &self,
        id: &str,
        version: &str,
        limit: u32,
        before: Option<&str>,
    ) -> Result<Vec<(i64, ChatEvent)>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self.conn.prepare(&format!(
            "{EVENTS} SELECT event_id,session_id,segment*1000000000+turn_index,role,content,tool_name,status,created_at,seq
             FROM events WHERE {VERSION}
               AND (?4 IS NULL OR (segment,turn_index,created_at,event_id) <
                    (SELECT segment,turn_index,created_at,event_id FROM events WHERE event_id=?4))
             ORDER BY segment DESC,turn_index DESC,created_at DESC,event_id DESC LIMIT ?3"
        ))?;
        let rows = statement.query_map(
            params![root, version, limit, before],
            crate::chat::chat_event_with_seq_from_row,
        )?;
        let mut events = rows.collect::<Result<Vec<_>, _>>()?;
        events.reverse();
        Ok(events)
    }

    /// The earlier version that has a message the chat no longer shows.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn chat_version_with(&self, id: &str, event: &str) -> Result<Option<String>, Error> {
        let root = self.conversation_id(id)?;
        let versions = self
            .conn
            .prepare_cached("SELECT id FROM chat_cut WHERE conversation_id=?1 ORDER BY goes_on")?
            .query_map([&root], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        for version in versions {
            let here: bool = self.conn.query_row(
                &format!(
                    "{EVENTS} SELECT EXISTS(SELECT 1 FROM events WHERE event_id=?3 AND {VERSION})"
                ),
                [root.as_str(), &version, event],
                |row| row.get(0),
            )?;
            if here {
                return Ok(Some(version));
            }
        }
        Ok(None)
    }

    /// Whether the person went back in the chat after message `seq` was stored: who has the
    /// messages up to it then shows some the chat no longer has.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn went_back_since(&self, id: &str, seq: i64) -> Result<bool, Error> {
        let root = self.conversation_id(id)?;
        Ok(self
            .conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM chat_cut WHERE conversation_id=?1 AND last_seq>=?2)",
            )?
            .query_row(params![root, seq], |row| row.get(0))?)
    }

    /// The times a chat no longer shows: from each message gone back to, until the person did.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn times_gone_back(&self, id: &str) -> Result<Vec<Span>, Error> {
        let root = self.conversation_id(id)?;
        let mut statement = self
            .conn
            .prepare_cached("SELECT cut_at, made_at FROM chat_cut WHERE conversation_id=?1")?;
        let rows = statement.query_map([root], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>().map_err(Error::from)
    }

    /// Remembers the change that put files back with an earlier version, or that it is undone.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be written.
    pub fn set_cut_undo(&self, version: &str, undo: Option<&str>) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE chat_cut SET undo=?2 WHERE id=?1",
            params![version, undo],
        )?;
        Ok(())
    }

    /// The log an agent keeps of its session `raw`, as it was last read.
    ///
    /// # Errors
    /// Returns [`Error`] if the store cannot be read.
    pub fn session_log(&self, raw: &str) -> Result<Option<String>, Error> {
        Ok(self
            .conn
            .query_row(
                "SELECT file_path FROM source_file WHERE substr(file_path, -length(?1))=?1
                 ORDER BY last_ingested_at DESC LIMIT 1",
                [format!("{raw}.jsonl")],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chat `one`: five messages in Codex, in its host `one`.
    fn world() -> Database {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','p','fixture','p');
                 INSERT INTO session(id,agent,surface,project_id,model,title,state,started_at,last_event_at,cwd)
                 VALUES ('codex:a','codex','cli','p','gpt','Cart','idle','2026-10-30T00:00:00Z','2026-10-30T00:00:00Z','/w');",
            )
            .unwrap();
        db.save_conversation_launch("one", "codex", "/w", Some("gpt"))
            .unwrap();
        db.bind_conversation_host("one", "codex:a").unwrap();
        for (turn, text) in ["ask", "answer", "more", "done", "last"].iter().enumerate() {
            say(&db, "codex:a", turn as i64 * 10, text);
        }
        db
    }

    fn say(db: &Database, session: &str, turn: i64, text: &str) {
        let role = if ["answer", "done", "other answer"].contains(&text) {
            ChatRole::Assistant
        } else {
            ChatRole::User
        };
        db.conn
            .execute(
                "INSERT OR IGNORE INTO session(id,agent,surface,project_id,model,title,state,started_at,last_event_at,cwd)
                 SELECT ?1,agent,surface,project_id,model,title,state,started_at,last_event_at,cwd FROM session WHERE id='codex:a'",
                [session],
            )
            .unwrap();
        db.insert_chat_event(&ChatEvent {
            event_id: format!("{session}/{text}"),
            session_id: session.into(),
            turn_index: turn,
            role,
            content: text.into(),
            created_at: Utc::now(),
            tool_name: None,
            status: None,
        })
        .unwrap();
    }

    fn back(
        db: &Database,
        event: &str,
        host: &str,
        copy: Option<&str>,
        skip: i64,
    ) -> Option<String> {
        let launch = db.conversation_launch("one").unwrap().unwrap();
        db.go_back(&GoBack {
            chat: "codex:a",
            event_id: event,
            host,
            copy: copy.map(|copy| (copy, "codex:a")),
            skip,
            needs_context: copy.is_none(),
            launch: &launch,
        })
        .unwrap()
    }

    fn texts(events: Vec<(i64, ChatEvent)>) -> Vec<String> {
        events.into_iter().map(|(_, event)| event.content).collect()
    }

    fn shown(db: &Database) -> Vec<String> {
        let all = texts(db.conversation_chat_with_seq("one", None, None).unwrap());
        assert_eq!(
            texts(db.conversation_chat_forward("one", None, None).unwrap()),
            all
        );
        assert_eq!(
            texts(db.conversation_chat_after_seq("one", 0, 100).unwrap()),
            all
        );
        all
    }

    #[test]
    fn what_came_after_leaves_the_chat_and_stays_readable() {
        let db = world();
        let seen = db.newest_chat_seq().unwrap();
        assert!(!db.went_back_since("one", seen).unwrap());
        let message = |event| db.shown_message("codex:a", event).unwrap();
        assert!(message("codex:a/ask").unwrap().first);
        let more = message("codex:a/more").unwrap();
        assert_eq!(
            (more.session.as_str(), more.at, more.first),
            ("codex:a", 20, false)
        );
        assert_eq!(message("codex:a/done"), None, "the agent's own words");
        let first = back(&db, "codex:a/more", "two", None, 0).unwrap();
        assert_eq!(shown(&db), ["ask", "answer"]);
        assert_eq!(db.shown_message("one", "codex:a/last").unwrap(), None);
        assert!(db.went_back_since("one", seen).unwrap());
        assert_eq!(
            db.conversation_target("one").unwrap(),
            Some(("two".into(), None, true)),
            "a new session that has to be told the talk so far"
        );
        // The old agent's last words may be stored late, the new one's at once.
        say(&db, "codex:a", 50, "done late");
        db.bind_conversation_host("two", "codex:b").unwrap();
        say(&db, "codex:b", 0, "other");
        say(&db, "codex:b", 10, "other answer");
        assert_eq!(shown(&db), ["ask", "answer", "other", "other answer"]);
        assert!(
            !db.went_back_since("one", db.newest_chat_seq().unwrap())
                .unwrap()
        );
        assert_eq!(
            texts(db.chat_version("one", &first, 100, None).unwrap()),
            ["more", "done", "last", "done late"]
        );
        assert_eq!(
            texts(
                db.chat_version("one", &first, 2, Some("codex:a/last"))
                    .unwrap()
            ),
            ["more", "done"]
        );
        let cuts = db.chat_cuts("codex:b").unwrap();
        assert_eq!(cuts.len(), 1);
        assert_eq!(cuts[0].after_event.as_deref(), Some("codex:a/answer"));
        assert_eq!(cuts[0].messages, 4);
    }

    /// The copy's log repeats the messages before the cut under new ids. Search must not offer
    /// them a second time, and the picture of a turn must not take one for the new message.
    #[test]
    fn what_a_copy_repeats_is_no_message_of_its_own() {
        let db = world();
        let seen = db.newest_chat_seq().unwrap();
        back(&db, "codex:a/more", "two", Some("codex:c"), 100).unwrap();
        for (turn, text) in [(0, "ask"), (10, "answer"), (100, "other")] {
            say(&db, "codex:c", turn, text);
        }
        let found = |query: &str| -> Vec<String> {
            let page = db
                .search_chat_messages(query, &crate::ChatSearchFilters::default())
                .unwrap();
            assert_eq!(page.total, page.hits.len());
            page.hits.into_iter().map(|hit| hit.event_id).collect()
        };
        assert_eq!(found("ask"), ["codex:a/ask"]);
        assert_eq!(found("other"), ["codex:c/other"]);
        let id = |event: Option<(i64, String, DateTime<Utc>)>| event.map(|it| it.1);
        assert_eq!(
            id(db.first_user_event_after("one", seen).unwrap()).as_deref(),
            Some("codex:c/other")
        );
        assert_eq!(
            id(db.newest_user_event("one").unwrap()).as_deref(),
            Some("codex:c/other")
        );
    }

    #[test]
    fn going_back_again_keeps_every_version() {
        let db = world();
        let first = back(&db, "codex:a/last", "two", None, 0).unwrap();
        db.bind_conversation_host("two", "codex:b").unwrap();
        say(&db, "codex:b", 0, "other");
        assert_eq!(
            back(&db, "codex:a/last", "three", None, 0),
            None,
            "a message the chat no longer shows"
        );
        assert_eq!(
            db.conversation_target("one")
                .unwrap()
                .map(|target| target.0),
            Some("two".into()),
            "a refusal changes nothing"
        );
        // The message after the first way back, edited too: both versions are at one place.
        let second = back(&db, "codex:b/other", "three", None, 0).unwrap();
        db.bind_conversation_host("three", "codex:c").unwrap();
        say(&db, "codex:c", 0, "third");
        assert_eq!(shown(&db), ["ask", "answer", "more", "done", "third"]);
        assert_eq!(db.chat_cuts("one").unwrap().len(), 2);
        // Further back than both: they are now inside the newest earlier version.
        let whole = back(&db, "codex:a/ask", "four", None, 0).unwrap();
        assert!(shown(&db).is_empty());
        let cuts = db.chat_cuts("one").unwrap();
        assert_eq!(cuts.len(), 1);
        assert_eq!(
            (cuts[0].id.as_str(), &cuts[0].after_event),
            (whole.as_str(), &None)
        );
        let version = |id: &str| texts(db.chat_version("one", id, 100, None).unwrap());
        assert_eq!(version(&whole), ["ask", "answer", "more", "done", "third"]);
        assert_eq!(version(&first), ["last"]);
        assert_eq!(version(&second), ["other"]);
        assert_eq!(
            db.chat_version_with("one", "codex:b/other").unwrap(),
            Some(second)
        );
        assert_eq!(db.chat_version_with("one", "nowhere").unwrap(), None);
        assert_eq!(db.conversation_first_user_event("one").unwrap(), None);
    }

    #[test]
    fn a_copy_the_agent_made_shows_only_what_is_new_in_it() {
        let db = world();
        back(&db, "codex:a/more", "two", Some("codex:copy"), 30).unwrap();
        assert_eq!(
            db.conversation_target("one").unwrap(),
            Some(("two".into(), Some("codex:copy".into()), false))
        );
        let session = db.get_session_focus_target("codex:copy").unwrap().unwrap();
        assert_eq!(
            session.repo_root.as_deref(),
            Some("/w"),
            "it can be started at once"
        );
        for (turn, text) in [(0, "ask"), (10, "answer"), (20, "/cost"), (30, "other")] {
            say(&db, "codex:copy", turn, text);
        }
        assert_eq!(shown(&db), ["ask", "answer", "other"]);
        assert_eq!(db.chat_cuts("one").unwrap()[0].messages, 3);
    }

    #[test]
    fn a_session_the_agent_began_by_itself_keeps_its_place() {
        let db = world();
        db.bind_conversation_host("one", "codex:own").unwrap();
        say(&db, "codex:own", 0, "fresh");
        say(&db, "codex:own", 10, "fresher");
        back(&db, "codex:own/fresher", "two", None, 0).unwrap();
        assert_eq!(
            shown(&db),
            ["ask", "answer", "more", "done", "last", "fresh"]
        );
        assert_eq!(db.conversation_id("codex:own").unwrap(), "one");
    }

    #[test]
    fn a_deleted_chat_forgets_where_it_went_back() {
        let db = world();
        let version = back(&db, "codex:a/more", "two", None, 0).unwrap();
        db.set_cut_undo(&version, Some("files")).unwrap();
        assert_eq!(
            db.chat_cuts("one").unwrap()[0].undo.as_deref(),
            Some("files")
        );
        assert_eq!(db.times_gone_back("one").unwrap().len(), 1);
        db.delete_conversation_chat("one").unwrap();
        assert!(db.chat_cuts("one").unwrap().is_empty());
        assert!(db.times_gone_back("one").unwrap().is_empty());
    }

    #[test]
    fn a_log_is_found_by_the_end_of_its_name() {
        let db = world();
        db.conn
            .execute_batch(
                "INSERT INTO source_file(file_path,last_read_offset,file_size,fingerprint,last_ingested_at) VALUES
                 ('/s/rollout-2026-abc.jsonl',0,0,'','2026-10-30T00:00:00Z'),
                 ('/s/abc/subagents/agent-1.jsonl',0,0,'','2026-10-31T00:00:00Z');",
            )
            .unwrap();
        assert_eq!(
            db.session_log("abc").unwrap().as_deref(),
            Some("/s/rollout-2026-abc.jsonl")
        );
        assert_eq!(db.session_log("zzz").unwrap(), None);
    }
}
