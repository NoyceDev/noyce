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
    /// The computers he can run on.
    Computer {
        #[command(subcommand)]
        action: ComputerAction,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum ComputerAction {
    /// Other computers on your account that he could also run on.
    List,
    /// Let him also run on another computer. It has to be allowed there too.
    Add {
        /// Its name, as Noyce lists it.
        name: String,
    },
    /// Let the computer that asked share its Jake with this one. What he knows here is replaced.
    Allow {
        /// The code Noyce shows with it.
        code: String,
    },
    /// Say no to the computer that asked.
    Refuse {
        /// The code Noyce shows with it.
        code: String,
    },
    /// Take him off a computer. He forgets everything there.
    Remove {
        /// Its name, as Noyce lists it.
        name: String,
    },
    /// Have him run on this one whenever it is on.
    First {
        /// Its name, as Noyce lists it.
        name: String,
    },
    /// Keep him on the first computer, also when it is off.
    Stay,
    /// Let him move when the first computer is off.
    Move,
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
        JakeAction::Computer { action } => {
            let on = |op: &str, name: &str| json!({"type": "jake", "op": op, "computer": name});
            let allow = |code: &str, yes: bool| json!({"type": "jake", "op": "allow_computer", "code": code, "on": yes});
            match action {
                ComputerAction::List => (json!({"type": "jake", "op": "computers"}), false),
                ComputerAction::Add { name } => (on("add_computer", name), false),
                ComputerAction::Allow { code } => (allow(code, true), true),
                ComputerAction::Refuse { code } => (allow(code, false), false),
                ComputerAction::Remove { name } => (on("remove_computer", name), true),
                ComputerAction::First { name } => (on("first_computer", name), false),
                ComputerAction::Stay => (set(json!({"stay": true})), false),
                ComputerAction::Move => (set(json!({"stay": false})), false),
            }
        }
    }
}

/// Jake's state in words.
pub(crate) fn text(state: &Value) -> String {
    if let Some(found) = state["computers"].as_array() {
        return choices(found, state["remote"] == true);
    }
    let settings = &state["settings"];
    let mut out = match (settings["enabled"].as_bool(), settings["paused"].as_bool()) {
        (Some(true), Some(true)) => "Jake is paused.\n",
        (Some(true), _) => "Jake is on.\n",
        _ => "Jake is off. Turn him on with noyce jake on.\n",
    }
    .to_owned();
    computers(&mut out, &state["machines"]);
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

fn choices(found: &[Value], remote: bool) -> String {
    if !remote {
        return "Turn on Remote on this computer first: that is how Jake's computers talk.\n"
            .into();
    }
    if found.is_empty() {
        return "No other computer is signed in to Noyce with your account.\n".into();
    }
    let one = |it: &Value| {
        let note = match (it["remote"] == true, it["online"] == true) {
            (false, _) => "turn on Remote there first",
            (true, true) => "online",
            (true, false) => "off right now",
        };
        format!("{} ({note})\n", it["name"].as_str().unwrap_or_default())
    };
    found.iter().map(one).collect()
}

/// Which computer he is on, and which wait for a yes.
fn computers(out: &mut String, all: &Value) {
    let name = |it: &Value| it["name"].as_str().unwrap_or_default().to_owned();
    if let Some(from) = all["asks"].as_object() {
        let word = |key: &str| from[key].as_str().unwrap_or_default();
        let (from, code) = (word("name"), word("code"));
        let _ = writeln!(
            out,
            "[WAIT] {from} wants to share its Jake with this computer: noyce jake computer allow {code} --yes, or refuse {code}."
        );
    }
    let list = |key: &str| all[key].as_array().cloned().unwrap_or_default();
    for it in list("list") {
        let note = match it["away"].as_str() {
            _ if it["id"] == all["on"] => "he is here now",
            Some(why) => &format!("not up to date: {why}"),
            None => "ready",
        };
        let _ = writeln!(out, "Computer {} ({note})", name(&it));
    }
    for it in list("waiting") {
        let _ = writeln!(out, "[WAIT] {} has to say yes first.", name(&it));
    }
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
    fn his_computers_are_named_with_what_they_need() {
        let state = json!({
            "settings": {"enabled": true},
            "machines": {
                "on": "a", "asks": null, "waiting": [{"id": "c", "name": "Server"}],
                "list": [
                    {"id": "a", "name": "Desk", "away": null},
                    {"id": "b", "name": "Laptop", "away": "Laptop does not answer."},
                ],
            },
        });
        assert_eq!(
            text(&state),
            "Jake is on.\n\
             Computer Desk (he is here now)\n\
             Computer Laptop (not up to date: Laptop does not answer.)\n\
             [WAIT] Server has to say yes first.\n"
        );
        let found = json!({"computers": [{"name": "Desk", "remote": true, "online": true}], "remote": true});
        assert_eq!(text(&found), "Desk (online)\n");
        assert!(text(&json!({"computers": [], "remote": false})).starts_with("Turn on Remote"));
        let asks =
            json!({"settings": {}, "machines": {"asks": {"name": "Desk", "code": "1a2b3c4d"}}});
        assert!(text(&asks).contains("computer allow 1a2b3c4d --yes"));
        let remove = ComputerAction::Remove {
            name: "Desk".into(),
        };
        assert!(request(&JakeAction::Computer { action: remove }).1);
        let allow = ComputerAction::Allow {
            code: "1a2b3c4d".into(),
        };
        assert!(request(&JakeAction::Computer { action: allow }).1);
    }

    #[test]
    fn what_others_see_or_what_is_lost_needs_a_yes() {
        let id = || "NOY-42".to_owned();
        assert!(request(&JakeAction::Approve { task: id() }).1);
        assert!(request(&JakeAction::Cancel { task: id() }).1);
        assert!(!request(&JakeAction::Start { task: id() }).1);
    }
}
