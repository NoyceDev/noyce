//! Guards against idle load: the reads the daemon repeats every second must stay cheap on a
//! database as large as a heavy user's, and every table must say how it stops growing.
//!
//! Cost is counted in SQLite virtual-machine steps (a progress callback every `STEP` of them),
//! which follows the rows a query touches and is the same on every computer.

use super::{Database, SourceCheckpoint};
use chrono::{Duration, Utc};
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, Project, QuotaSnapshot, QuotaWindow, Session,
    SessionState, Surface, TrustLevel,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

const STEP: i32 = 1000;

/// About three months of a heavy user's history, as seen on a real install.
const SESSIONS: usize = 1500;
const ACTIVITY: usize = 90_000;
const QUOTA_READINGS: usize = 80_000;
const CHAT_MESSAGES: usize = 245_000;
const USAGE_RECORDS: usize = 157_000;

fn heavy_database() -> (tempfile::TempDir, Database) {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut db = Database::open(&dir.path().join("state.db")).expect("open");
    let now = Utc::now();
    let project = Project::from_origin(None, "/workspace/heavy", None);
    let sessions: Vec<Session> = (0..SESSIONS)
        .map(|i| Session {
            id: format!("codex:heavy-{i}"),
            agent: if i % 5 == 0 {
                AgentId::Antigravity
            } else {
                AgentId::Codex
            },
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: now - Duration::days(90),
            last_event_at: now - Duration::minutes(i64::try_from(i).unwrap_or(0)),
        })
        .collect();
    let activity: Vec<ActivityEvent> = (0..ACTIVITY)
        .map(|i| ActivityEvent {
            session_id: sessions[i % SESSIONS].id.clone(),
            timestamp: now - Duration::minutes(i64::try_from(i).unwrap_or(0)),
            kind: if i % 10_000 == 0 {
                ActivityKind::RateLimited
            } else {
                ActivityKind::ToolStart
            },
            tool_name: Some("Bash".to_owned()),
            summary_redacted: Some("ran a command in the project folder".to_owned()),
            duration_ms: None,
        })
        .collect();
    // Four limits read every couple of minutes, each reading a little different so none is
    // folded into the one before.
    let quota: Vec<QuotaSnapshot> = (0..QUOTA_READINGS)
        .map(|i| QuotaSnapshot {
            provider: "codex".to_owned(),
            limit_id: format!("limit-{}", i % 4),
            window: QuotaWindow::FiveHour,
            used_pct: f64::from(u32::try_from(i % 97).unwrap_or(0)),
            resets_at: Some(now + Duration::hours(2)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now - Duration::minutes(i64::try_from(i / 4).unwrap_or(0) * 2),
            origin: String::new(),
        })
        .rev()
        .collect();
    let checkpoint = SourceCheckpoint {
        file_path: "/heavy.jsonl".to_owned(),
        last_read_offset: 1,
        file_size: 1,
        fingerprint: "fp".to_owned(),
        last_ingested_at: now,
    };
    db.commit_batch(&[project], &sessions, &[], &activity, &quota, &checkpoint)
        .expect("seed");
    // Chat messages and usage, spread over the chats, written in bulk.
    db.conn
        .execute_batch(&format!(
            "WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < {CHAT_MESSAGES})
             INSERT INTO chat_event (event_id, session_id, turn_index, role, content, created_at)
             SELECT 'chat-' || i, 'codex:heavy-' || (i % {SESSIONS}), i / {SESSIONS},
                 CASE WHEN i % 2 = 0 THEN 'user' ELSE 'assistant' END,
                 'A reply of ordinary length that explains a change and what was checked.',
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || i || ' seconds')
             FROM n;
             WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i + 1 FROM n WHERE i + 1 < {USAGE_RECORDS})
             INSERT INTO usage_record (dedup_key, session_id, timestamp, model, input_tokens, output_tokens,
                 reasoning_tokens, cache_read_tokens, cache_write_5m_tokens, cache_write_1h_tokens,
                 context_tokens, context_window, cost_usd, cache_savings_usd, cost_basis, pricing_version)
             SELECT 'usage-' || i, 'codex:heavy-' || (i % {SESSIONS}),
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now', '-' || (i * 30) || ' seconds'), 'gpt-heavy',
                 1000, 500, 0, 20000, 0, 0, 21500, 400000, 0.05, 0.02, 'estimated', 'fixture'
             FROM n;"
        ))
        .expect("seed messages and usage");
    (dir, db)
}

/// Thousands of virtual-machine steps `read` takes on `db`.
fn cost<T>(db: &mut Database, read: impl FnOnce(&Database) -> T) -> u64 {
    counted(db, STEP, read)
}

/// Virtual-machine steps `read` takes on `db`, in units of `every`.
pub(crate) fn counted<T>(db: &mut Database, every: i32, read: impl FnOnce(&Database) -> T) -> u64 {
    let steps = Arc::new(AtomicU64::new(0));
    let counter = Arc::clone(&steps);
    db.conn
        .progress_handler(
            every,
            Some(move || {
                counter.fetch_add(1, Ordering::Relaxed);
                false
            }),
        )
        .expect("progress handler");
    let _ = read(db);
    db.conn
        .progress_handler(every, None::<fn() -> bool>)
        .expect("progress handler off");
    steps.load(Ordering::Relaxed)
}

/// One of the reads to measure.
type Read = Box<dyn Fn(&Database)>;

/// Each read the daemon repeats every second, and each an open window repeats about once a
/// second while an agent writes, stays within a budget on a heavy database after the hourly
/// retention pass. A walk over the history blows these budgets many times over.
#[test]
fn repeated_reads_stay_cheap_on_a_heavy_database() {
    let (_dir, mut db) = heavy_database();
    db.purge_quota_snapshots_older_than(2).expect("retention");
    let checks: [(&str, u64, Read); 6] = [
        (
            "chats at work and turns that go on",
            50,
            Box::new(|db| {
                db.working_chats().expect("chats");
                db.open_turn_files().expect("turns");
            }),
        ),
        (
            "latest quota (with the Antigravity cross-check)",
            100,
            Box::new(|db| {
                db.get_latest_quota_snapshots().expect("quota");
            }),
        ),
        (
            "automation events",
            5,
            Box::new(|db| {
                db.automation_events().expect("events");
            }),
        ),
        (
            "active sessions",
            100,
            Box::new(|db| {
                db.list_active_sessions(1000).expect("sessions");
            }),
        ),
        (
            // Most of it sums the usage of the 200 chats shown (11 million steps without the
            // subagent, prompt and latest-activity indexes).
            "chat list page",
            3_000,
            Box::new(|db| {
                db.list_sessions_filtered_at(None, None, None, &[], Utc::now(), 0, 200)
                    .expect("list");
            }),
        ),
        (
            // 18 million steps without the subagent index.
            "active chat count",
            1_000,
            Box::new(|db| {
                db.list_sessions_filtered_at(None, Some("active"), None, &[], Utc::now(), 0, 1)
                    .expect("count");
            }),
        ),
    ];
    let over: Vec<String> = checks
        .iter()
        .filter_map(|(name, budget, read)| {
            let spent = cost(&mut db, read);
            (spent > *budget).then(|| format!("{name}: {spent}k steps (budget {budget}k)"))
        })
        .collect();
    assert!(over.is_empty(), "too costly on a heavy database: {over:?}");
}

/// How each table stops growing. A new table must be added here with its rule or a reason it
/// needs none, so nothing grows without bound unnoticed.
const TABLE_GROWTH: &[(&str, &str)] = &[
    (
        "action_receipt",
        "past the newest 1000, forgotten after 30 days",
    ),
    (
        "activity_dismissal",
        "one row per dismissed activity batch; removed with its chat",
    ),
    (
        "activity_event",
        "pruned by the activity retention setting (default 30 days)",
    ),
    (
        "alert",
        "alert rules the person made; removed when they delete one",
    ),
    ("archived_project", "one row per archived project"),
    (
        "automation_notice",
        "expired by age in expire_automation_records",
    ),
    (
        "browser_bookmark",
        "bookmarks the person saved; removed when they delete one",
    ),
    ("browser_tab_state", "one row per browser profile"),
    (
        "browser_visit",
        "browser history; the person clears it in the browser pane",
    ),
    (
        "chat_cut",
        "one row each time the person went back in a chat; removed with the chat",
    ),
    (
        "chat_event",
        "chat history the person keeps; pruned by the chat retention setting",
    ),
    (
        "chat_event_fts",
        "search index of chat_event; follows its rows",
    ),
    (
        "context_relay",
        "one row per relayed context; removed with its chat",
    ),
    ("context_relay_config", "a single settings row"),
    ("effort_history", "indexed by conversation and sequence"),
    ("conversation_effort", "one row per chat"),
    (
        "conversation_member",
        "one row per agent session of a chat; removed with the chat",
    ),
    (
        "conversation_native_alias",
        "one row per later session of a chat; removed with the chat",
    ),
    ("conversation_presentation", "one row per chat"),
    ("custom_model_pricing", "prices the person entered"),
    ("price_list", "a single row: the model prices in use"),
    (
        "deleted_chat_event",
        "tombstones of deleted chat messages, so a re-read log does not restore them",
    ),
    ("desktop_preferences", "one row per setting"),
    (
        "guest",
        "at most 8 with access; an ended one is removed after 30 days",
    ),
    ("guest_chat", "the chats of each guest, removed with either"),
    (
        "guest_suggestion",
        "at most 20 waiting and 100 answered of each guest, removed with the guest or the chat",
    ),
    ("hidden_conversation", "one row per chat the person hid"),
    (
        "jake_brief_item",
        "expired with their events in expire_automation_records",
    ),
    ("jake_cursor", "one row per source Jake watches"),
    ("jake_event", "expired by age in expire_automation_records"),
    (
        "jake_item",
        "one row per thing of Jake's in the account; removed with it",
    ),
    ("jake_list_item", "one row per thing on the person's lists"),
    ("jake_message", "one row per message the person sent Jake"),
    (
        "jake_reaction",
        "at most two rows per message, one per side",
    ),
    ("jake_reminder", "one row per reminder the person set"),
    ("jake_reply", "one row per answer to a message"),
    (
        "jake_outbox",
        "a few rows per task: what Jake sent or was told not to",
    ),
    ("jake_session", "one row per agent session Jake started"),
    ("jake_star", "one row per message the person marked"),
    ("jake_step", "a few rows per task"),
    ("jake_task", "one row per ticket Jake was offered"),
    (
        "ledger_mark",
        "one row per decision, request or topic put on record; removed with the chat",
    ),
    (
        "ledger_meta",
        "one row, plus one per chat whose record was deleted",
    ),
    (
        "ledger_step",
        "one row per tool call made since the ledger began; removed with the chat",
    ),
    ("notification_settings", "a single settings row"),
    ("profiles", "profiles the person made"),
    ("project", "one row per project folder"),
    (
        "queued_message",
        "messages waiting to be sent; removed once sent",
    ),
    (
        "quota_pool_member",
        "models of each provider limit, replaced on each read",
    ),
    (
        "quota_snapshot",
        "limit readings; unchanged ones fold into the newest, and readings over 2 days old are pruned hourly",
    ),
    (
        "resume_queue",
        "sessions waiting for a limit to reset; removed once resumed",
    ),
    ("rule", "rules the person made"),
    (
        "scheduled_message",
        "finished messages expired by age in expire_automation_records",
    ),
    ("schema_migrations", "one row per schema version"),
    (
        "session",
        "one row per agent session: the usage history reports show",
    ),
    ("source_file", "one checkpoint per agent log file read"),
    (
        "turn_files",
        "one row per turn; the newest 100 of a chat, for 30 days, removed with the chat",
    ),
    (
        "usage_record",
        "one row per model response: the usage history reports show, read through indexes",
    ),
    ("user_profile", "a single settings row"),
];

#[test]
fn every_table_says_how_it_stops_growing() {
    let db = Database::open_in_memory().expect("db");
    let tables: Vec<String> = db
        .conn
        .prepare(
            "SELECT name FROM sqlite_master WHERE type='table'
             AND name NOT LIKE 'sqlite_%' AND name NOT LIKE '%_fts_%' ORDER BY name",
        )
        .expect("prepare")
        .query_map([], |row| row.get(0))
        .expect("tables")
        .collect::<Result<_, _>>()
        .expect("collect");
    let listed: Vec<&str> = TABLE_GROWTH.iter().map(|(name, _)| *name).collect();
    let missing: Vec<&String> = tables
        .iter()
        .filter(|table| !listed.contains(&table.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "add these tables to TABLE_GROWTH with how they stop growing: {missing:?}"
    );
    let gone: Vec<&&str> = listed
        .iter()
        .filter(|name| !tables.iter().any(|table| table == *name))
        .collect();
    assert!(
        gone.is_empty(),
        "TABLE_GROWTH lists tables that no longer exist: {gone:?}"
    );
}

#[test]
fn one_more_connection_opens_while_another_one_writes() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("state.db");
    let first = Database::open(&path).expect("first");
    first.conn.execute_batch("BEGIN IMMEDIATE;").expect("write");
    let started = std::time::Instant::now();
    let second = Database::open_migrated(&path).expect("second");
    assert!(second.data_version().is_ok());
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
}

/// A console read scans the whole history. After a commit elsewhere SQLite forgets its cached
/// pages, so without the map each scan read the file again, and sorted into files on disk.
#[test]
fn read_connections_map_the_file_and_the_writer_keeps_working_beside_them() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("state.db");
    let writer = Database::open(&path).expect("writer");
    let reader = Database::open_read_only(&path).expect("reader");
    let number = |db: &Database, name: &str| -> i64 {
        db.conn
            .query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .expect(name)
    };
    assert_eq!(number(&reader, "mmap_size"), 256 * 1024 * 1024);
    assert_eq!(number(&reader, "temp_store"), 2, "in memory");
    assert_eq!(number(&writer, "temp_store"), 2, "in memory");
    assert_eq!(number(&writer, "mmap_size"), 0);
    for project in ["p1", "p2"] {
        writer.set_project_archived(project, true).expect("write");
        writer
            .conn
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .expect("checkpoint");
        assert!(
            reader.archived_projects().expect("read").contains(project),
            "the reader sees {project}"
        );
    }
}

/// The console reads the chat list after every change, and most of its time went into usage rows.
#[test]
fn the_chat_list_adds_up_usage_from_an_index_alone() {
    let db = Database::open_in_memory().expect("database");
    let list = include_str!("sessions.rs");
    let from = list
        .find("SELECT session_id, SUM(input_tokens)")
        .expect("the sums");
    let sums = &list[from..];
    let sums = &sums[..sums.find("GROUP BY session_id").expect("end")];
    let sums = sums.replace("(SELECT id FROM page)", "('one', 'two')");
    let plan: Vec<String> = db
        .conn
        .prepare(&format!("EXPLAIN QUERY PLAN {sums} GROUP BY session_id"))
        .expect("prepare")
        .query_map([], |row| row.get(3))
        .expect("plan")
        .collect::<Result<_, _>>()
        .expect("rows");
    let plan = plan.join("; ");
    assert!(
        plan.contains("USING COVERING INDEX idx_usage_session_totals"),
        "{plan}"
    );
    assert!(!plan.contains("TEMP B-TREE"), "{plan}");
}
