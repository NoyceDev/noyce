//! Guardrails execution and the Resume Queue. Noyce is free: there is no licence.

use noyce_core::AgentId;
use noyce_core::rules::{RuleAction, evaluate_guardrails};
use noyce_platform::noyce_home;
use noyce_store::Database;

use std::fs;
use std::time::{Duration, SystemTime};

/// Evaluates persisted rules after ingestion and records alerts. Spending limits are judged
/// per chat for every agent (see [`crate::spend_watch`]); turn-count rules per session. The
/// Claude Code hook reads the held sessions as an extra guard.
pub fn run_guardrails(db: &Database) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let mut blocked = crate::spend_watch::evaluate(db, chrono::Utc::now())?;
    let rules: Vec<_> = db
        .list_rules()?
        .into_iter()
        .filter(|rule| rule.max_spend_usd.is_none())
        .collect();
    if !rules.is_empty() {
        for session in db.list_active_sessions(500)? {
            let (cost, turns) = db.session_guardrail_totals(&session.id)?;
            for rule in &rules {
                let Some(action) =
                    evaluate_guardrails(&session, cost, turns, std::slice::from_ref(rule))
                else {
                    continue;
                };
                let action_name = match action {
                    RuleAction::Warn => "warn",
                    RuleAction::HardStop => "hard_stop",
                };
                if db.insert_alert_once(&session.id, &rule.id, action_name)? {
                    db.automation_notice(&format!("guardrail:{}:{}",session.id,rule.id),&session.id,"A chat passed one of your limits. Open Insights to see or change your limits.")?;
                }
                if action == RuleAction::HardStop && session.agent == AgentId::ClaudeCode {
                    blocked.push(session.id.clone());
                }
            }
        }
    }
    write_blocked(&blocked);
    Ok(())
}

/// Saves the sessions the Claude Code hook refuses tools for, with a fresh time so a stale
/// list fails open.
pub(crate) fn write_blocked(ids: &[String]) {
    let path = noyce_home().join("blocked-sessions.json");
    if let Err(error) = serde_json::to_vec(ids)
        .map_err(std::io::Error::other)
        .and_then(|raw| fs::write(path, raw))
    {
        tracing::warn!(%error, "could not save the sessions held by a spending limit");
    }
}

/// Retires context rotations for providers that manage their own context.
/// Explicit user-requested model and provider switches remain available.
pub fn run_context_relay(db: &Database) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    for relay in db.list_context_relays()? {
        if relay.status == "pending" {
            db.update_context_relay_status(&relay.id, "dismissed")?;
        }
    }
    Ok(())
}

/// Executes a Context Relay handoff:
/// 1. Writes zero-knowledge .noyce/HANDOFF.md checkpoint in project directory.
/// 2. Spawns fresh agent session in an interactive terminal window without permission escalation.
pub fn execute_relay_handoff(
    entry: &noyce_store::ContextRelayEntry,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let repo_dir = std::path::Path::new(&entry.cwd);
    crate::project_dir::migrate(repo_dir);
    let noyce_dir = repo_dir.join(crate::project_dir::DIR);
    let _ = std::fs::create_dir_all(&noyce_dir);
    // Keep Noyce's own folder out of the project's Git status (local exclude, never committed).
    if let Err(error) = crate::git_exclude::ensure_noyce_excluded(repo_dir) {
        tracing::warn!(%error, "could not add .noyce/ to the repository's local exclude file");
    }

    let handoff_path = noyce_dir.join("HANDOFF.md");
    let content = format!(
        "# Noyce Context Relay Checkpoint\n\n\
        - **Source Agent:** {}\n\
        - **Target Agent:** {}\n\
        - **Project:** {}\n\
        - **Saturation:** {}% context consumed (Safety reserve active)\n\
        - **Timestamp:** {}\n\n\
        ## Continuity Instructions for Fresh Session\n\
        This workspace was handed off by Noyce Context Relay because the previous session reached the context saturation limit.\n\
        1. Inspect modified workspace files and recent git status (`git status`).\n\
        2. Verify existing test suites (`cargo test` / `npm test`).\n\
        3. Continue the task from this clean context window without repeating saturated tokens.\n",
        entry.source_agent,
        entry.target_agent,
        entry.project_name,
        entry.fill_pct,
        entry.created_at,
    );
    std::fs::write(&handoff_path, content)?;

    // Spawn the fresh target agent session in an interactive terminal or focus editor
    if !noyce_platform::spawn_agent_in_terminal(&entry.target_agent, &entry.cwd) {
        return Err("agent session could not launch".into());
    }

    Ok(())
}

/// Notice shown once a relay handoff started the fresh chat.
pub(crate) fn relay_notice(entry: &noyce_store::ContextRelayEntry) -> String {
    format!(
        "Handoff complete: a fresh {} chat started in {}. The checkpoint is in .noyce/HANDOFF.md.",
        entry.target_agent, entry.project_name
    )
}

/// Checks whether a session is currently blocked by a guardrail rule.
/// Used for 50ms loopback IPC query.
pub fn is_session_blocked(session_id: &str) -> bool {
    let block_path = noyce_home().join("blocked-sessions.json");
    let Ok(meta) = fs::metadata(&block_path) else {
        return false;
    };

    // Stale check: if file is older than 30s, fail open
    if let Ok(mtime) = meta.modified()
        && let Ok(elapsed) = SystemTime::now().duration_since(mtime)
        && elapsed > Duration::from_secs(30)
    {
        return false;
    }

    let Ok(raw) = fs::read(block_path) else {
        return false;
    };
    let Ok(blocked) = serde_json::from_slice::<Vec<String>>(&raw) else {
        return false;
    };
    blocked.iter().any(|s| s == session_id)
}

#[cfg(test)]
mod remote_entitlement_tests {
    #[test]
    fn relay_handoff_does_not_claim_success_when_agent_cannot_launch() {
        let repo = tempfile::tempdir().expect("repo");
        let entry = noyce_store::ContextRelayEntry {
            id: "relay-test".to_owned(),
            session_id: "codex:test".to_owned(),
            source_agent: "codex".to_owned(),
            target_agent: "unsupported-agent".to_owned(),
            project_name: "test".to_owned(),
            cwd: repo.path().to_string_lossy().into_owned(),
            fill_pct: 92,
            status: "pending".to_owned(),
            created_at: chrono::Utc::now().to_rfc3339(),
            executed_at: None,
        };
        assert!(super::execute_relay_handoff(&entry).is_err());
    }

    #[test]
    fn native_compaction_clears_pending_relays_without_erasing_history() {
        let db = noyce_store::Database::open_in_memory().expect("db");
        for agent in ["claude-code", "codex", "antigravity"] {
            db.record_context_relay(&noyce_store::ContextRelayEntry {
                id: format!("relay-{agent}"),
                session_id: format!("{agent}:test"),
                source_agent: agent.into(),
                target_agent: agent.into(),
                project_name: "test".into(),
                cwd: "test".into(),
                fill_pct: 90,
                status: "pending".into(),
                created_at: chrono::Utc::now().to_rfc3339(),
                executed_at: None,
            })
            .expect("record");
        }
        super::run_context_relay(&db).expect("relay pass");
        let history = db.list_context_relays().expect("history");
        assert_eq!(history.len(), 3);
        assert!(history.iter().all(|row| row.status != "pending"));
    }

    #[test]
    fn context_relay_skips_auto_compacting_ides_and_agents() {
        let mut db = noyce_store::Database::open_in_memory().expect("db");
        let project = noyce_core::Project::from_origin(None, "/tmp/test", None);

        let now = chrono::Utc::now();
        let ide_sess = noyce_core::Session {
            id: "codex:ide-1".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Ide,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-6-luna".into()),
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let ide_usage = noyce_core::UsageRecord {
            dedup_key: "usage-ide-1".into(),
            session_id: ide_sess.id.clone(),
            timestamp: now,
            model: "gpt-6-luna".into(),
            input_tokens: 95000,
            output_tokens: 5000,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 95000,
            context_window: Some(100000),
            cost_usd: 0.1,
            cache_savings_usd: 0.0,
            cost_basis: noyce_core::TrustLevel::Exact,
            pricing_version: "test".into(),
        };

        let agy_sess = noyce_core::Session {
            id: "antigravity:cli-1".into(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gemini-3.8-flash".into()),
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let agy_usage = noyce_core::UsageRecord {
            dedup_key: "usage-agy-1".into(),
            session_id: agy_sess.id.clone(),
            timestamp: now,
            model: "gemini-3.8-flash".into(),
            input_tokens: 95000,
            output_tokens: 5000,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 95000,
            context_window: Some(100000),
            cost_usd: 0.1,
            cache_savings_usd: 0.0,
            cost_basis: noyce_core::TrustLevel::Exact,
            pricing_version: "test".into(),
        };

        let cp = noyce_store::SourceCheckpoint {
            file_path: "/tmp/log.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "test".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            &[project],
            &[ide_sess, agy_sess],
            &[ide_usage, agy_usage],
            &[],
            &[],
            &cp,
        )
        .expect("commit batch");

        super::run_context_relay(&db).expect("run_context_relay");
        let relays = db.list_context_relays().expect("list relays");
        assert!(
            relays.is_empty(),
            "auto-compacting sessions must not generate context relays"
        );
    }
}
