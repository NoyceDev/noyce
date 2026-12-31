//! SQLite storage schema, migrations, queries, and rollups (`SPEC §3.6`, `§4.3`).

use chrono::{DateTime, Datelike, Utc};

use noyce_core::rules::{GuardrailRule, ResumeQueueEntry};

use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, ChatEvent, ChatRole, Project, QuotaSnapshot, QuotaWindow,
    RoutingPolicy, Session, SessionState, Surface, TrustLevel, UsageRecord,
};

use rusqlite::{Connection, OptionalExtension, params};

use sha2::{Digest, Sha256};

use std::path::Path;

use thiserror::Error;

mod activity;
mod automation;
mod browser;
pub use browser::{Bookmark, BrowserVisit};

mod chat_cut;
mod conversation;
mod copies;

mod chat;
mod everywhere;
mod graph;
mod guest;
pub use chat::{ChatSearchFilters, ChatSearchHit, ChatSearchPage, QueuedMessage, escape_fts_query};
pub use graph::{ConversationMemberRow, GraphMark};
pub use guest::{Guest, GuestState, Refused, Suggestion, SuggestionState};
#[cfg(test)]
mod idle_cost_tests;
mod ingest;
mod jake;
mod jake_chat;
mod jake_move;
mod ledger;
mod pricing;
mod profiles;
mod projects;
mod quota;
mod receipt;
mod relay;
mod report;
mod rules;
mod schema;
mod sessions;
mod settings;
mod spend;
mod tidy;
mod trajectory;
mod turn_files;
mod usage_sync;
mod worktree_ports;
mod zone;

pub use activity::{ActivityFeedRow, ActivitySessionRow};
pub use automation::{AutomationNotice, JAKE, PendingPushNotice, PushKey, ScheduledMessage};

pub use chat_cut::{ChatCut, GoBack, ShownMessage, Span};
pub use conversation::{ConversationLaunch, SharedChats};
pub use copies::{Copies, CopyKind, DatabaseCopy, DatabaseNow, measure_free_space_with};
pub use schema::SCHEMA_VERSION;
pub use zone::{Zone, ZoneOffset};

pub use everywhere::{
    DayShare, ProjectShare, Usage, UsageDays, range_start, together, usage_of_days,
};
pub use ingest::*;
pub use jake::{BriefItemRow, JakeCursor, JakeStepRow, JakeTask, JakeUsage, OutboxRow, StepUse};
pub use jake_chat::{JakeChat, ListItem, Reminder, Turn};
pub use jake_move::JakeItem;
pub use pricing::*;
pub use projects::*;
pub use receipt::Receipt;
pub use relay::*;
pub use report::*;
pub use rules::*;
pub use sessions::*;
pub use settings::PendingHandoff;
pub use settings::*;
pub use spend::ChatSpend;
pub use tidy::{ChatPlace, SnoozedChat};
pub use trajectory::{
    NewestStep, TrajectoryRows, newest_step, read_trajectory, trajectory_max_generation,
};
pub use turn_files::TurnFiles;
pub use usage_sync::{CloudSessionMeta, CloudUsageRecord, UsageSyncWatermark};
pub use worktree_ports::{PortRange, WorktreePorts};

/// Storage layer error type.
#[derive(Debug, Error)]
pub enum Error {
    /// No port range remains for a new worktree.
    #[error(
        "Cannot assign development ports because all worktree ranges are reserved. Remove an unused worktree and retry."
    )]
    WorktreePortsExhausted,
    /// SQLite driver failure.
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Schema migration failure.
    #[error("migration error: {0}")]
    Migration(String),
    /// Invalid stored rule or queue payload.
    #[error("invalid stored JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// Caller supplied invalid profile input or violated a profile invariant.
    #[error("{0}")]
    InvalidInput(String),
    /// The drive has too little room for the copy that is kept before an update.
    #[error(
        "Noyce needs {} of free space to keep a copy of your chats before it changes how they are stored, and {} is free. Nothing was changed. Free up some space, then start Noyce again.",
        room(*.needed),
        room(*.free)
    )]
    NoRoom {
        /// Bytes that have to be free.
        needed: u64,
        /// Bytes that are free.
        free: u64,
    },
    /// The copy that is kept before an update could not be made.
    #[error(
        "Noyce could not keep a copy of your chats before it changes how they are stored ({0}). Nothing was changed. Check that this drive has free space and that you may write to Noyce's data folder, then start Noyce again."
    )]
    NoCopy(String),
    /// The update of the database stopped and was undone.
    #[error(
        "Noyce could not change how your chats are stored ({0}). Nothing was changed, and the version you had before still opens them."
    )]
    NotUpdated(String),
    /// A newer version has changed the database so that this one cannot read it.
    #[error(
        "A newer version of Noyce has changed how your chats are stored, and this version cannot read them ({0}). Nothing was changed. Install the newer version again, or go back to the copy from before that update."
    )]
    Newer(String),
}

/// A size in the units people know from their file manager.
fn room(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let mb = bytes as f64 / 1e6;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{mb:.0} MB")
    }
}

impl Error {
    /// What the start page says when Noyce could not open the database.
    fn for_the_start(&self) -> String {
        match self {
            Self::NoRoom { .. } | Self::NoCopy(_) | Self::NotUpdated(_) | Self::Newer(_) => {
                self.to_string()
            }
            other => format!("Noyce could not open its database ({other})."),
        }
    }

    /// The reason alone, to follow "was not installed:".
    fn why(&self) -> String {
        match self {
            Self::NoRoom { needed, free } => format!(
                "keeping a copy of your chats first needs {} of free space, and {} is free",
                room(*needed),
                room(*free)
            ),
            Self::NoCopy(why) => format!("a copy of your chats could not be kept first ({why})"),
            Self::NotUpdated(why) => format!("your chats could not be updated ({why})"),
            other => format!("your chats could not be opened ({other})"),
        }
    }

    /// Whether another process holds the database (SQLite busy or locked), so a later try may
    /// succeed.
    #[must_use]
    pub fn is_locked(&self) -> bool {
        matches!(self, Self::Sqlite(error) if matches!(
            error.sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        ))
    }
}

fn event_marker(id: &str) -> Vec<u8> {
    Sha256::digest(id.as_bytes()).to_vec()
}

fn mark_deleted<P: rusqlite::Params>(
    tx: &rusqlite::Transaction<'_>,
    query: &str,
    params: P,
) -> Result<(), Error> {
    let mut statement = tx.prepare(query)?;
    let ids = statement.query_map(params, |row| row.get::<_, String>(0))?;
    let mut insert =
        tx.prepare_cached("INSERT OR IGNORE INTO deleted_chat_event(event_id) VALUES (?1)")?;
    for id in ids {
        insert.execute([event_marker(&id?)])?;
    }
    Ok(())
}

/// Managed SQLite database handle wrapped with Noyce schema & queries.
pub struct Database {
    conn: Connection,
}

impl Database {
    /// Opens or creates the SQLite database at `path` and runs schema migrations, after a copy
    /// of an existing database is kept (see [`Copies`]).
    /// Configures WAL mode, normal synchronous, and 5-second busy timeout (`SPEC §4.3`).
    ///
    /// # Errors
    /// Returns [`Error`] if opening the connection, keeping the copy or applying migrations
    /// fails. An existing database is then as it was.
    pub fn open(path: &Path) -> Result<Self, Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Error::Migration(e.to_string()))?;
        }
        Self::open_with(path, &Copies::of(path))
    }

    /// Opens one more connection to a database this process has already opened with
    /// [`Self::open`]. It runs no migrations, which write: a second connection that wrote while
    /// it opened could find the database busy, fail, and leave its owner without one.
    ///
    /// # Errors
    /// Returns [`Error`] if the file cannot be opened.
    pub fn open_migrated(path: &Path) -> Result<Self, Error> {
        let mut conn = Connection::open(path)?;
        // A transaction that reads first and writes later is refused at once when another
        // connection wrote in between: no timeout helps it. So each asks for its turn as it begins.
        conn.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        Ok(Self { conn })
    }

    /// Opens an existing database read-only, for reads that must not queue behind the shared
    /// writer handle. Runs no migrations: the writer that opened `path` first already did.
    /// In WAL mode such a connection reads the last committed state while others write.
    ///
    /// # Errors
    /// Returns [`Error`] if the file cannot be opened.
    pub fn open_read_only(path: &Path) -> Result<Self, Error> {
        let conn = Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "query_only", true)?;
        // These connections scan the whole history. SQLite empties a connection's page cache
        // whenever another one commits, so only the memory map keeps a scan from reading every
        // page from the file again. The writer has none: a map would hinder resizing the file.
        conn.pragma_update(None, "mmap_size", 256 * 1024 * 1024)?;
        conn.pragma_update(None, "cache_size", -16 * 1024)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        Ok(Self { conn })
    }

    /// SQLite's `data_version`: it changes when another connection commits to the database,
    /// so a connection that keeps results can tell when they may be out of date.
    ///
    /// # Errors
    /// Returns [`Error`] if the pragma cannot be read.
    pub fn data_version(&self) -> Result<i64, Error> {
        Ok(self
            .conn
            .query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    /// Stays the same for as long as nothing in the database changes, by this connection or by
    /// another one. It says nothing outside this connection.
    ///
    /// # Errors
    /// Returns [`Error`] if the pragma cannot be read.
    pub fn changes_mark(&self) -> Result<(i64, u64), Error> {
        Ok((self.data_version()?, self.conn.total_changes()))
    }

    /// Creates an in-memory SQLite database for unit tests.
    ///
    /// # Errors
    /// Returns [`Error`] if initialization or migration fails.
    pub fn open_in_memory() -> Result<Self, Error> {
        let conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut db = Self { conn };
        db.migrate()?;
        Ok(db)
    }
}
