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
    /// The devices that have Jake's key and can read him.
    Device {
        #[command(subcommand)]
        action: DeviceAction,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum DeviceAction {
    /// Which devices read Jake, and whether this computer does.
    List,
    /// Keep Jake in your account, with this computer as the first that reads him. Prints the recovery code.
    SetUp,
    /// Ask to read Jake on this computer: prints a code to type on a device that has him.
    Join,
    /// Which device a code belongs to. Changes nothing.
    Check {
        /// The code the new device shows.
        code: String,
    },
    /// Let the device that shows this code read Jake.
    Add {
        /// The code the new device shows.
        code: String,
    },
    /// Stop a device from reading Jake. The others get a new key and you a new recovery code.
    Remove {
        /// Its name, as `noyce jake device list` prints it.
        device: String,
    },
    /// Get Jake back on this computer with your recovery code.
    Recover {
        /// The recovery code you saved.
        code: String,
    },
    /// Make a new recovery code. The old one stops working.
    NewCode,
    /// The recovery code is written down: stop reminding.
    Saved,
    /// Delete Jake from your account and begin again here. For when every device and the recovery code are gone.
    StartOver,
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
        JakeAction::Device { action } => {
            let ask = |op: &str| json!({"type": "jake_devices", "op": op});
            let with = |op: &str, key: &str, value: &str| json!({"type": "jake_devices", "op": op, key: value});
            match action {
                DeviceAction::List => (ask("look"), false),
                DeviceAction::SetUp => (ask("set_up"), false),
                DeviceAction::Join => (ask("join"), false),
                DeviceAction::Check { code } => (with("find", "code", code), false),
                DeviceAction::Add { code } => (with("approve", "code", code), true),
                DeviceAction::Remove { device } => (with("remove", "device", device), true),
                DeviceAction::Recover { code } => (with("recover", "code", code), false),
                DeviceAction::NewCode => (ask("recovery_new"), true),
                DeviceAction::Saved => (ask("recovery_saved"), false),
                // `--yes` is the typed confirmation here.
                DeviceAction::StartOver => (with("start_over", "confirm", "start over"), true),
            }
        }
    }
}

/// What Jake's devices answered, in words. A code is printed once, here.
pub(crate) fn devices_text(reply: &Value) -> String {
    let word = |key: &str| reply[key].as_str().filter(|it| !it.is_empty());
    let mut out = String::new();
    if reply["on"] == false {
        return "This Noyce does not keep Jake in your account yet.\n".into();
    }
    if let Some(code) = word("code") {
        let picture = noyce_core::byovm::render_qr_terminal(code, false).unwrap_or_default();
        let _ = writeln!(
            out,
            "{picture}\n{code}\n\nType or scan this code within ten minutes on a device that has Jake\n(Settings, Jake, Devices, Add a device), or there: noyce jake device add {code} --yes\nDo not send it to anybody. Whoever has it decides who reads Jake."
        );
        if let Some(wrong) = word("wrong") {
            let _ = writeln!(out, "{wrong}");
        }
        return out;
    }
    if let Some(name) = reply["device"]["name"].as_str() {
        let _ = writeln!(
            out,
            "This code belongs to {name}. Let it read Jake with: noyce jake device add <code> --yes"
        );
        return out;
    }
    if let Some(name) = word("approved") {
        let _ = writeln!(out, "{name} can read Jake now.");
    }
    if let Some(code) = word("recovery_code") {
        let _ = writeln!(
            out,
            "Your recovery code:\n\n{code}\n\nWrite it down and keep it away from this computer. It is shown once, and an older one no longer works.\nWith it and your account, Jake comes back when every device is gone. When it is saved: noyce jake device saved"
        );
    }
    let _ = writeln!(
        out,
        "{}",
        match word("state").unwrap_or_default() {
            "ready" => "This computer reads Jake.",
            "joining" => "This computer waits for its code to be typed on a device that has Jake.",
            "arriving" => "This computer is getting Jake's key from the one that set it up.",
            "removed" =>
                "This computer was removed from Jake's devices. Ask again with: noyce jake device join",
            "cannot" =>
                "This computer can no longer follow Jake: it may have been removed, or Jake was started over. Ask again with: noyce jake device join",
            "signed_out" => "Sign in to your Noyce account on this computer first.",
            _ if reply["account_has_jake"] == true =>
                "This computer does not read Jake yet. Ask with: noyce jake device join, or use your recovery code: noyce jake device recover <code>",
            _ => "Jake is not in your account yet. Start with: noyce jake device set-up",
        }
    );
    for it in reply["devices"].as_array().into_iter().flatten() {
        let name = it["name"].as_str().unwrap_or_default();
        let here = if it["me"] == true {
            " (this computer)"
        } else {
            ""
        };
        let _ = writeln!(out, "Device {name}{here}");
    }
    match word("recovery") {
        Some("unsaved") => out.push_str("[WAIT] Your recovery code changed. When the new one is written down: noyce jake device saved. If you did not see it: noyce jake device new-code --yes\n"),
        Some("lost") => out.push_str("[WAIT] The recovery copy in your account is not the one your devices made. Make a new code: noyce jake device new-code --yes\n"),
        _ => {}
    }
    if let Some(note) = word("note") {
        let _ = writeln!(out, "{note}");
    }
    out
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
    fn device_commands_ask_for_a_yes_where_they_change_who_reads_him() {
        let ask = |action| request(&JakeAction::Device { action });
        assert_eq!(
            ask(DeviceAction::Join),
            (json!({"type": "jake_devices", "op": "join"}), false)
        );
        // Looking up a code changes nothing. Letting its device in does.
        let code = || "BGNTZ-49EKR-X27CH-P9XA1".to_owned();
        assert_eq!(
            ask(DeviceAction::Check { code: code() }),
            (
                json!({"type": "jake_devices", "op": "find", "code": code()}),
                false
            )
        );
        assert_eq!(
            ask(DeviceAction::Add { code: code() }),
            (
                json!({"type": "jake_devices", "op": "approve", "code": code()}),
                true
            )
        );
        let device = "laptop".to_owned();
        for action in [
            DeviceAction::Remove { device },
            DeviceAction::NewCode,
            DeviceAction::StartOver,
        ] {
            assert!(ask(action).1);
        }
        assert_eq!(ask(DeviceAction::StartOver).0["confirm"], "start over");
        for action in [DeviceAction::List, DeviceAction::SetUp, DeviceAction::Saved] {
            assert!(!ask(action).1);
        }
    }

    #[test]
    fn what_jakes_devices_answer_is_said_in_words() {
        let joining = devices_text(&json!({
            "type": "jake_devices", "on": true, "state": "joining",
            "code": "BGNTZ-49EKR-X27CH-P9XA1",
        }));
        assert!(joining.contains("\nBGNTZ-49EKR-X27CH-P9XA1\n") && joining.contains("ten minutes"));
        assert!(joining.contains("noyce jake device add BGNTZ-49EKR-X27CH-P9XA1 --yes"));
        let list = devices_text(&json!({
            "on": true, "state": "ready", "recovery": "lost", "note": null,
            "devices": [{"name": "desk", "me": true}, {"name": "phone", "me": false}],
        }));
        assert_eq!(
            list,
            "This computer reads Jake.\n\
             Device desk (this computer)\n\
             Device phone\n\
             [WAIT] The recovery copy in your account is not the one your devices made. Make a new code: noyce jake device new-code --yes\n"
        );
        let removed = devices_text(&json!({
            "on": true, "state": "ready", "recovery": "unsaved", "devices": [],
            "recovery_code": "AAAAA-BBBBB", "note": "Something to know.",
        }));
        assert!(removed.starts_with("Your recovery code:\n\nAAAAA-BBBBB\n"));
        assert!(removed.ends_with("Something to know.\n"));
        assert_eq!(
            devices_text(&json!({"on": true, "state": "none", "account_has_jake": false})),
            "Jake is not in your account yet. Start with: noyce jake device set-up\n"
        );
        assert_eq!(
            devices_text(&json!({"on": false})),
            "This Noyce does not keep Jake in your account yet.\n"
        );
        let found = devices_text(&json!({"on": true, "device": {"name": "flex-pilot-vcn"}}));
        assert!(found.starts_with("This code belongs to flex-pilot-vcn."));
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
