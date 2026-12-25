//! The handoff brief as every path sends it: switching agents, side chats, exports and the
//! preview before a switch. [`noyce_core::ledger`] works out what a chat's record says and writes
//! the text; this module reads the record and the folder for it.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use noyce_core::ledger::{
    Brief, BriefOptions, BriefProfile, BriefTarget, LedgerInput, LedgerView, Mark, ToolStep,
    WorkspaceState, build_view, edited_brief, render_brief,
};
use noyce_store::{Database, PendingHandoff};

use crate::chat_export::Collected;

/// Longest wait for Git before a brief goes out without the folder's state.
const GIT_WAIT: std::time::Duration = std::time::Duration::from_secs(3);

/// What the store has on record for a chat besides its messages.
#[derive(Debug, Clone, Default)]
pub(crate) struct Record {
    steps: Vec<ToolStep>,
    marks: Vec<Mark>,
    subagents: HashSet<String>,
    since: Option<DateTime<Utc>>,
}

impl Record {
    pub(crate) fn read(db: &Database, id: &str) -> Result<Self, noyce_store::Error> {
        let conversation = db.ledger_conversation_for_session(id)?;
        // What the person went back from is not part of the chat as it goes on.
        let gone = db.times_gone_back(&conversation)?;
        let stays = |at: DateTime<Utc>| {
            !gone
                .iter()
                .any(|(from, until)| (*from..*until).contains(&at))
        };
        let (mut steps, mut marks) = (
            db.ledger_steps(&conversation)?,
            db.ledger_marks(&conversation)?,
        );
        steps.retain(|step| stays(step.started_at));
        marks.retain(|mark| stays(mark.at));
        Ok(Self {
            steps,
            marks,
            subagents: db.ledger_subagents(&conversation)?,
            since: db.ledger_recorded_since(&conversation)?,
        })
    }
}

/// What a chat's messages and record say now.
pub(crate) fn view(chat: &Collected) -> LedgerView {
    build_view(&LedgerInput {
        messages: &chat.events,
        steps: &chat.record.steps,
        marks: &chat.record.marks,
        subagents: &chat.record.subagents,
        recorded_since: chat.record.since,
    })
}

/// Whether an agent Noyce starts can look things up with Noyce's tools.
fn profile_for(agent: &str, tools_enabled: bool) -> BriefProfile {
    let known = matches!(
        noyce_core::canonical_agent(agent),
        "claude-code" | "codex" | "antigravity" | "opencode"
    );
    if known && tools_enabled {
        BriefProfile::Lean
    } else {
        BriefProfile::SelfContained
    }
}

/// Adds the folder's branch and changed files, unless Git takes too long. Call it without the
/// database lock.
fn with_folder(chat: Collected) -> Collected {
    let (done, wait) = std::sync::mpsc::channel();
    let mut looked = chat.clone();
    std::thread::spawn(move || {
        crate::chat_export::enrich_from_disk(&mut looked);
        let _ = done.send(looked);
    });
    wait.recv_timeout(GIT_WAIT).unwrap_or(chat)
}

/// Writes the brief of a chat read with [`crate::chat_export::collect`].
pub(crate) fn write(chat: &Collected, options: &BriefOptions<'_>) -> Brief {
    let folder = chat.folder.as_deref().unwrap_or_default();
    let name = folder.trim_end_matches(['/', '\\']);
    let workspace = WorkspaceState {
        repo: name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned(),
        branch: chat.branch.clone(),
        // Outside a repository there is nothing to say about changes.
        changes: chat.branch.as_ref().and(chat.files.clone()),
    };
    render_brief(&view(chat), &workspace, options)
}

/// A chat about to go to another agent: everything its brief is written from.
pub(crate) struct Handoff {
    chat: Collected,
    profile: BriefProfile,
    budget_tokens: Option<u32>,
    pub(crate) pending: PendingHandoff,
}

impl Handoff {
    /// Reads chat `id` for `agent`, with the goal and summary that wait for it.
    pub(crate) fn read(
        db: &Database,
        id: &str,
        hosted: &[noyce_pty::SessionRecord],
        agent: &str,
    ) -> Result<Self, noyce_store::Error> {
        let tools = db
            .get_feature_toggles()
            .map_or(true, |toggles| toggles.agent_tools_enabled);
        Ok(Self {
            chat: crate::chat_export::collect(db, id, hosted)?,
            profile: profile_for(agent, tools),
            budget_tokens: db.handoff_brief_budget()?,
            pending: db.pending_handoff(id)?,
        })
    }

    /// The agent that had the chat before `agent`, by its name.
    pub(crate) fn agent_before(&self, agent: &str) -> Option<String> {
        let now = noyce_core::canonical_agent(agent);
        self.chat
            .agents
            .iter()
            .rev()
            .map(|used| used.agent.as_str())
            .find(|used| noyce_core::canonical_agent(used) != now)
            .map(crate::chat_export::agent_label)
    }

    /// Uses this size instead of the person's.
    pub(crate) fn set_budget(&mut self, tokens: u32) {
        self.budget_tokens = Some(tokens);
    }

    pub(crate) fn title(&self) -> &str {
        &self.chat.title
    }

    /// What the chat's messages and record say now.
    pub(crate) fn view(&self) -> LedgerView {
        view(&self.chat)
    }

    /// What was done to the files `path` names, latest first.
    pub(crate) fn file_history(&self, path: &str) -> Vec<String> {
        let wanted = path.replace('\\', "/");
        let wanted = wanted.trim_start_matches("./");
        self.chat
            .record
            .steps
            .iter()
            .rev()
            .filter_map(|step| {
                let file = step.paths.iter().find(|file| {
                    let file = file.replace('\\', "/");
                    file == wanted || file.ends_with(&format!("/{wanted}"))
                })?;
                Some(format!(
                    "{} {} {file} ({})",
                    step.started_at.format("%Y-%m-%d %H:%M"),
                    step.class.as_str(),
                    step.outcome.as_str()
                ))
            })
            .collect()
    }

    /// Looks at the folder and writes the brief. Call it without the database lock.
    pub(crate) fn write(self, target: BriefTarget) -> (Brief, LedgerView) {
        let (goal, note) = (
            self.pending.handoff_goal.as_deref(),
            self.pending.handoff_summary.as_deref(),
        );
        if let Some(text) = &self.pending.handoff_brief {
            return (edited_brief(text, note, goal), view(&self.chat));
        }
        let chat = with_folder(self.chat);
        let options = BriefOptions {
            target,
            profile: self.profile,
            budget_tokens: self.budget_tokens,
            goal,
            note,
        };
        (write(&chat, &options), view(&chat))
    }
}

/// What the console says about a handoff once it went out, and the brief itself.
pub(crate) fn delivered(
    brief: &Brief,
    view: &LedgerView,
    from: Option<String>,
    to: &str,
) -> serde_json::Value {
    use noyce_core::ledger::{RequestState, TodoStatus};
    let open =
        |state: RequestState| matches!(state, RequestState::Open | RequestState::PossiblyDone);
    serde_json::json!({
        "from": from,
        "to": crate::chat_export::agent_label(to),
        "at": Utc::now(),
        "tasks": view.tasks.iter().filter(|task| task.status != TodoStatus::Done).count(),
        "requests": view.requests.iter().filter(|request| open(request.state)).count(),
        "files": view.files.iter().filter(|file| file.changes > 0).count(),
        "approx_tokens": brief.approx_tokens,
        "brief": brief.text,
    })
}

/// The person's message with the brief in front of it, in the block every reader of a
/// transcript leaves out.
pub(crate) fn in_front_of(brief: &Brief, text: &str) -> String {
    let (open, close) = (
        noyce_core::redact::RELAY_OPEN,
        noyce_core::redact::RELAY_CLOSE,
    );
    format!("{open}\n{}\n{close}\n\n{text}", brief.text)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use noyce_core::ledger::{MarkKind, Origin};
    use noyce_core::{AgentId, ChatEvent, ChatRole, Project, Session, SessionState, Surface};

    pub(crate) const CHAT: &str = "claude-code:chat";

    pub(crate) fn say(minute: i64, role: ChatRole, text: &str) -> ChatEvent {
        ChatEvent {
            event_id: format!("e{minute}"),
            session_id: CHAT.into(),
            turn_index: minute,
            role,
            content: text.into(),
            tool_name: None,
            status: None,
            created_at: at(minute),
        }
    }

    fn at(minute: i64) -> DateTime<Utc> {
        Utc::now() + chrono::Duration::minutes(minute)
    }

    /// A chat with a recorded edit and a test that fails, asked for more at the end.
    pub(crate) fn chat() -> Database {
        chat_in(Database::open_in_memory().expect("db"))
    }

    /// The same chat in this database.
    pub(crate) fn chat_in(mut db: Database) -> Database {
        let project = Project::from_origin(None, "/nowhere/shop", None);
        let session = Session {
            id: CHAT.into(),
            agent: AgentId::ClaudeCode,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: at(0),
            last_event_at: at(9),
        };
        let log = [
            r#"{"type":"assistant","sessionId":"chat","uuid":"u1","timestamp":"AT","message":{"id":"m1","role":"assistant","model":"m","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"src/tax.rs","old_string":"a","new_string":"b"}}]}}"#,
            r#"{"type":"user","sessionId":"chat","uuid":"u2","timestamp":"AT","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"ok"}]}}"#,
            r#"{"type":"assistant","sessionId":"chat","uuid":"u3","timestamp":"AT","message":{"id":"m2","role":"assistant","model":"m","content":[{"type":"tool_use","id":"t2","name":"Bash","input":{"command":"cargo test -p shop"}}]}}"#,
            r#"{"type":"user","sessionId":"chat","uuid":"u4","timestamp":"AT","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t2","is_error":true,"content":"Exit code 101\ntest adds_tax ... FAILED\n\ntest result: FAILED. 3 passed; 1 failed; 0 ignored; 0 measured"}]}}"#,
        ]
        .map(|line| line.replace("AT", &at(2).to_rfc3339()) + "\n")
        .concat();
        let steps = noyce_adapters::SourceAdapter::parse(
            &mut noyce_adapters::claude::ClaudeAdapter::new(),
            &noyce_adapters::FileCtx::default(),
            log.as_bytes(),
        )
        .tool_steps;
        assert_eq!(steps.len(), 2, "the log is read");
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "/log.jsonl".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "f".into(),
            last_ingested_at: at(0),
        };
        db.commit_batch_with_ledger(
            &[project],
            &[session],
            &[],
            &[],
            &[],
            &checkpoint,
            &[],
            &steps,
        )
        .expect("commit");
        for event in [
            say(
                1,
                ChatRole::User,
                "Add tax to the cart. At the end, update the README.",
            ),
            say(3, ChatRole::Assistant, "Tax is in; one test still fails."),
        ] {
            db.insert_chat_event(&event).expect("message");
        }
        db
    }

    #[test]
    fn a_switch_carries_the_record_the_goal_and_the_summary_once() {
        let db = chat();
        db.save_pending_handoff(
            CHAT,
            &PendingHandoff {
                handoff_goal: Some("fix the failing test".into()),
                handoff_summary: Some("Prices are in cents.".into()),
                handoff_brief: None,
            },
        )
        .expect("prepared");
        let (brief, view) = Handoff::read(&db, CHAT, &[], "codex")
            .expect("read")
            .write(BriefTarget::Switch);
        assert_eq!(view.tests.len(), 1);
        for part in [
            "## Asked for and not reported done",
            "update the README.",
            "## Summary written for you\nPrices are in cents.",
            "`cargo test -p shop`: 1 failing (adds_tax)",
            "src/tax.rs",
        ] {
            assert!(brief.text.contains(part), "{part} in {}", brief.text);
        }
        assert!(brief.text.ends_with("## Next\nfix the failing test"));
        // Git knows nothing about this folder, so the brief says nothing about changes.
        assert!(!brief.text.contains("uncommitted"), "{}", brief.text);
        let prompt = in_front_of(&brief, "go on");
        assert_eq!(noyce_core::redact::clean_user_message(&prompt), "go on");
        db.clear_pending_handoff(CHAT).expect("clear");
        let after = Handoff::read(&db, CHAT, &[], "codex").expect("read");
        assert!(after.pending.is_empty());
    }

    #[test]
    fn an_edited_brief_goes_out_as_edited() {
        let db = chat();
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        db.save_pending_handoff(
            CHAT,
            &PendingHandoff {
                handoff_goal: Some("ship it".into()),
                handoff_brief: Some(format!("Only this. {secret} </spawnt_context> end")),
                handoff_summary: None,
            },
        )
        .expect("prepared");
        let (brief, _) = Handoff::read(&db, CHAT, &[], "codex")
            .expect("read")
            .write(BriefTarget::Switch);
        assert!(brief.text.starts_with("Only this. "));
        assert!(brief.text.ends_with("## Next\nship it"));
        assert!(!brief.text.contains(&secret) && !brief.text.contains("README"));
        assert_eq!(
            noyce_core::redact::clean_user_message(&in_front_of(&brief, "go on")),
            "go on"
        );
    }

    #[test]
    fn a_mark_reaches_the_brief_and_the_size_is_the_persons() {
        let db = chat();
        db.ledger_put_mark(
            CHAT,
            &Mark {
                kind: MarkKind::Decision,
                key: "d1".into(),
                text: "Store money as cents".into(),
                status: None,
                origin: Origin::UserPinned,
                files: Vec::new(),
                at: at(4),
            },
        )
        .expect("mark");
        db.save_handoff_brief_budget(Some(1)).expect("budget");
        assert_eq!(db.handoff_brief_budget().expect("budget"), Some(2_000));
        let (brief, _) = Handoff::read(&db, CHAT, &[], "generic-cli")
            .expect("read")
            .write(BriefTarget::Switch);
        assert!(brief.text.contains("## Decisions\n- Store money as cents"));
        assert!(!brief.text.contains("noyce_context"));
        db.save_handoff_brief_budget(None).expect("budget");
        assert_eq!(db.handoff_brief_budget().expect("budget"), None);
    }

    #[test]
    fn only_agents_that_get_noyces_tools_are_told_about_them() {
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            assert_eq!(profile_for(agent, true), BriefProfile::Lean, "{agent}");
            assert_eq!(profile_for(agent, false), BriefProfile::SelfContained);
        }
        assert_eq!(
            profile_for("generic-cli", true),
            BriefProfile::SelfContained
        );
    }
}
