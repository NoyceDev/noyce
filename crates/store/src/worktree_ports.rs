//! Local SQLite reservations shared by the daemon and independent terminal launches.

use crate::Error;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use std::path::Path;
use std::time::Duration;

const FIRST: u16 = 20000;
const LAST: u16 = 29999;
const WIDTH: u16 = 20;

/// Inclusive TCP port range reserved for a worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct PortRange {
    /// First port and default for `PORT`.
    pub base: u16,
    /// Last port in the reservation.
    pub end: u16,
}

/// Durable reservations keyed by managed checkout ID.
pub struct WorktreePorts(Connection);

impl WorktreePorts {
    /// Opens the reservation store under the managed worktree directory.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot open or initialize the database.
    pub fn open(root: &Path) -> Result<Self, Error> {
        let conn = Connection::open(root.join("ports.sqlite3"))?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS worktree_port (
                lane TEXT PRIMARY KEY NOT NULL,
                base INTEGER UNIQUE NOT NULL
            );",
        )?;
        Ok(Self(conn))
    }

    /// Gets the lane's existing range or assigns a free one atomically.
    ///
    /// # Errors
    /// Returns an error if SQLite fails or all ranges are reserved.
    pub fn allocate(&mut self, lane: &str) -> Result<PortRange, Error> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing = tx
            .query_row(
                "SELECT base FROM worktree_port WHERE lane = ?1",
                [lane],
                |row| row.get::<_, u16>(0),
            )
            .optional()?;
        let base = if let Some(base) = existing {
            base
        } else {
            let base = tx
                .query_row(
                    "WITH RECURSIVE candidate(base) AS (
                    SELECT ?1 UNION ALL SELECT base + ?2 FROM candidate WHERE base + ?2 <= ?3
                 )
                 SELECT base FROM candidate WHERE base NOT IN (SELECT base FROM worktree_port)
                 ORDER BY base LIMIT 1",
                    (FIRST, WIDTH, LAST + 1 - WIDTH),
                    |row| row.get::<_, u16>(0),
                )
                .optional()?
                .ok_or(Error::WorktreePortsExhausted)?;
            tx.execute("INSERT INTO worktree_port VALUES (?1, ?2)", (lane, base))?;
            base
        };
        tx.commit()?;
        Ok(PortRange {
            base,
            end: base + WIDTH - 1,
        })
    }

    /// Releases the reservation after removal of its checkout.
    ///
    /// # Errors
    /// Returns an error if SQLite cannot delete the reservation.
    pub fn release(&self, lane: &str) -> Result<(), Error> {
        self.0
            .execute("DELETE FROM worktree_port WHERE lane = ?1", [lane])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_stable_disjoint_and_reused_after_removal() {
        let dir = tempfile::tempdir().unwrap();
        let mut ports = WorktreePorts::open(dir.path()).unwrap();
        let first = ports.allocate("first").unwrap();
        let second = ports.allocate("second").unwrap();
        assert!(first.end < second.base);
        drop(ports);
        let mut ports = WorktreePorts::open(dir.path()).unwrap();
        assert_eq!(ports.allocate("first").unwrap(), first);
        ports.release("first").unwrap();
        assert_eq!(ports.allocate("third").unwrap(), first);
        assert_eq!(ports.allocate("second").unwrap(), second);
    }
}
