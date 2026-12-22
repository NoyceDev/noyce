//! Names a chat's files from its repository, so a file has one name in the chat's record whether
//! an agent wrote its whole path, a relative one, or worked in a subfolder.

use noyce_core::{Session, ledger::ToolStep};
use noyce_store::Database;
use std::collections::HashMap;
use std::path::Path;

/// Rewrites step paths inside the chat's checkout to repository-relative ones. A file of another
/// checkout (a second worktree, another repository) keeps its whole path: the next agent must not
/// open the wrong copy. A subagent's files are named from the checkout of the chat it works for.
pub(crate) fn relative_to_checkout(
    db: &Database,
    steps: &mut [ToolStep],
    sessions: &[Session],
    cwds: &[(String, String)],
) {
    let folder_of = |session: &str| {
        db.session_folder(session).ok().flatten().or_else(|| {
            let seen = cwds.iter().find(|(id, _)| id == session)?;
            Some(seen.1.clone())
        })
    };
    let mut roots: HashMap<String, Option<(String, String)>> = HashMap::new();
    for step in steps.iter_mut().filter(|step| !step.paths.is_empty()) {
        let roots = roots.entry(step.session_id.clone()).or_insert_with(|| {
            let folder = folder_of(&step.session_id)?;
            let chat = sessions
                .iter()
                .find(|session| session.id == step.session_id)
                .and_then(|session| folder_of(session.parent_session_id.as_deref()?))
                .unwrap_or_else(|| folder.clone());
            let root = Path::new(&chat)
                .ancestors()
                .find(|dir| dir.is_absolute() && dir.join(".git").exists())
                .map_or_else(|| chat.clone(), |dir| dir.to_string_lossy().into_owned());
            Some((spelled(&folder), spelled(&root)))
        });
        if let Some((folder, root)) = roots {
            for path in &mut step.paths {
                *path = relative(path, folder, root);
            }
        }
    }
}

/// A folder as agents' own logs spell it: `/` separators, and a WSL folder without its share.
fn spelled(folder: &str) -> String {
    let linux = noyce_core::wsl::unc_to_linux(folder).map(|(_, linux)| linux);
    let folder = linux.unwrap_or_else(|| folder.replace('\\', "/"));
    folder.trim_end_matches('/').to_owned()
}

fn relative(path: &str, folder: &str, root: &str) -> String {
    let path = &noyce_core::wsl::unc_to_linux(path).map_or_else(|| path.to_owned(), |(_, p)| p);
    let drive = path.as_bytes().get(1) == Some(&b':');
    let whole = if drive || path.starts_with(['/', '~']) {
        path.to_owned()
    } else {
        format!("{folder}/{path}")
    };
    // Windows paths differ in letter case between agents.
    let inside = whole
        .get(..root.len())
        .is_some_and(|start| start == root || (drive && start.eq_ignore_ascii_case(root)));
    match whole
        .get(root.len()..)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        Some(rest) if inside && !rest.is_empty() => rest.to_owned(),
        _ => whole,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::{Project, SessionState, Surface};

    fn edited(db: &Database, session: &Session, path: &str, cwd: &str) -> String {
        let at = chrono::Utc::now();
        let mut steps = [ToolStep {
            session_id: session.id.clone(),
            call_id: "c".into(),
            turn_index: 0,
            started_at: at,
            ended_at: None,
            class: noyce_core::ledger::StepClass::Edit,
            tool_name: "Edit".into(),
            paths: vec![path.into()],
            command: None,
            query: None,
            outcome: StepOutcome::Unknown,
            exit_code: None,
            test: None,
            error_line: None,
            todos: None,
            handle: None,
        }];
        let cwds = [(session.id.clone(), cwd.to_owned())];
        relative_to_checkout(db, &mut steps, std::slice::from_ref(session), &cwds);
        steps[0].paths[0].clone()
    }

    #[test]
    fn a_subagents_own_worktree_is_not_mistaken_for_the_chats() {
        let home = tempfile::tempdir().expect("home");
        let folder = |name: &str| {
            let path = home.path().join(name);
            std::fs::create_dir_all(path.join(".git")).expect("checkout");
            path.to_string_lossy().replace('\\', "/")
        };
        let (main, worktree) = (folder("main"), folder("worktree"));
        let mut db = Database::open_in_memory().expect("database");
        let project = Project::from_origin(None, &main, None);
        let at = chrono::Utc::now();
        let session = |id: &str, parent: Option<&str>| Session {
            id: id.into(),
            agent: AgentId::ClaudeCode,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: parent.map(str::to_owned),
            model: None,
            title: None,
            state: SessionState::Idle,
            pid: None,
            started_at: at,
            last_event_at: at,
        };
        let (chat, helper) = (session("p", None), session("s", Some("p")));
        db.commit_batch(
            std::slice::from_ref(&project),
            &[chat.clone(), helper.clone()],
            &[],
            &[],
            &[],
            &noyce_store::SourceCheckpoint {
                file_path: "x".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: String::new(),
                last_ingested_at: at,
            },
        )
        .expect("sessions");
        db.record_session_cwd("p", &main).expect("folder");
        assert_eq!(edited(&db, &chat, "a.rs", &main), "a.rs");
        assert_eq!(edited(&db, &helper, &format!("{main}/a.rs"), &main), "a.rs");
        let elsewhere = format!("{worktree}/a.rs");
        assert_eq!(edited(&db, &helper, "a.rs", &worktree), elsewhere);
        // A Windows folder read on another system has no parents there to look through.
        assert_eq!(
            edited(&db, &session("w", None), "C:/repo/a.rs", r"C:\repo"),
            "a.rs"
        );
    }
    use crate::{DiscoveredFile, ListedSizes, PassReport, antigravity, ingest_file_list};
    use noyce_core::{AgentId, ledger::StepOutcome};

    /// A chat's log grows a line at a time and every pass reads only what is new, with a parser
    /// that remembers nothing: each call still ends with its result, once.
    #[test]
    fn a_growing_log_records_each_call_once_with_its_result() {
        let native = "019b4000-0000-7000-8000-000000000001";
        let agy = "aaaaaaaa-1111-4222-8333-444444444444";
        let claude = "11111111-2222-4333-8444-555555555555";
        for (agent, fixture, log, session, calls, edited) in [
            (
                AgentId::ClaudeCode,
                "claude-code/2026-12-ledger/session.jsonl",
                format!("projects/x/{claude}.jsonl"),
                format!("claude-code:{claude}"),
                10,
                "shop/src/cart.rs",
            ),
            (
                AgentId::Codex,
                "codex/2026-12-ledger/rollout.jsonl",
                format!("sessions/rollout-2026-12-22T09-00-00-{native}.jsonl"),
                format!("codex:{native}"),
                15,
                "shop/src/cart.py",
            ),
            (
                AgentId::Antigravity,
                "antigravity/2026-12-ledger/transcript.jsonl",
                format!("antigravity-cli/brain/{agy}/.system_generated/logs/transcript.jsonl"),
                format!("antigravity:{agy}"),
                8,
                "shop/src/cart.ts",
            ),
        ] {
            let home = tempfile::tempdir().expect("home");
            let shop = home.path().join("shop");
            // The chat works in a subfolder of its checkout.
            std::fs::create_dir_all(home.path().join(".git")).expect("checkout");
            let shop = shop.to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../fixtures")
                    .join(fixture),
            )
            .expect("fixture")
            .replace("/workspace/shop", &shop)
            // Later than the moment this database began to record.
            .replace("2026-12-22T09", "2099-12-22T09");
            let path = home.path().join(log);
            std::fs::create_dir_all(path.parent().expect("folder")).expect("folder");
            let files = [DiscoveredFile {
                agent,
                path: path.clone(),
            }];
            let mut db = Database::open_in_memory().expect("database");
            let pass = |db: &mut Database| {
                ingest_file_list(
                    db,
                    &antigravity::Catalog::default(),
                    &files,
                    &ListedSizes::new(),
                    false,
                    &mut PassReport::default(),
                )
                .expect("pass");
            };
            let mut so_far = String::new();
            for line in text.lines() {
                so_far.push_str(line);
                so_far.push('\n');
                std::fs::write(&path, &so_far).expect("log");
                pass(&mut db);
                if agent == AgentId::Antigravity {
                    // The log never names the workspace; Noyce learns it elsewhere.
                    db.record_session_cwd(&session, &shop).expect("folder");
                }
            }
            let steps = db.ledger_steps(&session).expect("steps");
            assert_eq!(steps.len(), calls, "{agent:?}: {steps:#?}");
            assert!(steps.iter().all(|s| s.ended_at.is_some()), "{agent:?}");
            assert!(steps.iter().any(|s| s.outcome == StepOutcome::Failed));
            assert!(
                steps.iter().any(|s| s.paths.iter().any(|p| p == edited)),
                "{agent:?}: {:?}",
                steps.iter().map(|s| &s.paths).collect::<Vec<_>>()
            );
            assert!(
                db.ledger_open_steps(&path.to_string_lossy())
                    .expect("open")
                    .is_empty()
            );
        }
    }

    #[test]
    fn files_are_named_from_the_checkout_they_are_in() {
        assert_eq!(relative("/r/src/a.rs", "/r", "/r"), "src/a.rs");
        assert_eq!(relative("a.rs", "/r/src", "/r"), "src/a.rs");
        assert_eq!(relative("/r-other/a.rs", "/r", "/r"), "/r-other/a.rs");
        assert_eq!(relative("c:/R/a.rs", "C:/r", "C:/r"), "a.rs");
        assert_eq!(relative("/tmp/x", "/r", "/r"), "/tmp/x");
        assert_eq!(
            relative(
                "//wsl.localhost/Ubuntu/home/a/x/b.rs",
                "/home/a/x",
                "/home/a/x"
            ),
            "b.rs"
        );
        assert_eq!(spelled(r"C:\repo\"), "C:/repo");
        assert_eq!(spelled(r"\\wsl.localhost\Ubuntu\home\a\x"), "/home/a/x");
    }
}
