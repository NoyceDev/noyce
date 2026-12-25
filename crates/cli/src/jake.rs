//! `noyce jake`: Jake from the command line.

use crate::ctl::{CtlGlobalOpts, EXIT_CONFIRM_OR_INPUT, EXIT_OK};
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
    /// Which device a code belongs to. Asks for the code the new device shows. Changes nothing.
    Check,
    /// Let a new device read Jake. Asks for the code it shows, or reads it from standard input.
    Add,
    /// Stop a device from reading Jake. Shows which devices stay and asks whether all are yours.
    Remove {
        /// The start of its id, as `noyce jake device list` prints it.
        device: String,
    },
    /// After a lost device: the new key this computer did not take was made by you.
    Trust {
        /// The start of its id, as `noyce jake device list` prints it.
        device: String,
    },
    /// Get Jake back on this computer. Asks for your recovery code, or reads it from standard input.
    Recover,
    /// Make a new recovery code. The old one stops working.
    NewCode,
    /// The recovery code is written down: stop reminding.
    Saved,
    /// Delete what Jake left on this computer, after another device took it off. Your other devices keep him.
    Forget,
    /// Delete Jake from your account and begin again here. For when every device and the recovery code are gone.
    StartOver,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(crate) enum Which {
    /// The one of this computer.
    Here,
    /// The one in your account.
    Account,
}

#[derive(Debug, Subcommand)]
pub(crate) enum ComputerAction {
    /// The computers he can run on, and which one he is on. `noyce jake device` adds and removes them.
    List,
    /// Two of him met: keep the Jake of this computer, or the one in your account. A copy of the other stays in Noyce's folder.
    Keep {
        /// Which one.
        #[arg(value_enum)]
        which: Which,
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
            let first =
                |name: &str| json!({"type": "jake", "op": "first_computer", "computer": name});
            let keep = |this: bool| json!({"type": "jake", "op": "keep", "this": this});
            match action {
                ComputerAction::List => (json!({"type": "jake", "op": "state"}), false),
                ComputerAction::Keep { which } => (keep(*which == Which::Here), true),
                ComputerAction::First { name } => (first(name), false),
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
                // A code is never an argument: `by_hand` asks for it.
                DeviceAction::Check => (ask("find"), false),
                DeviceAction::Add => (ask("approve"), true),
                // Its yes is typed after the devices that stay are shown, not passed.
                DeviceAction::Remove { device } => (with("remove", "device", device), false),
                DeviceAction::Trust { device } => (with("trust", "device", device), true),
                DeviceAction::Recover => (ask("recover"), false),
                DeviceAction::NewCode => (ask("recovery_new"), true),
                DeviceAction::Saved => (ask("recovery_saved"), false),
                DeviceAction::Forget => (ask("forget"), true),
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
            "{picture}\n{code}\n\nType or scan this code within ten minutes on a device that has Jake\n(Settings, Jake, Computers and phones, Add a device), or there: noyce jake device add --yes, which asks for it.\nDo not send it to anybody. Whoever has it decides who reads Jake."
        );
        if let Some(wrong) = word("wrong") {
            let _ = writeln!(out, "{wrong}");
        }
        return out;
    }
    if let Some(name) = reply["device"]["name"].as_str() {
        let _ = writeln!(
            out,
            "This code belongs to {name}. Let it read Jake with: noyce jake device add --yes"
        );
        return out;
    }
    if let Some(name) = word("approved") {
        let _ = writeln!(out, "{name} can read Jake now.");
    }
    if reply["removed"].is_string() {
        out.push_str(REMOVED);
    }
    if let Some(code) = word("recovery_code") {
        let _ = writeln!(
            out,
            "Your recovery code:\n\n{code}\n\nWrite it down and keep it away from this computer. It is shown once, and an older one no longer works.\nWith it and your account, Jake comes back when every device is gone. When it is saved: noyce jake device saved"
        );
    }
    if reply["asks"].is_object() {
        out.push_str(&asked_about(&reply["asks"]));
        return out;
    }
    let _ = writeln!(
        out,
        "{}",
        match word("state").unwrap_or_default() {
            "ready" => "This computer reads Jake.",
            "joining" => "This computer waits for its code to be typed on a device that has Jake.",
            "arriving" => "This computer is getting Jake's key from the one that set it up.",
            "removed" =>
                "Another device took this computer off Jake. What he had here stays until you decide. Sign-ins and the passwords of mail and calendar were taken off.\nAsk again with: noyce jake device join. If you did not do this, go on from what is here with: noyce jake device start-over --yes. To delete what he left here: noyce jake device forget --yes.",
            "cannot" =>
                "This computer can no longer follow Jake: the next key did not reach it. It may have been removed, or Jake was started over. It keeps what it has until you decide.\nWays back: a code from a device that reads Jake (noyce jake device join), your recovery code (noyce jake device recover), or noyce jake device start-over --yes.",
            "signed_out" => "Sign in to your Noyce account on this computer first.",
            _ if reply["account_has_jake"] == true =>
                "This computer does not read Jake yet. Ask with: noyce jake device join, or use your recovery code: noyce jake device recover",
            _ => "Jake is not in your account yet. Start with: noyce jake device set-up",
        }
    );
    for it in reply["devices"].as_array().into_iter().flatten() {
        let _ = write!(out, "Device {}", named(it));
        if it["removing"] == true {
            out.push_str(", being removed");
        }
        let _ = writeln!(out, "{}", listed_as(it, "listed_as"));
    }
    if let Some(pending) = word("pending") {
        let _ = writeln!(out, "[WAIT] {pending}");
    }
    if let Some(since) = reply["alone_since"].as_i64() {
        let _ = writeln!(
            out,
            "This computer knows the other devices only since {}.",
            when(since)
        );
    }
    match word("recovery") {
        Some("unsaved") => out.push_str("[WAIT] Your recovery code is not marked as saved. When it is written down: noyce jake device saved. If you did not see it: noyce jake device new-code --yes\n"),
        Some("lost") => out.push_str("[WAIT] The recovery copy in your account is not the one your devices made. Make a new code: noyce jake device new-code --yes\n"),
        _ => {}
    }
    if let Some(note) = word("note") {
        let _ = writeln!(out, "{note}");
    }
    out
}

/// After a lost device: whose key this computer did not take, and the two answers.
fn asked_about(by: &Value) -> String {
    let id: String = by["id"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take(8)
        .collect();
    let why = if by["lost"] == true {
        "It was reported lost."
    } else {
        "A device was lost, and this computer does not know whether this one is yours."
    };
    format!(
        "[WAIT] {} made a new key for Jake. {why} This computer did not take the key. It keeps what it has until you answer.\nTake it off: noyce jake device remove {id}\nIf that was you, with that device in your hands: noyce jake device trust {id} --yes\n",
        named(by)
    )
}

/// What a removal does not do. The step for a lost device, which also signs it out and takes it
/// off Remote and connected services, will be named here.
const REMOVED: &str = "It was removed from Jake's devices. Each device that stays gets the new key when it next looks.\nThis removed it from Jake only: its sign-in to your Noyce account, Remote and connected services are separate.\n";

/// A time this computer keeps, in local time.
fn when(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0).map_or_else(String::new, |at| {
        at.with_timezone(&chrono::Local)
            .format("%Y-%m-%d %H:%M")
            .to_string()
    })
}

/// A device as this computer knows it: its name, its kind and the start of its id.
fn named(device: &Value) -> String {
    let word = |key: &str| device[key].as_str().unwrap_or_default();
    let here = if device["me"] == true {
        ", this computer"
    } else {
        ""
    };
    let id: String = word("id").chars().take(8).collect();
    format!("{} ({}{here}) {id}", word("name"), word("kind"))
        .trim_end()
        .to_owned()
}

/// What the list in the account calls a device, when that is not what this computer knows it as.
fn listed_as(device: &Value, key: &str) -> String {
    let other = &device[key];
    match (other["name"].as_str(), other["since"].as_i64()) {
        (Some(name), Some(since)) => format!(
            ". The list in your account calls it \"{name}\" since {}",
            when(since)
        ),
        _ => String::new(),
    }
}

/// What the person is asked before a device is removed: every device that stays, as this computer
/// first saw it, the ones the removed device could have added first.
fn who_stays(confirm: &Value) -> String {
    let gone = &confirm["device"];
    let name = gone["name"].as_str().unwrap_or_default();
    let staying = confirm["staying"].as_array().cloned().unwrap_or_default();
    let mut out = if gone["me"] == true {
        format!(
            "Remove this computer ({name}) from Jake's devices. It deletes Jake's keys here at once{}.\n",
            if staying.iter().any(|it| it["kind"] == "computer") {
                ", and all he has here: his conversation, memory, lists and files"
            } else {
                ""
            }
        )
    } else {
        format!("Remove {} from Jake's devices.\n", named(gone))
    };
    if staying.is_empty() {
        out.push_str(
            "No device stays. Jake stays sealed in your account, and your recovery code still opens him.\n\nType yes to remove it: ",
        );
        return out;
    }
    out.push_str("These devices stay and get his new key:\n\n");
    for (at, it) in staying.iter().enumerate() {
        let lost = reported(confirm, it);
        let mark = match (lost, it["since"] == true) {
            (true, _) => "[LOST] ",
            (_, true) => "[CHECK] ",
            _ => "",
        };
        let _ = write!(out, "{:>2}. {mark}{}", at + 1, named(it));
        match it["first_seen"].as_i64() {
            _ if it["id"] == confirm["me"] => out.push_str(", this computer"),
            Some(seen) => {
                let _ = write!(out, ", first seen here {}", when(seen));
            }
            None => {}
        }
        out.push_str(&listed_as(it, "renamed"));
        if it["since"] == true {
            let _ = write!(out, ". {name} could have added it");
        }
        if lost {
            out.push_str(
                ". It was reported lost, so it is removed too; if you have it back, add it again",
            );
        }
        out.push_str(".\n");
    }
    if let Some(since) = confirm["alone_since"].as_i64() {
        let _ = write!(
            out,
            "\nThis computer knows the others only since {}. If you can, remove from a device you have used longer.\n",
            when(since)
        );
    }
    out.push_str(
        "\nAre all of these yours? Type yes, or the numbers of those that are not: they are removed too.\nA device that was added after this list was made is removed as well; it can be added again.\n> ",
    );
    out
}

/// Whether a device that stays was reported lost, and nobody said here that it is back.
fn reported(confirm: &Value, it: &Value) -> bool {
    let lost = confirm["lost"].as_array();
    lost.is_some_and(|lost| lost.contains(&it["id"]))
}

/// The devices the person confirmed, each with the key it was shown with, and none that was
/// reported lost. `None` when the answer is no yes: then nothing is removed.
fn confirmed(confirm: &Value, typed: &str) -> Option<Value> {
    let staying = confirm["staying"].as_array()?;
    let typed = typed.trim().to_ascii_lowercase();
    let not_mine: Vec<usize> = if typed == "yes" || typed == "y" {
        Vec::new()
    } else {
        let numbers = typed.split([' ', ',']).filter(|it| !it.is_empty());
        let all: Option<Vec<usize>> = numbers.map(|it| it.parse().ok()).collect();
        all.filter(|all| !all.is_empty())?
    };
    // This computer is the one that seals the new key: it is not one of the others.
    let not_one =
        |at: &usize| !(1..=staying.len()).contains(at) || staying[at - 1]["id"] == confirm["me"];
    if not_mine.iter().any(not_one) {
        return None;
    }
    let keep = staying.iter().enumerate();
    let keep = keep.filter(|(at, it)| !not_mine.contains(&(at + 1)) && !reported(confirm, it));
    Some(
        keep.map(|(_, it)| json!({"id": it["id"], "key": it["key"]}))
            .collect(),
    )
}

/// One line the person types or pipes in. `None` at the end of input.
async fn line(prompt: &str, hidden: bool) -> Option<String> {
    use std::io::IsTerminal as _;
    let typed = if std::io::stdin().is_terminal() && hidden {
        // With echo off, and Ctrl+C turns it back on.
        crate::read_password(prompt).await.ok()?
    } else {
        if std::io::stdin().is_terminal() {
            eprint!("{prompt}");
        }
        let read = tokio::task::spawn_blocking(|| {
            let mut typed = String::new();
            let read = std::io::stdin().read_line(&mut typed).ok()?;
            (read > 0).then_some(typed)
        });
        read.await.ok()??
    };
    Some(typed.trim().to_owned())
}

fn refused(message: &str) -> Option<(i32, Value)> {
    let reply = json!({"ok": false, "command": "jake_devices", "error": message});
    Some((EXIT_CONFIRM_OR_INPUT, reply))
}

/// What a device command needs from the person and never takes as an argument. A code is typed or
/// piped in, so it is in no shell history and no list of running programs. A removal first shows
/// which devices stay and asks whether all of them are the person's; nothing passes that by.
/// Answers the last reply when it sent the request itself.
pub(crate) async fn by_hand(payload: &mut Value, opts: &CtlGlobalOpts) -> Option<(i32, Value)> {
    if payload["type"] != "jake_devices" {
        return None;
    }
    let op = payload["op"].as_str().unwrap_or_default().to_owned();
    match op.as_str() {
        "find" | "approve" => {
            let code = line("The code the new device shows: ", false).await;
            let Some(code) = code.filter(|it| !it.is_empty()) else {
                return refused("No code was typed.");
            };
            payload["code"] = json!(code);
            None
        }
        "recover" => {
            let code = line("Your recovery code: ", true).await;
            let Some(code) = code.filter(|it| !it.is_empty()) else {
                return refused("No recovery code was typed.");
            };
            payload["code"] = json!(code);
            None
        }
        "remove" => Some(remove(payload, opts).await),
        "trust" => match find(payload, opts).await {
            Ok(id) => {
                payload["device"] = json!(id);
                None
            }
            Err(said) => Some(said),
        },
        _ => None,
    }
}

/// The id of the device the person named by the start of it: one that reads Jake, or the one this
/// computer asks about.
async fn find(payload: &Value, opts: &CtlGlobalOpts) -> Result<String, (i32, Value)> {
    let look = json!({"type": "jake_devices", "op": "look"});
    let (code, listed) = crate::ctl::send(look, false, opts).await;
    if code != EXIT_OK {
        return Err((code, listed));
    }
    let start = payload["device"].as_str().unwrap_or_default();
    let devices = listed["data"]["devices"].as_array().cloned();
    let mut found: Vec<String> = devices
        .unwrap_or_default()
        .iter()
        .chain([&listed["data"]["asks"]])
        .filter_map(|it| it["id"].as_str())
        .filter(|id| start.len() >= 4 && id.starts_with(start))
        .map(str::to_owned)
        .collect();
    found.sort();
    found.dedup();
    if let [id] = found.as_slice() {
        return Ok(id.clone());
    }
    let message = "Name the device by the start of its id (four characters or more), as noyce jake device list prints it.";
    Err(refused(message).unwrap_or((code, listed)))
}

/// Removes a device: finds it by the start of its id, shows who stays, and sends the removal with
/// exactly the devices the person confirmed. Asked again when another device changed the list
/// meanwhile.
async fn remove(payload: &Value, opts: &CtlGlobalOpts) -> (i32, Value) {
    let ask = |more: Value| {
        let mut request = json!({"type": "jake_devices"});
        if let (Some(request), Some(more)) = (request.as_object_mut(), more.as_object()) {
            request.extend(more.clone());
        }
        crate::ctl::send(request, false, opts)
    };
    let id = match find(payload, opts).await {
        Ok(id) => id,
        Err(said) => return said,
    };
    let mut request = json!({"op": "remove", "device": id});
    // Asked again only when another device changed who reads Jake meanwhile.
    for _ in 0..4 {
        let (code, reply) = ask(request.clone()).await;
        let confirm = &reply["data"]["confirm"];
        if code != EXIT_OK || !confirm.is_object() {
            return (code, reply);
        }
        if let Some(again) = reply["data"]["again"].as_str() {
            eprintln!("{again}");
        }
        // Shown also when the answer is piped in: what was confirmed is on the screen or in the log.
        eprint!("{}", who_stays(confirm));
        let typed = line("", false).await;
        let Some(keep) = typed.and_then(|typed| confirmed(confirm, &typed)) else {
            return refused("Nothing was removed.").unwrap_or((code, reply));
        };
        request = json!({"op": "remove", "device": id, "keep": keep});
    }
    refused("Jake's devices kept changing. Nothing was removed. Try again.")
        .unwrap_or((EXIT_CONFIRM_OR_INPUT, Value::Null))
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

/// Which computer he is on, and what the person has to decide.
fn computers(out: &mut String, all: &Value) {
    match all["choose"].as_str() {
        Some("which") => out.push_str(
            "[WAIT] There is a Jake on this computer and another one in your account. Keep one:\n       noyce jake computer keep here --yes, or keep account --yes. A copy of the other stays in Noyce's folder.\n",
        ),
        Some(_) => out.push_str(
            "[WAIT] The Jake here is an older copy. Add this computer with noyce jake device join,\n       or go on with the copy: noyce jake computer keep here --yes.\n",
        ),
        None => {}
    }
    for it in all["list"].as_array().into_iter().flatten() {
        let note = match it["away"].as_str() {
            _ if it["id"] == all["on"] && all["arriving"] == true => "he is on his way here",
            _ if it["id"] == all["on"] => "he is here now",
            Some(why) => &format!("files wait: {why}"),
            None => "ready",
        };
        let name = it["name"].as_str().unwrap_or_default();
        let _ = writeln!(out, "Computer {name} ({note})");
    }
    if let (Some(done), Some(of)) = (
        all["progress"]["done"].as_u64(),
        all["progress"]["of"].as_u64(),
    ) {
        let _ = writeln!(out, "[RUN] Moving into your account: {done} of {of}.");
    }
    if let Some(trouble) = all["trouble"].as_str() {
        let _ = writeln!(out, "{trouble}");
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
        // Looking up a code changes nothing. Letting its device in does. Neither request holds
        // a code: it is asked for, never passed.
        assert_eq!(
            ask(DeviceAction::Check),
            (json!({"type": "jake_devices", "op": "find"}), false)
        );
        assert_eq!(
            ask(DeviceAction::Add),
            (json!({"type": "jake_devices", "op": "approve"}), true)
        );
        assert_eq!(
            ask(DeviceAction::Recover),
            (json!({"type": "jake_devices", "op": "recover"}), false)
        );
        for action in [
            DeviceAction::NewCode,
            DeviceAction::StartOver,
            DeviceAction::Forget,
        ] {
            assert!(ask(action).1);
        }
        // A removal asks its own question, which `--yes` does not answer.
        let device = "3f9a2c1e".to_owned();
        assert_eq!(
            ask(DeviceAction::Remove { device }),
            (
                json!({"type": "jake_devices", "op": "remove", "device": "3f9a2c1e"}),
                false
            )
        );
        let device = "3f9a2c1e".to_owned();
        assert_eq!(
            ask(DeviceAction::Trust { device }),
            (
                json!({"type": "jake_devices", "op": "trust", "device": "3f9a2c1e"}),
                true
            )
        );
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
        // The code is shown once, and in no command to copy.
        assert_eq!(joining.matches("BGNTZ-49EKR-X27CH-P9XA1").count(), 1);
        assert!(joining.contains("noyce jake device add --yes, which asks for it."));
        let list = devices_text(&json!({
            "on": true, "state": "ready", "recovery": "lost", "note": null,
            "pending": "Not finished yet. Noyce tries again when it is online.",
            "devices": [
                {"id": "3f9a2c1e77aa", "name": "desk", "kind": "computer", "me": true},
                {"id": "0b1c2d3e44ff", "name": "phone", "kind": "phone", "me": false, "removing": true},
                {"id": "aa11bb22cc33", "name": "laptop", "kind": "computer",
                 "listed_as": {"name": "lost phone", "kind": "phone", "since": 1_800_000_000}},
            ],
        }));
        assert_eq!(
            list,
            format!(
                "This computer reads Jake.\n\
                 Device desk (computer, this computer) 3f9a2c1e\n\
                 Device phone (phone) 0b1c2d3e, being removed\n\
                 Device laptop (computer) aa11bb22. The list in your account calls it \"lost phone\" since {}\n\
                 [WAIT] Not finished yet. Noyce tries again when it is online.\n\
                 [WAIT] The recovery copy in your account is not the one your devices made. Make a new code: noyce jake device new-code --yes\n",
                when(1_800_000_000)
            )
        );
        // After a lost device: both answers, and no way back that would pass the question by.
        let asks = |lost: bool| {
            let by =
                json!({"id": "0b1c2d3e44ff", "name": "laptop", "kind": "computer", "lost": lost});
            devices_text(&json!({"on": true, "state": "cannot", "asks": by}))
        };
        for part in [
            "[WAIT] laptop (computer) 0b1c2d3e made a new key for Jake. It was reported lost.",
            "noyce jake device remove 0b1c2d3e\n",
            "noyce jake device trust 0b1c2d3e --yes\n",
        ] {
            assert!(asks(true).contains(part), "{part}");
        }
        assert!(asks(false).contains("does not know whether this one is yours"));
        assert!(!asks(true).contains("recover"));
        let gone = devices_text(&json!({"on": true, "state": "ready", "removed": "0b1c2d3e44ff"}));
        assert!(gone.starts_with("It was removed from Jake's devices."));
        assert!(gone.contains(
            "its sign-in to your Noyce account, Remote and connected services are separate"
        ));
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
    fn a_code_is_never_an_argument() {
        use clap::Parser as _;
        #[derive(Debug, clap::Parser)]
        struct Line {
            #[command(subcommand)]
            action: DeviceAction,
        }
        let code = "BGNTZ-49EKR-X27CH-P9XA1";
        let parse = |line: &[&str]| Line::try_parse_from(line.iter().copied()).map(|it| it.action);
        for command in ["add", "check", "recover"] {
            assert!(parse(&["device", command]).is_ok());
            assert!(parse(&["device", command, code]).is_err());
        }
    }

    #[test]
    fn a_removal_shows_who_stays_and_takes_only_what_was_confirmed() {
        let confirm = json!({
            "device": {"id": "0b1c2d3e44ff", "name": "lost phone", "kind": "phone", "me": false},
            "me": "3f9a2c1e77aa",
            "alone_since": null,
            "staying": [
                {"id": "ee55ff660011", "key": "k3", "name": "tablet", "kind": "phone",
                 "first_seen": 1_800_000_400, "since": true, "renamed": null},
                {"id": "aa11bb22cc33", "key": "k2", "name": "laptop", "kind": "computer",
                 "first_seen": 1_800_000_101, "since": false,
                 "renamed": {"name": "lost phone", "kind": "phone", "since": 1_800_000_500}},
                {"id": "3f9a2c1e77aa", "key": "k1", "name": "desk", "kind": "computer",
                 "first_seen": 1_800_000_000, "since": false, "renamed": null},
            ],
        });
        assert_eq!(
            who_stays(&confirm),
            format!(
                "Remove lost phone (phone) 0b1c2d3e from Jake's devices.\n\
                 These devices stay and get his new key:\n\n \
                 1. [CHECK] tablet (phone) ee55ff66, first seen here {}. lost phone could have added it.\n \
                 2. laptop (computer) aa11bb22, first seen here {}. The list in your account calls it \"lost phone\" since {}.\n \
                 3. desk (computer) 3f9a2c1e, this computer.\n\n\
                 Are all of these yours? Type yes, or the numbers of those that are not: they are removed too.\n\
                 A device that was added after this list was made is removed as well; it can be added again.\n> ",
                when(1_800_000_400),
                when(1_800_000_101),
                when(1_800_000_500)
            )
        );
        let key = |keep: &Value| -> Vec<String> {
            let all = keep.as_array().cloned().unwrap_or_default();
            all.iter().map(|it| it["key"].to_string()).collect()
        };
        assert_eq!(
            key(&confirmed(&confirm, " Yes\n").unwrap()),
            ["\"k3\"", "\"k2\"", "\"k1\""]
        );
        // The ones that are not the person's are left out, and so removed with it.
        assert_eq!(
            key(&confirmed(&confirm, "1").unwrap()),
            ["\"k2\"", "\"k1\""]
        );
        assert_eq!(key(&confirmed(&confirm, "1, 2").unwrap()), ["\"k1\""]);
        // Anything else is no yes, and `--yes` is not asked: nothing is removed.
        for typed in ["", "no", "n", "4", "0", "3", "yes please", "1 x"] {
            assert_eq!(confirmed(&confirm, typed), None, "{typed}");
        }
        // One that was reported lost does not stay by a yes to all of them.
        let mut lost = confirm.clone();
        lost["lost"] = json!(["aa11bb22cc33"]);
        assert!(who_stays(&lost).contains("2. [LOST] laptop (computer) aa11bb22, first seen here"));
        assert!(who_stays(&lost).contains("It was reported lost, so it is removed too"));
        assert_eq!(key(&confirmed(&lost, "yes").unwrap()), ["\"k3\"", "\"k1\""]);
        // A computer that came back with the recovery code says since when it knows the others,
        // and the last device is told what stays.
        let mut alone = confirm.clone();
        alone["alone_since"] = json!(1_800_000_000);
        assert!(who_stays(&alone).contains("knows the others only since"));
        let last = json!({"device": {"id": "3f9a2c1e77aa", "name": "desk", "kind": "computer", "me": true}, "me": "3f9a2c1e77aa", "staying": []});
        assert!(who_stays(&last).contains("your recovery code still opens him"));
        assert_eq!(confirmed(&last, "yes"), Some(json!([])));
    }

    #[test]
    fn his_computers_are_named_with_what_they_need() {
        let state = json!({
            "settings": {"enabled": true},
            "machines": {
                "on": "a", "arriving": false, "choose": null, "progress": {"done": 100, "of": 250},
                "trouble": "Check the connection.",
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
             Computer Laptop (files wait: Laptop does not answer.)\n\
             [RUN] Moving into your account: 100 of 250.\n\
             Check the connection.\n"
        );
        let two = json!({"settings": {}, "machines": {"choose": "which"}});
        assert!(text(&two).contains("keep here --yes, or keep account --yes"));
        // The other one goes, so it needs a yes.
        for (which, this) in [(Which::Here, true), (Which::Account, false)] {
            let keep = ComputerAction::Keep { which };
            let (request, yes) = request(&JakeAction::Computer { action: keep });
            assert!(yes && request["this"] == this);
        }
    }

    #[test]
    fn what_others_see_or_what_is_lost_needs_a_yes() {
        let id = || "NOY-42".to_owned();
        assert!(request(&JakeAction::Approve { task: id() }).1);
        assert!(request(&JakeAction::Cancel { task: id() }).1);
        assert!(!request(&JakeAction::Start { task: id() }).1);
    }
}
