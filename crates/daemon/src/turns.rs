//! Taking turns with heavy commands: one queue per computer, so that the builds and long tests
//! of several workers do not run at once and slow each other down. `noyce turn -- <command>`
//! asks for a place every [`POLL`], and its asking again is all that keeps the place: one that
//! falls silent is dropped. Nothing is stored. After a restart of Noyce the commands that still
//! run say so themselves. Nobody has to wait for Noyce: without an answer the command runs.

use noyce_store::Database;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// How often a command asks.
pub const POLL: Duration = Duration::from_secs(2);
/// Without a sign of life for this long, a place is free.
const SILENT: Duration = Duration::from_secs(15);
/// After a restart, how long the command that runs has to say so before another may start.
const SETTLE: Duration = Duration::from_secs(5);
/// A command that runs longer than this no longer keeps the others waiting.
const LONGEST: Duration = Duration::from_secs(2 * 60 * 60);
/// Set for a command that has its turn: what it starts in turn does not wait for it.
pub const INSIDE: &str = "NOYCE_TURN";
const COMMAND_CHARS: usize = 80;

static QUEUE: std::sync::Mutex<Queue> = std::sync::Mutex::new(Queue {
    entries: Vec::new(),
    settling: None,
});

fn queue() -> std::sync::MutexGuard<'static, Queue> {
    QUEUE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Clone)]
struct Entry {
    id: String,
    /// The chat whose agent runs the command.
    chat: Option<String>,
    command: String,
    joined: Instant,
    running: Option<Instant>,
    seen: Instant,
    /// Noyce's own, for the checks of a worker: freed when they end ([`Place`]).
    own: bool,
    /// Its worker has ended, so it keeps nobody waiting any more.
    left: bool,
}

/// What a command says when it asks.
#[derive(Debug, Clone, Default)]
struct Ask {
    id: String,
    chat: Option<String>,
    command: String,
    waited: Duration,
    /// How long it has been running, when it is.
    running: Option<Duration>,
    own: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Answer {
    Go,
    /// How many are ahead, and the one that runs.
    Wait(usize, Option<(String, Duration)>),
}

#[derive(Debug, Default)]
struct Queue {
    entries: Vec<Entry>,
    /// Nothing starts before this.
    settling: Option<Instant>,
}

impl Entry {
    fn keeps_waiting(&self, now: Instant) -> bool {
        !self.left
            && self
                .running
                .is_some_and(|since| now.saturating_duration_since(since) < LONGEST)
    }
}

impl Queue {
    fn prune(&mut self, now: Instant) {
        self.entries
            .retain(|it| it.own || now.saturating_duration_since(it.seen) < SILENT);
    }

    fn ask(&mut self, ask: Ask, now: Instant) -> Answer {
        self.prune(now);
        let ago = |time: Duration| now.checked_sub(time).unwrap_or(now);
        if let Some(entry) = self.entries.iter_mut().find(|it| it.id == ask.id) {
            entry.seen = now;
        } else {
            // It waited for a Noyce that has closed since: what runs may not have asked yet.
            if ask.running.is_none() && ask.waited >= POLL {
                self.settling.get_or_insert(now + SETTLE);
            }
            self.entries.push(Entry {
                joined: ago(ask.waited),
                running: ask.running.map(ago),
                seen: now,
                id: ask.id.clone(),
                chat: ask.chat,
                command: ask.command,
                own: ask.own,
                left: false,
            });
        }
        if self.settling.is_some_and(|until| now >= until) {
            self.settling = None;
        }
        self.entries.sort_by_key(|it| it.joined);
        let busy = self.entries.iter().find(|it| it.keeps_waiting(now));
        let runs = busy.map(|it| {
            let since = it.running.unwrap_or(now);
            (it.command.clone(), now.saturating_duration_since(since))
        });
        let running = self
            .entries
            .iter()
            .filter(|it| it.keeps_waiting(now))
            .count();
        let ahead = self
            .entries
            .iter()
            .filter(|it| it.running.is_none())
            .take_while(|it| it.id != ask.id)
            .count();
        let settling = self.settling.is_some();
        let Some(entry) = self.entries.iter_mut().find(|it| it.id == ask.id) else {
            return Answer::Go;
        };
        if entry.running.is_none() {
            if ask.running.is_none() && (running + ahead > 0 || settling) {
                return Answer::Wait(running + ahead, runs);
            }
            entry.running = Some(now);
        }
        Answer::Go
    }

    fn free(&mut self, id: &str) {
        self.entries.retain(|it| it.id != id);
    }

    /// The chats of the commands that keep others waiting.
    fn holders(&self) -> Vec<String> {
        self.entries
            .iter()
            .filter(|it| it.running.is_some() && !it.own && !it.left)
            .filter_map(|it| it.chat.clone())
            .collect()
    }
}

/// A place Noyce itself has taken; dropping it frees it.
pub(crate) struct Place(String);

impl Drop for Place {
    fn drop(&mut self) {
        queue().free(&self.0);
    }
}

/// Said by the checks of a worker while they wait.
pub(crate) const WAITS: &str = "Waiting for its turn: another heavy command is running.";

/// Whether a command that asked now would have to wait.
pub(crate) fn is_busy() -> bool {
    let now = Instant::now();
    let mut queue = queue();
    queue.prune(now);
    queue
        .entries
        .iter()
        .any(|it| it.running.is_none() || it.keeps_waiting(now))
}

/// Waits for a turn for `command`, which Noyce runs itself for the worker in `chat`.
pub(crate) async fn place(db: &Arc<Mutex<Database>>, chat: &str, command: &str) -> Place {
    let id = format!("noyce-{}", crate::unique_id::unique_nanos());
    let place = Place(id.clone());
    let ask = Ask {
        id,
        chat: Some(chat.to_owned()),
        command: short(command),
        own: true,
        ..Ask::default()
    };
    while take(db, ask.clone()).await != Answer::Go {
        tokio::time::sleep(POLL / 4).await;
    }
    place
}

/// [`Queue::ask`]. A worker that has ended keeps nobody waiting, even when its command goes on.
async fn take(db: &Arc<Mutex<Database>>, ask: Ask) -> Answer {
    let answer = queue().ask(ask.clone(), Instant::now());
    if answer == Answer::Go {
        return answer;
    }
    let holders = queue().holders();
    let mut left = false;
    for chat in holders {
        if !crate::workers::is_live(db, &chat).await {
            left = true;
            for entry in &mut queue().entries {
                entry.left |= !entry.own && entry.chat.as_ref() == Some(&chat);
            }
        }
    }
    if left {
        return queue().ask(ask, Instant::now());
    }
    answer
}

/// A command as others see it: one line, without secrets.
fn short(command: &str) -> String {
    let clean = noyce_core::redact::redact_chat_content(command);
    let line = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= COMMAND_CHARS {
        return line;
    }
    let cut: String = line.chars().take(COMMAND_CHARS).collect();
    format!("{cut}...")
}

/// `turn_take` and `turn_free` from the command line, and `turns_list`.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let id = crate::lead::field(request, "id");
    match request["type"].as_str() {
        Some("turns_list") => list(db, crate::lead::field(request, "lead_id")).await,
        Some("turn_free") => {
            queue().free(id.unwrap_or_default());
            json!({"type": "turn"})
        }
        _ => {
            let Some(id) = id.filter(|id| id.len() <= 100) else {
                return json!({"type": "error", "message": "Missing id"});
            };
            let seconds = |key: &str| request[key].as_u64().map(Duration::from_secs);
            let ask = Ask {
                id: id.to_owned(),
                chat: crate::lead::field(request, "chat").map(str::to_owned),
                command: short(request["command"].as_str().unwrap_or_default()),
                waited: seconds("waited_s").unwrap_or_default(),
                running: seconds("running_s"),
                own: false,
            };
            match take(db, ask).await {
                Answer::Go => json!({"type": "turn", "go": true}),
                Answer::Wait(ahead, runs) => {
                    let (command, since) = runs.unzip();
                    json!({"type": "turn", "go": false, "ahead": ahead, "running": command,
                        "running_s": since.map(|it: Duration| it.as_secs())})
                }
            }
        }
    }
}

/// Who runs and who waits, in order. For the chat `lead` the commands of other chats stay
/// unnamed: its pane may be open on a phone those chats are not shown on.
async fn list(db: &Arc<Mutex<Database>>, lead: Option<&str>) -> Value {
    let now = Instant::now();
    let entries = {
        let mut queue = queue();
        queue.prune(now);
        queue.entries.clone()
    };
    let guard = db.lock().await;
    let labels = crate::workers::chat_labels(&guard);
    let (running, waiting): (Vec<_>, Vec<_>) =
        entries.iter().partition(|entry| entry.running.is_some());
    let turns: Vec<Value> = running
        .into_iter()
        .chain(waiting)
        .map(|entry| {
            let chat = entry.chat.as_deref().unwrap_or_default();
            let known = lead.is_none_or(|lead| {
                crate::lead::same_chat(&guard, lead, chat)
                    || crate::workers::lead_of(&guard, chat)
                        .ok()
                        .flatten()
                        .is_some_and(|of| crate::lead::same_chat(&guard, lead, &of))
            });
            json!({
                "id": entry.id,
                "state": if entry.running.is_some() { "running" } else { "waiting" },
                "command": known.then_some(&entry.command),
                "worker": labels.get(chat).filter(|_| known),
                "seconds": now
                    .saturating_duration_since(entry.running.unwrap_or(entry.joined))
                    .as_secs(),
            })
        })
        .collect();
    json!({"type": "turns_list", "turns": turns})
}

// ---- telling workers ----------------------------------------------------------------------------

/// Where a worker in WSL finds its way to the queue of Noyce on Windows.
pub(crate) const SCRIPT_FILE: &str = ".noyce/worker/turn.sh";

/// That script, for a worktree in WSL when Noyce runs on Windows.
pub(crate) fn wsl_script(cwd: &str) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    noyce_core::wsl::distro_of(cwd)?;
    let program = noyce_platform::executables::own_program().ok()?;
    let program = noyce_platform::wsl::windows_to_wsl_path(&program.to_string_lossy())?;
    let quoted = format!("'{}'", program.replace('\'', r"'\''"));
    Some(include_str!("turn.sh").replace("@NOYCE@", &quoted))
}

/// How a worker in `cwd` takes its turn, as a line of the rules in its task file.
pub(crate) fn rule(cwd: &str) -> String {
    let way = if crate::ssh_host::scoped().is_some() {
        "If the `noyce` command is installed here, put `noyce turn --`".to_owned()
    } else if wsl_script(cwd).is_some() {
        format!("Put `sh {SCRIPT_FILE}`")
    } else if noyce_platform::executables::resolve_terminal_executable("noyce").is_some() {
        "Put `noyce turn --`".to_owned()
    } else {
        let program = noyce_platform::executables::own_program()
            .unwrap_or_else(|_| Path::new("noyce").to_path_buf());
        format!("Put `\"{}\" turn --`", program.display())
    };
    format!(
        "- {way} in front of a build, a long test run or any other command that keeps the whole computer busy. It waits until no other worker runs one, then runs yours as it is; when Noyce is closed it runs at once. Waiting can take a while, so give it a long time limit or run it in the background.\n"
    )
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
