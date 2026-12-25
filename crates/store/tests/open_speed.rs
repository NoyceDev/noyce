//! How long opening a large database takes. Not part of the normal run; it makes about 1 GB:
//! `cargo test --release -p noyce-store --test open_speed -- --ignored --nocapture`

#![allow(clippy::expect_used)]

use std::time::Instant;

/// Opens it a few times and tells the fastest, without the first one that fills the file cache.
fn fastest(path: &std::path::Path) -> f64 {
    (0..10)
        .map(|_| {
            let started = Instant::now();
            drop(noyce_store::Database::open(path).expect("open"));
            started.elapsed().as_secs_f64() * 1000.0
        })
        .skip(1)
        .fold(f64::MAX, f64::min)
}

#[test]
#[ignore = "makes a database of about 1 GB"]
fn opening_a_large_database() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("state.db");
    drop(noyce_store::Database::open(&path).expect("new"));
    println!("empty: {:.1} ms", fastest(&path));
    let conn = rusqlite::Connection::open(&path).expect("open");
    conn.execute_batch(
        "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i < 1999)
         INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
             SELECT 'codex:' || i,'codex','cli','p','idle','2026-11-10T09:00:00Z','2026-11-10T10:00:00Z' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i < 299999)
         INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
             SELECT 'e' || i,'codex:' || (i % 2000),i,'user',hex(randomblob(700)),'2026-11-10T09:00:00Z' FROM n;
         WITH RECURSIVE n(i) AS (SELECT 0 UNION ALL SELECT i+1 FROM n WHERE i < 199999)
         INSERT INTO usage_record(dedup_key,session_id,timestamp,model,input_tokens,output_tokens,reasoning_tokens,cache_read_tokens,cache_write_5m_tokens,cache_write_1h_tokens,context_tokens,cost_usd,cache_savings_usd,cost_basis,pricing_version)
             SELECT 'u' || i,'codex:' || (i % 2000),'2026-11-10T09:30:00Z','m',1,1,0,0,0,0,0,0,0,'estimated','t' FROM n;",
    )
    .expect("fill");
    drop(conn);
    let bytes = std::fs::metadata(&path).expect("size").len();
    println!("size: {} MB", bytes / 1_000_000);
    println!("large, nothing to update: {:.1} ms", fastest(&path));
    let conn = rusqlite::Connection::open(&path).expect("open");
    conn.execute_batch(
        "ALTER TABLE automation_notice DROP COLUMN title; DELETE FROM schema_migrations WHERE version >= 29;",
    )
    .expect("make it old");
    drop(conn);
    let started = Instant::now();
    drop(noyce_store::Database::open(&path).expect("update"));
    println!(
        "large, with an update: {:.1} s",
        started.elapsed().as_secs_f64()
    );
}
