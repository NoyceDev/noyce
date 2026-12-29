//! Where a chat stands in the list: pinned, snoozed, archived. Kept beside its own title, so
//! every device shows the same.

use super::*;
use std::collections::HashSet;

/// Every id a chat `p.id` answers to in the `session` table.
const SESSIONS_OF_P: &str = "SELECT p.id
     UNION ALL SELECT native_id FROM conversation_member WHERE conversation_id = p.id AND native_id IS NOT NULL
     UNION ALL SELECT native_id FROM conversation_native_alias WHERE conversation_id = p.id";

/// The sessions of pinned chats, read from the few pinned rows alone.
pub(crate) const PINNED_SESSIONS: &str = "SELECT id FROM conversation_presentation WHERE pinned = 1
     UNION SELECT m.native_id FROM conversation_presentation p JOIN conversation_member m ON m.conversation_id = p.id WHERE p.pinned = 1 AND m.native_id IS NOT NULL
     UNION SELECT m.host_id FROM conversation_presentation p JOIN conversation_member m ON m.conversation_id = p.id WHERE p.pinned = 1
     UNION SELECT a.native_id FROM conversation_presentation p JOIN conversation_native_alias a ON a.conversation_id = p.id WHERE p.pinned = 1";

/// Applies schema v31: pin and snooze, and what automatic archiving has to remember.
pub(crate) fn migrate_v31(conn: &mut Connection) -> Result<(), Error> {
    let has: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_table_info('conversation_presentation') WHERE name='pinned')",
        [],
        |row| row.get(0),
    )?;
    let tx = conn.savepoint()?;
    if !has {
        // `snooze_waited`: it already needed the person when they snoozed it.
        // `kept_at`: when the person last put it back in the list, which counts as using it.
        // `tidied_at`: when Noyce archived it by itself; empty when the person did.
        tx.execute_batch(
            "ALTER TABLE conversation_presentation ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE conversation_presentation ADD COLUMN snoozed_until TEXT;
             ALTER TABLE conversation_presentation ADD COLUMN snooze_waited INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE conversation_presentation ADD COLUMN kept_at TEXT;
             ALTER TABLE conversation_presentation ADD COLUMN tidied_at TEXT;",
        )?;
    }
    tx.execute_batch(
        "CREATE INDEX IF NOT EXISTS idx_presentation_pinned ON conversation_presentation(id) WHERE pinned = 1;
         CREATE INDEX IF NOT EXISTS idx_presentation_snoozed ON conversation_presentation(id) WHERE snoozed_until IS NOT NULL;
         CREATE INDEX IF NOT EXISTS idx_presentation_tidied ON conversation_presentation(id) WHERE tidied_at IS NOT NULL;
         INSERT OR IGNORE INTO schema_migrations(version, applied_at) VALUES (31, datetime('now'));",
    )?;
    tx.commit()?;
    Ok(())
}

/// Where a chat stands in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChatPlace {
    /// Out of the list until it is restored.
    pub archived: bool,
    /// On top of its project, however old.
    pub pinned: bool,
    /// Out of the list until this moment.
    pub snoozed_until: Option<DateTime<Utc>>,
}

/// A chat that is out of the list for a while.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnoozedChat {
    /// The conversation.
    pub id: String,
    /// When it comes back.
    pub until: DateTime<Utc>,
    /// It already needed the person when they snoozed it.
    pub waited: bool,
}

fn moment(text: Option<String>) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&text?)
        .ok()
        .map(|at| at.with_timezone(&Utc))
}

impl Database {
    /// Where the conversation `root` stands in the list. A snooze that is over is not reported.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn chat_place(&self, root: &str, now: DateTime<Utc>) -> Result<ChatPlace, Error> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT archived, pinned, snoozed_until FROM conversation_presentation WHERE id = ?1",
            )?
            .query_row([root], |row| {
                Ok(ChatPlace {
                    archived: row.get(0)?,
                    pinned: row.get(1)?,
                    snoozed_until: moment(row.get(2)?).filter(|until| *until > now),
                })
            })
            .optional()?
            .unwrap_or_default())
    }

    /// Pins a chat to the top of its project, or lets it go.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn pin_chat(&self, id: &str, pinned: bool, now: DateTime<Utc>) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "INSERT INTO conversation_presentation(id,pinned,kept_at) VALUES (?1,?2,?3)
             ON CONFLICT(id) DO UPDATE SET pinned=excluded.pinned, kept_at=excluded.kept_at",
            params![root, pinned, now.to_rfc3339()],
        )?;
        Ok(())
    }

    /// Takes a chat out of the list until `until`, or puts it back with `None`. `waited` says
    /// that it needs the person already, so that question does not wake it.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn snooze_chat(
        &self,
        id: &str,
        until: Option<DateTime<Utc>>,
        waited: bool,
        now: DateTime<Utc>,
    ) -> Result<(), Error> {
        let root = self.conversation_id(id)?;
        self.conn.execute(
            "INSERT INTO conversation_presentation(id,snoozed_until,snooze_waited,kept_at) VALUES (?1,?2,?3,?4)
             ON CONFLICT(id) DO UPDATE SET snoozed_until=excluded.snoozed_until,
                snooze_waited=excluded.snooze_waited, kept_at=excluded.kept_at",
            params![
                root,
                until.map(|at| at.to_rfc3339()),
                waited,
                now.to_rfc3339()
            ],
        )?;
        Ok(())
    }

    /// Every snoozed chat, also those whose time has come.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn snoozed_chats(&self) -> Result<Vec<SnoozedChat>, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT id, snoozed_until, snooze_waited FROM conversation_presentation WHERE snoozed_until IS NOT NULL",
        )?;
        let rows = query.query_map([], |row| {
            Ok(SnoozedChat {
                id: row.get(0)?,
                // A moment nobody can read is over, so the chat is never lost.
                until: moment(row.get(1)?).unwrap_or_default(),
                waited: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Notes that what a snoozed chat waited for is settled, so its next question wakes it.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn settle_snoozed_chat(&self, root: &str) -> Result<(), Error> {
        self.conn.execute(
            "UPDATE conversation_presentation SET snooze_waited=0 WHERE id=?1",
            [root],
        )?;
        Ok(())
    }

    /// Whether one of these sessions asked for an approval since `since` that is still open.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn awaits_approval(&self, ids: &[String], since: DateTime<Utc>) -> Result<bool, Error> {
        let mut query = self.conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM session WHERE id=?1 AND state='awaiting_approval' AND julianday(last_event_at) >= julianday(?2))",
        )?;
        let since = since.to_rfc3339();
        for id in ids {
            if query.query_row([id.as_str(), &since], |row| row.get(0))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Listed chats that nobody and no agent used since `before`: not archived, pinned, snoozed
    /// or put back since. Subagents count as use of their chat.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn chats_unused_since(&self, before: DateTime<Utc>) -> Result<Vec<String>, Error> {
        let mut query = self.conn.prepare(
            "WITH used AS (
                SELECT COALESCE(m.conversation_id, a.conversation_id, s.id) AS id, MAX(s.last_event_at) AS last
                FROM session s
                LEFT JOIN conversation_member m ON m.native_id = s.id
                LEFT JOIN conversation_native_alias a ON a.native_id = s.id
                WHERE s.parent_session_id IS NULL AND s.surface <> 'cloud'
                GROUP BY 1
            )
            SELECT used.id FROM used LEFT JOIN conversation_presentation p ON p.id = used.id
            WHERE used.last < ?1
              AND COALESCE(p.archived, 0) = 0 AND COALESCE(p.pinned, 0) = 0 AND p.snoozed_until IS NULL
              AND (p.kept_at IS NULL OR p.kept_at < ?1)
              AND NOT EXISTS (SELECT 1 FROM hidden_conversation h WHERE h.id = used.id)
              AND NOT EXISTS (SELECT 1 FROM session c WHERE c.last_event_at >= ?1 AND c.parent_session_id IN (
                SELECT used.id
                UNION ALL SELECT native_id FROM conversation_member WHERE conversation_id = used.id AND native_id IS NOT NULL
                UNION ALL SELECT native_id FROM conversation_native_alias WHERE conversation_id = used.id))
            ORDER BY used.last",
        )?;
        let rows = query.query_map([before.to_rfc3339()], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ids of chats with a message that has not reached the agent: queued, scheduled, failed or
    /// waiting for a limit to reset.
    ///
    /// # Errors
    /// Returns an error if the database cannot be read.
    pub fn chats_with_unsent_messages(&self) -> Result<HashSet<String>, Error> {
        let mut query = self.conn.prepare(
            "SELECT conversation_id FROM scheduled_message WHERE status IN ('pending','delivering','failed','uncertain')
             UNION SELECT session_id FROM queued_message
             UNION SELECT session_id FROM resume_queue",
        )?;
        let rows = query.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Archives a chat because of the person's rule. It comes back when it is used again. Does
    /// nothing, and says so, when the person pinned, snoozed or archived it meanwhile.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn archive_chat_by_rule(&self, root: &str, now: DateTime<Utc>) -> Result<bool, Error> {
        let changed = self.conn.execute(
            "INSERT INTO conversation_presentation(id,archived,tidied_at) VALUES (?1,1,?2)
             ON CONFLICT(id) DO UPDATE SET archived=1, tidied_at=excluded.tidied_at
             WHERE archived=0 AND pinned=0 AND snoozed_until IS NULL",
            params![root, now.to_rfc3339()],
        )?;
        Ok(changed > 0)
    }

    /// Puts back every chat the rule archived that was used since. Returns how many.
    ///
    /// # Errors
    /// Returns an error if the database cannot be updated.
    pub fn restore_chats_used_again(&self) -> Result<usize, Error> {
        Ok(self.conn.execute(
            &format!(
                "UPDATE conversation_presentation AS p SET archived=0, tidied_at=NULL
                 WHERE p.tidied_at IS NOT NULL AND EXISTS (
                    SELECT 1 FROM session s WHERE s.id IN ({SESSIONS_OF_P}) AND s.last_event_at > p.tidied_at)"
            ),
            [],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    /// `(id, last used)` as sessions of one project.
    fn chats(rows: &[(&str, &str)]) -> Database {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo')",
                [],
            )
            .unwrap();
        for (id, last) in rows {
            add(&db, id, None, last);
        }
        db
    }

    fn add(db: &Database, id: &str, parent: Option<&str>, last: &str) {
        db.conn
            .execute(
                "INSERT INTO session(id,agent,surface,project_id,parent_session_id,state,started_at,last_event_at)
                 VALUES (?1,'codex','cli','p',?2,'idle',?3,?3)",
                params![id, parent, at(last).to_rfc3339()],
            )
            .unwrap();
    }

    fn member(db: &Database, host: &str, native: &str) {
        db.conn
            .execute(
                "INSERT INTO conversation_member(host_id,conversation_id,native_id,position,agent,repo) VALUES (?1,?1,?2,0,'codex','/repo')",
                [host, native],
            )
            .unwrap();
    }

    const NOW: &str = "2026-12-25T10:00:00Z";
    const WEEK_AGO: &str = "2026-12-18T10:00:00Z";
    const OLD: &str = "2026-11-01T10:00:00Z";

    #[test]
    fn v31_upgrades_a_v30_database_and_keeps_what_was_archived() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("v30.sqlite");
        drop(Database::open(&path).unwrap());
        Connection::open(&path)
            .unwrap()
            .execute_batch(
                "DROP INDEX idx_presentation_pinned; DROP INDEX idx_presentation_snoozed; DROP INDEX idx_presentation_tidied;
                 ALTER TABLE conversation_presentation DROP COLUMN pinned;
                 ALTER TABLE conversation_presentation DROP COLUMN snoozed_until;
                 ALTER TABLE conversation_presentation DROP COLUMN snooze_waited;
                 ALTER TABLE conversation_presentation DROP COLUMN kept_at;
                 ALTER TABLE conversation_presentation DROP COLUMN tidied_at;
                 DELETE FROM schema_migrations WHERE version=31;
                 INSERT INTO conversation_presentation(id,title,archived) VALUES ('old','Kept',1);",
            )
            .unwrap();
        let db = Database::open(&path).unwrap();
        assert_eq!(
            db.chat_presentation("old").unwrap(),
            (Some("Kept".into()), true)
        );
        let place = db.chat_place("old", at(NOW)).unwrap();
        assert!(place.archived && !place.pinned && place.snoozed_until.is_none());
        drop(db);
        Database::open(&path).expect("a second start changes nothing");
    }

    #[test]
    fn pin_snooze_and_archive_do_not_touch_each_other_or_the_title() {
        let db = chats(&[("a", OLD)]);
        db.rename_chat("a", "Mine").unwrap();
        db.pin_chat("a", true, at(NOW)).unwrap();
        db.snooze_chat("a", Some(at("2026-12-26T09:00:00Z")), false, at(NOW))
            .unwrap();
        db.archive_chat("a", true).unwrap();
        db.archive_chat("a", false).unwrap();
        let place = db.chat_place("a", at(NOW)).unwrap();
        assert!(place.pinned && !place.archived);
        assert_eq!(place.snoozed_until, Some(at("2026-12-26T09:00:00Z")));
        assert_eq!(db.chat_title("a").unwrap().as_deref(), Some("Mine"));
        // Over is over, also before anything has cleared it.
        let later = db.chat_place("a", at("2026-12-26T09:00:00Z")).unwrap();
        assert_eq!(later.snoozed_until, None);
    }

    #[test]
    fn a_pinned_chat_is_listed_however_old_and_once() {
        let mut rows: Vec<(String, String)> = (0..30)
            .map(|n| (format!("new{n}"), format!("2026-12-24T10:{n:02}:00Z")))
            .collect();
        rows.push(("native".into(), OLD.into()));
        rows.push(("outside".into(), OLD.into()));
        let rows: Vec<(&str, &str)> = rows.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let db = chats(&rows);
        member(&db, "host", "native");
        member(&db, "other-host", "new0");
        let ids = |own| -> Vec<String> {
            db.list_sessions_and_own(None, None, None, &[], at(NOW), 0, 10, own)
                .unwrap()
                .0
                .into_iter()
                .map(|it| it.id)
                .collect()
        };
        assert_eq!(
            ids(100).len(),
            12,
            "the page and the chats started in Noyce"
        );
        db.pin_chat("host", true, at(NOW)).unwrap();
        db.pin_chat("outside", true, at(NOW)).unwrap();
        let listed = ids(100);
        assert_eq!(listed.len(), 13, "{listed:?}");
        for id in ["native", "outside"] {
            assert_eq!(listed.iter().filter(|it| *it == id).count(), 1, "{id}");
        }
        // Pinned chats come on top of the places for the person's own chats.
        let few = ids(1);
        assert_eq!(few.len(), 13, "{few:?}");
        assert!(few.contains(&"new0".to_owned()), "{few:?}");
        // Later pages ask without `own`, and repeat no pinned chat.
        assert_eq!(ids(0).len(), 10);
    }

    #[test]
    fn only_old_untouched_chats_are_unused() {
        let db = chats(&[
            ("old", OLD),
            ("fresh", NOW),
            ("pinned", OLD),
            ("away", OLD),
            ("archived", OLD),
            ("restored", OLD),
            ("deleted", OLD),
            ("parent", OLD),
            ("moved-1", OLD),
        ]);
        add(&db, "child", Some("parent"), NOW);
        member(&db, "moved", "moved-1");
        db.pin_chat("pinned", true, at(OLD)).unwrap();
        db.snooze_chat("away", Some(at("2026-12-30T00:00:00Z")), false, at(OLD))
            .unwrap();
        db.archive_chat("archived", true).unwrap();
        db.archive_chat("restored", true).unwrap();
        db.archive_chat("restored", false).unwrap();
        db.hide_conversation("deleted").unwrap();
        let mut unused = db.chats_unused_since(at(WEEK_AGO)).unwrap();
        unused.sort();
        assert_eq!(unused, ["moved", "old"]);
        // Taking the pin off counts as using it: it does not vanish the same hour.
        db.pin_chat("pinned", false, at(NOW)).unwrap();
        assert!(
            !db.chats_unused_since(at(WEEK_AGO))
                .unwrap()
                .contains(&"pinned".to_owned())
        );
    }

    #[test]
    fn a_chat_the_rule_archived_comes_back_when_used_and_one_archived_by_hand_does_not() {
        let db = chats(&[("ruled-1", OLD), ("hand", OLD), ("quiet", OLD)]);
        member(&db, "ruled", "ruled-1");
        assert!(db.archive_chat_by_rule("ruled", at(WEEK_AGO)).unwrap());
        assert!(db.archive_chat_by_rule("quiet", at(WEEK_AGO)).unwrap());
        assert!(!db.archive_chat_by_rule("quiet", at(WEEK_AGO)).unwrap());
        db.archive_chat("hand", true).unwrap();
        assert_eq!(db.restore_chats_used_again().unwrap(), 0);
        db.conn
            .execute(
                "UPDATE session SET last_event_at=?1 WHERE id IN ('ruled-1','hand')",
                [at(NOW).to_rfc3339()],
            )
            .unwrap();
        assert_eq!(db.restore_chats_used_again().unwrap(), 1);
        let archived = |id: &str| db.chat_place(id, at(NOW)).unwrap().archived;
        assert_eq!(
            (archived("ruled"), archived("hand"), archived("quiet")),
            (false, true, true)
        );
    }

    #[test]
    fn a_pin_made_meanwhile_wins_over_the_rule() {
        let db = chats(&[("a", OLD)]);
        db.pin_chat("a", true, at(NOW)).unwrap();
        assert!(!db.archive_chat_by_rule("a", at(NOW)).unwrap());
        assert!(!db.chat_place("a", at(NOW)).unwrap().archived);
    }

    #[test]
    fn unsent_messages_are_found_wherever_they_wait() {
        let db = chats(&[("a", OLD)]);
        db.conn
            .execute_batch(
                "INSERT INTO scheduled_message(id,conversation_id,text,due_at,status,created_at) VALUES
                    ('1','later','x',1,'pending',1),('2','failed','x',1,'failed',1),('3','sent','',1,'delivered',1);
                 INSERT INTO queued_message(id,session_id,text,created_at) VALUES ('4','queued','x','2026-12-25T10:00:00Z');",
            )
            .unwrap();
        let mut found: Vec<_> = db
            .chats_with_unsent_messages()
            .unwrap()
            .into_iter()
            .collect();
        found.sort();
        assert_eq!(found, ["failed", "later", "queued"]);
    }

    /// The chat list as the console asks for it.
    fn read_list(db: &Database) -> usize {
        db.list_sessions_and_own(None, None, None, &[], at(NOW), 0, 100, 100)
            .unwrap()
            .0
            .len()
    }

    /// `chats` of agents run elsewhere, every fifth one started in Noyce, newest first from `s1`.
    fn many(chats_in_all: usize) -> Database {
        let db = chats(&[]);
        db.conn
            .execute_batch(&format!(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<{chats_in_all})
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                   SELECT 's'||i,'codex','cli','p','idle',strftime('%Y-%m-%dT%H:%M:%S+00:00','2026-12-25','-'||i||' minutes'),strftime('%Y-%m-%dT%H:%M:%S+00:00','2026-12-25','-'||i||' minutes') FROM n;
                 INSERT INTO conversation_member(host_id,conversation_id,native_id,position,agent,repo)
                   SELECT 'h'||rowid,'h'||rowid,id,0,'codex','/repo' FROM session WHERE rowid%5=0;"
            ))
            .unwrap();
        db
    }

    /// The owner's condition: pinned and snoozed chats must not make the list slower. Counted in
    /// SQLite's own steps, which are the same on a busy computer.
    #[test]
    fn pinned_and_snoozed_chats_cost_the_list_next_to_nothing() {
        // The steps of the plain list, and what 20 snoozed and then 20 pinned chats add. They are
        // on the page already, so no row is added.
        let added = |chats_in_all: usize| {
            let mut db = many(chats_in_all);
            let steps = |db: &mut Database| crate::idle_cost_tests::counted(db, 1, read_list);
            let plain = steps(&mut db);
            for n in 1..=20 {
                let until = Some(at("2026-12-26T09:00:00Z"));
                db.snooze_chat(&format!("s{n}"), until, false, at(NOW))
                    .unwrap();
            }
            let snoozed = steps(&mut db);
            for n in 1..=20 {
                db.pin_chat(&format!("s{n}"), true, at(NOW)).unwrap();
            }
            (
                plain,
                snoozed.abs_diff(plain),
                steps(&mut db).abs_diff(plain),
            )
        };
        let (few, many) = (added(1000), added(3000));
        println!("plain, 20 snoozed, 20 pinned: {few:?} with 1000 chats, {many:?} with 3000");
        assert!(few.1 < 50 && many.1 < 50, "snoozed: {few:?}, {many:?}");
        // With pins each further chat may cost 2% more than without. It is 1%, for looking up the
        // person's own chats among the pins; another pass over all chats took 6% and more.
        assert!(
            (many.2 - few.2) * 50 < many.0 - few.0,
            "pinned: {few:?}, {many:?}"
        );
    }

    /// Prints what the list takes with many chats, to compare two versions of its query.
    #[test]
    #[ignore = "a measurement; run it by hand with --ignored --nocapture"]
    fn measure_the_list_with_many_chats() {
        let mut db = many(5000);
        db.conn
            .execute_batch(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM n WHERE i<200000)
                 INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
                   SELECT 'u'||i,'s'||(i%5000+1),'2026-12-25T00:00:00+00:00','m',1,1,0,0,0,0,0,0,0,'estimated','t' FROM n;",
            )
            .unwrap();
        let measure = |db: &mut Database, label: &str| {
            let mut took: Vec<_> = (0..101)
                .map(|_| {
                    let start = std::time::Instant::now();
                    read_list(db);
                    start.elapsed()
                })
                .collect();
            took.sort();
            println!(
                "{label}: {} steps, fastest {:?}, median {:?}, {} rows",
                crate::idle_cost_tests::counted(db, 1, read_list),
                took[0],
                took[50],
                read_list(db)
            );
        };
        measure(&mut db, "no pins");
        let old = || (4901..=4920).map(|n| format!("s{n}"));
        for id in old() {
            db.snooze_chat(&id, Some(at("2026-12-26T09:00:00Z")), false, at(NOW))
                .unwrap();
        }
        measure(&mut db, "20 snoozed");
        for id in old() {
            db.snooze_chat(&id, None, false, at(NOW)).unwrap();
            db.pin_chat(&id, true, at(NOW)).unwrap();
        }
        measure(&mut db, "20 old pins");
    }
}
