//! An agent's own copy of a session up to one of its messages, so that a chat goes on from there
//! with all the agent knew. Claude Code and Codex can make one: the session itself stays as it
//! is, and no model is asked. For every other agent, and whenever one says no, the chat goes on
//! in a new session that is told the talk so far, as after a switch between agents.

use noyce_platform::executables::path_in_workspace;
use noyce_store::Database;
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::{BufRead as _, BufReader, Read as _, Seek as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt as _, AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::Mutex;

type Db = Arc<Mutex<Database>>;

const TIME: Duration = Duration::from_secs(30);
/// More than an agent answers here.
const MAX_ANSWER: u64 = 16 * 1024 * 1024;
/// Copies of copies looked through for the turn before a message.
const MAX_BASES: usize = 20;

/// A session of the agent, and one message in its log.
pub(crate) struct Message<'a> {
    pub(crate) agent: &'a str,
    /// The agent's own id of the session.
    pub(crate) session: &'a str,
    /// The folder the session runs in.
    pub(crate) folder: &'a Path,
    /// Where the message is in the log, in bytes.
    pub(crate) at: u64,
    /// The profile's variables.
    pub(crate) env: &'a [(String, String)],
}

/// A finished copy.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Copy {
    /// The agent's own id of the new session.
    pub(crate) session: String,
    /// Length of its log, which so far only repeats the first one.
    pub(crate) length: i64,
}

/// Copies the session up to before `message`; `None` when the agent cannot.
pub(crate) async fn before(db: &Db, message: &Message<'_>) -> Option<Copy> {
    let id = message.session.to_owned();
    let log = crate::reads::read(db, move |db| db.session_log(&id)).await;
    let log = PathBuf::from(log?.ok()??);
    let made = match message.agent {
        "claude-code" => claude(message, &log).await,
        "codex" => codex(db, message, &log).await,
        _ => return None,
    };
    made.unwrap_or_else(|reason| {
        tracing::warn!(agent = message.agent, %reason, "no copy of the session");
        None
    })
}

/// A silent run of `program` where the session's folder is, also in a WSL distribution.
async fn command(
    program: &str,
    args: &[&str],
    message: &Message<'_>,
) -> Result<std::process::Command, String> {
    let Some((distro, folder)) = noyce_pty::wsl::target(message.folder) else {
        let mut command = noyce_platform::executables::background_agent_command(program);
        command
            .args(args)
            .current_dir(message.folder)
            .envs(message.env.iter().map(|(name, value)| (name, value)));
        return Ok(command);
    };
    let inner = noyce_pty::LaunchCommand {
        executable: program.to_owned(),
        arguments: args.iter().map(|arg| (*arg).to_owned()).collect(),
    };
    let env = message.env.to_vec();
    // It may look for the agent in the distribution, so off the async workers.
    let wrapped = tokio::task::spawn_blocking(move || {
        noyce_pty::wsl::wrap_with_env(&distro, &folder, &inner, &env)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let mut command = std::process::Command::new(wrapped.executable);
    command.args(wrapped.arguments);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    Ok(command)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> std::io::Result<T> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

/// Resumes as a new session that ends before the message, and runs a command of Claude Code's own
/// that only prints: a copy is saved with the first thing said in it.
async fn claude(message: &Message<'_>, log: &Path) -> Result<Option<Copy>, String> {
    let (file, at) = (log.to_owned(), message.at);
    let Some(last) = blocking(move || parent(&file, at)).await? else {
        return Ok(None);
    };
    let session = uuid()?;
    let args = [
        "-p",
        "/cost",
        "--resume",
        message.session,
        "--fork-session",
        "--resume-session-at",
        &last,
        "--session-id",
        &session,
        "--settings",
        r#"{"disableAllHooks":true}"#,
        "--strict-mcp-config",
        "--mcp-config",
        r#"{"mcpServers":{}}"#,
        "--tools",
        "",
        "--output-format",
        "json",
    ];
    let run = command("claude", &args, message).await?;
    let answer = crate::commit_writer::run_agent(run, "", None, TIME).await?;
    // An older version may not know an option and go its own way.
    let answer: Value = serde_json::from_str(&answer).map_err(|error| error.to_string())?;
    if answer["session_id"] != session.as_str() {
        return Err("it saved the copy under another name".into());
    }
    let copy = log.with_file_name(format!("{session}.jsonl"));
    let length = blocking(move || Ok(std::fs::metadata(copy)?.len())).await?;
    Ok(Some(Copy {
        session,
        length: i64::try_from(length).unwrap_or(i64::MAX),
    }))
}

/// The entry of a Claude Code log that the one at `at` follows.
fn parent(log: &Path, at: u64) -> std::io::Result<Option<String>> {
    let mut file = std::fs::File::open(log)?;
    file.seek(std::io::SeekFrom::Start(at))?;
    let mut line = Vec::new();
    BufReader::new(file.take(MAX_ANSWER)).read_until(b'\n', &mut line)?;
    let entry: Value = serde_json::from_slice(&line).unwrap_or_default();
    Ok(entry["parentUuid"].as_str().map(str::to_owned))
}

fn uuid() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| error.to_string())?;
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok([
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..],
    ]
    .join("-"))
}

/// Asks a Codex app-server of its own for a fork that ends with the turn before the message.
async fn codex(db: &Db, message: &Message<'_>, log: &Path) -> Result<Option<Copy>, String> {
    let Some(turn) = turn_before(db, log.to_owned(), message.at).await? else {
        return Ok(None);
    };
    let run = command("codex", &["app-server"], message).await?;
    let mut child = tokio::process::Command::from(run)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| error.to_string())?;
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err("it has no input or output".into());
    };
    let ask = async {
        noyce_pty::codex_app_server::send_initialize(&mut stdin, 1)
            .await
            .map_err(|error| error.to_string())?;
        let mut fork = json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "thread/fork",
            "params": {"threadId": message.session, "lastTurnId": turn, "excludeTurns": true},
        })
        .to_string();
        fork.push('\n');
        stdin
            .write_all(fork.as_bytes())
            .await
            .map_err(|error| error.to_string())?;
        let mut lines = tokio::io::BufReader::new(stdout.take(MAX_ANSWER)).lines();
        while let Some(line) = lines.next_line().await.map_err(|error| error.to_string())? {
            let answer: Value = serde_json::from_str(&line).unwrap_or_default();
            if answer["id"] == 2 && answer.get("method").is_none() {
                return Ok(answer);
            }
        }
        Err("it closed without an answer".to_owned())
    };
    let answer = tokio::time::timeout(TIME, ask)
        .await
        .map_err(|_| "it did not answer in time".to_owned())??;
    let thread = &answer["result"]["thread"];
    let Some(session) = thread["id"].as_str().filter(|id| *id != message.session) else {
        return Err(format!(
            "it refused: {}",
            answer["error"]["message"].as_str().unwrap_or("no reason")
        ));
    };
    // The new log names the first one and where in it the copy ends. An older version repeats
    // the lines instead.
    let copy = thread["path"]
        .as_str()
        .map(|path| path_in_workspace(message.folder, path));
    let length = match copy {
        Some(copy) => {
            blocking(move || Ok(std::fs::metadata(copy).map_or(0, |about| about.len()))).await?
        }
        None => 0,
    };
    Ok(Some(Copy {
        session: session.to_owned(),
        length: i64::try_from(length).unwrap_or(i64::MAX),
    }))
}

#[derive(Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    role: String,
    turn_id: Option<String>,
    history_base: Option<Base>,
}

/// The session a Codex log goes on from, and where in its log.
#[derive(Debug, Deserialize, PartialEq, Eq)]
struct Base {
    thread_id: String,
    end_byte_offset: u64,
}

/// The last turns of a Codex log up to one place in it.
#[derive(Debug, Default, PartialEq, Eq)]
struct Turns {
    last: Option<String>,
    before: Option<String>,
    /// The agent did something in the last turn already.
    at_work: bool,
    base: Option<Base>,
}

fn turns(log: &Path, until: u64) -> std::io::Result<Turns> {
    let mut lines = BufReader::new(std::fs::File::open(log)?.take(until));
    let mut found = Turns::default();
    let mut line = Vec::new();
    while lines.read_until(b'\n', &mut line)? > 0 {
        let entry = serde_json::from_slice::<Entry>(&line);
        line.clear();
        let Ok(Entry { kind, payload }) = entry else {
            continue;
        };
        match (kind.as_str(), payload.kind.as_str()) {
            ("session_meta", _) => found.base = found.base.or(payload.history_base),
            ("event_msg", "task_started") => {
                found.before = found.last.take().or(found.before);
                found.last = payload.turn_id;
                found.at_work = false;
            }
            ("response_item", "message") if payload.role != "assistant" => {}
            ("response_item", _) => found.at_work = true,
            _ => {}
        }
    }
    Ok(found)
}

/// The turn that ended before the message at `at`. `None` when the message began the session or
/// was sent while the agent worked: Codex copies whole turns only.
async fn turn_before(db: &Db, log: PathBuf, at: u64) -> Result<Option<String>, String> {
    let own = blocking(move || turns(&log, at)).await?;
    if own.at_work || own.last.is_none() {
        return Ok(None);
    }
    let (mut turn, mut base) = (own.before, own.base);
    for _ in 0..MAX_BASES {
        let Some(from) = base.take().filter(|_| turn.is_none()) else {
            break;
        };
        let log = crate::reads::read(db, move |db| db.session_log(&from.thread_id)).await;
        let Some(Ok(Some(log))) = log else {
            break;
        };
        let first = blocking(move || turns(Path::new(&log), from.end_byte_offset)).await?;
        (turn, base) = (first.last, first.base);
    }
    Ok(turn)
}

#[cfg(test)]
#[path = "agent_copy_tests.rs"]
mod tests;
