use super::*;

/// Raw rows read from an Antigravity conversation database (`conversations/<id>.db`).
#[derive(Debug, Default)]
pub struct TrajectoryRows {
    /// `gen_metadata` rows `(idx, data)` with `idx` above the requested start.
    pub generations: Vec<(i64, Vec<u8>)>,
    /// `steps.metadata` blobs, used to date each model call.
    pub step_metadata: Vec<Vec<u8>>,
}

fn open_trajectory(path: &Path) -> Result<Connection, Error> {
    let conn = Connection::open_with_flags(
        path,
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(std::time::Duration::from_millis(500))?;
    Ok(conn)
}

/// The newest row of `steps`: `(idx, step_type, status, step_payload)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewestStep {
    /// Its place in the conversation.
    pub idx: i64,
    /// What kind of step it is.
    pub kind: i64,
    /// Whether it is finished.
    pub status: i64,
    /// Its contents.
    pub payload: Vec<u8>,
}

/// Largest conversation read whole into memory (see [`newest_step`]).
const MAX_IN_MEMORY: u64 = 48 * 1024 * 1024;

/// The newest step of a conversation Antigravity is writing. With `shared` (a file in WSL, read
/// from Windows, where a database in use cannot be locked) the file and its write-ahead log are
/// read into memory instead of opened; nothing is written to disk.
///
/// # Errors
/// Returns [`Error`] if the database cannot be read or lacks the expected table.
pub fn newest_step(path: &Path, shared: bool) -> Result<Option<NewestStep>, Error> {
    let conn = if shared {
        in_memory(path)?
    } else {
        open_trajectory(path)?
    };
    conn.query_row(
        "SELECT idx, step_type, status, COALESCE(step_payload, x'') FROM steps ORDER BY idx DESC LIMIT 1",
        [],
        |row| {
            Ok(NewestStep {
                idx: row.get(0)?,
                kind: row.get(1)?,
                status: row.get(2)?,
                payload: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(Error::from)
}

fn in_memory(path: &Path) -> Result<Connection, Error> {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |meta| meta.len());
    if size(path) + size(Path::new(&wal)) > MAX_IN_MEMORY {
        return Err(rusqlite::Error::InvalidQuery.into());
    }
    // The log first: a checkpoint in between moves pages from it into the file, never back.
    let wal = std::fs::read(&wal).unwrap_or_default();
    let mut image = std::fs::read(path).map_err(|_| rusqlite::Error::InvalidQuery)?;
    apply_wal(&mut image, &wal);
    // Bytes 18 and 19 say that a write-ahead log is used; this copy has none.
    if let Some(mode) = image.get_mut(18..20) {
        mode.fill(1);
    }
    let mut conn = Connection::open_in_memory()?;
    conn.deserialize_read_exact("main", image.as_slice(), image.len(), true)?;
    Ok(conn)
}

/// Puts the pages of every finished transaction in `wal` into the database `image`
/// (<https://www.sqlite.org/fileformat2.html#walformat>).
fn apply_wal(image: &mut Vec<u8>, wal: &[u8]) {
    let word = |bytes: &[u8], at: usize| {
        bytes
            .get(at..at + 4)
            .and_then(|word| word.try_into().ok())
            .map_or(0, u32::from_be_bytes) as usize
    };
    let page = word(wal, 8);
    let (Some(salt), Some(log)) = (wal.get(16..24), wal.get(32..)) else {
        return;
    };
    if !(512..=65_536).contains(&page) {
        return;
    }
    // Frames of an older round have another salt; those after the last commit do not count yet.
    let frames: Vec<&[u8]> = log
        .chunks_exact(24 + page)
        .take_while(|frame| &frame[8..16] == salt)
        .collect();
    let committed = frames
        .iter()
        .rposition(|frame| word(frame, 4) != 0)
        .map_or(0, |last| last + 1);
    for frame in &frames[..committed] {
        let Some(start) = word(frame, 0).checked_sub(1).map(|number| number * page) else {
            continue;
        };
        if image.len() < start + page {
            image.resize(start + page, 0);
        }
        image[start..start + page].copy_from_slice(&frame[24..]);
    }
}

/// Highest `gen_metadata` index of a conversation database, or `None` when it has no rows.
///
/// # Errors
/// Returns [`Error`] if the database cannot be opened or lacks the table.
pub fn trajectory_max_generation(path: &Path) -> Result<Option<i64>, Error> {
    let conn = open_trajectory(path)?;
    conn.query_row("SELECT MAX(idx) FROM gen_metadata", [], |row| row.get(0))
        .map_err(Error::from)
}

/// Reads the model calls after `after` (exclusive) and the step metadata that dates them.
/// The file is opened read-only and closed before returning; nothing is written.
///
/// # Errors
/// Returns [`Error`] if the database cannot be opened or lacks the expected tables.
pub fn read_trajectory(path: &Path, after: i64) -> Result<TrajectoryRows, Error> {
    let conn = open_trajectory(path)?;
    let mut rows = TrajectoryRows::default();
    let mut statement = conn.prepare(
        "SELECT idx, data FROM gen_metadata WHERE idx > ?1 AND data IS NOT NULL ORDER BY idx",
    )?;
    for row in statement.query_map([after], |row| Ok((row.get(0)?, row.get(1)?)))? {
        rows.generations.push(row?);
    }
    if !rows.generations.is_empty() {
        let mut statement =
            conn.prepare("SELECT metadata FROM steps WHERE metadata IS NOT NULL")?;
        for row in statement.query_map([], |row| row.get(0))? {
            rows.step_metadata.push(row?);
        }
    }
    Ok(rows)
}

impl Database {
    /// Whether a session row exists.
    ///
    /// # Errors
    /// Returns [`Error`] if the query fails.
    pub fn session_exists(&self, id: &str) -> Result<bool, Error> {
        self.conn
            .query_row("SELECT 1 FROM session WHERE id=?1", [id], |_| Ok(()))
            .optional()
            .map(|row| row.is_some())
            .map_err(Error::from)
    }

    /// Commits an Antigravity conversation's model-call usage with its checkpoint, atomically.
    ///
    /// The trajectory is the single usage source of a conversation, so usage a transcript recorded
    /// earlier under another key (`<id>:<step>`) is removed in the same transaction instead of
    /// being counted twice.
    ///
    /// # Errors
    /// Returns [`Error`] if any statement fails.
    pub fn commit_trajectory_usage(
        &mut self,
        session_id: &str,
        usage: &[UsageRecord],
        replaces_prefix: &str,
        checkpoint: &SourceCheckpoint,
    ) -> Result<(), Error> {
        let tx = self.conn.transaction()?;
        {
            let mut insert = tx.prepare_cached(
                r#"
                INSERT OR IGNORE INTO usage_record (
                    dedup_key, session_id, timestamp, model,
                    input_tokens, output_tokens, reasoning_tokens,
                    cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens,
                    context_tokens, context_window, cost_usd, cache_savings_usd,
                    cost_basis, pricing_version
                )
                VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)
                "#,
            )?;
            for u in usage {
                insert.execute(params![
                    u.dedup_key,
                    u.session_id,
                    u.timestamp.to_rfc3339(),
                    u.model,
                    i64::try_from(u.input_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.output_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.reasoning_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.cache_read_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.cache_write_5m_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.cache_write_1h_tokens).unwrap_or(i64::MAX),
                    i64::try_from(u.context_tokens).unwrap_or(i64::MAX),
                    u.context_window.and_then(|w| i64::try_from(w).ok()),
                    u.cost_usd,
                    u.cache_savings_usd,
                    u.cost_basis.as_str(),
                    u.pricing_version,
                ])?;
            }
        }
        if !usage.is_empty() {
            tx.execute(
                "DELETE FROM usage_record WHERE session_id=?1 AND substr(dedup_key,1,length(?2)) <> ?2",
                params![session_id, replaces_prefix],
            )?;
        }
        tx.execute(
            r#"
            INSERT INTO source_file (file_path, last_read_offset, file_size, fingerprint, last_ingested_at)
            VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(file_path) DO UPDATE SET
                last_read_offset = excluded.last_read_offset,
                file_size = excluded.file_size,
                fingerprint = excluded.fingerprint,
                last_ingested_at = excluded.last_ingested_at
            "#,
            params![
                checkpoint.file_path,
                i64::try_from(checkpoint.last_read_offset).unwrap_or(i64::MAX),
                i64::try_from(checkpoint.file_size).unwrap_or(i64::MAX),
                checkpoint.fingerprint,
                checkpoint.last_ingested_at.to_rfc3339(),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Sets the stored surface of existing sessions; absent sessions and unchanged rows are
    /// skipped. Returns how many rows changed.
    ///
    /// # Errors
    /// Returns [`Error`] if the update fails.
    pub fn set_session_surfaces(&mut self, surfaces: &[(String, Surface)]) -> Result<usize, Error> {
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        {
            let mut update =
                tx.prepare_cached("UPDATE session SET surface=?2 WHERE id=?1 AND surface<>?2")?;
            for (id, surface) in surfaces {
                changed += update.execute(params![id, surface.as_str()])?;
            }
        }
        tx.commit()?;
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live test: Antigravity holding its conversation database flooded the log with warnings.
    /// The error says the file is held, so ingest can wait quietly and try again.
    #[test]
    fn a_held_trajectory_reads_as_locked_and_a_broken_one_does_not() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("a.db");
        let writer = Connection::open(&path).expect("open");
        writer
            .execute_batch(
                "CREATE TABLE gen_metadata(idx INTEGER, data BLOB);
                 CREATE TABLE steps(metadata BLOB);
                 BEGIN EXCLUSIVE; INSERT INTO gen_metadata VALUES (1, x'00');",
            )
            .expect("hold");
        let error = read_trajectory(&path, -1).expect_err("held");
        assert!(error.is_locked(), "{error}");
        writer.execute_batch("COMMIT").expect("release");
        assert_eq!(
            read_trajectory(&path, -1).expect("read").generations.len(),
            1
        );
        writer.execute_batch("DROP TABLE steps").expect("drop");
        let other = read_trajectory(&path, -1).expect_err("no steps table");
        assert!(!other.is_locked(), "{other}");
    }
}

#[cfg(test)]
mod newest_step_tests {
    use super::*;

    /// A conversation is read while its writer still has it open, both ways, before and after a
    /// checkpoint, and an unfinished transaction is not seen.
    #[test]
    fn the_newest_step_is_read_while_it_is_written() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("chat.db");
        let writer = Connection::open(&path).expect("open");
        writer
            .pragma_update(None, "journal_mode", "wal")
            .expect("wal");
        writer
            .execute_batch("CREATE TABLE steps(idx INTEGER PRIMARY KEY, step_type INTEGER, status INTEGER, step_payload BLOB)")
            .expect("table");
        for shared in [false, true] {
            assert_eq!(newest_step(&path, shared).expect("empty"), None);
        }
        let write = |idx: i64, payload: &[u8]| {
            writer
                .execute(
                    "INSERT OR REPLACE INTO steps VALUES(?1, 15, 8, ?2)",
                    params![idx, payload],
                )
                .expect("write");
        };
        let both = |idx: i64, payload: &[u8]| {
            for shared in [false, true] {
                let step = newest_step(&path, shared).expect("read").expect("step");
                assert_eq!((step.idx, step.kind, step.status), (idx, 15, 8), "{shared}");
                assert_eq!(step.payload, payload, "{shared}");
            }
        };
        write(1, b"one");
        both(1, b"one");
        let long = vec![7u8; 20_000];
        write(2, &long);
        both(2, &long);
        writer
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .expect("checkpoint");
        both(2, &long);
        write(2, b"after");
        both(2, b"after");
        writer.execute_batch("BEGIN").expect("begin");
        write(3, b"unfinished");
        both(2, b"after");
        writer.execute_batch("COMMIT").expect("commit");
        both(3, b"unfinished");
        assert!(newest_step(&dir.path().join("none.db"), true).is_err());
        // A log cut off anywhere is no reason to fail.
        let image = std::fs::read(&path).expect("file");
        let log = std::fs::read(dir.path().join("chat.db-wal")).expect("log");
        for len in [0, 10, 24, 31, 32, 100, log.len() - 1] {
            apply_wal(&mut image.clone(), &log[..len]);
        }
    }
}
