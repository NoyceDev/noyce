//! `task_output`: what a background task of a chat prints, while it runs and after. One request, one
//! answer, like the message being written (`writing.rs`): a screen asks for what is newer than what
//! it has. A phone only gets it for a chat that is shared, like every request that names a chat.
//!
//! The request names a chat and a task, never a file: where the output is comes from the agent's
//! own log. It is redacted and stored nowhere.

use crate::running::FoundTask;
use noyce_core::running::codex_logged_output;
use noyce_core::task_output::{KEPT_BYTES, TaskOutput, piece};
use noyce_store::Database;
use serde_json::{Value, json};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// Least time between two answers a screen gets.
const SPACING: Duration = Duration::from_millis(250);
/// How long a request waits for something newer, and how often a file is looked at meanwhile.
const WAIT: Duration = Duration::from_millis(1_500);
const LOOK_EVERY: Duration = Duration::from_millis(150);
/// The most of a Codex log that is read again for what Codex itself saw.
const LOG_BYTES: u64 = 2 * 1024 * 1024;

const NOT_LISTED: &str = "This task is no longer listed. Noyce keeps a finished task for an hour.";
const NOT_KEPT: &str = "This agent did not say where it keeps the output of this task.";
const NOT_HERE: &str = "The output of this task is no longer on this computer.";
const ONLY_READ: &str = "Codex is running in its own terminal, so this shows only what Codex has read of the output so far. To see output as it is written, turn on approvals in Noyce for Codex in Settings.";

/// The bytes of a task's output that are kept, and the position of the first.
type Kept = (u64, Vec<u8>);

pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    let seen = request["seen"].as_u64();
    if seen.is_some() {
        tokio::time::sleep(SPACING).await;
    }
    let Some(found) = crate::running::find_task(db, word("session_id"), word("task_id")).await
    else {
        return json!({"type": "error", "message": NOT_LISTED});
    };
    let ended = matches!(
        found.task.state.as_str(),
        "completed" | "failed" | "stopped"
    );
    let wait = if request["wait"] == false || ended {
        Duration::ZERO
    } else {
        WAIT
    };
    let (kept, notice) = output_of(&found, seen, wait).await;
    let mut reply = json!({
        "type": "task_output",
        "task": found.task,
        "notice": notice,
    });
    if let Some((start, bytes)) = kept {
        let piece = piece(&bytes, start, request["after"].as_u64());
        reply["seen"] = json!(start + bytes.len() as u64);
        reply["text"] = json!(piece.text);
        reply["line"] = json!(piece.line);
        reply["next"] = json!(piece.next);
        reply["fresh"] = json!(piece.fresh);
        reply["cut"] = json!(piece.cut);
    }
    reply
}

/// The task's output as soon as there is more than `seen` or `wait` is over, and what to say about
/// it when it is missing or not all there.
async fn output_of(
    found: &FoundTask,
    seen: Option<u64>,
    wait: Duration,
) -> (Option<Kept>, Option<&'static str>) {
    let path = match &found.task.output {
        None => return (None, Some(NOT_KEPT)),
        Some(TaskOutput::Session(number)) => {
            if let Some(host) = &found.host
                && let Ok(Some(heard)) = noyce_pty::command_output(host, *number, seen, wait).await
            {
                return (Some((heard.start, heard.text.into_bytes())), None);
            }
            let ended = found.task.state != "running";
            let (log, number) = (PathBuf::from(&found.log), *number);
            let text = tokio::task::spawn_blocking(move || logged(&log, number))
                .await
                .unwrap_or_default();
            return (Some((0, text.into_bytes())), (!ended).then_some(ONLY_READ));
        }
        Some(TaskOutput::File(path)) => named_in(&found.log, path),
        Some(TaskOutput::BesideLog) => beside(&found.log, &found.task.id),
    };
    let Some(path) = path else {
        return (None, Some(NOT_HERE));
    };
    let kept = read_when_newer(path, seen, wait).await;
    let notice = kept.is_none().then_some(NOT_HERE);
    (kept, notice)
}

/// The file `path` as this computer opens it: an agent in WSL names it the way WSL sees it.
fn named_in(log: &str, path: &str) -> Option<PathBuf> {
    match noyce_core::wsl::distro_of(log) {
        Some(distro) => noyce_core::wsl::linux_to_unc(distro, path).map(PathBuf::from),
        None => Path::new(path).is_absolute().then(|| PathBuf::from(path)),
    }
}

/// Antigravity keeps `tasks/<id>.log` beside the `logs` folder of the conversation.
fn beside(log: &str, id: &str) -> Option<PathBuf> {
    let folder = Path::new(log).parent()?.parent()?;
    Some(folder.join("tasks").join(format!("{id}.log")))
}

async fn read_when_newer(path: PathBuf, seen: Option<u64>, wait: Duration) -> Option<Kept> {
    let until = Instant::now() + wait;
    loop {
        let file = path.clone();
        let last = Instant::now() >= until;
        let kept = tokio::task::spawn_blocking(move || read_end(&file, seen.filter(|_| !last)))
            .await
            .ok()?;
        match kept.ok()? {
            Some(kept) => return Some(kept),
            None => tokio::time::sleep(LOOK_EVERY).await,
        }
    }
}

/// The end of a file, or `None` while it is as long as `seen`. A link is not followed: the agent
/// writes the file itself.
fn read_end(path: &Path, seen: Option<u64>) -> std::io::Result<Option<Kept>> {
    let found = std::fs::symlink_metadata(path)?;
    if !found.is_file() {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut file = noyce_platform::open_shared_read(path).map_err(std::io::Error::other)?;
    // Windows may tell an old size of a file another program is writing: the open file knows.
    let size = file.metadata()?.len();
    if seen == Some(size) {
        return Ok(None);
    }
    let start = size.saturating_sub(KEPT_BYTES as u64);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(size - start).read_to_end(&mut bytes)?;
    Ok(Some((start, bytes)))
}

/// What the end of a Codex log says about terminal session `number`.
fn logged(log: &Path, number: u64) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = noyce_platform::open_shared_read(log).map_err(std::io::Error::other)?;
        let start = file.metadata()?.len().saturating_sub(LOG_BYTES);
        file.seek(SeekFrom::Start(start))?;
        let mut bytes = Vec::new();
        file.take(LOG_BYTES).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let rows: Vec<Value> = read()
        .unwrap_or_default()
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect();
    codex_logged_output(&rows, number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};
    use std::io::Write;

    /// A chat of `agent` whose log is `log`, as Noyce ingested it just now.
    fn chat(db: &mut Database, agent: AgentId, native: &str, log: &Path, rows: &[Value]) -> String {
        std::fs::create_dir_all(log.parent().expect("parent")).expect("folder");
        let text: String = rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(log, &text).expect("log");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/w", None);
        let id = format!("{}:{native}", agent.as_str());
        db.commit_batch(
            std::slice::from_ref(&project),
            &[Session {
                id: id.clone(),
                agent,
                surface: Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: None,
                state: SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            }],
            &[],
            &[],
            &[],
            &noyce_store::SourceCheckpoint {
                file_path: log.to_string_lossy().into_owned(),
                last_read_offset: text.len() as u64,
                file_size: text.len() as u64,
                fingerprint: native.into(),
                last_ingested_at: now,
            },
        )
        .expect("ingested");
        id
    }

    async fn ask(db: &Arc<Mutex<Database>>, chat: &str, task: &str, had: Option<&Value>) -> Value {
        let mut request = json!({"type": "task_output", "session_id": chat, "task_id": task});
        if let Some(had) = had {
            request["after"] = had["next"].clone();
            request["seen"] = had["seen"].clone();
        }
        command(db, &request).await
    }

    #[tokio::test]
    async fn the_output_of_a_running_task_arrives_as_it_is_written_whichever_agent_runs_it() {
        let dir = tempfile::tempdir().expect("dir");
        let now = chrono::Utc::now().to_rfc3339();
        let mut db = Database::open_in_memory().expect("db");
        let claude_file = dir.path().join("tmp").join("tasks").join("b1.output");
        let claude = chat(
            &mut db,
            AgentId::ClaudeCode,
            "11111111-aaaa-4aaa-8aaa-111111111111",
            &dir.path()
                .join("11111111-aaaa-4aaa-8aaa-111111111111.jsonl"),
            &[
                json!({"type":"user","timestamp":now,"toolUseResult":{"backgroundTaskId":"b1","backgroundOutputPath":claude_file}}),
                json!({"type":"user","timestamp":now,"toolUseResult":{"backgroundTaskId":"b2"}}),
            ],
        );
        let agy_folder = dir
            .path()
            .join("22222222-bbbb-4bbb-8bbb-222222222222")
            .join(".system_generated");
        let agy = chat(
            &mut db,
            AgentId::Antigravity,
            "22222222-bbbb-4bbb-8bbb-222222222222",
            &agy_folder.join("logs").join("transcript.jsonl"),
            &[json!({"type":"GENERIC","created_at":now,
                "content":"Tool is running as a background task with task id: 2222/task-9\nTask Description: cargo test"})],
        );
        let db = Arc::new(Mutex::new(db));
        for (chat, task, file) in [
            (&claude, "b1", claude_file.clone()),
            (&agy, "task-9", agy_folder.join("tasks").join("task-9.log")),
        ] {
            let missing = ask(&db, chat, task, None).await;
            assert_eq!(missing["notice"], NOT_HERE, "{missing}");
            assert!(missing.get("text").is_none());
            std::fs::create_dir_all(file.parent().expect("parent")).expect("folder");
            let mut out = std::fs::File::create(&file).expect("output");
            write!(
                out,
                "one\nkey sk-ant-api03-abcdefghijklmnopqrstuvwxyz012345\ntw"
            )
            .expect("write");
            out.flush().expect("flush");
            let first = ask(&db, chat, task, None).await;
            assert_eq!(first["type"], "task_output", "{first}");
            assert!(
                first["text"]
                    .as_str()
                    .expect("text")
                    .starts_with("one\nkey ")
            );
            assert!(!first.to_string().contains("abcdefghijkl"));
            assert_eq!(
                (&first["line"], &first["fresh"]),
                (&json!("tw"), &json!(true))
            );
            assert_eq!(first["task"]["state"], "running");
            // Where it is stays on this computer.
            assert!(
                !first
                    .to_string()
                    .contains(&*file.file_name().expect("name").to_string_lossy())
            );
            let began = Instant::now();
            let (more, ()) = tokio::join!(ask(&db, chat, task, Some(&first)), async {
                tokio::time::sleep(Duration::from_millis(600)).await;
                writeln!(out, "o").expect("write");
                out.flush().expect("flush");
            });
            assert_eq!(
                (&more["text"], &more["line"], &more["fresh"]),
                (&json!("two\n"), &json!(""), &json!(false))
            );
            assert!(
                began.elapsed() < Duration::from_millis(1_600),
                "{:?}",
                began.elapsed()
            );
        }
        assert_eq!(ask(&db, &claude, "b2", None).await["notice"], NOT_KEPT);
        assert_eq!(
            ask(&db, &claude, "task-9", None).await["message"],
            NOT_LISTED
        );
        assert_eq!(
            ask(&db, "codex:none", "b1", None).await["message"],
            NOT_LISTED
        );
    }

    /// Codex in its own terminal hands its output to nobody: what it read is in its log.
    #[tokio::test]
    async fn codex_in_a_terminal_shows_what_it_read_and_says_so() {
        let dir = tempfile::tempdir().expect("dir");
        let now = chrono::Utc::now().to_rfc3339();
        let mut db = Database::open_in_memory().expect("db");
        let native = "01a2c8dc-ac78-7531-86fc-b04bf2c76beb";
        let row =
            |payload: Value| json!({"timestamp":now,"type":"response_item","payload":payload});
        let codex = chat(
            &mut db,
            AgentId::Codex,
            native,
            &dir.path().join(format!("rollout-{native}.jsonl")),
            &[
                row(
                    json!({"type":"function_call","name":"exec_command","call_id":"call_a","arguments":"{\"cmd\":\"npm run dev\"}"}),
                ),
                row(
                    json!({"type":"function_call_output","call_id":"call_a","output":"Process running with session ID 7\nOutput:\nready\n"}),
                ),
            ],
        );
        let db = Arc::new(Mutex::new(db));
        let reply = ask(&db, &codex, "call_a", None).await;
        assert_eq!(
            (&reply["text"], &reply["notice"]),
            (&json!("ready\n"), &json!(ONLY_READ))
        );
        assert_eq!(reply["task"]["label"], "npm run dev");
    }

    #[test]
    fn a_file_is_opened_only_where_the_agent_put_it() {
        assert_eq!(named_in("/home/me/log.jsonl", "tasks/b1.output"), None);
        assert_eq!(
            named_in(
                r"\\wsl.localhost\Ubuntu\home\me\log.jsonl",
                "/tmp/claude-1000/tasks/b1.output"
            ),
            Some(PathBuf::from(
                r"\\wsl.localhost\Ubuntu\tmp\claude-1000\tasks\b1.output"
            ))
        );
        let dir = tempfile::tempdir().expect("dir");
        assert!(read_end(dir.path(), None).is_err());
        #[cfg(unix)]
        {
            let secret = dir.path().join("secret");
            std::fs::write(&secret, "x").expect("write");
            let link = dir.path().join("b1.output");
            std::os::unix::fs::symlink(&secret, &link).expect("link");
            assert!(read_end(&link, None).is_err());
        }
    }
}
