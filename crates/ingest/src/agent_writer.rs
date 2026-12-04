//! Keeps Noyce's own one-shot agent runs out of the chat list.
//!
//! Noyce asks an agent to write commit messages and pull request text from one fixed folder,
//! [`agent_writer_folder`]. Some agents (Antigravity, OpenCode) save every run, even in print
//! mode, so their logs would show up as new chats. Ingest drops any session that ran in that
//! folder, or whose first request starts with [`AGENT_WRITER_MARKER`], with its chat, activity
//! and usage rows. The marker covers logs that name no folder, and logs read while the agent is
//! still running, before it has recorded its folder anywhere.

use noyce_adapters::ParsedBatch;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

/// The first line of every prompt Noyce's one-shot writer sends.
pub const AGENT_WRITER_MARKER: &str = "Noyce writer request: answer in one reply, with no tools.";

/// Whether a user message is a writer request (agents may wrap it, e.g. in `<USER_REQUEST>`).
fn is_writer_request(content: &str) -> bool {
    let head: String = content.chars().take(200).collect();
    head.contains(AGENT_WRITER_MARKER)
}

/// The folder Noyce runs one-shot writer agents in.
#[must_use]
pub fn agent_writer_folder() -> PathBuf {
    noyce_platform::noyce_home().join("agent-writer")
}

/// Sessions already dropped in this process. A transcript is read in pieces, and only the first
/// piece names its folder, so later pieces of a dropped session are dropped by id.
fn dropped() -> &'static Mutex<HashSet<String>> {
    static DROPPED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    DROPPED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// One spelling for a folder: forward slashes, no `\\?\` prefix, no trailing slash, lower case.
fn normalized(path: &str) -> String {
    let slashed = path.trim().replace('\\', "/");
    let slashed = slashed.strip_prefix("//?/").unwrap_or(&slashed);
    let slashed = slashed.strip_prefix("file://").unwrap_or(slashed);
    slashed.trim_end_matches('/').to_lowercase()
}

/// Whether `folder` is the writer folder or inside it.
fn is_inside(folder: &str, writer: &str) -> bool {
    let folder = normalized(folder);
    !writer.is_empty()
        && (folder == writer
            || folder
                .strip_prefix(writer)
                .is_some_and(|rest| rest.starts_with('/')))
}

/// Removes every session (and its rows) that ran in `writer`. Returns how many were dropped.
pub(crate) fn drop_writer_sessions_in(batch: &mut ParsedBatch, writer: &Path) -> usize {
    let writer = normalized(&writer.to_string_lossy());
    let projects: HashSet<String> = batch
        .projects
        .iter()
        .filter(|project| is_inside(&project.repo_root, &writer))
        .map(|project| project.id.clone())
        .collect();
    let requests: HashSet<&str> = batch
        .chat_events
        .iter()
        .filter(|event| {
            event.role == noyce_core::ChatRole::User && is_writer_request(&event.content)
        })
        .map(|event| event.session_id.as_str())
        .collect();
    let mut known = dropped().lock().unwrap_or_else(PoisonError::into_inner);
    let sessions: HashSet<String> = batch
        .sessions
        .iter()
        .filter(|session| {
            projects.contains(&session.project_id)
                || known.contains(&session.id)
                || requests.contains(session.id.as_str())
        })
        .map(|session| session.id.clone())
        .collect();
    if sessions.is_empty() && known.is_empty() {
        return 0;
    }
    let before = batch.sessions.len();
    batch
        .sessions
        .retain(|session| !sessions.contains(&session.id));
    let gone = |id: &String| sessions.contains(id) || known.contains(id);
    batch.chat_events.retain(|event| !gone(&event.session_id));
    batch
        .activity_events
        .retain(|event| !gone(&event.session_id));
    batch
        .usage_records
        .retain(|record| !gone(&record.session_id));
    // A project used only by dropped sessions goes too, so no empty project appears.
    let used: HashSet<&str> = batch
        .sessions
        .iter()
        .map(|session| session.project_id.as_str())
        .collect();
    batch
        .projects
        .retain(|project| !projects.contains(&project.id) || used.contains(project.id.as_str()));
    let count = before - batch.sessions.len();
    known.extend(sessions);
    count
}

/// Removes Noyce's own writer runs from a freshly parsed batch.
pub(crate) fn drop_writer_sessions(batch: &mut ParsedBatch) -> usize {
    drop_writer_sessions_in(batch, &agent_writer_folder())
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_adapters::{FileCtx, SourceAdapter, opencode::OpenCodeAdapter};

    #[test]
    fn folders_match_in_any_spelling_and_only_inside() {
        let writer = normalized(r"C:\Users\me\.noyce\agent-writer");
        assert!(is_inside(r"C:\Users\me\.noyce\agent-writer", &writer));
        assert!(is_inside("c:/users/me/.noyce/agent-writer/", &writer));
        assert!(is_inside(r"\\?\C:\Users\me\.noyce\agent-writer\x", &writer));
        assert!(!is_inside(r"C:\Users\me\.noyce\agent-writer-2", &writer));
        assert!(!is_inside(r"C:\Users\me\code\app", &writer));
    }

    #[test]
    fn opencode_runs_in_the_writer_folder_are_dropped_and_others_kept() {
        let writer = Path::new("/home/me/.noyce/agent-writer-oc-test");
        let log = |cwd: &str, id: &str| {
            format!(
                "{{\"type\":\"session\",\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"timestamp\":\"2026-12-04T10:00:00Z\"}}\n{{\"type\":\"user\",\"id\":\"u1\",\"content\":\"Write a git commit message for the changes below.\",\"timestamp\":\"2026-12-04T10:00:01Z\"}}\n{{\"type\":\"assistant\",\"id\":\"a1\",\"content\":\"Fix login retry\",\"model\":\"m\",\"timestamp\":\"2026-12-04T10:00:02Z\"}}\n"
            )
        };
        let ctx = |id: &str| FileCtx {
            source_path: format!("/logs/{id}.jsonl"),
            ..FileCtx::default()
        };
        let mut ours = OpenCodeAdapter::new().parse(
            &ctx("oc-writer"),
            log(&writer.to_string_lossy(), "oc-writer").as_bytes(),
        );
        assert!(!ours.sessions.is_empty() && !ours.chat_events.is_empty());
        assert_eq!(drop_writer_sessions_in(&mut ours, writer), 1);
        assert!(ours.sessions.is_empty());
        assert!(ours.chat_events.is_empty());
        assert!(ours.usage_records.is_empty());
        assert!(ours.projects.is_empty());

        // A later piece of the same log no longer names the folder; it is dropped by id.
        let mut later = OpenCodeAdapter::new().parse(
            &ctx("oc-writer"),
            b"{\"type\":\"assistant\",\"id\":\"a2\",\"content\":\"more\",\"timestamp\":\"2026-12-04T10:00:03Z\"}\n",
        );
        assert!(!later.sessions.is_empty());
        drop_writer_sessions_in(&mut later, writer);
        assert!(later.sessions.is_empty() && later.chat_events.is_empty());

        let mut theirs = OpenCodeAdapter::new().parse(
            &ctx("oc-user"),
            log("/home/me/code/app", "oc-user").as_bytes(),
        );
        assert_eq!(drop_writer_sessions_in(&mut theirs, writer), 0);
        assert_eq!(theirs.sessions.len(), 1);
        assert!(!theirs.chat_events.is_empty());
    }

    fn antigravity_fixture() -> Vec<u8> {
        std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/antigravity/cli-1.5.8/multiturn.jsonl"),
        )
        .expect("fixture")
    }

    fn antigravity_ctx(conversation: &str, cwd: Option<&str>) -> FileCtx {
        FileCtx {
            source_path: format!(
                "/h/.gemini/antigravity-cli/brain/{conversation}/.system_generated/logs/transcript.jsonl"
            ),
            fallback_cwd: cwd.map(str::to_owned),
            ..FileCtx::default()
        }
    }

    #[test]
    fn antigravity_print_runs_in_the_writer_folder_are_dropped_and_others_kept() {
        use noyce_adapters::antigravity::AntigravityAdapter;
        let writer = Path::new(r"C:\Users\me\.noyce\agent-writer-agy-test");
        let fixture = antigravity_fixture();

        // The folder known from Antigravity's own records.
        let mut recorded = AntigravityAdapter::new().parse(
            &antigravity_ctx(
                "00000000-0000-4000-8000-00000000a001",
                Some(r"C:\Users\me\.noyce\agent-writer-agy-test"),
            ),
            &fixture,
        );
        assert!(!recorded.sessions.is_empty() && !recorded.chat_events.is_empty());
        assert_eq!(drop_writer_sessions_in(&mut recorded, writer), 1);
        assert!(recorded.sessions.is_empty());
        assert!(recorded.chat_events.is_empty());
        assert!(recorded.usage_records.is_empty());

        // The folder named only in the transcript's own environment text.
        let mut named = String::from_utf8(fixture.clone()).expect("utf8");
        named.insert_str(
            0,
            "{\"step_index\": 100, \"source\": \"SYSTEM\", \"type\": \"USER_INPUT\", \"status\": \"DONE\", \"created_at\": \"2026-11-12T08:59:00Z\", \"content\": \"Command Working Directory: c:/users/me/.noyce/agent-writer-agy-test\"}\n",
        );
        let mut from_text = AntigravityAdapter::new().parse(
            &antigravity_ctx("00000000-0000-4000-8000-00000000a002", None),
            named.as_bytes(),
        );
        assert!(!from_text.sessions.is_empty());
        assert_eq!(drop_writer_sessions_in(&mut from_text, writer), 1);
        assert!(from_text.chat_events.is_empty());

        let mut theirs = AntigravityAdapter::new().parse(
            &antigravity_ctx(
                "00000000-0000-4000-8000-00000000a003",
                Some("/home/me/code/app"),
            ),
            &fixture,
        );
        let sessions = theirs.sessions.len();
        let events = theirs.chat_events.len();
        assert_eq!(drop_writer_sessions_in(&mut theirs, writer), 0);
        assert_eq!(theirs.sessions.len(), sessions);
        assert_eq!(theirs.chat_events.len(), events);
    }

    /// A real `agy -p` commit message run, recorded on Windows. Antigravity's transcript names
    /// no folder; its conversation summary records the run's folder as
    /// `file:///C:/Users/<user>/.noyce/agent-writer`, which ingest reads as the fallback folder.
    #[test]
    fn a_recorded_antigravity_print_run_never_reaches_the_store() {
        use noyce_adapters::antigravity::AntigravityAdapter;
        let transcript = std::fs::read(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/antigravity/cli-print/transcript.jsonl"),
        )
        .expect("fixture");
        let conversation = "d72fe053-a595-49b3-85ac-8620cdfe0547";
        let ctx = antigravity_ctx(conversation, Some("C:/Users/me/.noyce/agent-writer"));
        let mut batch = AntigravityAdapter::new().parse(&ctx, &transcript);
        assert_eq!(batch.sessions.len(), 1, "the run parses as a session");
        assert!(!batch.chat_events.is_empty());
        assert_eq!(
            drop_writer_sessions_in(&mut batch, Path::new(r"C:\Users\me\.noyce\agent-writer")),
            1
        );

        let dir = tempfile::tempdir().expect("dir");
        let mut db = noyce_store::Database::open(&dir.path().join("t.db")).expect("db");
        db.commit_batch_with_chat(
            &batch.projects,
            &batch.sessions,
            &batch.usage_records,
            &batch.activity_events,
            &batch.quota_snapshots,
            &noyce_store::SourceCheckpoint {
                file_path: ctx.source_path.clone(),
                last_read_offset: transcript.len() as u64,
                file_size: transcript.len() as u64,
                fingerprint: String::new(),
                last_ingested_at: chrono::Utc::now(),
            },
            &batch.chat_events,
        )
        .expect("commit");
        let session = format!("antigravity:{conversation}");
        assert!(
            !db.session_exists(&session).expect("lookup"),
            "no chat appears"
        );
    }

    /// The marker alone drops a run whose folder is unknown, as when a transcript is read while
    /// the agent is still running.
    #[test]
    fn a_writer_request_with_no_known_folder_is_dropped_by_its_marker() {
        use noyce_adapters::antigravity::AntigravityAdapter;
        let transcript = std::fs::read_to_string(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/antigravity/cli-print/transcript.jsonl"),
        )
        .expect("fixture");
        // The recorded run starts with the marker; the same run without it is a plain chat.
        assert!(transcript.contains(AGENT_WRITER_MARKER));
        let marked = transcript.clone();
        let transcript = transcript.replacen(&format!("{AGENT_WRITER_MARKER}\\n"), "", 1);
        assert_ne!(marked, transcript);
        let mut batch = AntigravityAdapter::new().parse(
            &antigravity_ctx("00000000-0000-4000-8000-00000000a004", None),
            marked.as_bytes(),
        );
        assert_eq!(batch.sessions.len(), 1);
        assert_eq!(
            drop_writer_sessions_in(&mut batch, Path::new("/nowhere/agent-writer")),
            1
        );
        assert!(batch.chat_events.is_empty());

        // Without the marker and without the folder, it is an ordinary chat.
        let mut plain = AntigravityAdapter::new().parse(
            &antigravity_ctx("00000000-0000-4000-8000-00000000a005", None),
            transcript.as_bytes(),
        );
        assert_eq!(
            drop_writer_sessions_in(&mut plain, Path::new("/nowhere/agent-writer")),
            0
        );
    }
}
