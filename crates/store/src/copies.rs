//! Copies of the database around updates, so that no update can cost anybody their chats.
//!
//! A new version may change how chats are stored. Before it does, [`Database::open`] keeps a copy
//! of the database as it was. SQLite makes that copy, so what still sits in the write-ahead log
//! is in it too. The change itself is one transaction: it happens whole or not at all, also when
//! the computer loses power in the middle. A version that meets a database which a newer one has
//! changed can go back to the copy it can read. What the database held until then is kept beside
//! it, and only the person deletes that.
//!
//! Everything lies in `<database>-copies`, next to the database.

use super::*;
use rusqlite::OpenFlags;
use rusqlite::backup::{Backup, StepResult};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

/// Copies from before an update that are kept: the newest ones.
const KEEP: usize = 2;
/// Days after which such a copy goes in any case.
const KEEP_DAYS: i64 = 30;
/// Free room that is left besides a copy.
const SPARE: u64 = 64 * 1024 * 1024;
/// How often a copy asks again for a database that another program is writing to.
const TRIES: u32 = 60;
/// `schema_migrations` also holds marks of one-time repairs of what is stored, such as 1002 for
/// chats that were read again. They say nothing about the layout and start here.
const REPAIR_MARKS: i64 = 1000;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const TIME: &str = "%Y%m%dT%H%M%S%3fZ";

type FreeSpace = fn(&Path) -> Option<u64>;
static FREE_SPACE: OnceLock<FreeSpace> = OnceLock::new();

/// Says how to read the free space of a drive, which this crate cannot do itself. Without it a
/// copy that does not fit still stops the update, but only when the drive is full.
pub fn measure_free_space_with(free: FreeSpace) {
    let _ = FREE_SPACE.set(free);
}

/// Why a copy was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyKind {
    /// A version was about to change how chats are stored. Old ones are deleted by rule.
    Before,
    /// The person went back to an older copy: this is what they had until then. Never deleted by rule.
    Aside,
}

/// One copy of the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseCopy {
    /// Its file name, which is also how it is asked for.
    pub name: String,
    /// Why it was made.
    pub kind: CopyKind,
    /// The Noyce version that made it.
    pub version: String,
    /// The schema version of what it holds.
    pub schema: i64,
    /// When it was made.
    pub made_at: DateTime<Utc>,
    /// Its size on disk.
    pub bytes: u64,
    /// Whether this version of Noyce can read it.
    pub readable: bool,
}

/// What is happening to the database while Noyce does not answer yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseNow {
    /// This process copies or changes it.
    Working(u32),
    /// The last start ended here. The reason fits after "was not installed:".
    Stopped(String),
}

/// What the person asked for, until the next start does it.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Asked {
    name: String,
    /// Only for this version of Noyce; none means whichever starts next.
    version: Option<String>,
    /// What the database held is already kept under this name.
    aside: Option<String>,
    /// It did not work.
    failed: Option<String>,
}

/// The copies of one database.
#[derive(Debug, Clone)]
pub struct Copies {
    db: PathBuf,
    dir: PathBuf,
    free: Option<FreeSpace>,
}

impl Copies {
    /// The copies of the database at `db`.
    #[must_use]
    pub fn of(db: &Path) -> Self {
        let mut dir = db.as_os_str().to_owned();
        dir.push("-copies");
        Self {
            db: db.to_path_buf(),
            dir: dir.into(),
            free: FREE_SPACE.get().copied(),
        }
    }

    /// All copies, the newest first.
    #[must_use]
    pub fn list(&self) -> Vec<DatabaseCopy> {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut copies: Vec<_> = entries
            .flatten()
            .filter_map(|entry| {
                parse_name(entry.file_name().to_str()?, entry.metadata().ok()?.len())
            })
            .collect();
        copies.sort_by_key(|copy| std::cmp::Reverse(copy.made_at));
        copies
    }

    /// The copy to offer when a newer version has changed the database, which holds `schema`
    /// now: the newest one from before that change that this version can read.
    #[must_use]
    pub fn offer(&self, schema: i64) -> Option<DatabaseCopy> {
        if schema <= SCHEMA_VERSION {
            return None;
        }
        self.list()
            .into_iter()
            .find(|copy| copy.kind == CopyKind::Before && copy.readable)
    }

    /// The copy that fits Noyce `version`, an older one: from before the first update after it.
    #[must_use]
    pub fn fitting(&self, version: &str) -> Option<DatabaseCopy> {
        use noyce_core::update::is_newer_version;
        // Newest first, and a tie keeps the one already found.
        self.list()
            .into_iter()
            .filter(|copy| {
                copy.kind == CopyKind::Before && is_newer_version(version, &copy.version)
            })
            .reduce(|found, copy| {
                if is_newer_version(&copy.version, &found.version) {
                    copy
                } else {
                    found
                }
            })
    }

    fn find(&self, name: &str) -> Result<DatabaseCopy, Error> {
        self.list()
            .into_iter()
            .find(|copy| copy.name == name)
            .ok_or_else(|| Error::InvalidInput("Noyce no longer has this copy.".into()))
    }

    /// Deletes one copy.
    ///
    /// # Errors
    /// Returns [`Error`] when there is no such copy or its file cannot be deleted.
    pub fn delete(&self, name: &str) -> Result<(), Error> {
        let copy = self.find(name)?;
        fs::remove_file(self.dir.join(copy.name))
            .map_err(|error| Error::InvalidInput(format!("The copy was not deleted: {error}.")))
    }

    /// Remembers to go back to `name` at the next start, of `version` alone if one is given.
    ///
    /// # Errors
    /// Returns [`Error`] when there is no such copy, when the version that starts next cannot
    /// read it, or when the wish cannot be saved.
    pub fn ask(&self, name: &str, version: Option<&str>) -> Result<(), Error> {
        let copy = self.find(name)?;
        if version.is_none() && !copy.readable {
            return Err(Error::InvalidInput(
                "This copy is from a newer version of Noyce. Install that version to use it."
                    .into(),
            ));
        }
        self.save_asked(&Asked {
            name: copy.name,
            version: version.map(str::to_owned),
            ..Asked::default()
        })
    }

    /// Forgets [`Self::ask`], and why it did not work.
    pub fn forget_asked(&self) {
        let _ = fs::remove_file(self.asked_file());
    }

    /// The copy that the next start goes back to.
    #[must_use]
    pub fn waiting(&self) -> Option<String> {
        self.asked()
            .filter(|asked| asked.failed.is_none())
            .map(|asked| asked.name)
    }

    /// Why going back to a copy did not work the last time, until it is asked for again.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        self.asked()?.failed
    }

    fn asked_file(&self) -> PathBuf {
        self.dir.join("go-back.json")
    }

    fn asked(&self) -> Option<Asked> {
        serde_json::from_slice(&fs::read(self.asked_file()).ok()?).ok()
    }

    fn save_asked(&self, asked: &Asked) -> Result<(), Error> {
        fs::write(self.asked_file(), serde_json::to_vec(asked)?)
            .map_err(|error| Error::InvalidInput(format!("Noyce could not save this: {error}.")))
    }

    /// Goes back to a copy if the person asked for it and `version` starts now. Call it before
    /// the database is opened, while nothing else of Noyce works with it. Returns the name of
    /// the copy that holds what the database had until now.
    ///
    /// # Errors
    /// Returns [`Error`] when it did not work. The database is then as it was, and
    /// [`Self::problem`] says why.
    pub fn go_back_if_asked(&self, version: &str) -> Result<Option<String>, Error> {
        let Some(mut asked) = self.asked().filter(|asked| {
            asked.failed.is_none() && asked.version.as_deref().is_none_or(|it| it == version)
        }) else {
            return Ok(None);
        };
        match self.replace(&mut asked) {
            Ok(aside) => {
                self.forget_asked();
                Ok(Some(aside))
            }
            Err(error) => {
                asked.failed = Some(error.to_string());
                self.save_asked(&asked)?;
                Err(error)
            }
        }
    }

    /// Goes back to the copy `name` now. The same rules as [`Self::go_back_if_asked`].
    ///
    /// # Errors
    /// Returns [`Error`] when it did not work. The database is then as it was.
    pub fn go_back(&self, name: &str) -> Result<String, Error> {
        self.save_asked(&Asked {
            name: self.find(name)?.name,
            ..Asked::default()
        })?;
        self.go_back_if_asked(VERSION)?
            .ok_or_else(|| Error::InvalidInput("Noyce could not save this.".into()))
    }

    /// Puts a copy in the place of what the database holds. SQLite writes it as one transaction,
    /// so a stop in the middle leaves the database as it was, and a program that still has the
    /// database open simply sees the older chats.
    fn replace(&self, asked: &mut Asked) -> Result<String, Error> {
        let copy = self.find(&asked.name)?;
        let _turn = self.turn();
        let _working = self.working();
        let mut live = Database::open_migrated(&self.db)?.conn;
        // Stopped in the middle the last time: what the person had is already kept.
        let aside = match asked.aside.take().filter(|name| self.find(name).is_ok()) {
            Some(name) => name,
            None => self.keep(&live, CopyKind::Aside, copy.bytes)?.name,
        };
        asked.aside = Some(aside.clone());
        self.save_asked(asked)?;
        let from = Connection::open_with_flags(
            self.dir.join(&copy.name),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        if let Err(error) = copy_pages(&from, &mut live) {
            asked.aside = None;
            let _ = self.delete(&aside);
            return Err(error);
        }
        let _ = live.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        Ok(aside)
    }

    /// Keeps what `conn` reads before this version changes it.
    fn keep_before(&self, conn: &Connection) -> Result<DatabaseCopy, Error> {
        let schema = schema_version(conn)?;
        // A service that starts again and again after a failed update must not write the same
        // copy each time.
        if let Some(last) = self
            .list()
            .into_iter()
            .find(|copy| copy.kind == CopyKind::Before)
            && (last.schema, last.version.as_str()) == (schema, VERSION)
            && self.unchanged_since(&last)
        {
            return Ok(last);
        }
        // Before the copy, so that a full drive gets the room of the one that would go anyway.
        self.tidy(KEEP - 1);
        self.keep(conn, CopyKind::Before, size(conn)? / 4)
    }

    /// Whether nothing was written to the database after `copy` was made or last checked.
    fn unchanged_since(&self, copy: &DatabaseCopy) -> bool {
        let changed = |path: &Path| fs::metadata(path).and_then(|it| it.modified()).ok();
        let Some(made) = changed(&self.dir.join(&copy.name)) else {
            return false;
        };
        // SQLite keeps the log beside the real file when the database is a link to it.
        let real = fs::canonicalize(&self.db).unwrap_or_else(|_| self.db.clone());
        let mut log = real.into_os_string();
        log.push("-wal");
        let log = PathBuf::from(log);
        let empty = fs::metadata(&log).map_or(true, |it| it.len() == 0);
        changed(&self.db).is_some_and(|at| at <= made)
            && (empty || changed(&log).is_some_and(|at| at <= made))
    }

    /// Notes that the database still holds what is in `copy`: the update was undone.
    fn still_fits(&self, copy: &DatabaseCopy) {
        if let Ok(file) = OpenOptions::new()
            .write(true)
            .open(self.dir.join(&copy.name))
        {
            let _ = file.set_modified(SystemTime::now());
        }
    }

    /// Copies what `conn` reads into a new file. `room` is what the work after it needs.
    fn keep(&self, conn: &Connection, kind: CopyKind, room: u64) -> Result<DatabaseCopy, Error> {
        let schema = schema_version(conn)?;
        let bytes = size(conn)?;
        let needed = bytes + room + SPARE;
        if let Some(free) = self.free.and_then(|free| free(&self.db))
            && free < needed
        {
            return Err(Error::NoRoom { needed, free });
        }
        let copy = DatabaseCopy {
            name: String::new(),
            kind,
            version: VERSION.into(),
            schema,
            made_at: Utc::now(),
            bytes,
            readable: schema <= SCHEMA_VERSION,
        };
        let name = write_name(&copy);
        let part = self.dir.join(format!("{name}.part"));
        let made = (|| -> Result<(), Box<dyn std::error::Error>> {
            private_folder(&self.dir)?;
            private_file(&part)?;
            let mut to = Connection::open(&part)?;
            // Nobody reads this file before it is whole, so it needs no journal of its own.
            to.pragma_update(None, "journal_mode", "OFF")?;
            to.pragma_update(None, "synchronous", "OFF")?;
            copy_pages(conn, &mut to)?;
            // One file, without a write-ahead log beside it.
            to.pragma_update(None, "journal_mode", "DELETE")?;
            if schema_version(&to)? != schema {
                return Err("the copy could not be read back".into());
            }
            drop(to);
            OpenOptions::new().write(true).open(&part)?.sync_all()?;
            fs::rename(&part, self.dir.join(&name))?;
            // The new name has to survive a power cut as well. Windows has no such call.
            let _ = File::open(&self.dir).and_then(|dir| dir.sync_all());
            Ok(())
        })();
        if let Err(error) = made {
            self.remove_unfinished();
            return Err(Error::NoCopy(error.to_string()));
        }
        Ok(DatabaseCopy { name, ..copy })
    }

    /// Deletes copies by rule, and what an interrupted one left. Call it once the database is open.
    pub fn tidy_up(&self) {
        if self.dir.is_dir() {
            let _turn = self.turn();
            self.tidy(KEEP);
        }
    }

    fn tidy(&self, keep: usize) {
        self.remove_unfinished();
        let oldest = Utc::now() - chrono::Duration::days(KEEP_DAYS);
        let before = self
            .list()
            .into_iter()
            .filter(|copy| copy.kind == CopyKind::Before);
        for (place, copy) in before.enumerate() {
            if place >= keep || copy.made_at < oldest {
                let _ = fs::remove_file(self.dir.join(copy.name));
            }
        }
    }

    fn remove_unfinished(&self) {
        for entry in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().contains(".part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Waits until no other process copies or changes this database, and keeps others waiting
    /// until the returned file is closed.
    fn turn(&self) -> Option<File> {
        private_folder(&self.dir).ok()?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("lock"))
            .ok()?;
        file.lock().ok()?;
        Some(file)
    }

    fn now_file(&self) -> PathBuf {
        self.dir.join("now.json")
    }

    /// Lets the app and the update helper wait for as long as this takes.
    fn working(&self) -> Working<'_> {
        self.save_now(&serde_json::json!({ "pid": std::process::id() }));
        Working(self)
    }

    fn save_now(&self, now: &serde_json::Value) {
        if private_folder(&self.dir).is_ok() {
            let _ = fs::write(self.now_file(), now.to_string());
        }
    }

    /// What happens to the database right now, or why the last start ended.
    #[must_use]
    pub fn now(&self) -> Option<DatabaseNow> {
        let now: serde_json::Value =
            serde_json::from_slice(&fs::read(self.now_file()).ok()?).ok()?;
        if let Some(why) = now["why"].as_str() {
            return Some(DatabaseNow::Stopped(why.to_owned()));
        }
        Some(DatabaseNow::Working(
            u32::try_from(now["pid"].as_u64()?).ok()?,
        ))
    }

    /// Forgets why the last start ended.
    pub fn forget_now(&self) {
        let _ = fs::remove_file(self.now_file());
    }
}

/// While it lives, [`Copies::now`] answers that this process works on the database.
struct Working<'a>(&'a Copies);

impl Drop for Working<'_> {
    fn drop(&mut self) {
        self.0.forget_now();
    }
}

impl Database {
    /// The schema version of what the database holds, which a newer version may have raised.
    ///
    /// # Errors
    /// Returns [`Error`] if it cannot be read.
    pub fn schema_version(&self) -> Result<i64, Error> {
        schema_version(&self.conn)
    }

    /// How many copies of this database still hold messages of one of these chats, so that
    /// deleting a chat does not promise more than it does.
    ///
    /// # Errors
    /// Returns [`Error`] if the chats cannot be looked up.
    pub fn copies_holding(&self, chats: &[String]) -> Result<usize, Error> {
        self.holding(chats, false)
    }

    /// The same for the conversation with Jake.
    ///
    /// # Errors
    /// Returns [`Error`] if his chats cannot be looked up.
    pub fn copies_holding_jake(&self) -> Result<usize, Error> {
        self.holding(&self.jake_chats()?, true)
    }

    fn holding(&self, chats: &[String], jake: bool) -> Result<usize, Error> {
        // A database in memory has no path and no copies.
        let Some(path) = self.conn.path().filter(|path| !path.is_empty()) else {
            return Ok(0);
        };
        let copies = Copies::of(Path::new(path));
        let mut list = copies.list();
        if list.is_empty() {
            return Ok(0);
        }
        // A chat has several ids, and the copy may be from when it had fewer.
        let mut sessions: BTreeSet<String> = chats.iter().cloned().collect();
        let mut ids = self.conn.prepare(
            "SELECT ?1 UNION SELECT host_id FROM conversation_member WHERE conversation_id=?1
             UNION SELECT native_id FROM conversation_member WHERE conversation_id=?1 AND native_id IS NOT NULL
             UNION SELECT native_id FROM conversation_native_alias WHERE conversation_id=?1",
        )?;
        for chat in chats {
            let root = self.conversation_id(chat)?;
            for id in ids.query_map([root], |row| row.get(0))? {
                sessions.insert(id?);
            }
        }
        list.retain(|copy| {
            Self::open_read_only(&copies.dir.join(&copy.name))
                .and_then(|copy| copy.holds(&sessions, jake))
                // One that cannot be read now may well hold them.
                .unwrap_or(true)
        });
        Ok(list.len())
    }

    fn holds(&self, sessions: &BTreeSet<String>, jake: bool) -> Result<bool, Error> {
        let any = "SELECT EXISTS(SELECT 1 FROM jake_message)";
        // A copy from before Jake has no such table.
        if jake
            && self
                .conn
                .query_row(any, [], |row| row.get(0))
                .unwrap_or(false)
        {
            return Ok(true);
        }
        let mut chat = self
            .conn
            .prepare("SELECT EXISTS(SELECT 1 FROM chat_event WHERE session_id=?1)")?;
        for id in sessions {
            if chat.query_row([id], |row| row.get(0))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn open_with(path: &Path, copies: &Copies) -> Result<Self, Error> {
        let opened = Self::open_migrated(path).and_then(|db| db.brought_up_to_date(copies));
        match &opened {
            Ok(_) => copies.forget_now(),
            // Another process holds the database for a moment: nothing to tell the person about.
            Err(error) if error.is_locked() => {}
            Err(error) => {
                let offer = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .ok()
                    .and_then(|conn| copies.offer(schema_version(&conn).ok()?));
                copies.save_now(&serde_json::json!({
                    "problem": error.for_the_start(),
                    "why": error.why(),
                    "offer": offer.map(|copy| serde_json::json!({ "name": copy.name, "made_at": copy.made_at })),
                }));
            }
        }
        opened
    }

    /// Applies what this version changes about the database, after a copy of it is kept.
    fn brought_up_to_date(mut self, copies: &Copies) -> Result<Self, Error> {
        let waited = behind(&self.conn)?.then(|| copies.turn());
        // Asked again: another process may have done it while this one waited.
        let work = if waited.is_some() && behind(&self.conn)? {
            let working = copies.working();
            Some((copies.keep_before(&self.conn)?, working))
        } else {
            None
        };
        let done = self.migrate_after(|| match &work {
            Some(_) => Ok(()),
            // A change without a number of its own shows only now. It does not count yet, so
            // another connection still reads the database as it was.
            None => {
                let before =
                    Connection::open_with_flags(&copies.db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                copies.keep_before(&before).map(|_| ())
            }
        });
        let Err(error) = done else {
            self.load_price_list()?;
            return Ok(self);
        };
        let newer = schema_version(&self.conn).is_ok_and(|it| it > SCHEMA_VERSION);
        drop(self);
        if let Some((copy, _)) = &work {
            copies.still_fits(copy);
        }
        Err(match error {
            error if error.is_locked() => error,
            error @ (Error::NoRoom { .. } | Error::NoCopy(_)) => error,
            error if newer => Error::Newer(error.to_string()),
            error if work.is_some() => Error::NotUpdated(error.to_string()),
            error => error,
        })
    }
}

/// Whether the database holds something that this version has yet to change.
fn behind(conn: &Connection) -> Result<bool, Error> {
    Ok(!is_empty(conn)? && schema_version(conn)? < SCHEMA_VERSION)
}

/// Whether the database is new.
pub(crate) fn is_empty(conn: &Connection) -> Result<bool, Error> {
    Ok(conn.query_row(
        "SELECT NOT EXISTS(SELECT 1 FROM sqlite_master)",
        [],
        |row| row.get(0),
    )?)
}

fn schema_version(conn: &Connection) -> Result<i64, Error> {
    let numbered: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE name='schema_migrations')",
        [],
        |row| row.get(0),
    )?;
    if !numbered {
        return Ok(0);
    }
    Ok(conn.query_row(
        "SELECT COALESCE(max(version), 0) FROM schema_migrations WHERE version < ?1",
        [REPAIR_MARKS],
        |row| row.get(0),
    )?)
}

/// The size of the database as `conn` reads it, the write-ahead log included.
fn size(conn: &Connection) -> Result<u64, Error> {
    let bytes: i64 = conn.query_row(
        "SELECT page_count * page_size FROM pragma_page_count(), pragma_page_size()",
        [],
        |row| row.get(0),
    )?;
    Ok(u64::try_from(bytes).unwrap_or(0))
}

/// Replaces what `to` holds with what `from` reads. All pages go in one step: that reads one
/// moment of the database, while other programs go on writing to it.
fn copy_pages(from: &Connection, to: &mut Connection) -> Result<(), Error> {
    let backup = Backup::new(from, to)?;
    for _ in 0..TRIES {
        match backup.step(-1)? {
            StepResult::Done => return Ok(()),
            _ => std::thread::sleep(Duration::from_millis(250)),
        }
    }
    Err(Error::InvalidInput(
        "another program keeps the database busy".into(),
    ))
}

/// A folder only the person's own account may open. On Windows it has the rights of the data
/// folder it is made in, like the database itself.
fn private_folder(dir: &Path) -> io::Result<()> {
    let mut folder = fs::DirBuilder::new();
    folder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
    folder.create(dir)
}

fn private_file(path: &Path) -> io::Result<File> {
    let mut file = OpenOptions::new();
    file.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut file, 0o600);
    file.open(path)
}

/// `before_2.6.0_30_20261225T140300123Z.db`: why, the version that made it, its schema, when.
fn write_name(copy: &DatabaseCopy) -> String {
    let kind = match copy.kind {
        CopyKind::Before => "before",
        CopyKind::Aside => "aside",
    };
    let at = copy.made_at.format(TIME);
    format!("{kind}_{}_{}_{at}.db", copy.version, copy.schema)
}

fn parse_name(name: &str, bytes: u64) -> Option<DatabaseCopy> {
    let mut parts = name.strip_suffix(".db")?.split('_');
    let kind = match parts.next()? {
        "before" => CopyKind::Before,
        "aside" => CopyKind::Aside,
        _ => return None,
    };
    let version = parts.next()?.to_owned();
    let schema = parts.next()?.parse().ok()?;
    let made_at = chrono::NaiveDateTime::parse_from_str(parts.next()?, TIME)
        .ok()?
        .and_utc();
    parts.next().is_none().then(|| DatabaseCopy {
        name: name.to_owned(),
        kind,
        version,
        schema,
        made_at,
        bytes,
        readable: schema <= SCHEMA_VERSION,
    })
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
