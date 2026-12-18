//! Spending limits for every agent. Noyce adds up what each chat has cost across all of its
//! sessions (a model or agent switch starts a new one), warns once when a chat passes a
//! warning, and at a stop limit ends the agent's turn the way the chat's Stop button does,
//! then holds the chat until the person resumes it or raises the limit.
//!
//! Costs come from each agent's own logs: Claude Code, Codex, Antigravity and OpenCode report
//! token use, which the price list turns into a cost. Generic terminal agents report nothing.

use chrono::{DateTime, Duration, Utc};
use noyce_core::Session;
use noyce_core::rules::{GuardrailRule, RuleAction, evaluate_guardrails};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::Mutex;

const KEY: &str = "spending_limit_hits";
/// Chats judged: those with activity this recent, so a new limit does not flag old chats.
const RECENT: Duration = Duration::minutes(30);
/// A warning stays in Activity this long unless dismissed or the limit changes.
const WARN_KEEP: Duration = Duration::hours(12);
/// At most one stop request per chat in this many seconds.
const STOP_GAP_SECS: u64 = 15;
/// A stopped turn that has logged nothing for this long has ended.
const STALL_SECS: i64 = 20;

/// A chat that passed one of the person's spending limits.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Hit {
    /// The chat (conversation) id.
    pub chat: String,
    pub title: String,
    pub agent: String,
    pub rule_id: String,
    /// True for a stop limit, false for a warning.
    pub stop: bool,
    pub limit: f64,
    /// What the chat has cost so far, across all its sessions.
    pub cost: f64,
    /// When the limit was passed.
    pub at: String,
    /// The person chose to let the chat go on past this limit.
    #[serde(default)]
    pub resumed: bool,
    /// When Noyce last ended a turn of this chat because of the limit.
    #[serde(default)]
    pub stopped_at: Option<String>,
    /// Noyce is not running the chat (a terminal or IDE it did not start, or a Noyce chat whose
    /// agent ended before Noyce stopped it), so Noyce cannot end its turns and only tells the
    /// person.
    #[serde(default)]
    pub outside: bool,
}

impl Hit {
    /// Whether the chat is held: a stop limit the person has not resumed.
    pub(crate) fn holding(&self) -> bool {
        self.stop && !self.resumed && !self.outside
    }
}

/// The stop limit holding the chat a session belongs to, if any.
pub(crate) fn held_limit(db: &Database, session: &str) -> Option<f64> {
    let chat = db.conversation_id(session).ok()?;
    hits(db)
        .into_iter()
        .find(|hit| hit.chat == chat && hit.holding())
        .map(|hit| hit.limit)
}

fn stopped_time(hit: &Hit) -> Option<DateTime<Utc>> {
    hit.stopped_at
        .as_deref()
        .and_then(|at| DateTime::parse_from_rfc3339(at).ok())
        .map(|at| at.with_timezone(&Utc))
}

/// The stop limit of a chat Noyce stopped at least `STALL_SECS` ago whose agent has logged
/// nothing since. Antigravity records no end for a stopped turn, so its chat would otherwise
/// look busy until a run's time limit.
pub(crate) fn stalled_after_stop(db: &Database, session: &str, now: DateTime<Utc>) -> Option<f64> {
    let chat = db.conversation_id(session).ok()?;
    let hit = hits(db)
        .into_iter()
        .find(|hit| hit.chat == chat && hit.holding())?;
    let stopped = stopped_time(&hit)?;
    if now - stopped < Duration::seconds(STALL_SECS) {
        return None;
    }
    let members = db.conversation_member_ids(&chat).ok()?;
    let sessions = db.list_active_sessions(usize::MAX).ok()?;
    let quiet = sessions
        .iter()
        .filter(|session| members.contains(&session.id))
        .all(|session| session.last_event_at <= stopped);
    quiet.then_some(hit.limit)
}

pub(crate) fn hits(db: &Database) -> Vec<Hit> {
    db.conn_query_pref(KEY)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save(db: &Database, hits: &[Hit]) -> Result<(), noyce_store::Error> {
    db.conn_execute_pref(
        KEY,
        &serde_json::to_string(hits).unwrap_or_else(|_| "[]".into()),
    )
}

/// What a chat has cost across every session it has had (and their subagents), and how many
/// priced turns.
fn chat_spend(
    db: &Database,
    members: &[String],
    children: &HashMap<String, Vec<String>>,
) -> Result<(f64, u64), noyce_store::Error> {
    let mut cost = 0.0;
    let mut turns = 0;
    for id in members.iter().chain(
        members
            .iter()
            .flat_map(|id| children.get(id).into_iter().flatten()),
    ) {
        let (spent, count) = db.session_guardrail_totals(id)?;
        cost += spent;
        turns += count;
    }
    Ok((cost, turns))
}

fn money(value: f64) -> String {
    format!("${value:.2}")
}

/// Recent sessions grouped into the chats worth judging, each with its latest session (which
/// names the agent and project), and every subagent session by its parent.
type Chats = (BTreeMap<String, Session>, HashMap<String, Vec<String>>);

fn recent_chats(db: &Database, now: DateTime<Utc>) -> Result<Chats, noyce_store::Error> {
    let mut chats: BTreeMap<String, Session> = BTreeMap::new();
    let mut children: HashMap<String, Vec<String>> = HashMap::new();
    for session in db.list_active_sessions(500)? {
        // A subagent's cost belongs to the chat that started it.
        if let Some(parent) = &session.parent_session_id {
            children
                .entry(parent.clone())
                .or_default()
                .push(session.id.clone());
            continue;
        }
        if now - session.last_event_at > RECENT {
            continue;
        }
        let chat = db.conversation_id(&session.id)?;
        if chats
            .get(&chat)
            .is_none_or(|seen| session.last_event_at > seen.last_event_at)
        {
            chats.insert(chat, session);
        }
    }
    Ok((chats, children))
}

/// Whether a hit still matches a saved rule with the same limit. Raising or removing the limit
/// clears it.
fn still_applies(hit: &Hit, rules: &[GuardrailRule]) -> bool {
    rules.iter().any(|rule| {
        rule.id == hit.rule_id
            && rule.max_spend_usd == Some(hit.limit)
            && (rule.action == RuleAction::HardStop) == hit.stop
    })
}

/// Judges recent chats against the spending limits after each ingestion pass. Returns every
/// session id of the chats held by a stop limit, for the Claude Code hook's extra guard.
///
/// # Errors
/// Returns an error when the database cannot be read or written.
pub(crate) fn evaluate(
    db: &Database,
    now: DateTime<Utc>,
) -> Result<Vec<String>, noyce_store::Error> {
    let hosts: Vec<String> = noyce_pty::list_active_sessions()
        .into_iter()
        .map(|record| record.session_id)
        .collect();
    evaluate_with(db, now, &hosts)
}

/// [`evaluate`] with the ids of the agents Noyce is running right now.
fn evaluate_with(
    db: &Database,
    now: DateTime<Utc>,
    hosts: &[String],
) -> Result<Vec<String>, noyce_store::Error> {
    let rules: Vec<GuardrailRule> = db
        .list_rules()?
        .into_iter()
        .filter(|rule| rule.max_spend_usd.is_some())
        .collect();
    let mut all = hits(db);
    let before = all.clone();
    all.retain(|hit| {
        still_applies(hit, &rules)
            && (hit.stop
                || DateTime::parse_from_rfc3339(&hit.at)
                    .is_ok_and(|at| now - at.with_timezone(&Utc) < WARN_KEEP))
    });
    let (chats, children) = recent_chats(db, now)?;
    for (chat, session) in chats {
        let members = db.conversation_member_ids(&chat)?;
        let (cost, turns) = chat_spend(db, &members, &children)?;
        let outside = !members.iter().any(|id| hosts.contains(id));
        for rule in &rules {
            if evaluate_guardrails(&session, cost, turns, std::slice::from_ref(rule)).is_none() {
                continue;
            }
            let limit = rule.max_spend_usd.unwrap_or_default();
            if let Some(hit) = all
                .iter_mut()
                .find(|hit| hit.chat == chat && hit.rule_id == rule.id)
            {
                hit.cost = cost;
                // A chat Noyce runs again later is held again; one it no longer runs is told.
                // A chat Noyce already stopped stays held after its agent ends (a finished
                // scheduled run): reopening it waits for Resume.
                hit.outside = outside && hit.stopped_at.is_none();
                continue;
            }
            let stop = rule.action == RuleAction::HardStop;
            // Once per chat and limit, across restarts: a raised limit gets its own alert.
            if !db.insert_alert_once(
                &chat,
                &format!("{}@{limit}", rule.id),
                if stop { "hard_stop" } else { "warn" },
            )? {
                continue;
            }
            let title = crate::conversation_title(db, &chat)
                .or_else(|| session.title.clone())
                .unwrap_or_else(|| "A chat".to_owned());
            let message = if stop && outside {
                format!(
                    "“{title}” has cost ~{}, past your {} stop limit. Noyce is not running this chat, so it cannot end its turns.",
                    money(cost),
                    money(limit)
                )
            } else if stop {
                format!(
                    "Noyce stopped “{title}”: it has cost ~{}, which reached your {} limit. Open the chat to resume it, or raise the limit in Insights.",
                    money(cost),
                    money(limit)
                )
            } else {
                format!(
                    "“{title}” has cost ~{}, more than your {} warning. It keeps going. Open Insights to change your limits.",
                    money(cost),
                    money(limit)
                )
            };
            db.automation_notice(
                &format!("spend:{chat}:{}@{limit}", rule.id),
                &chat,
                &message,
            )?;
            all.push(Hit {
                chat: chat.clone(),
                title,
                agent: session.agent.as_str().to_owned(),
                rule_id: rule.id.clone(),
                stop,
                limit,
                cost,
                at: now.to_rfc3339(),
                resumed: false,
                stopped_at: None,
                outside,
            });
        }
    }
    if all != before {
        save(db, &all)?;
    }
    held_ids(db, &all)
}

fn held_ids(db: &Database, all: &[Hit]) -> Result<Vec<String>, noyce_store::Error> {
    let mut ids = Vec::new();
    // Claude Code's hook also refuses tools for chats outside Noyce: an extra guard.
    for hit in all.iter().filter(|hit| hit.stop && !hit.resumed) {
        ids.extend(db.conversation_member_ids(&hit.chat)?);
    }
    Ok(ids)
}

/// Ends the running turn of every held chat, as the chat's Stop button does. Runs on the
/// automation loop, so a held chat that starts again (a prompt sent from anywhere) is stopped
/// again within seconds.
pub(crate) async fn enforce(db: &Arc<Mutex<Database>>) {
    static LAST: std::sync::Mutex<Option<HashMap<String, Instant>>> = std::sync::Mutex::new(None);
    let held: Vec<Hit> = hits(&*db.lock().await)
        .into_iter()
        .filter(Hit::holding)
        .collect();
    for hit in held {
        let working = {
            let guard = db.lock().await;
            let Ok(sessions) = guard.list_active_sessions(usize::MAX) else {
                continue;
            };
            let hosted = noyce_pty::list_active_sessions();
            let native =
                crate::remote::active_conversation_id(&guard, &hit.chat, &sessions, &hosted)
                    .unwrap_or_else(|_| hit.chat.clone());
            let hosted_here =
                crate::remote::conversation_host(&guard, &hit.chat, &sessions, &hosted)
                    .ok()
                    .flatten()
                    .is_some();
            let stopped = stopped_time(&hit);
            hosted_here
                && sessions.iter().any(|session| {
                    session.id == native
                        && matches!(
                            session.state,
                            noyce_core::SessionState::Thinking | noyce_core::SessionState::Tool
                        )
                        // Stopped again only after the agent did something since: Antigravity
                        // logs no end for a stopped turn, and a second Esc opens its rewind.
                        && stopped.is_none_or(|at| session.last_event_at > at)
                })
        };
        if !working {
            continue;
        }
        {
            let mut last = LAST
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let last = last.get_or_insert_with(HashMap::new);
            if last
                .get(&hit.chat)
                .is_some_and(|at| at.elapsed().as_secs() < STOP_GAP_SECS)
            {
                continue;
            }
            last.insert(hit.chat.clone(), Instant::now());
        }
        let request_id = format!("spendlimit-{}", Utc::now().timestamp_millis());
        let reply = crate::interrupt::command(
            db,
            json!({"type": "interrupt", "session_id": hit.chat, "request_id": request_id}),
        )
        .await;
        if reply.get("sent").and_then(Value::as_bool) == Some(true) {
            let guard = db.lock().await;
            let mut all = hits(&guard);
            if let Some(saved) = all
                .iter_mut()
                .find(|item| item.chat == hit.chat && item.rule_id == hit.rule_id)
            {
                saved.stopped_at = Some(Utc::now().to_rfc3339());
                let _ = save(&guard, &all);
            }
            tracing::info!(chat = %hit.chat, "ended a turn at the person's spending limit");
        }
    }
}

/// `spending_limit_hits` lists the limits a chat (or every chat) has passed;
/// `spending_limit_resume` lets a held chat go on past its stop limit.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let guard = db.lock().await;
    let chat = match request.get("session_id").and_then(Value::as_str) {
        Some(id) => match guard.conversation_id(id) {
            Ok(chat) => Some(chat),
            Err(error) => return json!({"type": "error", "message": error.to_string()}),
        },
        None => None,
    };
    let mut all = hits(&guard);
    match request.get("type").and_then(Value::as_str) {
        Some("spending_limit_resume") => {
            let Some(chat) = chat else {
                return json!({"type": "error", "message": "Missing session_id."});
            };
            let mut changed = false;
            for hit in all
                .iter_mut()
                .filter(|hit| hit.chat == chat && hit.holding())
            {
                hit.resumed = true;
                changed = true;
            }
            if changed && let Err(error) = save(&guard, &all) {
                return json!({"type": "error", "message": format!("Could not save that: {error}")});
            }
            if let Ok(ids) = held_ids(&guard, &all) {
                crate::pro::write_blocked(&ids);
            }
            json!({"type": "spending_limit_resumed", "session_id": chat})
        }
        _ => {
            let shown: Vec<&Hit> = all
                .iter()
                .filter(|hit| chat.as_ref().is_none_or(|chat| &hit.chat == chat))
                .collect();
            json!({"type": "spending_limit_hits", "hits": shown})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{AgentId, Project, SessionState, Surface, TrustLevel, UsageRecord};

    fn session(id: &str, agent: AgentId, project: &str, at: DateTime<Utc>) -> Session {
        Session {
            id: id.into(),
            agent,
            surface: Surface::Cli,
            project_id: project.into(),
            parent_session_id: None,
            model: None,
            title: Some("Fix the login page".into()),
            state: SessionState::Thinking,
            pid: None,
            started_at: at,
            last_event_at: at,
        }
    }

    fn usage(session: &str, key: &str, cost: f64, at: DateTime<Utc>) -> UsageRecord {
        UsageRecord {
            dedup_key: key.into(),
            session_id: session.into(),
            timestamp: at,
            model: "gpt-5".into(),
            input_tokens: 10,
            output_tokens: 10,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 10,
            context_window: None,
            cost_usd: cost,
            cache_savings_usd: 0.0,
            cost_basis: TrustLevel::Estimated,
            pricing_version: "test".into(),
        }
    }

    fn rule(id: &str, limit: f64, action: RuleAction) -> GuardrailRule {
        GuardrailRule {
            id: id.into(),
            project_id: None,
            agent: None,
            max_spend_usd: Some(limit),
            max_turns: None,
            action,
        }
    }

    fn store(db: &mut Database, sessions: Vec<Session>, usage: Vec<UsageRecord>) {
        let project = Project::from_origin(None, "/tmp/spend", None);
        let sessions: Vec<Session> = sessions
            .into_iter()
            .map(|mut item| {
                item.project_id = project.id.clone();
                item
            })
            .collect();
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "spend-fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: Utc::now(),
        };
        db.commit_batch(&[project], &sessions, &usage, &[], &[], &checkpoint)
            .expect("ingest");
    }

    #[test]
    fn every_agent_is_judged_on_what_the_whole_chat_cost_across_its_sessions() {
        let now = Utc::now();
        for agent in [
            AgentId::ClaudeCode,
            AgentId::Codex,
            AgentId::Antigravity,
            AgentId::OpenCode,
        ] {
            let mut db = Database::open_in_memory().expect("db");
            let first = format!("{}:first", agent.as_str());
            let second = format!("{}:second", agent.as_str());
            store(
                &mut db,
                vec![
                    session(&first, agent, "p", now - Duration::minutes(5)),
                    session(&second, agent, "p", now),
                ],
                vec![
                    usage(&first, "a", 3.0, now - Duration::minutes(5)),
                    usage(&second, "b", 2.5, now),
                ],
            );
            // The person switched model: the chat carries on in a second session.
            db.bind_conversation_host("host-1", &first).expect("bind");
            db.continue_conversation("host-1", "host-2")
                .expect("continue");
            db.bind_conversation_host("host-2", &second).expect("bind");
            db.save_rule(&rule("spend-warn", 4.0, RuleAction::Warn))
                .expect("rule");
            db.save_rule(&rule("spend-stop", 5.0, RuleAction::HardStop))
                .expect("rule");

            let held = evaluate_with(&db, now, &["host-2".to_owned()]).expect("evaluate");
            let all = hits(&db);
            assert_eq!(all.len(), 2, "{agent:?}: {all:?}");
            assert!(
                all.iter()
                    .all(|hit| hit.chat == "host-1" && (hit.cost - 5.5).abs() < 1e-9)
            );
            assert!(all.iter().any(|hit| hit.holding() && hit.limit == 5.0));
            assert!(held.contains(&first) && held.contains(&second), "{held:?}");
            // One notice each, however many passes run.
            evaluate_with(&db, now, &["host-2".to_owned()]).expect("again");
            assert_eq!(db.automation_notices().expect("notices").len(), 2);
        }
    }

    #[test]
    fn a_stopped_turn_that_logs_nothing_more_has_ended() {
        let now = Utc::now();
        let started = now - Duration::minutes(2);
        let mut db = Database::open_in_memory().expect("db");
        let id = "antigravity:one";
        store(
            &mut db,
            vec![session(id, AgentId::Antigravity, "p", started)],
            vec![usage(id, "a", 6.0, started)],
        );
        db.save_rule(&rule("spend-stop", 5.0, RuleAction::HardStop))
            .expect("rule");
        evaluate_with(&db, now, &[id.to_owned()]).expect("held");
        assert_eq!(stalled_after_stop(&db, id, now), None, "not stopped yet");

        let mut all = hits(&db);
        all[0].stopped_at = Some((now - Duration::seconds(30)).to_rfc3339());
        save(&db, &all).expect("save");
        // Stopped 30 seconds ago and quiet since, though the session still reads as thinking.
        assert_eq!(stalled_after_stop(&db, id, now), Some(5.0));
        // Stopped 10 seconds ago: the agent may still log the end of its turn.
        assert_eq!(
            stalled_after_stop(&db, id, now - Duration::seconds(20)),
            None
        );
        // The agent logged more after the stop, so it is working again.
        store(
            &mut db,
            vec![session(id, AgentId::Antigravity, "p", now)],
            vec![],
        );
        assert_eq!(stalled_after_stop(&db, id, now), None);
    }

    #[test]
    fn a_chat_noyce_stopped_stays_held_after_its_agent_ends() {
        let now = Utc::now();
        let mut db = Database::open_in_memory().expect("db");
        let id = "codex:run";
        store(
            &mut db,
            vec![session(id, AgentId::Codex, "p", now)],
            vec![usage(id, "a", 6.0, now)],
        );
        db.save_rule(&rule("spend-stop", 5.0, RuleAction::HardStop))
            .expect("rule");
        evaluate_with(&db, now, &[id.to_owned()]).expect("held");
        let mut all = hits(&db);
        all[0].stopped_at = Some(now.to_rfc3339());
        save(&db, &all).expect("save");
        // The finished run's agent has ended: the stop stands until the person resumes.
        evaluate_with(&db, now, &[]).expect("ended");
        let all = hits(&db);
        assert!(!all[0].outside && all[0].holding(), "{all:?}");
        assert_eq!(held_limit(&db, id), Some(5.0));
    }

    #[test]
    fn raising_the_limit_or_resuming_lets_the_chat_go_on() {
        let now = Utc::now();
        let mut db = Database::open_in_memory().expect("db");
        store(
            &mut db,
            vec![session("codex:one", AgentId::Codex, "p", now)],
            vec![usage("codex:one", "a", 6.0, now)],
        );
        db.save_rule(&rule("spend-stop", 5.0, RuleAction::HardStop))
            .expect("rule");
        let here = ["codex:one".to_owned()];
        assert_eq!(
            evaluate_with(&db, now, &here).expect("held"),
            vec!["codex:one".to_owned()]
        );

        db.save_rule(&rule("spend-stop", 10.0, RuleAction::HardStop))
            .expect("raise");
        assert!(evaluate(&db, now).expect("raised").is_empty());
        assert!(hits(&db).is_empty());

        db.save_rule(&rule("spend-stop", 5.0, RuleAction::HardStop))
            .expect("lower");
        let rt = tokio::runtime::Runtime::new().expect("rt");
        let shared = Arc::new(Mutex::new(db));
        let reply = rt.block_on(remote_command(
            &shared,
            &json!({"type": "spending_limit_resume", "session_id": "codex:one"}),
        ));
        assert_eq!(reply["type"], "spending_limit_resumed");
        let db = rt.block_on(shared.lock());
        assert!(hits(&db).iter().all(|hit| !hit.holding()));
    }

    #[test]
    fn old_chats_are_not_flagged_by_a_new_limit() {
        let now = Utc::now();
        let mut db = Database::open_in_memory().expect("db");
        let old = now - Duration::days(3);
        store(
            &mut db,
            vec![session("claude-code:old", AgentId::ClaudeCode, "p", old)],
            vec![usage("claude-code:old", "a", 50.0, old)],
        );
        db.save_rule(&rule("spend-warn", 1.0, RuleAction::Warn))
            .expect("rule");
        evaluate(&db, now).expect("evaluate");
        assert!(hits(&db).is_empty());
    }

    #[test]
    fn subagents_count_toward_their_chat_and_chats_outside_noyce_are_told_not_stopped() {
        let now = Utc::now();
        let mut db = Database::open_in_memory().expect("db");
        let mut child = session("claude-code:agent-1", AgentId::ClaudeCode, "p", now);
        child.parent_session_id = Some("claude-code:main".into());
        store(
            &mut db,
            vec![
                session("claude-code:main", AgentId::ClaudeCode, "p", now),
                child,
            ],
            vec![
                usage("claude-code:main", "a", 1.0, now),
                usage("claude-code:agent-1", "b", 1.5, now),
            ],
        );
        db.save_rule(&rule("spend-stop", 2.0, RuleAction::HardStop))
            .expect("rule");
        // Nothing of this chat runs in Noyce: it is reported, not held, and only the hook guards it.
        let held = evaluate_with(&db, now, &[]).expect("evaluate");
        let all = hits(&db);
        assert_eq!(
            all.len(),
            1,
            "the subagent is not judged as a chat of its own: {all:?}"
        );
        assert!((all[0].cost - 2.5).abs() < 1e-9);
        assert!(all[0].outside && !all[0].holding());
        assert_eq!(held, vec!["claude-code:main".to_owned()]);
        let notice = &db.automation_notices().expect("notices")[0];
        assert!(
            notice.message.contains("cannot end its turns"),
            "{}",
            notice.message
        );
    }
}
