//! Quota snapshots, pools and Antigravity cross-checks.

use super::*;

/// The newest reading of each limit per account; served by `idx_quota_latest`.
const LATEST_QUOTA_SQL: &str = r#"
            SELECT q1.provider, q1.limit_id, q1.window, q1.used_pct, q1.resets_at, q1.plan, q1.basis, q1.observed_at, q1.origin
            FROM quota_snapshot q1
            JOIN (
                SELECT provider, limit_id, window, origin, MAX(observed_at) AS max_obs
                FROM quota_snapshot
                GROUP BY provider, limit_id, window, origin
            ) q2 ON q1.provider = q2.provider
                AND q1.limit_id = q2.limit_id
                AND q1.window = q2.window
                AND q1.origin = q2.origin
                AND q1.observed_at = q2.max_obs
            ORDER BY q1.provider, q1.limit_id, q1.origin
            "#;

fn quota_snapshot_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QuotaSnapshot> {
    let win_str: String = row.get(2)?;
    let window = match win_str.as_str() {
        "five_hour" => QuotaWindow::FiveHour,
        "monthly" => QuotaWindow::Monthly,
        _ => QuotaWindow::Weekly,
    };
    let resets_str: Option<String> = row.get(4)?;
    let resets_at = resets_str.and_then(|s| {
        DateTime::parse_from_rfc3339(&s)
            .map(|dt| dt.with_timezone(&Utc))
            .ok()
    });
    let obs_str: String = row.get(7)?;
    let observed_at = DateTime::parse_from_rfc3339(&obs_str)
        .map(|dt| dt.with_timezone(&Utc))
        .unwrap_or_else(|_| Utc::now());

    Ok(QuotaSnapshot {
        provider: row.get(0)?,
        limit_id: row.get(1)?,
        window,
        used_pct: row.get(3)?,
        resets_at,
        plan: row.get(5)?,
        basis: match row.get::<_, String>(6)?.as_str() {
            "exact" => TrustLevel::Exact,
            "estimated" => TrustLevel::Estimated,
            "api" => TrustLevel::Api,
            _ => TrustLevel::Unknown,
        },
        observed_at,
        origin: row.get(8)?,
    })
}

impl Database {
    /// The latest reading of each pool and window on this computer and its WSL distros. SSH
    /// machines are left out: their accounts must not steer work that runs here.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn get_latest_quota_snapshots(&self) -> Result<Vec<QuotaSnapshot>, Error> {
        let mut out = self.get_quota_snapshots_everywhere()?;
        out.retain(|q| !q.origin.starts_with("ssh:"));
        Ok(out)
    }

    /// [`Self::get_latest_quota_snapshots`] with the readings of SSH machines
    /// (`ssh:<address>`), to show every place or to pick the one a chat runs in.
    ///
    /// # Errors
    /// Returns [`Error`] if query execution fails.
    pub fn get_quota_snapshots_everywhere(&self) -> Result<Vec<QuotaSnapshot>, Error> {
        let mut stmt = self.conn.prepare(LATEST_QUOTA_SQL)?;

        let rows = stmt.query_map([], quota_snapshot_from_row)?;

        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }

        out.retain(|q| !q.limit_id.to_lowercase().contains("placeholder"));
        // The rate-limit errors it checks against come from this computer's sessions.
        let (ssh, mut out): (Vec<_>, Vec<_>) =
            out.into_iter().partition(|q| q.origin.starts_with("ssh:"));
        self.apply_antigravity_resource_exhausted_crosscheck(&mut out)?;
        out.extend(ssh);
        Ok(out)
    }

    /// Returns recent observations for the same source, pool and window as `latest`.
    ///
    /// # Errors
    /// Returns [`Error`] if the observations cannot be read.
    pub fn recent_quota_samples(
        &self,
        latest: &QuotaSnapshot,
    ) -> Result<Vec<QuotaSnapshot>, Error> {
        let start = latest.observed_at - chrono::Duration::minutes(15);
        let window = match latest.window {
            QuotaWindow::FiveHour => "five_hour",
            QuotaWindow::Weekly => "weekly",
            QuotaWindow::Monthly => "monthly",
        };
        let mut stmt = self.conn.prepare_cached(
            "SELECT provider, limit_id, window, used_pct, resets_at, plan, basis, observed_at, origin
             FROM quota_snapshot WHERE provider=?1 AND limit_id=?2 AND window=?3 AND origin=?4
               AND observed_at >= ?5 AND observed_at < ?6 ORDER BY observed_at",
        )?;
        let mut samples = stmt
            .query_map(
                params![
                    latest.provider,
                    latest.limit_id,
                    window,
                    latest.origin,
                    start.to_rfc3339(),
                    latest.observed_at.to_rfc3339(),
                ],
                quota_snapshot_from_row,
            )?
            .collect::<Result<Vec<_>, _>>()?;
        // Unchanged readings fold into the first and last of their run, so a run that began
        // before the window leaves no row at its start. Its value held there: count it from it.
        let before = self
            .conn
            .prepare_cached(
                "SELECT provider, limit_id, window, used_pct, resets_at, plan, basis, observed_at, origin
                 FROM quota_snapshot WHERE provider=?1 AND limit_id=?2 AND window=?3 AND origin=?4
                   AND observed_at < ?5 ORDER BY observed_at DESC LIMIT 1",
            )?
            .query_row(
                params![latest.provider, latest.limit_id, window, latest.origin, start.to_rfc3339()],
                quota_snapshot_from_row,
            )
            .optional()?;
        if let (Some(mut before), Some(first)) = (before, samples.first())
            && before.used_pct == first.used_pct
            && before.resets_at == first.resets_at
            && before.basis == first.basis
        {
            before.observed_at = start;
            samples.insert(0, before);
        }
        Ok(samples)
    }

    /// Replaces `provider`'s pool membership (`(pool, model name)` pairs) as reported by its limits
    /// source. An empty list keeps what is stored, since a failed read says nothing about pools.
    ///
    /// # Errors
    /// Returns [`Error`] if the transaction fails.
    pub fn replace_quota_pool_members(
        &mut self,
        provider: &str,
        members: &[(String, String)],
    ) -> Result<(), Error> {
        if members.is_empty() {
            return Ok(());
        }
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM quota_pool_member WHERE provider = ?1",
            params![provider],
        )?;
        for (pool, member) in members {
            tx.execute(
                "INSERT OR IGNORE INTO quota_pool_member (provider, limit_id, member) VALUES (?1, ?2, ?3)",
                params![provider, pool, member],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Resolves the quota pool (`limit_id`) that owns `model` for `provider` from `quota_pool_member`.
    ///
    /// # Errors
    /// Returns [`Error`] on SQLite query failure.
    pub fn quota_pool_for_model(
        &self,
        provider: &str,
        model: &str,
    ) -> Result<Option<String>, Error> {
        let model = model.trim();
        if model.is_empty() {
            return Ok(None);
        }
        let mut stmt = self
            .conn
            .prepare("SELECT limit_id, member FROM quota_pool_member WHERE provider = ?1")?;
        let rows: Vec<(String, String)> = stmt
            .query_map([provider], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(Result::ok)
            .collect();
        let needle = model.to_ascii_lowercase();
        if let Some((pool, _)) = rows
            .iter()
            .find(|(_, member)| member.trim().eq_ignore_ascii_case(&needle))
        {
            return Ok(Some(pool.clone()));
        }
        let norm_needle: String = needle
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let mut matches = Vec::new();
        for (pool, member) in &rows {
            let norm_member: String = member
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric())
                .collect();
            if !norm_member.is_empty()
                && (norm_member == norm_needle
                    || norm_needle.contains(&norm_member)
                    || norm_member.contains(&norm_needle)
                    // `gemini-4-neon-high` is of `Gemini Neon`.
                    || noyce_core::quota::model_matches_pool_name(model, member))
                && !matches.contains(pool)
            {
                matches.push(pool.clone());
            }
        }
        if matches.len() == 1 {
            return Ok(matches.into_iter().next());
        }
        Ok(None)
    }

    /// Applies each recorded `RESOURCE_EXHAUSTED` error to the pool of the model that raised it.
    ///
    /// The model is mapped to a pool from the limits source's own data (the pool name and its
    /// listed models). Exactly one pool: its unreset windows read 100% used, `exact`. No pool or
    /// several: no reading is changed and an `estimated` exhausted hint for that model is added.
    pub(crate) fn apply_antigravity_resource_exhausted_crosscheck(
        &self,
        snapshots: &mut Vec<QuotaSnapshot>,
    ) -> Result<(), Error> {
        let mut stmt = self.conn.prepare(
            "SELECT a.tool_name, MAX(a.timestamp) FROM activity_event a
             JOIN session s ON s.id = a.session_id
             WHERE s.agent = 'antigravity' AND a.kind = 'rate_limited'
             GROUP BY a.tool_name",
        )?;
        let errors: Vec<(Option<String>, DateTime<Utc>)> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, Option<String>>(0)?, row.get::<_, String>(1)?))
            })?
            .filter_map(Result::ok)
            .filter_map(|(model, at)| {
                let at = DateTime::parse_from_rfc3339(&at).ok()?.with_timezone(&Utc);
                Some((model, at))
            })
            .collect();
        if errors.is_empty() {
            return Ok(());
        }
        let mut members = self.conn.prepare(
            "SELECT limit_id, member FROM quota_pool_member WHERE provider = 'antigravity'",
        )?;
        let members: Vec<(String, String)> = members
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(Result::ok)
            .collect();
        // Added rows are never newer than the provider's newest reading, so the API does not
        // treat them as a fresher report and supersede the other pools.
        let newest = snapshots
            .iter()
            .filter(|snap| snap.provider == "antigravity")
            .map(|snap| snap.observed_at)
            .max();
        let now = Utc::now();

        for (model, rl_dt) in errors {
            let mut pools: Vec<&str> = Vec::new();
            if let Some(model) = model.as_deref() {
                for snap in snapshots
                    .iter()
                    .filter(|snap| snap.provider == "antigravity")
                {
                    let pool = snap.limit_id.as_str();
                    let covers = noyce_core::quota::model_matches_pool_name(model, pool)
                        || members.iter().any(|(id, member)| {
                            id == pool && noyce_core::quota::model_matches_pool_name(model, member)
                        });
                    if covers && !pools.contains(&pool) {
                        pools.push(pool);
                    }
                }
            }
            if let [pool] = pools[..] {
                let pool = pool.to_owned();
                for snap in snapshots
                    .iter_mut()
                    .filter(|snap| snap.provider == "antigravity" && snap.limit_id == pool)
                {
                    let unreset = snap.resets_at.is_none_or(|reset| rl_dt < reset);
                    let recent = rl_dt >= snap.observed_at - chrono::Duration::hours(5);
                    if snap.used_pct < 100.0 && unreset && recent {
                        snap.used_pct = 100.0;
                        snap.basis = TrustLevel::Exact;
                        snap.observed_at =
                            snap.observed_at.max(newest.map_or(rl_dt, |n| rl_dt.min(n)));
                    }
                }
            } else if rl_dt > now - chrono::Duration::hours(5) {
                snapshots.push(QuotaSnapshot {
                    provider: "antigravity".to_owned(),
                    limit_id: model.unwrap_or_else(|| "antigravity".to_owned()),
                    window: QuotaWindow::FiveHour,
                    used_pct: 100.0,
                    resets_at: None,
                    plan: None,
                    basis: TrustLevel::Estimated,
                    observed_at: newest.map_or(rl_dt, |n| rl_dt.min(n)),
                    origin: String::new(),
                });
            }
        }
        Ok(())
    }

    /// Deletes quota readings older than `days` days, except each limit's newest reading (a
    /// limit read long ago still shows). Only the newest reading and the last minutes before it
    /// are ever read, and the latest-reading query walks every kept row several times a second.
    ///
    /// # Errors
    /// Returns [`Error`] if the delete fails.
    pub fn purge_quota_snapshots_older_than(&self, days: u32) -> Result<usize, Error> {
        Ok(self.conn.execute(
            "DELETE FROM quota_snapshot
             WHERE julianday(observed_at) < julianday('now', '-' || ?1 || ' days')
               AND EXISTS (
                   SELECT 1 FROM quota_snapshot newer
                   WHERE newer.provider = quota_snapshot.provider
                     AND newer.limit_id = quota_snapshot.limit_id
                     AND newer.window = quota_snapshot.window
                     AND newer.origin = quota_snapshot.origin
                     AND newer.observed_at > quota_snapshot.observed_at
               )",
            [days],
        )?)
    }

    /// Removes stored quota snapshots for `provider` (and optionally a specific `origin`, such as
    /// `""` for this computer or `"wsl:<distro>"`). When `origin` is `None`, clears all origins
    /// as well as cached pool-member mappings for `provider`.
    ///
    /// # Errors
    /// Returns [`Error`] if SQLite deletion fails.
    pub fn clear_quota_snapshots(
        &self,
        provider: &str,
        origin: Option<&str>,
    ) -> Result<usize, Error> {
        let canonical = noyce_core::canonical_profile_agent(provider).unwrap_or(provider);
        let (a, b): (&str, &str) = match canonical {
            "claude-code" => ("claude-code", "claude"),
            "antigravity" => ("antigravity", "agy"),
            other => (other, provider),
        };
        let deleted = match origin {
            Some(orig) => self.conn.execute(
                "DELETE FROM quota_snapshot WHERE (provider = ?1 OR provider = ?2) AND origin = ?3",
                params![a, b, orig],
            )?,
            None => {
                let count = self.conn.execute(
                    "DELETE FROM quota_snapshot WHERE provider = ?1 OR provider = ?2",
                    params![a, b],
                )?;
                self.conn.execute(
                    "DELETE FROM quota_pool_member WHERE provider = ?1 OR provider = ?2",
                    params![a, b],
                )?;
                count
            }
        };
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, LATEST_QUOTA_SQL, SourceCheckpoint};

    /// The latest-reading query runs several times a second, so it must stream from its index
    /// instead of grouping the whole snapshot history in a temporary B-tree.
    #[test]
    fn latest_quota_query_reads_its_index_without_a_group_by_sort() {
        let db = Database::open_in_memory().expect("db");
        let plan: Vec<String> = db
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {LATEST_QUOTA_SQL}"))
            .expect("plan")
            .query_map([], |row| row.get::<_, String>(3))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("plan rows");
        let plan = plan.join("\n");
        assert!(plan.contains("COVERING INDEX idx_quota_latest"), "{plan}");
        assert!(!plan.contains("TEMP B-TREE FOR GROUP BY"), "{plan}");
    }
    use chrono::Utc;
    use noyce_core::TrustLevel;

    /// Activity reads by kind run every second (automation events, the Antigravity limit
    /// cross-check): they must seek an index, not walk every activity row.
    #[test]
    fn activity_reads_by_kind_use_an_index() {
        let db = Database::open_in_memory().expect("db");
        for sql in [
            "SELECT a.tool_name, MAX(a.timestamp) FROM activity_event a JOIN session s ON s.id = a.session_id WHERE s.agent = 'antigravity' AND a.kind = 'rate_limited' GROUP BY a.tool_name",
            "SELECT id FROM activity_event WHERE kind IN ('rate_limited','approval_wait','error') AND julianday(timestamp)>=julianday('now','-30 minutes') ORDER BY id DESC LIMIT 100",
        ] {
            let plan: Vec<String> = db
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .expect("plan")
                .query_map([], |row| row.get::<_, String>(3))
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("plan rows");
            let plan = plan.join("\n");
            assert!(plan.contains("idx_activity_kind"), "{plan}");
        }
    }

    #[test]
    fn an_unchanged_reading_moves_the_newest_forward_instead_of_adding_a_row() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let start = Utc::now() - chrono::Duration::minutes(10);
        let reading = |minute: i64, used: f64| noyce_core::QuotaSnapshot {
            observed_at: start + chrono::Duration::minutes(minute),
            ..pool("codex", FIVE, used, start)
        };
        let cp = SourceCheckpoint {
            file_path: "q.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp".to_owned(),
            last_ingested_at: start,
        };
        for minute in 0..5 {
            db.commit_batch(&[], &[], &[], &[], &[reading(minute, 10.0)], &cp)
                .expect("commit");
        }
        db.commit_batch(&[], &[], &[], &[], &[reading(5, 12.0)], &cp)
            .expect("commit");
        let rows: Vec<(f64, String)> = db
            .conn
            .prepare("SELECT used_pct, observed_at FROM quota_snapshot ORDER BY observed_at")
            .expect("prepare")
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .expect("rows")
            .collect::<Result<_, _>>()
            .expect("collect");
        // The unchanged stretch keeps its first and last reading, so the pace still sees when
        // usage really started to move.
        let at = |minute: i64| (start + chrono::Duration::minutes(minute)).to_rfc3339();
        assert_eq!(rows, [(10.0, at(0)), (10.0, at(4)), (12.0, at(5))]);
    }

    #[test]
    fn pace_samples_count_a_folded_run_from_the_window_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let start = Utc::now() - chrono::Duration::minutes(40);
        let reading = |minute: i64, used: f64| noyce_core::QuotaSnapshot {
            observed_at: start + chrono::Duration::minutes(minute),
            ..pool("codex", FIVE, used, start)
        };
        let cp = SourceCheckpoint {
            file_path: "q.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp".to_owned(),
            last_ingested_at: start,
        };
        // 10% from minute 0 to 30 (folded to rows at 0 and 30), then 13% at minute 32.
        for minute in (0..=30).step_by(2) {
            db.commit_batch(&[], &[], &[], &[], &[reading(minute, 10.0)], &cp)
                .expect("commit");
        }
        let latest = reading(32, 13.0);
        db.commit_batch(&[], &[], &[], &[], std::slice::from_ref(&latest), &cp)
            .expect("commit");
        let samples = db.recent_quota_samples(&latest).expect("samples");
        let seen: Vec<(f64, chrono::DateTime<Utc>)> = samples
            .iter()
            .map(|s| (s.used_pct, s.observed_at))
            .collect();
        // 10% held at the window start (minute 17), so the pace is 3% in 15 minutes, not in 2.
        let at = |minute: i64| start + chrono::Duration::minutes(minute);
        assert_eq!(seen, [(10.0, at(17)), (10.0, at(30))]);
    }

    #[test]
    fn old_quota_readings_are_dropped_but_each_limits_newest_stays() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let now = Utc::now();
        // Each reading differs, so none folds into the one before.
        let reading = |id: &str, days: i64| noyce_core::QuotaSnapshot {
            observed_at: now - chrono::Duration::days(days),
            ..pool(
                id,
                FIVE,
                10.0 + f64::from(u8::try_from(days).unwrap_or(0)),
                now,
            )
        };
        let readings = [
            reading("busy", 9),
            reading("busy", 5),
            reading("busy", 0),
            reading("quiet", 30),
            reading("quiet", 20),
        ];
        let cp = SourceCheckpoint {
            file_path: "q.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp".to_owned(),
            last_ingested_at: now,
        };
        db.commit_batch(&[], &[], &[], &[], &readings, &cp)
            .expect("commit");
        assert_eq!(db.purge_quota_snapshots_older_than(2).expect("purge"), 3);
        let left: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM quota_snapshot", [], |r| r.get(0))
            .expect("count");
        assert_eq!(left, 2);
        let mut latest: Vec<_> = db
            .get_latest_quota_snapshots()
            .expect("latest")
            .into_iter()
            .map(|q| (q.limit_id, (now - q.observed_at).num_days()))
            .collect();
        latest.sort();
        assert_eq!(latest, [("busy".to_owned(), 0), ("quiet".to_owned(), 20)]);
    }

    fn pool(
        id: &str,
        window: noyce_core::QuotaWindow,
        used: f64,
        now: chrono::DateTime<Utc>,
    ) -> noyce_core::QuotaSnapshot {
        noyce_core::QuotaSnapshot {
            provider: "antigravity".to_owned(),
            limit_id: id.to_owned(),
            window,
            used_pct: used,
            resets_at: Some(now + chrono::Duration::hours(4)),
            plan: None,
            basis: TrustLevel::Api,
            observed_at: now + chrono::Duration::seconds(30),
            origin: String::new(),
        }
    }

    /// Commits Antigravity pools plus one `RESOURCE_EXHAUSTED` error that named `model`, then
    /// returns the cross-checked latest readings as `(pool, window, used, basis)`.
    fn crosscheck(
        model: Option<&str>,
        age: chrono::Duration,
        members: &[(&str, &str)],
        pools: &[noyce_core::QuotaSnapshot],
    ) -> Vec<(String, noyce_core::QuotaWindow, f64, TrustLevel)> {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let now = Utc::now();
        let proj = noyce_core::Project::from_origin(None, "/repo", None);
        let sess = noyce_core::Session {
            id: "antigravity:ag-1".to_owned(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::Cli,
            project_id: proj.id.clone(),
            parent_session_id: None,
            model: model.map(str::to_owned),
            title: None,
            state: noyce_core::SessionState::Error,
            pid: None,
            started_at: now - age,
            last_event_at: now - age,
        };
        let act = noyce_core::ActivityEvent {
            session_id: sess.id.clone(),
            timestamp: now - age,
            kind: noyce_core::ActivityKind::RateLimited,
            tool_name: model.map(str::to_owned),
            summary_redacted: Some("RESOURCE_EXHAUSTED".to_owned()),
            duration_ms: None,
        };
        let cp = SourceCheckpoint {
            file_path: "ag.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp".to_owned(),
            last_ingested_at: now,
        };
        db.commit_batch(&[proj], &[sess], &[], &[act], pools, &cp)
            .expect("commit");
        let members: Vec<_> = members
            .iter()
            .map(|(p, m)| ((*p).to_owned(), (*m).to_owned()))
            .collect();
        db.replace_quota_pool_members("antigravity", &members)
            .expect("members");
        db.get_latest_quota_snapshots()
            .expect("latest")
            .into_iter()
            .map(|q| (q.limit_id, q.window, q.used_pct, q.basis))
            .collect()
    }

    const FIVE: noyce_core::QuotaWindow = noyce_core::QuotaWindow::FiveHour;

    const WEEK: noyce_core::QuotaWindow = noyce_core::QuotaWindow::Weekly;

    const MEMBERS: [(&str, &str); 5] = [
        ("Gemini Models", "Gemini Models"),
        ("Gemini Models", "Gemini Pro"),
        ("Claude and GPT models", "Claude and GPT models"),
        ("Claude and GPT models", "Claude Opus"),
        ("Claude and GPT models", "GPT-OSS"),
    ];

    fn two_pools(now: chrono::DateTime<Utc>) -> Vec<noyce_core::QuotaSnapshot> {
        vec![
            pool("Claude and GPT models", FIVE, 0.0, now),
            pool("Claude and GPT models", WEEK, 10.0, now),
            pool("Gemini Models", FIVE, 20.0, now),
            pool("Gemini Models", WEEK, 30.0, now),
        ]
    }

    #[test]
    fn latest_quota_snapshots_keep_one_row_per_origin() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let now = Utc::now();
        let host = pool("premium", FIVE, 10.0, now);
        let mut wsl = pool("premium", FIVE, 70.0, now);
        wsl.origin = "wsl:Ubuntu".to_owned();
        let cp = SourceCheckpoint {
            file_path: "q.jsonl".to_owned(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp".to_owned(),
            last_ingested_at: now,
        };
        db.commit_batch(&[], &[], &[], &[], &[host, wsl], &cp)
            .expect("commit");
        let rows = db.get_latest_quota_snapshots().expect("latest");
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|r| r.origin.is_empty() && r.used_pct == 10.0)
        );
        assert!(
            rows.iter()
                .any(|r| r.origin == "wsl:Ubuntu" && r.used_pct == 70.0)
        );
    }

    #[test]
    fn antigravity_exhausted_error_marks_only_the_pool_of_its_model() {
        let rows = crosscheck(
            Some("Claude Opus 5.5 (High)"),
            chrono::Duration::minutes(1),
            &MEMBERS,
            &two_pools(Utc::now()),
        );
        assert_eq!(rows.len(), 4, "no hint row when the model maps");
        for (id, window, used, basis) in rows {
            if id == "Claude and GPT models" {
                assert_eq!((used, basis), (100.0, TrustLevel::Exact), "{window:?}");
            } else {
                assert_eq!(basis, TrustLevel::Api, "{id} must stay untouched");
                assert!(used < 100.0);
            }
        }
    }

    #[test]
    fn antigravity_exhausted_error_maps_a_model_named_by_the_older_per_model_source() {
        let now = Utc::now();
        let pools = [
            pool("Claude Opus 5.5", FIVE, 0.0, now),
            pool("Gemini 3.1 Pro", FIVE, 0.0, now),
        ];
        let rows = crosscheck(
            Some("Claude Opus 5.5 (High)"),
            chrono::Duration::minutes(1),
            &[],
            &pools,
        );
        assert_eq!(rows.len(), 2);
        assert!(
            rows.iter()
                .any(|r| r.0 == "Claude Opus 5.5" && r.2 == 100.0 && r.3 == TrustLevel::Exact)
        );
        assert!(
            rows.iter()
                .any(|r| r.0 == "Gemini 3.1 Pro" && r.2 == 0.0 && r.3 == TrustLevel::Api)
        );
    }

    #[test]
    fn antigravity_exhausted_error_for_an_unmapped_model_marks_nothing_exact() {
        let rows = crosscheck(
            Some("Mystery Model 9"),
            chrono::Duration::minutes(1),
            &MEMBERS,
            &two_pools(Utc::now()),
        );
        assert_eq!(rows.len(), 5);
        assert!(rows.iter().all(|r| r.3 != TrustLevel::Exact));
        assert!(
            rows.iter()
                .filter(|r| r.0 != "Mystery Model 9")
                .all(|r| r.2 < 100.0 && r.3 == TrustLevel::Api)
        );
        let hint = rows
            .iter()
            .find(|r| r.0 == "Mystery Model 9")
            .expect("hint row");
        assert_eq!((hint.2, hint.3), (100.0, TrustLevel::Estimated));
    }

    #[test]
    fn antigravity_exhausted_error_without_a_model_is_only_an_estimated_hint() {
        let rows = crosscheck(
            None,
            chrono::Duration::minutes(1),
            &MEMBERS,
            &two_pools(Utc::now()),
        );
        assert!(rows.iter().all(|r| r.3 != TrustLevel::Exact));
        assert!(
            rows.iter()
                .any(|r| r.0 == "antigravity" && r.3 == TrustLevel::Estimated)
        );
    }

    #[test]
    fn antigravity_exhausted_error_with_no_pool_data_marks_nothing_exact() {
        let rows = crosscheck(
            Some("Claude Opus 5.5 (High)"),
            chrono::Duration::minutes(1),
            &[],
            &two_pools(Utc::now()),
        );
        assert!(rows.iter().all(|r| r.3 != TrustLevel::Exact));
        assert!(rows.iter().any(|r| r.3 == TrustLevel::Estimated));
    }

    #[test]
    fn antigravity_exhausted_error_matching_two_pools_is_not_guessed() {
        let now = Utc::now();
        let pools = [
            pool("Claude A", FIVE, 0.0, now),
            pool("Claude B", FIVE, 0.0, now),
        ];
        let members = [("Claude A", "Claude Opus"), ("Claude B", "Claude Opus")];
        let rows = crosscheck(
            Some("Claude Opus 5.5"),
            chrono::Duration::minutes(1),
            &members,
            &pools,
        );
        assert!(rows.iter().all(|r| r.3 != TrustLevel::Exact));
    }

    #[test]
    fn antigravity_old_exhausted_error_leaves_readings_and_drops_the_hint() {
        let rows = crosscheck(
            Some("Mystery Model 9"),
            chrono::Duration::hours(6),
            &MEMBERS,
            &two_pools(Utc::now()),
        );
        assert_eq!(rows.len(), 4);
        assert!(rows.iter().all(|r| r.3 == TrustLevel::Api));
    }

    #[test]
    fn pool_members_survive_an_empty_refresh_and_are_replaced_by_a_new_list() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut db = Database::open(&dir.path().join("store.db")).expect("open");
        let count = |db: &Database| -> i64 {
            db.conn
                .query_row("SELECT COUNT(*) FROM quota_pool_member", [], |row| {
                    row.get(0)
                })
                .expect("count")
        };
        let list = vec![
            ("A".to_owned(), "x".to_owned()),
            ("A".to_owned(), "y".to_owned()),
        ];
        db.replace_quota_pool_members("antigravity", &list)
            .expect("first");
        db.replace_quota_pool_members("antigravity", &[])
            .expect("empty");
        assert_eq!(count(&db), 2);
        db.replace_quota_pool_members("antigravity", &list[..1])
            .expect("replace");
        assert_eq!(count(&db), 1);
    }

    #[test]
    fn clear_quota_snapshots_removes_targeted_origin_or_all_with_pool_members() {
        use noyce_core::{QuotaSnapshot, QuotaWindow};
        let mut db = Database::open_in_memory().expect("open");
        let now = Utc::now();
        let cp = SourceCheckpoint {
            file_path: "clear-fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".into(),
            last_ingested_at: now,
        };
        let host_claude = QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "claude".into(),
            window: QuotaWindow::Weekly,
            used_pct: 29.0,
            resets_at: Some(now + chrono::Duration::days(2)),
            plan: None,
            basis: TrustLevel::Api,
            observed_at: now,
            origin: String::new(),
        };
        let mut wsl_claude = host_claude.clone();
        wsl_claude.origin = "wsl:Ubuntu".into();
        let mut codex = host_claude.clone();
        codex.provider = "codex".into();
        codex.limit_id = "codex".into();
        db.commit_batch(&[], &[], &[], &[], &[host_claude, wsl_claude, codex], &cp)
            .expect("commit");
        db.replace_quota_pool_members("claude-code", &[("claude".into(), "sonnet".into())])
            .expect("members");

        let removed_host = db
            .clear_quota_snapshots("claude", Some(""))
            .expect("clear host");
        assert_eq!(removed_host, 1);
        let remaining = db.get_latest_quota_snapshots().expect("latest");
        assert_eq!(remaining.len(), 2);
        assert!(remaining.iter().any(|q| q.origin == "wsl:Ubuntu"));
        assert!(remaining.iter().any(|q| q.provider == "codex"));

        let removed_all = db
            .clear_quota_snapshots("claude-code", None)
            .expect("clear all");
        assert_eq!(removed_all, 1);
        let after = db.get_latest_quota_snapshots().expect("latest after");
        assert_eq!(after.len(), 1);
        assert_eq!(after[0].provider, "codex");
        let members: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM quota_pool_member", [], |r| r.get(0))
            .expect("members count");
        assert_eq!(members, 0);
    }
}
