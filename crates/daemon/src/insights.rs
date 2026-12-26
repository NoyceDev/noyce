//! Insights over all computers of the person. Each keeps its own history; the one that is asked
//! asks the others (`jake::hop`, over Remote and end-to-end encrypted) and adds up what they say.
//! What they used by day is kept here, so one that is off still counts. Nothing of it goes into the
//! account.

use crate::jake::hop;
use noyce_core::jake::JakeMachine;
use noyce_store::{
    ActivityHeatmap, Database, Usage, UsageDays, range_start, together, usage_of_days,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How long the page waits for another computer before it takes what that one said last.
const WAIT: Duration = Duration::from_secs(4);
/// How long it waits for one that did not answer the last time: that one is probably off.
const WAIT_SILENT: Duration = Duration::from_millis(300);
/// An answer, or none, counts this long: the page asks again with every change of a chat.
const FRESH: Duration = Duration::from_secs(60);
/// How often the days of the others are kept here.
const KEEP: Duration = Duration::from_secs(15 * 60);
/// When one that did not answer is asked for its days again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// What another computer said last about all of its days.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Kept {
    /// When it said so.
    at: chrono::DateTime<chrono::Utc>,
    days: UsageDays,
    heat: ActivityHeatmap,
}

/// By the computer's id.
type AllKept = BTreeMap<String, Kept>;

/// An answer about a range, or `None` where the computer gave none. One that did not answer the last
/// time it was asked is also here without a range.
type Told = BTreeMap<(String, String), (Instant, Option<Usage>)>;
static TOLD: StdMutex<Told> = StdMutex::new(BTreeMap::new());

fn file() -> std::path::PathBuf {
    noyce_platform::noyce_home().join("insights-computers.json")
}

/// One that cannot be read is made again from what the others say.
fn kept() -> AllKept {
    std::fs::read(file())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn said() -> std::sync::MutexGuard<'static, Told> {
    TOLD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What `machine` says about `range` now, or said within the last minute.
async fn told(machine: &JakeMachine, range: &str) -> Option<Usage> {
    let key = (machine.id.clone(), range.to_owned());
    let last = said().get(&key).cloned();
    if let Some((at, usage)) = &last
        && at.elapsed() < FRESH
    {
        return usage.clone();
    }
    if !hop::reachable(machine) {
        return None;
    }
    // Until it answers its last answer holds, so the page does not ask twice.
    said().insert(key.clone(), (Instant::now(), last.and_then(|it| it.1)));
    let silent = (key.0.clone(), String::new());
    let wait = match said().get(&silent) {
        Some(_) => WAIT_SILENT,
        None => WAIT,
    };
    let (machine, begun) = (machine.clone(), Instant::now());
    let ask = tokio::spawn(async move {
        let mut request = json!({"type": "insights", "range": key.1});
        if let Some(from) = range_start(&key.1) {
            request["from"] = json!(from);
        }
        let reply = hop::ask_computer(&machine, request).await.ok();
        let usage: Option<Usage> = reply.and_then(|it| serde_json::from_value(it).ok());
        said().insert(key, (Instant::now(), usage.clone()));
        if usage.is_some() {
            said().remove(&silent);
        } else {
            said().insert(silent, (Instant::now(), None));
        }
        if usage.is_some() && begun.elapsed() >= wait {
            // The page went on without it and looks again.
            crate::changes::notify(&["projects"], Vec::new());
        }
        usage
    });
    tokio::time::timeout(wait, ask).await.ok()?.ok()?
}

/// `insights` for every computer together, or for the one named by `only`.
pub(crate) async fn everywhere(
    db: &Arc<Mutex<Database>>,
    own: Value,
    range: &str,
    only: Option<&str>,
) -> Value {
    let Some((me, others)) = hop::computers().filter(|(_, others)| !others.is_empty()) else {
        return own;
    };
    let asked = others.iter().map(|machine| told(machine, range));
    let answers = futures_util::future::join_all(asked).await;
    let kept = tokio::task::spawn_blocking(kept).await.unwrap_or_default();
    let profile = db.lock().await.get_user_profile().unwrap_or_default();
    let others = others.into_iter().zip(answers).collect();
    add_up(own, &me, others, &kept, range, only, &profile)
}

fn add_up(
    own: Value,
    me: &JakeMachine,
    others: Vec<(JakeMachine, Option<Usage>)>,
    kept: &AllKept,
    range: &str,
    only: Option<&str>,
    profile: &noyce_store::UserProfile,
) -> Value {
    let row = |machine: &JakeMachine, on: bool, as_of: Option<String>| json!({"id": machine.id, "name": machine.name, "on": on, "as_of": as_of});
    let wanted = |machine: &JakeMachine| only.is_none_or(|only| only == machine.id);
    let mut computers = vec![row(me, true, None)];
    let mut parts = Vec::new();
    if wanted(me) {
        parts.extend(serde_json::from_value(own));
    }
    for (machine, answer) in others {
        let last = kept.get(&machine.id).filter(|_| answer.is_none());
        computers.push(row(
            &machine,
            answer.is_some(),
            last.map(|it| it.at.to_rfc3339()),
        ));
        if wanted(&machine) {
            parts.extend(
                answer.or_else(|| last.map(|it| usage_of_days(&it.days, it.heat.clone(), range))),
            );
        }
    }
    let Some(all) = together(parts, chrono::Utc::now().date_naive()) else {
        return json!({"type": "error", "message": "That computer is off and has not told what it used yet. Turn it on, or choose another."});
    };
    let roi = crate::api::report_roi(&all.timeline, profile, range);
    json!({
        "type": "insights",
        "range": range,
        "timeline": all.timeline,
        "roi_by_provider": roi["roi_by_provider"],
        "activity_heatmap": all.activity_heatmap,
        "projects": all.projects,
        "computers": computers,
    })
}

/// Keeps the days of the other computers here, for as long as Noyce runs.
pub(crate) async fn serve() {
    let mut next = BTreeMap::<String, Instant>::new();
    loop {
        tokio::time::sleep(FRESH).await;
        let Some((_, others)) = hop::computers() else {
            continue;
        };
        let due = |it: &&JakeMachine| next.get(&it.id).is_none_or(|at| *at <= Instant::now());
        let due: Vec<_> = others.iter().filter(due).cloned().collect();
        let due: Vec<_> = due.into_iter().filter(hop::reachable).collect();
        if due.is_empty() {
            continue;
        }
        for (id, said) in keep(&others, &due).await {
            next.insert(id, Instant::now() + if said { KEEP } else { AGAIN });
        }
    }
}

/// Asks the `due` ones of the `others`, and says which of them answered.
async fn keep(others: &[JakeMachine], due: &[JakeMachine]) -> Vec<(String, bool)> {
    let ask = json!({"type": "insights", "range": "today", "days": true});
    let asked = due
        .iter()
        .map(|machine| hop::ask_computer(machine, ask.clone()));
    let answers = futures_util::future::join_all(asked).await;
    let ids = due.iter().map(|it| it.id.clone());
    let answers: Vec<_> = ids.zip(answers.into_iter().map(Result::ok)).collect();
    let said = answers.iter().map(|(id, it)| (id.clone(), it.is_some()));
    let said = said.collect();
    let theirs: Vec<_> = others.iter().map(|it| it.id.clone()).collect();
    let saved = tokio::task::spawn_blocking(move || {
        let before = kept();
        let count = before.len();
        let (all, news) = with(before, &theirs, answers);
        if !news && all.len() == count {
            return Ok(());
        }
        noyce_platform::write_private_file(&file(), &serde_json::to_vec(&all).unwrap_or_default())
    })
    .await;
    if let Ok(Err(error)) = saved {
        tracing::warn!("The usage of the other computers could not be kept: {error}");
    }
    said
}

/// `all` with what the asked ones said now, and whether one said something. One that is not among
/// `theirs` any more goes, one that is off stays.
fn with(
    mut all: AllKept,
    theirs: &[String],
    answers: Vec<(String, Option<Value>)>,
) -> (AllKept, bool) {
    all.retain(|id, _| theirs.contains(id));
    let mut news = false;
    for (id, answer) in answers {
        let Some(mut answer) = answer else { continue };
        // An older Noyce does not tell its days.
        let days = serde_json::from_value(answer["days"].take());
        let heat = serde_json::from_value(answer["activity_heatmap"].take());
        if let (Ok(days), Ok(heat)) = (days, heat) {
            let at = chrono::Utc::now();
            all.insert(id, Kept { at, days, heat });
            news = true;
        }
    }
    (all, news)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(id: &str, name: &str) -> JakeMachine {
        JakeMachine {
            id: id.into(),
            name: name.into(),
        }
    }

    /// A computer that used `tokens` now, and what it answers with its days.
    fn answer(tokens: u64) -> Value {
        let mut db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/work/shop", None);
        let session = noyce_core::Session {
            id: "claude-code:s".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("claude-opus-5-6".into()),
            title: None,
            state: noyce_core::SessionState::Idle,
            started_at: now,
            last_event_at: now,
            pid: None,
        };
        let usage = noyce_core::UsageRecord {
            dedup_key: "u".into(),
            session_id: session.id.clone(),
            timestamp: now,
            model: "claude-opus-5-6".into(),
            input_tokens: tokens,
            output_tokens: 0,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_5m_tokens: 0,
            cache_write_1h_tokens: 0,
            context_tokens: 0,
            context_window: None,
            cost_usd: 1.0,
            cache_savings_usd: 0.0,
            cost_basis: noyce_core::TrustLevel::Estimated,
            pricing_version: "t".into(),
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/tmp/log.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "test".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[usage], &[], &[], &checkpoint)
            .expect("usage");
        let mut reply = crate::sync::remote_insights(&db, "7d", None).expect("reply");
        reply["days"] = json!(db.usage_days().expect("days"));
        reply
    }

    #[test]
    fn computers_add_up_and_one_that_is_off_counts_with_what_it_said_last() {
        let (me, vm, old) = (
            machine("a", "Laptop"),
            machine("b", "VM"),
            machine("c", "Old"),
        );
        let (kept, news) = with(
            AllKept::new(),
            &["b".into(), "c".into()],
            vec![("b".into(), Some(answer(200))), ("c".into(), None)],
        );
        assert!(news);
        let ask = |on: bool, only: Option<&str>| {
            let said = on.then(|| serde_json::from_value(answer(250)).expect("usage"));
            let others = vec![(vm.clone(), said), (old.clone(), None)];
            add_up(
                answer(100),
                &me,
                others,
                &kept,
                "7d",
                only,
                &noyce_store::UserProfile::default(),
            )
        };
        let tokens = |reply: &Value| reply["timeline"]["total_tokens"].as_u64();
        let on = ask(true, None);
        assert_eq!(tokens(&on), Some(350));
        assert_eq!(on["activity_heatmap"]["stats"]["current_streak"], 1);
        assert_eq!(on["projects"][0]["sessions"], 2, "{}", on["projects"]);
        let off = ask(false, None);
        assert_eq!(tokens(&off), Some(300));
        let computers = off["computers"].as_array().expect("computers");
        let shown: Vec<_> = computers
            .iter()
            .map(|it| {
                (
                    it["name"].as_str(),
                    it["on"] == true,
                    it["as_of"].is_string(),
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                (Some("Laptop"), true, false),
                (Some("VM"), false, true),
                // It was never asked: the page says that it is not counted.
                (Some("Old"), false, false),
            ]
        );
        assert_eq!(tokens(&ask(true, Some("a"))), Some(100));
        assert_eq!(tokens(&ask(false, Some("b"))), Some(200));
        assert_eq!(ask(true, Some("c"))["type"], "error");
    }

    #[test]
    fn a_computer_that_is_off_or_older_keeps_what_it_said_and_a_removed_one_goes() {
        let (all, _) = with(
            AllKept::new(),
            &["b".into()],
            vec![("b".into(), Some(answer(200)))],
        );
        let mut older = answer(900);
        older["days"] = Value::Null;
        for silent in [None, Some(older)] {
            let (same, news) = with(all.clone(), &["b".into()], vec![("b".into(), silent)]);
            assert!(!news);
            assert_eq!(same["b"].at, all["b"].at);
        }
        assert_eq!(with(all.clone(), &["b".into()], vec![]).0.len(), 1);
        assert!(with(all, &["c".into()], vec![]).0.is_empty());
    }
}
