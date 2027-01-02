//! A record of computer use, for the agent graph.
//!
//! Agents' own logs keep next to nothing of a `noyce_desktop` call (Codex and Antigravity even
//! less than Claude Code), so the daemon keeps its own: per chat, which apps were used, how many
//! calls of each kind, and for each of the newest calls what it was and how it ended. Calls of
//! one chat less than [`SESSION_IDLE_SECS`] apart are one use.
//!
//! Kept: the app's name, the action, the plain words of each step (its kind and the name of its
//! target) and the outcome. Never kept: a step's value, typed text, a pressed key, a window's
//! title, what was read from a window, or a picture. Every name goes through the redactor first.
//! The record stays on this computer, in one preference; it is not part of account sync.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use noyce_core::redact::redact_summary;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::Mutex;

use super::{NOT_ANSWERED, SAID_NO, SESSION_IDLE_SECS, STEPS_NOT_ALLOWED, STOPPED, UNATTENDED};

/// The preference the record is kept in.
pub(crate) const USES_PREF: &str = "desktop_uses";
/// Uses kept: the newest.
const MAX_USES: usize = 100;
/// Calls listed for one use: the newest. The rest are only counted.
const MAX_ROWS: usize = 30;
/// Steps put into words for one call.
const MAX_STEP_WORDS: usize = 12;
/// Apps named for one use.
const MAX_APPS: usize = 8;
/// The longest name or step kept, in characters.
const MAX_NAME: usize = 60;
/// The actions the tool has; anything else is kept as `unknown`.
const ACTIONS: &[&str] = &[
    "windows",
    "open",
    "snapshot",
    "act",
    "screenshot",
    "stop",
    "routine_save",
    "routine_run",
    "routines",
];

/// How a call ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    /// It did what was asked.
    Done,
    /// It did not work.
    Failed,
    /// The person stopped computer use.
    Stopped,
    /// The person said no, or the run is one nobody watches.
    Refused,
    /// The person did not answer in time.
    NotAnswered,
    /// Some steps ran; the rest wait for the person's yes or for the person to be done.
    Partial,
}

/// One call of a use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Row {
    /// When the call came in.
    pub at: DateTime<Utc>,
    /// The tool's action, or `unknown`.
    pub action: String,
    /// The app it was about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    /// The first steps it tried, each as its kind and the name of its target.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<String>,
    /// How many steps it tried or, when none ran, was asked to take.
    #[serde(default)]
    pub step_count: usize,
    /// How it ended.
    pub outcome: Outcome,
}

/// One use of the computer by a chat's agent: its calls close together in time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Use {
    /// The chat, as the tool knows it (the chat's newest host).
    pub chat: String,
    /// The agent's plain name.
    pub agent: String,
    /// When its first call came in.
    pub started_at: DateTime<Utc>,
    /// When its last call ended.
    pub updated_at: DateTime<Utc>,
    /// The apps it used, in the order they came up.
    pub apps: Vec<String>,
    /// Every call, also those `rows` no longer lists.
    pub calls: usize,
    /// Times it read a window.
    pub looked: usize,
    /// Times it ran steps.
    pub acted: usize,
    /// Pictures it took.
    pub pictures: usize,
    /// Apps it opened.
    pub opened: usize,
    /// Steps it tried.
    pub steps: usize,
    /// Whether the person stopped it, and it has not gone on since.
    pub stopped: bool,
    /// Calls that did not work.
    pub failed: usize,
    /// The newest calls, oldest first.
    pub rows: Vec<Row>,
    /// Earlier calls `rows` no longer lists.
    #[serde(default)]
    pub hidden_rows: usize,
}

/// One call, as it goes into the record.
#[derive(Debug, Clone)]
pub(super) struct Call {
    pub(super) chat: String,
    pub(super) agent: String,
    /// When it came in, and when it ended.
    pub(super) began: DateTime<Utc>,
    pub(super) ended: DateTime<Utc>,
    pub(super) action: String,
    pub(super) app: Option<String>,
    pub(super) steps: Vec<String>,
    /// How many steps the agent asked for.
    pub(super) asked: usize,
    pub(super) outcome: Outcome,
}

/// Whether a call at `next` belongs to the use whose last call was at `last`: less than
/// [`SESSION_IDLE_SECS`] later. The overlay gives up the screen after the same time.
pub(crate) fn same_use(last: DateTime<Utc>, next: DateTime<Utc>) -> bool {
    let gap = i64::try_from(SESSION_IDLE_SECS).unwrap_or(i64::MAX);
    (next - last).num_seconds() < gap
}

/// A name as it is kept: secrets masked, one line, at most [`MAX_NAME`] characters.
fn name(text: &str) -> String {
    redact_summary("", text).chars().take(MAX_NAME).collect()
}

/// How a call ended, from the tool's reply.
pub(super) fn outcome_of(reply: &Value) -> Outcome {
    let message = reply["message"].as_str().unwrap_or("");
    if reply["type"] == "error" {
        return match message {
            STOPPED => Outcome::Stopped,
            SAID_NO | STEPS_NOT_ALLOWED | UNATTENDED => Outcome::Refused,
            NOT_ANSWERED => Outcome::NotAnswered,
            _ => Outcome::Failed,
        };
    }
    match reply["ended"].as_str() {
        Some("failed") => Outcome::Failed,
        Some("stopped") => Outcome::Stopped,
        Some("needs_ok" | "needs_access" | "paused") => Outcome::Partial,
        _ => Outcome::Done,
    }
}

/// The steps a reply says were tried, in the words the person saw while they ran: the kind of
/// step and the name of its target. A pressed key is the step's value, so it is left out.
pub(super) fn steps_of(reply: &Value) -> Vec<String> {
    reply["desktop_content"]["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["did"].as_str())
        .map(|did| {
            if did.starts_with("Pressing ") {
                "Pressing a key".to_owned()
            } else {
                name(did)
            }
        })
        .collect()
}

/// Adds a call to the record: to its chat's newest use when that is recent enough, else as a
/// new use. Keeps the record within its limits.
pub(super) fn add(uses: &mut Vec<Use>, call: Call) {
    let app = call.app.as_deref().map(name).filter(|app| !app.is_empty());
    let action = if ACTIONS.contains(&call.action.as_str()) {
        call.action
    } else {
        "unknown".to_owned()
    };
    let current = uses
        .iter()
        .rposition(|used| used.chat == call.chat)
        .filter(|&index| same_use(uses[index].updated_at, call.began));
    let index = current.unwrap_or_else(|| {
        uses.push(Use {
            chat: call.chat,
            agent: name(&call.agent),
            started_at: call.began,
            updated_at: call.ended,
            apps: Vec::new(),
            calls: 0,
            looked: 0,
            acted: 0,
            pictures: 0,
            opened: 0,
            steps: 0,
            stopped: false,
            failed: 0,
            rows: Vec::new(),
            hidden_rows: 0,
        });
        uses.len() - 1
    });
    let used = &mut uses[index];
    used.updated_at = call.ended.max(used.updated_at);
    used.calls += 1;
    let worked = matches!(call.outcome, Outcome::Done | Outcome::Partial);
    match action.as_str() {
        "snapshot" if worked => used.looked += 1,
        "screenshot" if worked => used.pictures += 1,
        "open" if worked => used.opened += 1,
        "act" | "routine_run" if !call.steps.is_empty() => used.acted += 1,
        _ => {}
    }
    used.steps += call.steps.len();
    used.stopped = call.outcome == Outcome::Stopped;
    used.failed += usize::from(call.outcome == Outcome::Failed);
    if let Some(app) = &app
        && !used.apps.contains(app)
        && used.apps.len() < MAX_APPS
    {
        used.apps.push(app.clone());
    }
    used.rows.push(Row {
        at: call.began,
        action,
        app,
        step_count: call.steps.len().max(call.asked),
        steps: call.steps.into_iter().take(MAX_STEP_WORDS).collect(),
        outcome: call.outcome,
    });
    let extra = used.rows.len().saturating_sub(MAX_ROWS);
    used.rows.drain(..extra);
    used.hidden_rows += extra;
    let extra = uses.len().saturating_sub(MAX_USES);
    uses.drain(..extra);
}

/// Marks the chat's newest use as stopped by the person. False when the chat has none.
pub(super) fn mark_stopped(uses: &mut [Use], chat: &str) -> bool {
    match uses.iter_mut().rev().find(|used| used.chat == chat) {
        Some(used) => {
            used.stopped = true;
            true
        }
        None => false,
    }
}

/// The record, oldest use first.
pub(crate) fn load(db: &Database) -> Vec<Use> {
    super::pref(db, USES_PREF)
}

/// Saves the record and tells open views. A record that cannot be saved never fails a call.
fn save(db: &Database, uses: &Vec<Use>) {
    if super::set_pref(db, USES_PREF, uses).is_err() {
        tracing::warn!("the record of computer use could not be saved");
        return;
    }
    crate::changes::notify(&["desktop"], Vec::new());
}

/// Records one call of `chat`'s agent that began at `began` and was answered with `reply`.
pub(super) async fn record(
    db: &Arc<Mutex<Database>>,
    chat: String,
    agent: String,
    began: DateTime<Utc>,
    request: &Value,
    reply: &Value,
) {
    // What `open` started, else the app the chat has on screen now.
    let app = reply["app"].as_str().map(str::to_owned).or_else(|| {
        let shown = super::status::now();
        (shown.active && shown.chat == chat && !shown.app.is_empty()).then_some(shown.app)
    });
    let call = Call {
        chat,
        agent,
        began,
        ended: Utc::now(),
        action: request["action"].as_str().unwrap_or("").to_owned(),
        app,
        steps: steps_of(reply),
        asked: request["steps"].as_array().map_or(0, Vec::len),
        outcome: outcome_of(reply),
    };
    let db = db.lock().await;
    let mut uses = load(&db);
    add(&mut uses, call);
    save(&db, &uses);
}

/// The person stopped computer use while `chat` had the screen.
pub(super) async fn stopped(db: &Arc<Mutex<Database>>, chat: &str) {
    let db = db.lock().await;
    let mut uses = load(&db);
    if mark_stopped(&mut uses, chat) {
        save(&db, &uses);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000 + secs, 0).expect("time")
    }

    fn call(chat: &str, secs: i64, action: &str) -> Call {
        Call {
            chat: chat.to_owned(),
            agent: "Claude Code".to_owned(),
            began: at(secs),
            ended: at(secs + 1),
            action: action.to_owned(),
            app: Some("Photoshop".to_owned()),
            steps: Vec::new(),
            asked: 0,
            outcome: Outcome::Done,
        }
    }

    #[test]
    fn calls_less_than_five_minutes_apart_are_one_use() {
        assert!(same_use(at(0), at(299)));
        assert!(
            !same_use(at(0), at(300)),
            "exactly five minutes is a new use"
        );
        let mut uses = Vec::new();
        add(&mut uses, call("a", 0, "open"));
        // The gap counts from the end of the call before: 1 + 299.
        add(&mut uses, call("a", 300, "snapshot"));
        assert_eq!(uses.len(), 1);
        assert_eq!((uses[0].calls, uses[0].opened, uses[0].looked), (2, 1, 1));
        assert_eq!((uses[0].started_at, uses[0].updated_at), (at(0), at(301)));
        // Another chat in between is its own use and does not split this one.
        add(&mut uses, call("b", 310, "snapshot"));
        add(&mut uses, call("a", 600, "screenshot"));
        assert_eq!(uses.len(), 2);
        assert_eq!((uses[0].calls, uses[0].pictures), (3, 1));
        // Five minutes after its last call ended, the chat starts a new use.
        add(&mut uses, call("a", 901, "snapshot"));
        assert_eq!(
            uses.iter()
                .map(|u| (u.chat.as_str(), u.calls))
                .collect::<Vec<_>>(),
            vec![("a", 3), ("b", 1), ("a", 1)]
        );
    }

    #[test]
    fn the_record_keeps_within_its_limits() {
        let mut uses = Vec::new();
        for n in 0..40 {
            let mut one = call("a", n, "act");
            one.steps = (0..20).map(|step| format!("Clicking {step}")).collect();
            add(&mut uses, one);
        }
        let used = &uses[0];
        assert_eq!((used.calls, used.acted, used.steps), (40, 40, 800));
        assert_eq!((used.rows.len(), used.hidden_rows), (MAX_ROWS, 10));
        assert_eq!(used.rows[0].at, at(10), "the newest calls stay listed");
        assert_eq!(used.rows[0].steps.len(), MAX_STEP_WORDS);
        assert_eq!(used.rows[0].step_count, 20);
        // Many apps and many uses.
        let mut uses = Vec::new();
        for n in 0..12 {
            let mut one = call("a", n, "snapshot");
            one.app = Some(format!("App {n}"));
            add(&mut uses, one);
        }
        assert_eq!(uses[0].apps.len(), MAX_APPS);
        for n in 0..150 {
            add(&mut uses, call(&format!("chat-{n}"), 1_000 + n, "snapshot"));
        }
        assert_eq!(uses.len(), MAX_USES);
        assert_eq!(uses.last().map(|u| u.chat.as_str()), Some("chat-149"));
    }

    #[test]
    fn names_are_cut_and_secrets_masked_and_other_actions_are_not_kept() {
        let mut uses = Vec::new();
        let mut one = call("a", 0, "please run rm -rf");
        one.app = Some(format!("Notes {}", "and more ".repeat(40)));
        one.agent = "Custom agent sk-live-graphfixture0123456789abcdef".to_owned();
        add(&mut uses, one);
        let used = &uses[0];
        assert_eq!(used.rows[0].action, "unknown");
        assert_eq!(used.apps[0].chars().count(), MAX_NAME);
        assert!(!used.agent.contains("graphfixture"), "{}", used.agent);
        let mut two = call("a", 2, "snapshot");
        two.app = Some("  ".to_owned());
        add(&mut uses, two);
        assert_eq!(uses[0].rows[1].app, None);
    }

    #[test]
    fn the_outcome_is_read_from_the_reply() {
        let error = |message: &str| json!({ "type": "error", "message": message });
        assert_eq!(outcome_of(&error(STOPPED)), Outcome::Stopped);
        assert_eq!(outcome_of(&error(SAID_NO)), Outcome::Refused);
        assert_eq!(outcome_of(&error(STEPS_NOT_ALLOWED)), Outcome::Refused);
        assert_eq!(outcome_of(&error(UNATTENDED)), Outcome::Refused);
        assert_eq!(outcome_of(&error(NOT_ANSWERED)), Outcome::NotAnswered);
        assert_eq!(outcome_of(&error("w9 is not open.")), Outcome::Failed);
        let ack = |ended: &str| json!({ "type": "desktop_ack", "ended": ended });
        assert_eq!(outcome_of(&ack("done")), Outcome::Done);
        assert_eq!(outcome_of(&ack("failed")), Outcome::Failed);
        assert_eq!(outcome_of(&ack("stopped")), Outcome::Stopped);
        for ended in ["needs_ok", "needs_access", "paused"] {
            assert_eq!(outcome_of(&ack(ended)), Outcome::Partial);
        }
        assert_eq!(outcome_of(&json!({ "type": "desktop_ack" })), Outcome::Done);
    }

    #[test]
    fn steps_are_kept_as_the_person_saw_them_without_keys() {
        let reply = json!({ "desktop_content": { "text": "what the window says", "steps": [
            { "step": 1, "did": "Clicking Crop", "result": "done" },
            { "step": 2, "did": "Typing into Search", "result": "done" },
            { "step": 3, "did": "Pressing ctrl+v on Search", "result": "done" },
            { "step": 4, "did": "Pressing h", "result": "It did not work." },
        ] } });
        assert_eq!(
            steps_of(&reply),
            vec![
                "Clicking Crop",
                "Typing into Search",
                "Pressing a key",
                "Pressing a key"
            ]
        );
        assert!(steps_of(&json!({ "type": "error" })).is_empty());
    }

    #[test]
    fn a_stop_marks_the_chats_newest_use_until_it_goes_on() {
        let mut uses = Vec::new();
        add(&mut uses, call("a", 0, "snapshot"));
        add(&mut uses, call("b", 10, "snapshot"));
        assert!(mark_stopped(&mut uses, "a"));
        assert!(!mark_stopped(&mut uses, "c"));
        assert_eq!((uses[0].stopped, uses[1].stopped), (true, false));
        // The agent is told so on its next call, and the use stays stopped.
        let mut told = call("a", 20, "act");
        told.outcome = Outcome::Stopped;
        told.asked = 3;
        add(&mut uses, told);
        assert!(uses[0].stopped);
        assert_eq!((uses[0].rows[1].step_count, uses[0].steps), (3, 0));
        assert_eq!(
            uses[0].acted, 0,
            "a call that did nothing is not counted as acting"
        );
        // The person asked again: it goes on.
        add(&mut uses, call("a", 30, "snapshot"));
        assert!(!uses[0].stopped);
        let mut failed = call("a", 40, "open");
        failed.outcome = Outcome::Failed;
        add(&mut uses, failed);
        assert_eq!((uses[0].failed, uses[0].opened), (1, 0));
    }
}
