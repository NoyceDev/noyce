//! `noyce jake`: Jake from the command line.

use clap::Subcommand;
use serde_json::{Value, json};
use std::fmt::Write as _;

#[derive(Debug, Subcommand)]
pub(crate) enum JakeAction {
    /// What Jake is doing and what waits for you.
    Status,
    /// Start a task he offered, or let one that waits go on.
    Start {
        /// Ticket (NOY-42) or task ID.
        task: String,
    },
    /// End a task.
    Cancel {
        /// Ticket (NOY-42) or task ID.
        task: String,
    },
    /// Send the result of a finished task: the pull request and the ticket comment.
    Approve {
        /// Ticket (NOY-42) or task ID.
        task: String,
    },
    /// Send nothing. The work stays on its branch.
    Discard {
        /// Ticket (NOY-42) or task ID.
        task: String,
    },
    /// Turn Jake on.
    On,
    /// Turn Jake off.
    Off,
    /// Start nothing new. A running step finishes.
    Pause,
    /// Go on after a pause.
    Resume,
}

/// The request, and whether it needs `--yes`.
pub(crate) fn request(action: &JakeAction) -> (Value, bool) {
    let task = |op: &str, task: &str| json!({"type": "jake", "op": op, "task": task});
    let set = |change: Value| json!({"type": "jake", "op": "settings", "settings": change});
    match action {
        JakeAction::Status => (json!({"type": "jake", "op": "state"}), false),
        JakeAction::Start { task: id } => (task("start", id), false),
        JakeAction::Cancel { task: id } => (task("cancel", id), true),
        JakeAction::Approve { task: id } => (task("approve", id), true),
        JakeAction::Discard { task: id } => (task("discard", id), true),
        JakeAction::On => (set(json!({"enabled": true})), false),
        JakeAction::Off => (set(json!({"enabled": false})), false),
        JakeAction::Pause => (set(json!({"paused": true})), false),
        JakeAction::Resume => (set(json!({"paused": false})), false),
    }
}

/// Jake's state in words.
pub(crate) fn text(state: &Value) -> String {
    let settings = &state["settings"];
    let mut out = match (settings["enabled"].as_bool(), settings["paused"].as_bool()) {
        (Some(true), Some(true)) => "Jake is paused.\n",
        (Some(true), _) => "Jake is on.\n",
        _ => "Jake is off. Turn him on with noyce jake on.\n",
    }
    .to_owned();
    for entry in state["tasks"].as_array().into_iter().flatten() {
        let task = &entry["task"];
        let word = |key: &str| task[key].as_str().unwrap_or_default();
        let (tag, says) = match word("status") {
            "running" => ("[RUN]", "is being worked on"),
            "queued" => ("[NEXT]", "is next"),
            "waiting" => ("[WAIT]", "waits"),
            "drafted" => ("[WAIT]", "is finished; read it and approve or discard it"),
            "publishing" => ("[RUN]", "is being sent"),
            "published" => ("[DONE]", "is done"),
            "proposed" => ("[NEW]", "is offered; start it if you want"),
            "discarded" => ("[ENDED]", "was not sent"),
            "cancelled" => ("[ENDED]", "was cancelled"),
            _ => ("[ENDED]", "did not work out"),
        };
        let _ = writeln!(
            out,
            "{tag} {} {} ({says})",
            word("ticket_key"),
            word("title")
        );
    }
    let today = &state["usage_today"];
    if let Some(tokens) = today["input_tokens"].as_u64().filter(|it| *it > 0) {
        let cost = today["cost_usd"].as_f64().map_or_else(String::new, |usd| {
            format!(", about ${usd:.2} at API prices")
        });
        let _ = writeln!(out, "Used today: {tokens} input tokens{cost}.");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_is_plain_words() {
        let task = |status: &str| json!({"task": {"ticket_key": "NOY-42", "title": "Fix login", "status": status}});
        let state = json!({
            "settings": {"enabled": true, "paused": false},
            "tasks": [task("running"), task("drafted")],
            "usage_today": {"input_tokens": 1200, "cost_usd": 0.5},
        });
        assert_eq!(
            text(&state),
            "Jake is on.\n\
             [RUN] NOY-42 Fix login (is being worked on)\n\
             [WAIT] NOY-42 Fix login (is finished; read it and approve or discard it)\n\
             Used today: 1200 input tokens, about $0.50 at API prices.\n"
        );
        let off =
            text(&json!({"settings": {"enabled": false}, "usage_today": {"input_tokens": 0}}));
        assert_eq!(off, "Jake is off. Turn him on with noyce jake on.\n");
    }

    #[test]
    fn what_others_see_or_what_is_lost_needs_a_yes() {
        let id = || "NOY-42".to_owned();
        assert!(request(&JakeAction::Approve { task: id() }).1);
        assert!(request(&JakeAction::Cancel { task: id() }).1);
        assert!(!request(&JakeAction::Start { task: id() }).1);
    }
}
