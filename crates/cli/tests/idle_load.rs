//! An idle daemon on a heavy user's database stays nearly idle. Every-second reads that walked
//! the whole history once kept a full core busy on a three-month-old install while nothing ran.

#![allow(clippy::expect_used)]

use chrono::{Duration as Age, Utc};
use noyce_core::{
    ActivityEvent, ActivityKind, AgentId, Project, QuotaSnapshot, QuotaWindow, Session,
    SessionState, Surface, TrustLevel,
};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

mod common;

/// CPU time the idle daemon may use per `MEASURE` (2.5% of a core, debug build). On Linux it
/// used about 200 ms with every-second reads that seek indexes, 860 ms when they walked the
/// history.
const IDLE_CPU_BUDGET_MS: u64 = 500;
const SETTLE: Duration = Duration::from_secs(20);
const MEASURE: Duration = Duration::from_secs(20);

/// About three months of a heavy user's sessions, activity and limit readings.
fn seed(data: &Path) {
    let mut db = noyce_store::Database::open(&data.join("state.db")).expect("open");
    let now = Utc::now();
    let project = Project::from_origin(None, "/workspace/heavy", None);
    let sessions: Vec<Session> = (0..1500_i64)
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
            started_at: now - Age::days(90),
            last_event_at: now - Age::minutes(i + 60),
        })
        .collect();
    let activity: Vec<ActivityEvent> = (0..90_000_i64)
        .map(|i| ActivityEvent {
            session_id: format!("codex:heavy-{}", i % 1500),
            timestamp: now - Age::minutes(i + 60),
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
    let quota: Vec<QuotaSnapshot> = (0..80_000_i64)
        .rev()
        .map(|i| QuotaSnapshot {
            provider: "codex".to_owned(),
            limit_id: format!("limit-{}", i % 4),
            window: QuotaWindow::FiveHour,
            used_pct: f64::from(u8::try_from(i % 97).unwrap_or(0)),
            resets_at: Some(now + Age::hours(2)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now - Age::minutes(i / 4 * 2 + 60),
            origin: String::new(),
        })
        .collect();
    let checkpoint = noyce_store::SourceCheckpoint {
        file_path: "/heavy.jsonl".to_owned(),
        last_read_offset: 1,
        file_size: 1,
        fingerprint: "fp".to_owned(),
        last_ingested_at: now,
    };
    db.commit_batch(&[project], &sessions, &[], &activity, &quota, &checkpoint)
        .expect("seed");
}

/// Milliseconds of CPU time the process has used so far.
fn cpu_ms(system: &mut sysinfo::System, pid: sysinfo::Pid) -> u64 {
    system.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[pid]),
        true,
        sysinfo::ProcessRefreshKind::nothing().with_cpu(),
    );
    system
        .process(pid)
        .expect("daemon is running")
        .accumulated_cpu_time()
}

/// Stops the daemon when the test ends, also when an assertion panics first.
struct Stop(std::process::Child);

impl Drop for Stop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn an_idle_daemon_on_a_heavy_database_stays_idle() {
    let home = tempfile::tempdir().expect("home");
    let data = home.path().join(".noyce");
    std::fs::create_dir_all(&data).expect("data folder");
    seed(&data);
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .and_then(|listener| listener.local_addr())
        .expect("free port")
        .port();
    let daemon = Stop(
        common::noyce(home.path())
            .args(["daemon", "--headless", "--port", &port.to_string()])
            .env("NOYCE_AUTO_UPDATE", "0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("daemon"),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !data.join("daemon.json").is_file() {
        assert!(Instant::now() < deadline, "the daemon did not start");
        std::thread::sleep(Duration::from_millis(100));
    }
    // Start-up work (migrations, retention, the first scan) is not idle.
    std::thread::sleep(SETTLE);
    let pid = sysinfo::Pid::from_u32(daemon.0.id());
    let mut system = sysinfo::System::new();
    let before = cpu_ms(&mut system, pid);
    std::thread::sleep(MEASURE);
    let used = cpu_ms(&mut system, pid) - before;
    assert!(
        used <= IDLE_CPU_BUDGET_MS,
        "the idle daemon used {used} ms of CPU in {MEASURE:?}; budget {IDLE_CPU_BUDGET_MS} ms"
    );
}
