//! Desktop Remote visibility toggle and per-chat Remote exposure scope (`PR 4A`).

use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};

const PREF_KEY: &str = "desktop_remote_settings_v1";

static SCREEN_LOCKED: AtomicBool = AtomicBool::new(false);

/// Terminals that are not chats, by id: a chat's workspace shell maps to that chat, and a
/// machine's shell (Settings > Machines) to `None`. Filled when a command that passed the
/// Remote check opens one, so a phone may then read and type in that terminal.
static TERMINAL_OWNERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Option<String>>>,
> = std::sync::LazyLock::new(Default::default);

/// Notes who owns the terminal a `workspace_terminal` or `ssh_machine_terminal` reply opened.
pub(crate) fn remember_terminal(request: &Value, reply: &Value) {
    let Some(terminal) = reply.get("terminal_id").and_then(Value::as_str) else {
        return;
    };
    let owner = match reply.get("type").and_then(Value::as_str) {
        Some("workspace_terminal") => match request.get("session_id").and_then(Value::as_str) {
            Some(chat) if !chat.trim().is_empty() => Some(chat.trim().to_owned()),
            _ => return,
        },
        Some("ssh_machine_terminal" | "agent_terminal") => None,
        _ => return,
    };
    if let Ok(mut owners) = TERMINAL_OWNERS.lock() {
        owners.insert(terminal.to_owned(), owner);
    }
}

/// The owner of a terminal that is not a chat: `Some(None)` for a machine's shell.
fn terminal_owner(id: &str) -> Option<Option<String>> {
    TERMINAL_OWNERS.lock().ok()?.get(id).cloned()
}

/// Persisted Desktop Remote access toggles: the one Remote switch (Settings > Devices and phone,
/// mirrored by the title-bar cloud and the tray) and its lock-screen option.
///
/// Both count only once the computer has phone access through the account, which turning either
/// on grants (see [`with_account_access`]). Interactive desktops default to `enabled: false`,
/// whereas headless BYOVM daemons default to `enabled: true` and get access from `noyce host enroll`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DesktopRemoteSettings {
    pub enabled: bool,
    #[serde(default = "default_auto_on_lock")]
    pub auto_on_lock: bool,
}

const fn default_auto_on_lock() -> bool {
    true
}

impl Default for DesktopRemoteSettings {
    fn default() -> Self {
        Self {
            enabled: crate::byovm::is_headless_mode(),
            auto_on_lock: true,
        }
    }
}

/// Loads Desktop Remote toggle settings, falling back cleanly when unset or malformed.
#[must_use]
pub(crate) fn load_settings(db: &Database) -> DesktopRemoteSettings {
    let Ok(Some(raw)) = db.conn_query_pref(PREF_KEY) else {
        return DesktopRemoteSettings::default();
    };
    serde_json::from_str::<DesktopRemoteSettings>(&raw).unwrap_or_default()
}

/// Persists Desktop Remote toggle settings.
pub(crate) fn save_settings(
    db: &Database,
    settings: &DesktopRemoteSettings,
) -> Result<(), noyce_store::Error> {
    let encoded = serde_json::to_string(settings).unwrap_or_else(|_| "{}".to_owned());
    db.conn_execute_pref(PREF_KEY, &encoded)
}

/// Records OS lock-screen state observed by the Electron main process.
pub(crate) fn set_screen_locked(locked: bool) -> bool {
    SCREEN_LOCKED.swap(locked, Ordering::SeqCst)
}

/// Returns whether the host OS screen is currently reported locked.
#[must_use]
pub(crate) fn is_screen_locked() -> bool {
    SCREEN_LOCKED.load(Ordering::Acquire)
}

/// Pure helper computing effective Remote state from persisted settings and lock state.
#[must_use]
pub(crate) const fn effective_enabled_for(settings: &DesktopRemoteSettings, locked: bool) -> bool {
    settings.enabled || (settings.auto_on_lock && locked)
}

/// Effective Remote availability: explicit user toggle, or automatic lock-screen activation.
#[must_use]
pub(crate) fn effective_enabled(db: &Database) -> bool {
    effective_enabled_for(&load_settings(db), is_screen_locked())
}

/// Whether `conversation_or_session_id` should be exposed to paired Remote/mobile clients.
///
/// Headless hosts expose all chats; interactive desktops only the marked ones, or all when the
/// person chose that.
#[must_use]
pub(crate) fn chat_visible_to_remote(db: &Database, conversation_or_session_id: &str) -> bool {
    if crate::byovm::is_headless_mode() {
        return true;
    }
    db.is_conversation_remote_exposed(conversation_or_session_id)
        .unwrap_or(false)
}

/// Said to a phone that names a chat the computer has not shared.
pub(crate) const NOT_SHARED: &str = "This chat is not shown on your phone. In Noyce on your computer, open the chat and turn on Show on phone in its Overview, or show all your chats in Settings > Devices and phone.";
/// Said to a phone that tries to turn Remote access on or off.
pub(crate) const TOGGLE_FROM_REMOTE: &str = "Remote access can only be turned on or off on the computer. In Noyce there, use Settings > Devices and phone > Use this desktop from your phone.";
/// Said to a phone that asks for a turn in this computer's queue of heavy commands.
const TURN_FROM_REMOTE: &str = "Only commands on the computer take turns there.";
/// Said to a phone that tries to share a chat.
pub(crate) const SHARE_FROM_REMOTE: &str = "Chats can only be shared from Noyce on the computer. Open the chat there and turn on Show on phone in its Overview.";

/// Said to a phone that tries to change sign-in sync on a computer someone sits at.
pub(crate) const SIGN_IN_SYNC_FROM_REMOTE: &str = "Sign-in sync on a computer is changed in Noyce on that computer. From a phone you can change it only on a VM or server that runs Noyce without a screen.";

/// Request fields that name a chat in Remote commands (`lead_id`: the chat that leads workers).
pub(crate) const CHAT_FIELDS: [&str; 5] = [
    "session_id",
    "with_session_id",
    "main_id",
    "conversation_id",
    "lead_id",
];

fn refusal(kind: &str, message: &str) -> Value {
    let code = (message == NOT_SHARED)
        .then_some("not_shared")
        .or_else(|| crate::jake::sealed::code_of(message));
    json!({"type": "error", "request_type": kind, "message": message, "code": code})
}

/// Why a request from a paired phone or browser must not run, or `None` when it may.
///
/// Remote clients may change neither the computer's Remote switch nor which chats are shared, and
/// every command that names a chat (directly, or through a queued message, approval, image or
/// scheduled message that belongs to one) runs only for chats shared with Remote.
#[cfg(test)]
#[must_use]
pub(crate) fn remote_refusal(db: &Database, request: &Value) -> Option<Value> {
    remote_refusal_for(db, request, false)
}

/// [`remote_refusal`] for a request that came sealed with Jake's newest key (`his`) or not: once
/// he is in the account, what is his needs that (`crate::jake::sealed`).
#[must_use]
pub(crate) fn remote_refusal_for(db: &Database, request: &Value, his: bool) -> Option<Value> {
    refusal_on(db, request, his, crate::byovm::is_headless_mode())
}

/// [`remote_refusal_for`] on a VM that shows every chat (`headless`), or on a computer.
fn refusal_on(db: &Database, request: &Value, his: bool, headless: bool) -> Option<Value> {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // Before anything else, and on a VM too: a request to Jake, or one that names his
    // conversation, is answered only while what is his may go to whoever asks.
    let names_him = CHAT_FIELDS
        .iter()
        .any(|field| request[*field].as_str().map(str::trim) == Some(crate::jake::HERE));
    if (kind == "jake" || names_him)
        && let Some(why) = crate::jake::sealed::closed_for(db, his)
    {
        return Some(refusal(kind, why));
    }
    if kind == "remote_toggle_set" {
        return Some(refusal(kind, TOGGLE_FROM_REMOTE));
    }
    if kind == "set_chat_remote"
        && request
            .get("remote_exposed")
            .or_else(|| request.get("exposed"))
            .and_then(Value::as_bool)
            != Some(false)
    {
        return Some(refusal(kind, SHARE_FROM_REMOTE));
    }
    if matches!(kind, "turn_take" | "turn_free") {
        return Some(refusal(kind, TURN_FROM_REMOTE));
    }
    if headless {
        // A VM shows every chat. A card of Jake's still needs his key.
        let his_card = |id: &str| {
            let pending = crate::approvals::global().pending();
            let mut all = pending.iter();
            all.any(|it| it.id == id && it.tool == crate::jake::CARD)
        };
        let of_jake = kind == "approval" && request["id"].as_str().is_some_and(his_card);
        return of_jake
            .then(|| crate::jake::sealed::closed_for(db, his))
            .flatten()
            .map(|why| refusal(kind, why));
    }
    // Without a chat it would name the commands of every chat.
    if kind == "turns_list" && request["lead_id"].as_str().is_none_or(str::is_empty) {
        return Some(refusal(kind, NOT_SHARED));
    }
    // Writing agent sign-ins is a request the person makes at the computer; a VM has no screen.
    if kind == "credential_sync" && request.get("action").is_some() {
        return Some(refusal(kind, SIGN_IN_SYNC_FROM_REMOTE));
    }
    let mut named: Vec<String> = CHAT_FIELDS
        .iter()
        .filter_map(|field| request.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    let item = request
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty());
    // A terminal that is not a chat answers to its owner: a workspace shell to its chat, a
    // machine's shell to nobody (a paired client may manage machines anyway).
    if matches!(
        kind,
        "terminal_screen" | "terminal_input" | "terminal_subscribe" | "terminal_unsubscribe"
    ) && let Some(id) = request.get("session_id").and_then(Value::as_str)
        && let Some(owner) = terminal_owner(id.trim())
    {
        return owner
            .filter(|chat| !chat_visible_to_remote(db, chat))
            .map(|_| refusal(kind, NOT_SHARED));
    }
    match kind {
        "chat_image" => {
            if let Some(event) = request.get("event_id").and_then(Value::as_str)
                && let Ok(Some((session, _))) = db.chat_event_location(event)
            {
                named.push(session);
            }
        }
        "chat_queue_add" | "chat_queue_update" | "chat_queue_delete" => {
            if let Some(id) = item
                && let Ok(Some(session)) = db.queued_message_session(id)
            {
                named.push(session);
            }
        }
        "approval" => {
            if let Some(id) = item
                && let Some(pending) = crate::approvals::global()
                    .pending()
                    .into_iter()
                    .find(|approval| approval.id == id)
            {
                if pending.tool != crate::jake::CARD {
                    named.push(pending.session_id);
                } else if let Some(why) = crate::jake::sealed::closed_for(db, his) {
                    return Some(refusal(kind, why));
                }
            }
        }
        "chat_copies" => named.extend(
            (request["session_ids"].as_array().into_iter().flatten())
                .filter_map(Value::as_str)
                .map(str::to_owned),
        ),
        // Without a list it means every chat, also those this phone does not know about.
        "reopen_chats" | "reopen_dismiss" => match request["sessions"].as_array() {
            Some(ids) => named.extend(ids.iter().filter_map(Value::as_str).map(str::to_owned)),
            None => return Some(refusal(kind, NOT_SHARED)),
        },
        // A worker answers to the chat that started it.
        "workers_step" | "workers_retry" | "workers_stop" | "workers_discard" => {
            let plan = request.get("plan_id").and_then(Value::as_str);
            if let Some(id) = item.or(request.get("worker_id").and_then(Value::as_str)) {
                named.extend(crate::workers::lead_of_worker(db, plan, id));
            }
        }
        "orchestration_budget" => {
            if let Some(plan) = request.get("plan_id").and_then(Value::as_str) {
                named.extend(crate::orchestration::lead_of_plan(db, plan));
            }
        }
        "cancel_schedule" if named.is_empty() => {
            if let Some(id) = item
                && let Ok(Some(conversation)) = db.scheduled_message_conversation(id)
            {
                named.push(conversation);
            }
        }
        _ => {}
    }
    // The conversation with Jake is open to the person's phone; its files are too, nothing else.
    // Whether it is open at all was asked at the top.
    if matches!(
        kind,
        "upload_attachment" | "repo_file" | "read_document" | "read_media"
    ) {
        named.retain(|id| id != crate::jake::HERE);
    }
    if named.iter().any(|id| !chat_visible_to_remote(db, id)) {
        return Some(refusal(kind, NOT_SHARED));
    }
    folder_refusal(db, kind, request).or_else(|| config_folder_refusal(db, kind, request))
}

/// Said to a phone that points an agent at a config folder no profile uses yet.
pub(crate) const NEW_CONFIG_FOLDER: &str = "A custom config folder for an agent can only be chosen in Noyce on your computer. Keep the folder this profile already uses, or change it there.";

/// Refuses a Remote profile save that points an agent at a config folder (where it reads its
/// settings and keeps its sign-in) that no saved profile uses. Saving a profile with the folders
/// it already has is fine.
fn config_folder_refusal(db: &Database, kind: &str, request: &Value) -> Option<Value> {
    let asked: Vec<&str> = match kind {
        "save_profile" => request
            .get("config_root")
            .and_then(Value::as_str)
            .into_iter()
            .collect(),
        "unified_profile_save" => request
            .get("agents")
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|agents| agents.values())
            .filter(|agent| agent.pointer("/account_mode/mode") == Some(&json!("custom_path")))
            .filter_map(|agent| agent.pointer("/account_mode/path").and_then(Value::as_str))
            .collect(),
        _ => return None,
    };
    if asked.is_empty() {
        return None;
    }
    let mut saved: Vec<String> = db
        .list_provider_profiles()
        .unwrap_or_default()
        .into_iter()
        .map(|profile| profile.config_root)
        .collect();
    for profile in db.list_profiles().unwrap_or_default() {
        for agent in profile.agents.into_values() {
            if let noyce_core::profiles::AccountMode::CustomPath { path } = agent.account_mode {
                saved.push(path);
            }
        }
    }
    let saved: Vec<String> = saved
        .iter()
        .map(|path| crate::project_trust::normalize(path))
        .collect();
    asked
        .iter()
        .any(|path| !saved.contains(&crate::project_trust::normalize(path)))
        .then(|| refusal(kind, NEW_CONFIG_FOLDER))
}

/// Said when a phone names a folder on an SSH machine that starts with neither `/` nor `~`.
pub(crate) const RELATIVE_FOLDER: &str = "From a phone, name a folder on an SSH machine from its root or home folder, starting with / or ~ (for example ~/app). Noyce cannot tell a folder like app from /app there, so it did not use it.";

/// Said to a phone that names a folder Noyce does not know as a project.
pub(crate) const UNKNOWN_FOLDER: &str = "That folder is not one of your projects. From a phone, Noyce works only in project folders it already knows. Start a chat in that folder from Noyce on your computer first, then try again here.";

/// Request fields that name a folder on this computer (or a project on an SSH machine), by
/// command. Every other path a Remote command takes is relative to its chat's folder and
/// checked there, or is chosen by Noyce itself.
fn folder_fields(kind: &str) -> &'static [&'static str] {
    match kind {
        "workspaces" | "folder_create" => &["path"],
        "launch"
        | "tasks"
        | "task_start_worktree"
        | "orchestration_create"
        | "unified_profile_resolve" => &["repo_path"],
        "pr_loop_status" | "pr_loop_check_log" | "pr_loop_draft" | "pr_loop_create_stacked" => {
            &["workspace"]
        }
        "project_trust" | "project_trust_get" | "set_project_trust" => &["folder", "repo"],
        "agent_commands" => &["folder"],
        "host_repo_map_set" => &["local_path"],
        "resolve_or_clone_repo" => &["workspace_root"],
        "bot_connector_save" | "automation_job_create" | "automation_job_update" => &["repo"],
        "ssh_launch" => &["folder"],
        _ => &[],
    }
}

/// The SSH machine whose folders a command names: a scheduled task's `machine_id`, a chat's
/// `target_id`. `None` for a command about this computer.
fn machine_field(kind: &str) -> Option<&'static str> {
    match kind {
        "automation_job_create" | "automation_job_update" => Some("machine_id"),
        "ssh_launch" => Some("target_id"),
        _ => None,
    }
}

/// A folder a Remote command names: as a project is spelled (an `ssh://` label for a folder on
/// an SSH machine), and as given (relative to the home folder there unless it starts with `/`).
type Named = (String, String);

/// The folders a Remote command names, the SSH machine they are on (`None`: this computer), and
/// the known folders they must be in. `None` when it names none, or names an SSH machine that is
/// not saved (refused when the task is saved or the chat starts).
fn named_folders(
    db: &Database,
    kind: &str,
    request: &Value,
) -> Option<(Vec<Named>, Option<crate::ssh::SshTarget>, Vec<String>)> {
    if kind == "ssh_target_save" {
        // Saving a machine from a phone may not make a new folder known: a new machine, or
        // another folder, address, user or port for a saved one, must name a known folder.
        // Saving a machine as it is (a new name) is fine.
        let asked = crate::ssh::requested_target(request)?;
        let label = crate::ssh_remote::workspace_label(&asked, &asked.cwd);
        let saved = crate::ssh::load_targets(db)
            .into_iter()
            .find(|t| t.id == asked.id)
            .map(|t| (crate::ssh_remote::workspace_label(&t, &t.cwd), t.cwd));
        // The folder as given too: `srv/app` and `/srv/app` share a label.
        return (saved != Some((label.clone(), asked.cwd.clone()))).then(|| {
            (
                vec![(label, asked.cwd.clone())],
                Some(asked),
                known_folders(db),
            )
        });
    }
    // A scheduled task or a chat on an SSH machine names a folder there: it is checked as that
    // machine's folder, never as one on this computer.
    let machine = machine_field(kind)
        .and_then(|field| request.get(field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|id| !id.is_empty());
    let target = match machine {
        Some(id) => Some(
            crate::ssh::load_targets(db)
                .into_iter()
                .find(|t| t.id == id)?,
        ),
        None => None,
    };
    let named: Vec<Named> = folder_fields(kind)
        .iter()
        .filter_map(|field| request.get(*field).and_then(Value::as_str))
        .map(str::trim)
        .filter(|path| !path.is_empty())
        .map(|path| match &target {
            Some(target) => (
                crate::ssh_remote::workspace_label(target, path),
                path.to_owned(),
            ),
            None => (path.to_owned(), path.to_owned()),
        })
        .collect();
    if named.is_empty() {
        return None;
    }
    let mut known = known_folders(db);
    // A chat's own folder, so a command about the chat may name it (the chat is shared: checked above).
    if let Some(chat) = request.get("session_id").and_then(Value::as_str)
        && let Ok(folder) = crate::workspace_files::resolve_session_workspace(db, chat.trim())
    {
        add_known(&mut known, &folder.to_string_lossy());
    }
    Some((named, target, known))
}

/// Refuses a Remote command that names a folder outside every known project (see [`folder_known`]).
fn folder_refusal(db: &Database, kind: &str, request: &Value) -> Option<Value> {
    let (named, target, known) = named_folders(db, kind, request)?;
    // A relative SSH folder is labelled as one at the root: only the machine's own, as saved.
    if let Some(target) = target {
        let saved = crate::ssh::load_targets(db)
            .into_iter()
            .find(|t| t.id == target.id)
            .map(|t| t.cwd);
        if named.iter().any(|(_, given)| {
            !given.starts_with(['/', '~']) && saved.as_deref() != Some(given.as_str())
        }) {
            return Some(refusal(kind, RELATIVE_FOLDER));
        }
    }
    named
        .iter()
        .any(|(path, _)| !folder_known(&known, path))
        .then(|| refusal(kind, UNKNOWN_FOLDER))
}

/// An SSH machine or a WSL distribution whose folders a phone names.
#[derive(Debug, Clone)]
pub(crate) enum Machine {
    Ssh(crate::ssh::SshTarget),
    Wsl(String),
}

/// A folder a phone names on an SSH machine or in WSL that is inside known projects there by its
/// spelling, with those projects, all as paths on that machine (`~` or `/~` for its home, a
/// relative folder inside it). A link inside
/// a project can lead anywhere there, so it must also be inside one of them by its real path,
/// read on that machine ([`machine_link_refusal`]). `machine` is `None` for an `ssh://` folder
/// of no saved machine: it cannot be read, so it is refused.
#[derive(Debug, Clone)]
pub(crate) struct MachineFolder {
    machine: Option<Machine>,
    path: String,
    roots: Vec<String>,
}

/// The folders a Remote command names on SSH machines or in WSL that [`folder_known`] accepts by
/// their spelling inside a known project there (not at one: a known folder itself is fine).
/// Folders on this computer are already compared by their real path. Blocking.
pub(crate) fn machine_folders(db: &Database, request: &Value) -> Vec<MachineFolder> {
    if crate::byovm::is_headless_mode() {
        return Vec::new();
    }
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some((named, target, known)) = named_folders(db, kind, request) else {
        return Vec::new();
    };
    let given_on = target.is_some();
    let targets: Vec<_> = target
        .into_iter()
        .chain(crate::ssh::load_targets(db))
        .collect();
    let label = |t: &crate::ssh::SshTarget, folder: &str| {
        crate::project_trust::normalize(&crate::ssh_remote::workspace_label(t, folder))
    };
    let home = home_spellings();
    named
        .into_iter()
        .map(|(folder, given)| (crate::project_trust::normalize(&folder), given))
        .filter(|(folder, _)| !known.contains(folder))
        .filter_map(|(folder, given)| {
            let (machine, prefix) = if let Some(rest) = folder.strip_prefix("wsl://") {
                let distro = rest.split('/').next().unwrap_or_default();
                (Machine::Wsl(distro.to_owned()), format!("wsl://{distro}"))
            } else if folder.starts_with("ssh://") {
                let Some(t) = targets
                    .iter()
                    .find(|t| folder.starts_with(&format!("{}/", label(t, "/"))))
                else {
                    return Some(MachineFolder {
                        machine: None,
                        path: folder,
                        roots: Vec::new(),
                    });
                };
                (Machine::Ssh(t.clone()), label(t, "/"))
            } else {
                return None;
            };
            let roots: Vec<String> = known
                .iter()
                .filter(|root| {
                    !holds_everything(root, &home) && crate::project_trust::within(&folder, root)
                })
                .filter_map(|root| {
                    // A machine's own folder is read as it was saved (it may be relative).
                    let saved = match &machine {
                        Machine::Ssh(t) => targets
                            .iter()
                            .find(|saved| saved.id == t.id && label(saved, &saved.cwd) == *root)
                            .map(|saved| saved.cwd.clone()),
                        Machine::Wsl(_) => None,
                    };
                    saved.or_else(|| root.strip_prefix(&prefix).map(str::to_owned))
                })
                .collect();
            if roots.is_empty() {
                // Not inside a known project even by its spelling: refused already.
                return None;
            }
            // A folder given for a chosen SSH machine is read as given there: its label spells a
            // relative folder (inside the home folder) as one at the root.
            let path = if given_on {
                given
            } else {
                folder.get(prefix.len()..).unwrap_or_default().to_owned()
            };
            Some(MachineFolder {
                machine: Some(machine),
                path,
                roots,
            })
        })
        .collect()
}

/// Prints the real path of each argument on that machine, one per line after a marker: links
/// resolved through the nearest folder that exists (`cd -P`), `~` or `/~` for the home folder and
/// a relative folder inside it, an empty line when a link there cannot be followed. POSIX `sh`,
/// so it runs on any SSH machine and in WSL.
const REAL_PATHS: &str = r#"printf '\036NOYCE-REAL\036\n'
for a in "$@"; do
  case $a in "~"|"/~") a=$HOME;; "~/"*) a=$HOME/${a#"~/"};; "/~/"*) a=$HOME/${a#"/~/"};; /*) ;; *) a=$HOME/$a;; esac
  rest=
  while :; do
    if r=$(cd -P -- "$a" 2>/dev/null && pwd -P); then o=${r%/}$rest; printf '%s\n' "${o:-/}"; break; fi
    if [ -L "$a" ]; then printf '\n'; break; fi
    case $a in /*/*) ;; /?*) ;; *) printf '\n'; break;; esac
    rest=/${a##*/}$rest
    a=${a%/*}
    [ -n "$a" ] || a=/
  done
done
"#;

/// The real paths [`REAL_PATHS`] printed for `count` folders, or `None` when its answer is not
/// one absolute path per folder.
fn real_paths(stdout: &[u8], count: usize) -> Option<Vec<String>> {
    let text = std::str::from_utf8(stdout).ok()?;
    let (_, answer) = text.split_once("\u{1e}NOYCE-REAL\u{1e}\n")?;
    let lines: Vec<String> = answer
        .lines()
        .map(|line| crate::project_trust::normalize(line.trim_end_matches('\r')))
        .collect();
    (lines.len() == count && lines.iter().all(|line| line.starts_with('/'))).then_some(lines)
}

/// Whether the first of `real` (the folder) is inside one of the rest (its projects).
fn inside_by_real_path(real: &[String]) -> bool {
    real.split_first().is_some_and(|(folder, roots)| {
        roots
            .iter()
            .any(|root| crate::project_trust::within(folder, root))
    })
}

/// Said when Noyce could not read where a folder on an SSH machine or in WSL really is.
pub(crate) const UNCHECKED_FOLDER: &str = "Noyce could not check where that folder really is on that machine, so it did not use it from your phone. Check that the machine is on and reachable, then try again, or start the chat from Noyce on your computer.";

/// How long reading real paths on an SSH machine or in WSL may take.
const REAL_PATH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Reads the real paths of `paths` on `machine`.
async fn read_real_paths(machine: &Machine, paths: &[&str]) -> Option<Vec<String>> {
    let stdout = match machine {
        Machine::Ssh(target) => {
            crate::ssh_remote::run_raw(target, REAL_PATHS, paths, None, REAL_PATH_TIMEOUT)
                .await
                .ok()
                .filter(|ran| ran.code == 0)?
                .stdout
        }
        Machine::Wsl(distro) => {
            let args = crate::credential_sync::wsl_args(distro, REAL_PATHS, paths)?;
            let command = tokio::process::Command::from(crate::credential_sync::wsl_exe(&args));
            let work = crate::ssh_remote::run_piped(command, None, 64 * 1024, 64 * 1024);
            let output = tokio::time::timeout(REAL_PATH_TIMEOUT, work)
                .await
                .ok()?
                .ok()?;
            output.status.success().then_some(output.stdout)?
        }
    };
    real_paths(&stdout, paths.len())
}

/// Refuses a Remote command whose folder on an SSH machine or in WSL is inside a known project
/// only by its spelling: a link there leads out of it. Fails closed: a machine that does not
/// answer, or an answer Noyce cannot read, refuses the command.
pub(crate) async fn machine_link_refusal(kind: &str, folders: Vec<MachineFolder>) -> Option<Value> {
    for folder in folders {
        let Some(machine) = &folder.machine else {
            return Some(refusal(kind, UNCHECKED_FOLDER));
        };
        let paths: Vec<&str> = std::iter::once(folder.path.as_str())
            .chain(folder.roots.iter().map(String::as_str))
            .collect();
        match read_real_paths(machine, &paths).await {
            None => return Some(refusal(kind, UNCHECKED_FOLDER)),
            Some(real) if !inside_by_real_path(&real) => {
                return Some(refusal(kind, UNKNOWN_FOLDER));
            }
            Some(_) => {}
        }
    }
    None
}

/// The real spelling of a folder on this computer: links, `/private/var` and Windows short
/// (8.3) names resolved, in [`crate::project_trust::normalize`] spelling. A folder that does
/// not exist yet is resolved through its nearest existing parent. `None` for a WSL or network
/// share or an SSH label, which are matched by their spelling: resolving them could wake a
/// stopped distribution, wait on the network, or read this computer for another machine's path.
/// Blocking: call it off the async workers.
pub(crate) fn real_spelling(folder: &str) -> Option<String> {
    let spelled = crate::project_trust::normalize(folder);
    if spelled.starts_with("//") || spelled.contains("://") {
        return None;
    }
    let path = std::path::Path::new(folder.trim());
    if !path.is_absolute() {
        return None;
    }
    let mut rest = Vec::new();
    for parent in path.ancestors() {
        if let Ok(real) = parent.canonicalize() {
            let real = rest.iter().rev().fold(real, |real, part| real.join(part));
            return Some(crate::project_trust::normalize(&real.to_string_lossy()));
        }
        rest.push(parent.file_name()?);
    }
    None
}

fn add_known(known: &mut Vec<String>, folder: &str) {
    if folder.trim().is_empty() {
        return;
    }
    let spelled = crate::project_trust::normalize(folder);
    // A home folder or one above it is known by itself only (see [`folder_known`]), so its real
    // path (`/System/Volumes/Data/home/bob` for `/home/bob` on macOS, or where a linked home
    // leads) is not added: that spelling is no home folder and would open every folder below.
    let real = real_spelling(folder)
        .filter(|real| *real == spelled || !holds_everything(&spelled, &home_spellings()));
    known.push(spelled);
    known.extend(real);
}

/// Every folder Noyce knows as a project, in [`crate::project_trust::normalize`] spelling (WSL
/// folders in either share name, `/mnt/c` as `c:/`), with its real path when it is a link: project
/// roots, folders chats ran or were started in, the folders bots and scheduled tasks work in (set
/// on the computer, or checked here when a phone set them), and SSH machines' folders and chat
/// folders as `ssh://` labels.
pub(crate) fn known_folders(db: &Database) -> Vec<String> {
    let mut known = Vec::new();
    for folder in db.known_workspace_folders().unwrap_or_default() {
        add_known(&mut known, &folder);
    }
    for profile in crate::bots::all_profile_ids(db) {
        let bots: Vec<Value> =
            crate::bots::load_json_for_profile(db, &profile, crate::bots::CONNECTORS_KEY)
                .unwrap_or_default();
        for bot in bots {
            add_known(&mut known, bot["repo"].as_str().unwrap_or(""));
        }
    }
    let targets = crate::ssh::load_targets(db);
    for job in crate::repo_triggers::load_jobs(db).unwrap_or_default() {
        // A scheduled task on an SSH machine knows that machine's folder, not this computer's.
        match &job.machine_id {
            None => add_known(&mut known, &job.repo),
            Some(id) => {
                if let Some(target) = targets.iter().find(|t| &t.id == id) {
                    known.push(crate::project_trust::normalize(
                        &crate::ssh_remote::workspace_label(target, &job.repo),
                    ));
                }
            }
        }
    }
    for target in &targets {
        known.push(crate::project_trust::normalize(
            &crate::ssh_remote::workspace_label(target, &target.cwd),
        ));
    }
    for folder in crate::ssh_remote::clone_folders(db) {
        known.push(crate::project_trust::normalize(&folder));
    }
    for session in crate::ssh_remote::load_sessions(db) {
        if let Some(target) = targets.iter().find(|t| t.id == session.target_id) {
            // A worktree chat's repository too: it is the project the chat is listed under and
            // the folder whose trust covers it.
            let repo = session.worktree.as_ref().map(|tree| tree.repo.as_str());
            for folder in std::iter::once(session.folder.as_str()).chain(repo) {
                known.push(crate::project_trust::normalize(
                    &crate::ssh_remote::workspace_label(target, folder),
                ));
            }
        }
    }
    known
}

/// A folder that holds everything: a drive or filesystem root, a home folder or any folder above
/// one (`/home`, `/Users`, `C:/Users`, and this computer's home and its parents), on this
/// computer, in WSL or on an SSH machine. Naming it is fine when it is known, but it does not
/// make every folder under it a project.
/// `home` holds this computer's home folder spellings ([`home_spellings`]).
fn holds_everything(folder: &str, home: &[String]) -> bool {
    if let Some(rest) = folder
        .strip_prefix("wsl://")
        .or_else(|| folder.strip_prefix("ssh://"))
    {
        return remote_home(rest);
    }
    let path = match folder.as_bytes() {
        [drive, b':', ..] if drive.is_ascii_alphabetic() => &folder[2..],
        _ => folder,
    };
    home_or_above(path)
        || home
            .iter()
            .any(|home| crate::project_trust::within(home, folder))
}

/// This computer's home folder as written and by its real path.
fn home_spellings() -> Vec<String> {
    let home = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    let mut spellings = vec![crate::project_trust::normalize(&home)];
    spellings.extend(real_spelling(&home));
    spellings
}

/// Whether the part of a `wsl://` or `ssh://` label after the distro or machine is the root or
/// a home folder there (see [`home_or_above`]).
fn remote_home(label: &str) -> bool {
    label
        .split_once('/')
        .is_none_or(|(_, path)| home_or_above(path))
}

/// Whether a path (without a drive) is the root, a home folder (`~`, `/root`,
/// `/home/<user>`, `/Users/<user>`) or the folder holding them.
fn home_or_above(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let homes =
        |part: &str| part.eq_ignore_ascii_case("home") || part.eq_ignore_ascii_case("users");
    match parts.as_slice() {
        [] | ["~"] | ["root"] => true,
        [first] | [first, _] => homes(first),
        _ => false,
    }
}

/// Whether `path` is a known folder (normalized, see [`known_folders`]) or inside one. A `..`
/// step is refused outright. A folder on this computer is compared by its real path (see
/// [`real_spelling`]), as the known folders also are: a project reached through a link, a short
/// Windows name or `/var` for `/private/var` matches, and a link inside a project cannot lead
/// out of it. WSL, network share and SSH folders are compared by their spelling (a WSL or SSH
/// folder inside a project is then also read on its machine, see [`machine_folders`]). Blocking.
pub(crate) fn folder_known(known: &[String], path: &str) -> bool {
    if path.split(['/', '\\']).any(|step| step == "..") {
        return false;
    }
    let spelled = crate::project_trust::normalize(path);
    let folder = real_spelling(path).unwrap_or_else(|| spelled.clone());
    let home = home_spellings();
    known.iter().any(|root| {
        if holds_everything(root, &home) {
            // Known by itself only, as written or by its real path.
            folder == *root || spelled == *root
        } else {
            folder == *root || crate::project_trust::within(&folder, root)
        }
    })
}

/// Drops entries about unshared chats from a list reply sent to a Remote client.
#[cfg(test)]
pub(crate) fn filter_remote_reply(db: &Database, reply: &mut Value) {
    filter_remote_reply_for(db, reply, false);
}

/// [`filter_remote_reply`] for a request that came sealed with Jake's newest key (`his`) or not.
/// A VM shows every chat, and still keeps what is Jake's for a device that has his key.
pub(crate) fn filter_remote_reply_for(db: &Database, reply: &mut Value, his: bool) {
    filter_on(db, reply, his, crate::byovm::is_headless_mode());
}

fn filter_on(db: &Database, reply: &mut Value, his: bool, headless: bool) {
    let (list, field) = match reply.get("type").and_then(Value::as_str) {
        Some("approvals" | "activity_feed") => ("items", "session_id"),
        Some("running" | "reopen_list") => ("chats", "session_id"),
        Some("notices") => ("notices", "conversation_id"),
        // The pull request belongs to a project the phone lists; only its chat may be kept off.
        Some("pull_requests") => {
            if !headless {
                crate::pull_requests::hide_chats(reply, |chat| chat_visible_to_remote(db, chat));
            }
            return;
        }
        _ => return,
    };
    let jake = crate::jake::sealed::closed_for(db, his).is_none();
    if let Some(items) = reply.get_mut(list).and_then(Value::as_array_mut) {
        items.retain(|item| {
            if from_jake(item) {
                jake
            } else if headless {
                true
            } else {
                match item.get(field).and_then(Value::as_str) {
                    Some(id) if !id.is_empty() => chat_visible_to_remote(db, id),
                    // A notice about no chat in particular (a provider limit) says nothing about one.
                    _ => field == "conversation_id",
                }
            }
        });
    }
}

/// A card or a notice of Jake's. Those follow his own switch, whichever chat did the work.
fn from_jake(item: &Value) -> bool {
    let word = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default();
    word("tool") == crate::jake::CARD || word("conversation_id") == noyce_store::JAKE
}

/// Whether a reply of this kind may list several chats and goes through [`filter_remote_reply`].
#[must_use]
pub(crate) fn needs_remote_filter(kind: &str) -> bool {
    matches!(
        kind,
        "approvals" | "activity_feed" | "running" | "notices" | "reopen_list" | "pull_requests"
    )
}

/// Serializes the full Remote toggle status payload shared across HTTP, WS, and Electron tray.
#[must_use]
pub(crate) fn status_json(db: &Database) -> Value {
    let settings = load_settings(db);
    let locked = is_screen_locked();
    let effective = settings.enabled || (settings.auto_on_lock && locked);
    json!({
        "type": "remote_toggle",
        "enabled": settings.enabled,
        "auto_on_lock": settings.auto_on_lock,
        // None until the person has chosen.
        "share_all": db.remote_shares_all().unwrap_or(None),
        "screen_locked": locked,
        "effective_enabled": effective,
        "headless": crate::byovm::is_headless_mode(),
        "host_name": noyce_platform::hostname(),
    })
}

/// The Remote status as this computer's own screens show it. Phones reach the computer only
/// through the account, so without account access the switch and its lock option read off,
/// whatever an older version saved: there is one switch, never a second one hidden behind it.
#[must_use]
pub(crate) fn with_account_access(mut status: Value, account_access: bool) -> Value {
    if !account_access {
        for field in ["enabled", "auto_on_lock", "effective_enabled"] {
            status[field] = json!(false);
        }
    }
    status["account_access"] = json!(account_access);
    status
}

/// Applies optional `enabled`, `auto_on_lock`, `share_all` and `screen_locked` fields and returns updated JSON.
pub(crate) fn apply_update(db: &Database, payload: &Value) -> Result<Value, String> {
    let mut settings = load_settings(db);
    let mut dirty = false;
    if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
        settings.enabled = enabled;
        dirty = true;
    }
    if let Some(auto_on_lock) = payload.get("auto_on_lock").and_then(Value::as_bool) {
        settings.auto_on_lock = auto_on_lock;
        dirty = true;
    }
    if let Some(all) = payload.get("share_all").and_then(Value::as_bool) {
        db.set_remote_shares_all(all)
            .map_err(|e| format!("Could not save which chats your phone shows: {e}"))?;
        crate::changes::notify(crate::changes::CHATS, Vec::new());
    }
    if let Some(screen_locked) = payload.get("screen_locked").and_then(Value::as_bool) {
        set_screen_locked(screen_locked);
    }
    if dirty {
        save_settings(db, &settings).map_err(|e| format!("Could not save Remote setting: {e}"))?;
    }
    Ok(status_json(db))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_phone_may_use_the_terminals_it_opened_through_a_checked_command() {
        let db = Database::open_in_memory().expect("db");
        let input = |id: &str| json!({"type": "terminal_input", "session_id": id, "text": "ls\r"});
        // Unknown terminals are treated as chats: not shared, so refused.
        assert!(remote_refusal(&db, &input("machine-terminal-unit-1")).is_some());
        remember_terminal(
            &json!({"type": "ssh_machine_terminal", "target_id": "t1"}),
            &json!({"type": "ssh_machine_terminal", "terminal_id": "machine-terminal-unit-1"}),
        );
        assert!(remote_refusal(&db, &input("machine-terminal-unit-1")).is_none());
        // A workspace shell follows its chat, which is not shared here.
        remember_terminal(
            &json!({"type": "workspace_terminal", "session_id": "chat-unit-1"}),
            &json!({"type": "workspace_terminal", "terminal_id": "workspace-terminal-unit-1"}),
        );
        assert!(remote_refusal(&db, &input("workspace-terminal-unit-1")).is_some());
        // An error reply records nothing.
        remember_terminal(
            &json!({"type": "workspace_terminal", "session_id": "chat-unit-2"}),
            &json!({"type": "error", "terminal_id": "workspace-terminal-unit-2"}),
        );
        assert!(terminal_owner("workspace-terminal-unit-2").is_none());
    }

    #[test]
    fn a_phone_sees_what_was_sent_to_jake_only_while_he_is_on_it() {
        let db = Database::open_in_memory().expect("db");
        let file = json!({"type": "repo_file", "session_id": "jake", "path": "note.txt"});
        let refused = remote_refusal(&db, &file).expect("refused");
        assert!(
            refused.to_string().contains("on your phone yet"),
            "{refused}"
        );
        let mut settings = db.jake_settings().expect("settings");
        settings.on_phone = true;
        db.jake_set_settings(&settings).expect("save");
        assert!(remote_refusal(&db, &file).is_none());
    }

    /// Every word in the source of the Remote dispatch that could be the name of a request: more
    /// than there are, and none left out, so a request that is added later is asked too.
    fn every_request_name() -> std::collections::BTreeSet<&'static str> {
        let name = |it: &&str| {
            let mut all = it.bytes();
            (2..=40).contains(&it.len())
                && it.as_bytes()[0].is_ascii_lowercase()
                && all.all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        let source = include_str!("remote.rs");
        source.split('"').filter(name).collect()
    }

    fn jake_on_the_phone() -> Database {
        let db = Database::open_in_memory().expect("db");
        let mut settings = db.jake_settings().expect("settings");
        settings.on_phone = true;
        db.jake_set_settings(&settings).expect("save");
        db
    }

    /// Being let in by Remote says that a device is signed in. Once Jake is in the account that
    /// is not enough for anything of his: whatever a request is called and in whichever field it
    /// names his conversation, it is refused without his key, on a computer and on a VM.
    #[test]
    fn once_jake_is_in_the_account_no_request_that_names_him_is_answered_without_his_key() {
        use crate::jake::sealed::{HELD, NEEDS_KEY, NOT_HERE, held_as, test_keys};
        let db = jake_on_the_phone();
        let names = every_request_name();
        let known = [
            "jake",
            "repo_file",
            "read_media",
            "approvals",
            "chat",
            "prompt",
        ];
        assert!(names.len() > 200 && known.iter().all(|it| names.contains(it)));
        let asks = |kind: &str, field: &str| {
            let mut request = json!({"type": kind, "path": "note.txt", "id": "1"});
            request[field] = json!("jake");
            request
        };
        let files = [
            "upload_attachment",
            "repo_file",
            "read_document",
            "read_media",
        ];
        // He is not in the account: with the switch on his files are open to the phone, as before.
        for kind in files {
            assert!(remote_refusal(&db, &asks(kind, "session_id")).is_none());
        }
        let (owner, ring) = test_keys(1);
        HELD.sync_scope(held_as(&owner, Some(&ring)), || {
            for headless in [false, true] {
                for kind in names
                    .iter()
                    .copied()
                    .chain(["plugin_new", "", "not_made_yet"])
                {
                    for field in CHAT_FIELDS {
                        let request = asks(kind, field);
                        let refused = refusal_on(&db, &request, false, headless);
                        let refused = refused.unwrap_or_default();
                        assert_eq!(refused["message"], NEEDS_KEY, "{request}");
                        assert_eq!(refused["code"], "jake_key_needed", "{request}");
                    }
                }
                // A request to him names no chat at all.
                for op in ["state", "thread", "say", "memory", "not_made_yet"] {
                    let request = json!({"type": "jake", "op": op});
                    let refused = refusal_on(&db, &request, false, headless);
                    assert_eq!(refused.expect("refused")["message"], NEEDS_KEY, "{op}");
                    // Sealed with his newest key it goes on to him.
                    assert!(refusal_on(&db, &request, true, headless).is_none(), "{op}");
                }
                for kind in files {
                    let request = asks(kind, "session_id");
                    assert!(
                        refusal_on(&db, &request, true, headless).is_none(),
                        "{kind}"
                    );
                }
            }
            // What is no file of his stays what it was for a device with his key: no chat of that
            // name is shared.
            let other = refusal_on(&db, &asks("chat", "session_id"), true, false);
            assert_eq!(other.expect("refused")["message"], NOT_SHARED);
        });
        // A computer that was removed from Jake answers nobody, with or without a key.
        HELD.sync_scope(held_as(&owner, None), || {
            for (his, headless) in [(false, false), (true, false), (false, true), (true, true)] {
                let request = asks("read_media", "session_id");
                let refused = refusal_on(&db, &request, his, headless).expect("refused");
                assert_eq!(refused["message"], NOT_HERE);
            }
        });
        // The switch stays on top: off, it is all that is said, to a device with his key too.
        let off = Database::open_in_memory().expect("db");
        HELD.sync_scope(held_as(&owner, Some(&ring)), || {
            let request = json!({"type": "jake", "op": "thread"});
            for his in [false, true] {
                let refused = refusal_on(&off, &request, his, false).expect("refused");
                assert_eq!(refused["message"], crate::jake::NOT_ON_PHONE);
            }
        });
    }

    /// His cards and notices are in lists with those of every chat. They stay out of a list for a
    /// device without his key, and his card is not answered by one, on a computer and on a VM.
    #[test]
    fn once_jake_is_in_the_account_his_cards_and_notices_need_his_key() {
        use crate::jake::sealed::{HELD, NEEDS_KEY, held_as, test_keys};
        let db = jake_on_the_phone();
        let list = |kind: &str| {
            let (name, his) = match kind {
                "notices" => (
                    "notices",
                    json!({"conversation_id": "jake", "message": "his"}),
                ),
                _ => (
                    "items",
                    json!({"tool": crate::jake::CARD, "session_id": "s"}),
                ),
            };
            let mut reply = json!({"type": kind});
            reply[name] = json!([his]);
            (name, reply)
        };
        let left = |kind: &str, his: bool, headless: bool| {
            let (name, mut reply) = list(kind);
            filter_on(&db, &mut reply, his, headless);
            reply[name].as_array().map_or(0, Vec::len)
        };
        let card = crate::approvals::global()
            .create("jake", "jake-card-of-a-test", crate::jake::CARD, "his", 60)
            .expect("card");
        let answer = json!({"type": "approval", "id": card.id, "decision": "approve"});
        let kinds = ["approvals", "activity_feed", "notices"];
        // He is not in the account: with the switch on they are the phone's, as before.
        for kind in kinds {
            assert!(needs_remote_filter(kind));
            assert_eq!(left(kind, false, false), 1, "{kind}");
        }
        assert!(remote_refusal(&db, &answer).is_none());
        let (owner, ring) = test_keys(1);
        HELD.sync_scope(held_as(&owner, Some(&ring)), || {
            for headless in [false, true] {
                for kind in kinds {
                    assert_eq!(left(kind, false, headless), 0, "{kind} {headless}");
                    assert_eq!(left(kind, true, headless), 1, "{kind} {headless}");
                }
                let refused = refusal_on(&db, &answer, false, headless).expect("refused");
                assert_eq!(refused["message"], NEEDS_KEY, "{headless}");
                assert!(refusal_on(&db, &answer, true, headless).is_none());
            }
        });
        crate::approvals::global().cancel(&card.id);
    }

    #[test]
    fn a_phone_keeps_but_never_chooses_an_agent_config_folder() {
        let db = Database::open_in_memory().expect("db");
        let custom = |path: &str| {
            json!({"type": "unified_profile_save", "name": "Work", "agents": {
                "claude-code": {"account_mode": {"mode": "custom_path", "path": path}},
                "codex": {"account_mode": {"mode": "isolated"}},
            }})
        };
        let refused = |request: &Value| {
            remote_refusal(&db, request).is_some_and(|reply| reply["message"] == NEW_CONFIG_FOLDER)
        };
        assert!(refused(&custom("/tmp/elsewhere")));
        assert!(refused(
            &json!({"type": "save_profile", "label": "Work", "agent": "codex", "config_root": "/tmp/elsewhere"})
        ));
        assert!(!refused(
            &json!({"type": "unified_profile_save", "name": "Work", "agents": {"codex": {"account_mode": {"mode": "shared"}}}})
        ));
        db.save_provider_profile(noyce_core::ProviderProfile {
            id: "work".into(),
            label: "Work".into(),
            agent: "claude-code".into(),
            config_root: "/home/ada/.claude-work".into(),
        })
        .expect("saved on the computer");
        assert!(!refused(&custom("/home/ada/.claude-work")));
        assert!(!refused(
            &json!({"type": "save_profile", "label": "Work", "agent": "claude-code", "config_root": "/home/ada/.claude-work"})
        ));
        assert!(refused(&custom("/home/ada/.claude-other")));
    }

    #[test]
    fn workers_answer_to_their_lead_chat_sharing() {
        let db = Database::open_in_memory().expect("db");
        for kind in [
            "workers_list",
            "workers_start",
            "workers_auto_merge",
            "workers_message",
            "workers_read",
            "workers_pause",
            "workers_resume",
            "workers_stop",
            "orchestration_add",
            "turns_list",
        ] {
            let reply = remote_refusal(&db, &json!({"type": kind, "lead_id": "private-lead"}));
            assert_eq!(reply.expect("refused")["message"], NOT_SHARED, "{kind}");
        }
        for kind in ["turns_list", "turn_take", "turn_free"] {
            assert!(
                remote_refusal(&db, &json!({"type": kind})).is_some(),
                "{kind}"
            );
        }
        db.set_conversation_remote_exposed("shared-lead", true)
            .expect("share");
        assert!(
            remote_refusal(
                &db,
                &json!({"type": "workers_list", "lead_id": "shared-lead"})
            )
            .is_none()
        );
    }

    #[tokio::test]
    async fn a_worker_named_by_its_id_answers_to_its_lead_chat_too() {
        let db = crate::lead::tests::memory();
        crate::lead::tests::know(&*db.lock().await, "private-lead");
        let (plan, _) = crate::lead::tests::plan_worker(&db, "private-lead", "codex").await;
        let guard = db.lock().await;
        for request in [
            json!({"type": "workers_step", "id": format!("{plan}:w1"), "step": "merge"}),
            json!({"type": "workers_step", "plan_id": plan, "worker_id": "w1", "step": "merge"}),
        ] {
            let reply = remote_refusal(&guard, &request).expect("refused");
            assert_eq!(reply["message"], NOT_SHARED);
        }
        guard
            .set_conversation_remote_exposed("private-lead", true)
            .expect("share");
        let request = json!({"type": "workers_step", "id": format!("{plan}:w1"), "step": "merge"});
        assert!(remote_refusal(&guard, &request).is_none());
    }

    #[test]
    fn without_account_access_the_switch_reads_off_whatever_was_saved() {
        let db = Database::open_in_memory().expect("db");
        apply_update(&db, &json!({ "enabled": true, "auto_on_lock": true })).expect("save");
        let off = with_account_access(status_json(&db), false);
        assert_eq!(off["enabled"], false);
        assert_eq!(off["auto_on_lock"], false);
        assert_eq!(off["effective_enabled"], false);
        assert_eq!(off["account_access"], false);
        let on = with_account_access(status_json(&db), true);
        assert_eq!(on["enabled"], true);
        assert_eq!(on["auto_on_lock"], true);
        assert_eq!(on["effective_enabled"], true);
        assert_eq!(on["account_access"], true);
    }

    #[test]
    fn settings_persist_and_lock_screen_temporarily_enables_remote() {
        let db = Database::open_in_memory().expect("db");
        let defaults = load_settings(&db);
        assert_eq!(defaults.enabled, crate::byovm::is_headless_mode());
        assert!(defaults.auto_on_lock);

        apply_update(&db, &json!({ "enabled": false, "auto_on_lock": true })).expect("save off");
        let loaded = load_settings(&db);
        assert!(!effective_enabled_for(&loaded, false));
        assert!(effective_enabled_for(&loaded, true));

        apply_update(&db, &json!({ "enabled": false, "auto_on_lock": false })).expect("save off2");
        let loaded = load_settings(&db);
        assert!(!effective_enabled_for(&loaded, true));

        apply_update(&db, &json!({ "enabled": true })).expect("save on");
        let loaded = load_settings(&db);
        assert!(effective_enabled_for(&loaded, false));
    }

    fn known(folders: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for folder in folders {
            add_known(&mut out, folder);
        }
        out
    }

    #[test]
    fn a_folder_counts_only_inside_a_known_project() {
        let k = known(&["/work/app", "/srv/other/"]);
        assert!(folder_known(&k, "/work/app"));
        assert!(folder_known(&k, "/work/app/"));
        assert!(folder_known(&k, "/work/app/crates/core"));
        assert!(folder_known(&k, "/srv/other"));
        // A neighbour that only shares the prefix, and anything else, is not a project.
        assert!(!folder_known(&k, "/work/app2"));
        assert!(!folder_known(&k, "/work"));
        assert!(!folder_known(&k, "/etc"));
        // `..` is refused even when it would land back inside.
        assert!(!folder_known(&k, "/work/app/../../etc"));
        assert!(!folder_known(&k, "/work/app/../app"));
        assert!(!folder_known(&k, r"C:\Work\App\..\..\Windows"));
        // An empty known folder never makes every path known.
        assert!(!folder_known(&known(&["", "  "]), "/etc"));
    }

    #[test]
    fn windows_wsl_and_ssh_spellings_match_their_project() {
        let k = known(&[
            r"C:\Work\App",
            r"\\wsl$\Ubuntu\home\ada\api",
            "ssh://dev@vm.example:2222/srv/site",
        ]);
        assert!(folder_known(&k, "c:/work/app/src"));
        assert!(folder_known(&k, r"\\?\C:\Work\App"));
        assert!(folder_known(&k, "/mnt/c/Work/App/docs"));
        assert!(folder_known(&k, r"\\wsl.localhost\Ubuntu\home\ada\api\src"));
        assert!(!folder_known(&k, r"\\wsl.localhost\Debian\home\ada\api"));
        assert!(!folder_known(&k, r"C:\Work\Apps"));
        assert!(folder_known(&k, "ssh://dev@vm.example:2222/srv/site/app"));
        assert!(!folder_known(&k, "ssh://dev@vm.example/srv/site"));
        assert!(!folder_known(&k, "ssh://dev@vm.example:2222/srv"));
    }

    #[test]
    fn a_root_or_home_project_does_not_make_everything_under_it_known() {
        let home = noyce_platform::user_home_dir()
            .to_string_lossy()
            .into_owned();
        let k = known(&["/", "D:\\", r"\\wsl$\Ubuntu", &home]);
        assert!(folder_known(&k, "/"));
        assert!(folder_known(&k, &home));
        assert!(!folder_known(&k, "/etc"));
        assert!(!folder_known(&k, r"D:\secrets"));
        assert!(!folder_known(&k, r"\\wsl$\Ubuntu\etc"));
        assert!(!folder_known(
            &k,
            &std::path::Path::new(&home).join("other").to_string_lossy()
        ));
    }

    /// A chat once started in `/home`, `C:\Users`, another person's home or above this
    /// computer's home folder does not make every folder under it known to a phone.
    #[test]
    fn a_folder_above_or_at_a_home_folder_is_no_project_root() {
        let home = noyce_platform::user_home_dir();
        let above: Vec<String> = home
            .ancestors()
            .skip(1)
            .map(|folder| folder.to_string_lossy().into_owned())
            .collect();
        let mut folders = vec![
            "/home",
            "/Users/",
            r"C:\Users",
            r"c:\users\bob",
            "/home/bob",
            "/root",
            r"\\wsl$\Ubuntu\home",
            r"\\wsl.localhost\Ubuntu\home\ada",
            "ssh://dev@vm/home",
        ];
        folders.extend(above.iter().map(String::as_str));
        let k = known(&folders);
        for asked in [
            "/home/bob/secrets",
            "/home/alice",
            "/Users/ada/.ssh",
            r"C:\Users\Ada\AppData",
            r"C:\Users\bob\.aws",
            "/root/.ssh",
            r"\\wsl$\Ubuntu\home\ada\.ssh",
            r"\\wsl$\Ubuntu\home\eve",
            "ssh://dev@vm/home/dev/.ssh",
            &home.join(".ssh").to_string_lossy(),
        ] {
            assert!(!folder_known(&k, asked), "{asked}");
        }
        // Each is still known by itself, and real projects below a home folder still count.
        assert!(folder_known(&k, "/home"));
        assert!(folder_known(&k, r"C:\Users"));
        let k = known(&[
            "/home/bob/app",
            r"C:\Users\Ada\src\site",
            r"\\wsl$\Ubuntu\home\ada\api",
        ]);
        assert!(folder_known(&k, "/home/bob/app/src"));
        assert!(folder_known(&k, r"C:\Users\Ada\src\site\docs"));
        assert!(folder_known(&k, r"\\wsl$\Ubuntu\home\ada\api\src"));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_project_cannot_lead_out_of_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        let outside = dir.path().join("outside");
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::create_dir_all(&outside).expect("outside");
        std::os::unix::fs::symlink(&outside, project.join("escape")).expect("link");
        let k = known(&[&project.to_string_lossy()]);
        assert!(folder_known(&k, &project.join("src").to_string_lossy()));
        assert!(!folder_known(&k, &project.join("escape").to_string_lossy()));
        // A project reached through a link still matches its real folder, both ways, and so
        // does a folder in it that does not exist yet.
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&project, &alias).expect("alias");
        let by_alias = known(&[&alias.to_string_lossy()]);
        assert!(folder_known(&by_alias, &project.to_string_lossy()));
        assert!(folder_known(
            &by_alias,
            &project.join("src").to_string_lossy()
        ));
        assert!(folder_known(&k, &alias.join("src").to_string_lossy()));
        assert!(folder_known(
            &k,
            &alias.join("new").join("deeper").to_string_lossy()
        ));
        assert!(!folder_known(&by_alias, &outside.to_string_lossy()));
        assert!(!folder_known(
            &k,
            &alias.join("escape").join("x").to_string_lossy()
        ));
    }

    /// The temp folder is reached through a link on macOS (`/var` is `/private/var`) and by a
    /// short 8.3 name on Windows CI: either spelling of a project, its subfolders and a folder
    /// not made yet match the other, on every system.
    #[test]
    fn a_project_matches_by_its_real_path_on_every_system() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        std::fs::create_dir_all(project.join("src")).expect("project");
        let real = project.canonicalize().expect("real");
        let written = project.to_string_lossy().into_owned();
        let resolved = noyce_platform::workspaces::display_path(&real);
        for (saved, asked) in [(&written, &resolved), (&resolved, &written)] {
            let k = known(&[saved]);
            for folder in [
                asked.clone(),
                Path::new(asked).join("src").to_string_lossy().into_owned(),
                Path::new(asked)
                    .join("later")
                    .to_string_lossy()
                    .into_owned(),
            ] {
                assert!(folder_known(&k, &folder), "{saved} {folder}");
            }
            assert!(!folder_known(&k, &dir.path().to_string_lossy()), "{saved}");
            assert!(
                !folder_known(&k, &format!("{asked}2")),
                "a neighbour sharing the prefix"
            );
        }
    }

    #[test]
    fn remote_commands_name_only_known_project_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        let chat_folder = dir.path().join("chat-only");
        std::fs::create_dir_all(&project).expect("project");
        std::fs::create_dir_all(&chat_folder).expect("chat folder");
        let project = project.to_string_lossy().into_owned();
        let db = Database::open_in_memory().expect("db");
        db.save_conversation_launch("known-chat", "codex", &project, None)
            .expect("launch");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/site"}]"#,
        )
        .expect("ssh target");
        let refused = |request: Value| {
            remote_refusal(&db, &request).is_some_and(|reply| reply["message"] == UNKNOWN_FOLDER)
        };
        let unknown = dir.path().join("elsewhere").to_string_lossy().into_owned();
        // Every command that names a folder, in every field it uses.
        for (kind, field) in [
            ("tasks", "repo_path"),
            ("task_start_worktree", "repo_path"),
            ("launch", "repo_path"),
            ("orchestration_create", "repo_path"),
            ("unified_profile_resolve", "repo_path"),
            ("workspaces", "path"),
            ("pr_loop_status", "workspace"),
            ("pr_loop_draft", "workspace"),
            ("set_project_trust", "folder"),
            ("project_trust_get", "repo"),
            ("agent_commands", "folder"),
            ("host_repo_map_set", "local_path"),
            ("resolve_or_clone_repo", "workspace_root"),
            ("bot_connector_save", "repo"),
            ("automation_job_create", "repo"),
            ("automation_job_update", "repo"),
        ] {
            assert!(
                refused(json!({"type": kind, field: unknown})),
                "{kind} {field}"
            );
            assert!(
                !refused(json!({"type": kind, field: project})),
                "{kind} {field}"
            );
        }
        assert!(refused(json!({"type": "tasks", "repo_path": "/"})));
        assert!(!refused(json!({"type": "tasks", "provider": "linear"})));
        // An SSH machine's folder is a project too.
        assert!(!refused(
            json!({"type": "set_project_trust", "folder": "ssh://dev@vm.example/srv/site"})
        ));
        // A chat's own folder may be named by a command about that chat once it is shared.
        let chat_path = chat_folder.to_string_lossy().into_owned();
        db.save_conversation_launch("shared-chat", "codex", &chat_path, None)
            .expect("chat launch");
        db.set_conversation_remote_exposed("shared-chat", true)
            .expect("share");
        assert!(!refused(
            json!({"type": "pr_loop_status", "session_id": "shared-chat", "workspace": chat_path})
        ));
        // Folders a bot or scheduled task already works in stay usable from the phone.
        let bot_folder = dir.path().join("bot-repo").to_string_lossy().into_owned();
        assert!(refused(
            json!({"type": "bot_connector_save", "repo": bot_folder})
        ));
        db.conn_execute_pref(
            crate::bots::CONNECTORS_KEY,
            &json!([{"id": "b1", "repo": bot_folder}]).to_string(),
        )
        .expect("bot");
        assert!(!refused(
            json!({"type": "bot_connector_save", "repo": bot_folder})
        ));
    }

    /// Issue 694 on SSH machines: a chat's folder there is checked like a scheduled task's, an
    /// SSH machine's root or home is not a project for everything under it, and a phone cannot
    /// make a new folder known by saving a machine.
    #[test]
    fn a_phone_starts_ssh_chats_only_in_known_folders_there() {
        let db = Database::open_in_memory().expect("db");
        let targets = json!([
            {"id": "vm", "host": "vm.example", "user": "dev", "cwd": "/srv/site"},
            {"id": "root", "host": "root.example", "user": "dev", "cwd": "/"},
            {"id": "home", "host": "home.example", "user": "dev", "cwd": "/home/dev"},
            {"id": "tilde", "host": "tilde.example", "cwd": "~"},
        ]);
        db.conn_execute_pref("ssh_targets", &targets.to_string())
            .expect("ssh targets");
        let refused = |request: Value| {
            remote_refusal(&db, &request).is_some_and(|reply| reply["message"] == UNKNOWN_FOLDER)
        };
        let launch = |target: &str, folder: &str| json!({"type": "ssh_launch", "target_id": target, "agent": "codex", "folder": folder});
        // A chat in the machine's folder, or inside it, starts; anywhere else it does not.
        assert!(!refused(json!({"type": "ssh_launch", "target_id": "vm"})));
        assert!(!refused(launch("vm", "/srv/site")));
        assert!(!refused(launch("vm", "/srv/site/app")));
        assert!(refused(launch("vm", "/etc")));
        assert!(refused(launch("vm", "/srv/site/../../etc")));
        // A machine saved at its root or a home folder opens nothing under it.
        assert!(!refused(launch("root", "/")));
        assert!(refused(launch("root", "/etc")));
        assert!(refused(launch("home", "/home/dev/other")));
        assert!(refused(launch("tilde", "~/other")));
        for folder in [
            "ssh://dev@root.example/etc",
            "ssh://dev@home.example/home/dev/.ssh",
        ] {
            assert!(
                refused(json!({"type": "set_project_trust", "folder": folder, "level": "full"})),
                "{folder}"
            );
        }
        // A repository Noyce cloned there (or updated) is a project.
        let clone = "/home/dev/noyce/repos/github.com/acme/widgets";
        assert!(refused(launch("home", clone)));
        db.conn_execute_pref(
            "ssh_cloned_folders",
            &json!([format!("ssh://dev@home.example{clone}")]).to_string(),
        )
        .expect("clones");
        assert!(!refused(launch("home", clone)));
        assert!(!refused(launch("home", &format!("{clone}/src"))));

        // Saving a machine from a phone: as it is (a new name) is fine; another folder, address,
        // user or port, or a new machine, must name a folder that is already known.
        let save = |fields: Value| {
            let mut request = json!({"type": "ssh_target_save", "id": "vm", "host": "vm.example", "user": "dev", "cwd": "/srv/site"});
            for (key, value) in fields.as_object().expect("fields") {
                request[key] = value.clone();
            }
            refused(request)
        };
        assert!(!save(json!({"name": "Build box"})));
        assert!(!save(json!({"cwd": "/srv/site/app"})));
        assert!(save(json!({"cwd": "/"})));
        assert!(save(json!({"cwd": "/etc"})));
        assert!(save(json!({"host": "other.example"})));
        assert!(save(json!({"user": "root"})));
        assert!(save(json!({"port": 2222})));
        assert!(save(
            json!({"id": "new", "host": "new.example", "cwd": "/"})
        ));
        assert!(
            !save(json!({"id": "new"})),
            "another entry for a known folder"
        );
        assert!(!save(
            json!({"id": "home", "host": "home.example", "cwd": clone})
        ));
    }

    /// A relative SSH folder is inside the home folder there, yet its label spells it as one at
    /// the root (`srv/app` and `/srv/app` are both `ssh://h/srv/app`), so from a phone it could
    /// pass as a known absolute folder. A phone names SSH folders from `/` or `~`; only a saved
    /// machine's own relative folder, as saved, is taken.
    #[test]
    fn a_phone_names_ssh_folders_from_the_root_or_home() {
        let db = Database::open_in_memory().expect("db");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/app"},
                {"id":"rel","host":"rel.example","user":"dev","cwd":"site"}]"#,
        )
        .expect("ssh targets");
        let message = |request: Value| {
            remote_refusal(&db, &request)
                .map(|reply| reply["message"].as_str().unwrap_or_default().to_owned())
        };
        let relative = Some(RELATIVE_FOLDER.to_owned());
        let launch = |target: &str, folder: &str| json!({"type": "ssh_launch", "target_id": target, "agent": "codex", "folder": folder});
        assert_eq!(message(launch("vm", "srv/app")), relative);
        assert_eq!(message(launch("vm", "srv/app/x")), relative);
        assert_eq!(message(launch("vm", "/srv/app")), None);
        assert_eq!(
            message(launch("rel", "site")),
            None,
            "the machine's own folder"
        );
        assert_eq!(message(launch("rel", "site/app")), relative);
        assert_eq!(
            message(
                json!({"type": "automation_job_create", "machine_id": "vm", "repo": "srv/app"})
            ),
            relative
        );
        assert_eq!(
            message(
                json!({"type": "ssh_target_save", "id": "vm", "host": "vm.example", "user": "dev", "cwd": "srv/app"})
            ),
            relative
        );
        assert_eq!(
            message(
                json!({"type": "ssh_target_save", "id": "rel", "host": "rel.example", "user": "dev", "cwd": "site", "name": "Box"})
            ),
            None
        );
    }

    #[test]
    fn a_scheduled_task_on_an_ssh_machine_names_a_folder_there() {
        let db = Database::open_in_memory().expect("db");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/site"}]"#,
        )
        .expect("ssh target");
        let refused = |request: Value| {
            remote_refusal(&db, &request).is_some_and(|reply| reply["message"] == UNKNOWN_FOLDER)
        };
        for kind in ["automation_job_create", "automation_job_update"] {
            // The machine's project folder, and folders inside it, are known there.
            assert!(!refused(
                json!({"type": kind, "machine_id": "vm", "repo": "/srv/site/app"})
            ));
            assert!(refused(
                json!({"type": kind, "machine_id": "vm", "repo": "/etc"})
            ));
            // The same path on this computer is not a project.
            assert!(refused(json!({"type": kind, "repo": "/srv/site"})));
        }
        // A saved task on the machine does not make its folder known on this computer.
        let job = json!([{"id": "auto-1", "name": "Nightly", "repo": "/opt/tools",
            "trigger_kind": "interval", "interval_minutes": 60, "timezone_offset_minutes": 0,
            "prompt": "Run the tests.", "paused": false, "cancelled": false,
            "requires_approval": false, "next_run_at": "2026-12-18T00:00:00Z",
            "last_run_at": null, "last_run_key": null, "machine_id": "vm"}]);
        db.conn_execute_pref("automation_jobs", &job.to_string())
            .expect("job");
        assert_eq!(crate::repo_triggers::load_jobs(&db).expect("jobs").len(), 1);
        assert!(refused(
            json!({"type": "automation_job_create", "repo": "/opt/tools"})
        ));
        assert!(!refused(
            json!({"type": "automation_job_create", "machine_id": "vm", "repo": "/opt/tools"})
        ));
    }

    /// Issue S9: SSH and WSL folders match their projects by spelling, so a link inside a known
    /// project there could name a folder outside it. Each one inside a project (not at it) is
    /// read on its machine with its projects, and a machine Noyce cannot read is refused.
    #[test]
    fn a_folder_inside_an_ssh_or_wsl_project_is_read_where_it_really_is() {
        let db = Database::open_in_memory().expect("db");
        db.conn_execute_pref(
            "ssh_targets",
            r#"[{"id":"vm","host":"vm.example","user":"dev","cwd":"/srv/site"},
                {"id":"rel","host":"rel.example","user":"dev","cwd":"site"}]"#,
        )
        .expect("ssh targets");
        db.save_conversation_launch(
            "wsl-chat",
            "codex",
            r"\\wsl.localhost\Ubuntu\home\me\proj",
            None,
        )
        .expect("wsl chat");
        db.conn_execute_pref(
            "ssh_cloned_folders",
            &json!(["ssh://dev@gone.example/srv/app"]).to_string(),
        )
        .expect("clones");
        let launch = |target: &str, folder: &str| json!({"type": "ssh_launch", "target_id": target, "agent": "codex", "folder": folder});
        let trust =
            |folder: &str| json!({"type": "set_project_trust", "folder": folder, "level": "full"});
        let checked = |request: &Value| {
            // By spelling, every one of these is inside a known project.
            assert!(remote_refusal(&db, request).is_none(), "{request}");
            machine_folders(&db, request)
                .into_iter()
                .map(|folder| {
                    let machine = match folder.machine {
                        Some(Machine::Ssh(t)) => t.id,
                        Some(Machine::Wsl(distro)) => format!("wsl:{distro}"),
                        None => "unknown".to_owned(),
                    };
                    (machine, folder.path, folder.roots)
                })
                .collect::<Vec<_>>()
        };
        let one = |machine: &str, path: &str, roots: &[&str]| {
            vec![(
                machine.to_owned(),
                path.to_owned(),
                roots.iter().map(|root| (*root).to_owned()).collect(),
            )]
        };
        assert_eq!(
            checked(&launch("vm", "/srv/site/link")),
            one("vm", "/srv/site/link", &["/srv/site"])
        );
        assert_eq!(
            checked(&trust("ssh://dev@vm.example/srv/site/link")),
            one("vm", "/srv/site/link", &["/srv/site"])
        );
        assert_eq!(
            checked(&trust(r"\\wsl.localhost\Ubuntu\home\me\proj\link")),
            one("wsl:ubuntu", "/home/me/proj/link", &["/home/me/proj"])
        );
        // An SSH folder of no saved machine cannot be read there: it is refused.
        assert_eq!(
            checked(&trust("ssh://dev@gone.example/srv/app/x")),
            one("unknown", "ssh://dev@gone.example/srv/app/x", &[])
        );
        // A known folder itself, and folders on this computer (compared by their real path
        // here), are not read again.
        assert!(checked(&launch("vm", "/srv/site")).is_empty());
        assert!(checked(&json!({"type": "ssh_launch", "target_id": "vm"})).is_empty());
        assert!(checked(&trust(r"\\wsl.localhost\Ubuntu\home\me\proj")).is_empty());
    }

    /// The script that reads real paths on an SSH machine or in WSL, run here by `sh`: a link out
    /// of a project is outside it, a folder not made yet and a home-relative folder are inside,
    /// and a broken link cannot be read.
    #[cfg(unix)]
    #[test]
    fn real_paths_there_follow_links_out_of_a_project() {
        let dir = tempfile::tempdir().expect("tempdir");
        let home = dir.path().canonicalize().expect("real");
        let project = home.join("proj");
        std::fs::create_dir_all(project.join("src")).expect("project");
        std::fs::create_dir_all(home.join("outside")).expect("outside");
        std::os::unix::fs::symlink(home.join("outside"), project.join("escape")).expect("link");
        std::os::unix::fs::symlink(home.join("missing"), project.join("broken")).expect("link");
        let read = |paths: &[&str]| {
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(REAL_PATHS)
                .arg("sh")
                .args(paths)
                .env("HOME", &home)
                .output()
                .expect("sh");
            real_paths(&out.stdout, paths.len())
        };
        let proj = project.to_string_lossy().into_owned();
        let inside =
            |path: &str, root: &str| inside_by_real_path(&read(&[path, root]).expect("read"));
        assert!(inside(&format!("{proj}/src"), &proj));
        assert!(inside(&format!("{proj}/new/deeper"), &proj));
        assert!(inside("~/proj/src", "/~/proj"));
        assert!(inside("proj/new", "~/proj"));
        assert!(!inside(&format!("{proj}/escape"), &proj));
        assert!(!inside(&format!("{proj}/escape/deeper"), &proj));
        assert!(!inside("/~/proj/escape", "proj"));
        assert_eq!(read(&[&format!("{proj}/broken/x"), &proj]), None);
        // An answer that is not one absolute path per folder is not read.
        assert_eq!(real_paths(b"\x1eNOYCE-REAL\x1e\n/a\n", 2), None);
        assert_eq!(real_paths(b"/a\n/b\n", 2), None);
    }

    /// A machine Noyce cannot read refuses the command rather than letting it through.
    #[tokio::test]
    async fn an_ssh_or_wsl_folder_that_cannot_be_read_is_refused() {
        let unread = |machine: Option<Machine>| MachineFolder {
            machine,
            path: "/srv/site/link".into(),
            roots: vec!["/srv/site".into()],
        };
        for machine in [None, Some(Machine::Wsl("not a distro!".into()))] {
            let reply = machine_link_refusal("ssh_launch", vec![unread(machine)])
                .await
                .expect("refused");
            assert_eq!(reply["message"], UNCHECKED_FOLDER);
        }
        assert!(
            machine_link_refusal("ssh_launch", Vec::new())
                .await
                .is_none()
        );
    }
}
