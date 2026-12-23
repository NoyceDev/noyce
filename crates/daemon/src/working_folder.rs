//! The checkout a chat's agent works in. A chat is opened in one folder, but its agent may add a
//! Git worktree by itself and work there: the branch, the changes and the pull request a person
//! wants to see are then that worktree's, not the opened folder's.
//!
//! The chat's own record says where: the latest file it changed, worktree it added or commit it
//! made, for every agent alike. Only a worktree of the same repository counts, as Git lists it.
//! A chat on an SSH target has no such record here and keeps its folder.

use noyce_core::ledger::{StepClass, ToolStep};
use noyce_store::Database;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex as StdMutex};
use tokio::sync::Mutex;

/// The checkout each chat was last shown in, so that an action lands in the one the person sees
/// even if the agent has moved on since.
static SHOWN: LazyLock<StdMutex<HashMap<String, PathBuf>>> = LazyLock::new(StdMutex::default);

/// The folder to show for `chat`: the worktree its agent works in, else the one it was opened in.
pub(crate) async fn shown(db: &Arc<Mutex<Database>>, chat: &str) -> Result<PathBuf, &'static str> {
    let folder = find(db, chat).await?;
    if let Ok(mut shown) = SHOWN.lock() {
        shown.insert(chat.to_owned(), folder.clone());
    }
    Ok(folder)
}

/// The folder an action on `chat` changes: the one last shown.
pub(crate) async fn acted_on(
    db: &Arc<Mutex<Database>>,
    chat: &str,
) -> Result<PathBuf, &'static str> {
    let seen = SHOWN.lock().ok().and_then(|shown| shown.get(chat).cloned());
    match seen.filter(|folder| crate::ssh_host::scoped_folder().is_none() && folder.is_dir()) {
        Some(folder) => Ok(folder),
        None => shown(db, chat).await,
    }
}

/// The folder and the path in it of a file of `chat`. A name both checkouts could have is the one
/// the agent works in; a link to the other still opens.
pub(crate) async fn of_file(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    path: &str,
    changes: bool,
) -> Result<(PathBuf, String), &'static str> {
    let folder = if changes {
        acted_on(db, chat).await?
    } else {
        shown(db, chat).await?
    };
    let opened = opened_in(&*db.lock().await, chat)?;
    let named = spelled(path);
    for root in [&folder, &opened] {
        if let Some(rest) = within(&named, &spelled(&root.to_string_lossy()))
            && !rest.is_empty()
        {
            return Ok((root.clone(), rest.to_owned()));
        }
    }
    let there = |root: &Path| root.join(path.trim_start_matches('/')).exists();
    let root = if !there(&folder) && there(&opened) {
        opened
    } else {
        folder
    };
    Ok((root, path.to_owned()))
}

fn opened_in(db: &Database, chat: &str) -> Result<PathBuf, &'static str> {
    crate::workspace_files::resolve_session_workspace(db, chat)
}

async fn find(db: &Arc<Mutex<Database>>, chat: &str) -> Result<PathBuf, &'static str> {
    let (opened, steps) = {
        let db = db.lock().await;
        let opened = opened_in(&db, chat)?;
        // A worktree made through Noyce belongs to its chat.
        if crate::ssh_host::scoped_folder().is_some()
            || opened.starts_with(crate::worktree_session::managed_root())
        {
            return Ok(opened);
        }
        let steps = db
            .ledger_conversation_for_session(chat)
            .and_then(|conversation| db.ledger_checkout_steps(&conversation))
            .unwrap_or_default();
        (opened, steps)
    };
    let home = spelled(&opened.to_string_lossy());
    // Most chats never leave their folder: no need to ask Git.
    if steps
        .first()
        .is_none_or(|(step, folder)| works_at_home(step, folder.as_deref(), &home))
    {
        return Ok(opened);
    }
    let listed = crate::worktree_session::run("git", &opened, &["worktree", "list", "--porcelain"]);
    let Ok(listed) = listed.await else {
        return Ok(opened);
    };
    let trees: Vec<String> = listed
        .stdout
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(spelled)
        .collect();
    let (Some(own), Some(tree)) = (
        holding(&trees, &home),
        steps
            .iter()
            .find_map(|(step, folder)| place(step, folder.as_deref().unwrap_or(&home), &trees)),
    ) else {
        return Ok(opened);
    };
    if own == tree {
        return Ok(opened);
    }
    // A chat opened in a subfolder sees the same subfolder.
    let root = noyce_platform::executables::path_in_workspace(&opened, tree);
    let inner = root.join(within(&home, own).unwrap_or_default());
    Ok([inner, root]
        .into_iter()
        .find(|folder| folder.is_dir())
        .unwrap_or(opened))
}

/// Whether a step changed files only by names inside the folder the chat was opened in.
fn works_at_home(step: &ToolStep, folder: Option<&str>, home: &str) -> bool {
    step.class != StepClass::Shell
        && folder.is_none_or(|folder| within(&spelled(folder), home).is_some())
        && step.paths.iter().all(|path| !is_whole(&spelled(path)))
}

/// The checkout of `trees` a step worked in, when it says. `folder` is where its session ran.
fn place<'a>(step: &ToolStep, folder: &str, trees: &'a [String]) -> Option<&'a String> {
    if step.class != StepClass::Shell {
        return step.paths.iter().rev().find_map(|path| {
            let path = spelled(path);
            // The record names a file of the session's own checkout from its root.
            holding(trees, if is_whole(&path) { &path } else { folder })
        });
    }
    let command = step.command.as_deref()?;
    let named = |word: &str| {
        let word = spelled(word);
        if is_whole(&word) {
            return holding(trees, &word);
        }
        // `../shop-prices`: only its last name is sure.
        let name = word
            .starts_with(['.', '~'])
            .then(|| word.rsplit('/').next())
            .flatten()?;
        trees
            .iter()
            .find(|tree| tree.rsplit('/').next() == Some(name))
    };
    if let Some((_, added)) = command.split_once("worktree add ") {
        return split_words(added).find_map(named);
    }
    let (before, _) = command.rsplit_once(" commit")?;
    split_words(before).filter_map(named).last()
}

fn split_words(text: &str) -> impl Iterator<Item = &str> {
    text.split([' ', '\n', ';', '&', '"', '\'', '='])
        .filter(|word| !word.is_empty())
}

/// The innermost of `trees` that holds `path`: a worktree may lie inside the main folder.
fn holding<'a>(trees: &'a [String], path: &str) -> Option<&'a String> {
    let path = spelled(path);
    trees
        .iter()
        .filter(|tree| within(&path, tree).is_some())
        .max_by_key(|tree| tree.len())
}

/// What is left of `path` inside `folder`; both as [`spelled`]. Windows ignores letter case.
fn within<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let start = path.get(..folder.len())?;
    let drive = path.as_bytes().get(1) == Some(&b':');
    if folder.is_empty() || !(start == folder || drive && start.eq_ignore_ascii_case(folder)) {
        return None;
    }
    match &path[folder.len()..] {
        "" => Some(""),
        rest => rest.strip_prefix('/'),
    }
}

/// Whether a [`spelled`] path is complete, on any system.
fn is_whole(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1) == Some(&b':')
}

/// A path as agents and Git both write it: `/` between names, a WSL folder without its share.
fn spelled(path: &str) -> String {
    let path = noyce_core::wsl::unc_to_linux(path)
        .map_or_else(|| path.replace('\\', "/"), |(_, linux)| linux);
    path.trim_end_matches('/').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use noyce_core::ledger::StepOutcome;
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};
    use serde_json::json;

    struct Case {
        _home: tempfile::TempDir,
        db: Arc<Mutex<Database>>,
        chat: String,
        main: PathBuf,
        tree: PathBuf,
        calls: i64,
    }

    fn git(dir: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(out.status.success(), "{args:?}: {out:?}");
    }

    fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }

    impl Case {
        /// A chat opened in a repository's main folder, which has a second worktree.
        fn new(chat: &str) -> Self {
            let home = tempfile::tempdir().expect("home");
            let base = home.path().canonicalize().expect("base");
            let base = PathBuf::from(noyce_platform::workspaces::display_path(&base));
            let (main, tree) = (base.join("shop"), base.join("shop-prices"));
            std::fs::create_dir(&main).expect("main");
            git(&main, &["init", "-q", "-b", "main"]);
            std::fs::write(main.join("a.txt"), "one\n").expect("file");
            git(&main, &["add", "."]);
            git(&main, &["commit", "-qm", "first"]);
            git(
                &main,
                &["worktree", "add", "-q", "-b", "feat/prices", &text(&tree)],
            );
            let mut case = Self {
                _home: home,
                db: Arc::new(Mutex::new(Database::open_in_memory().expect("db"))),
                chat: chat.to_owned(),
                main,
                tree,
                calls: 0,
            };
            case.step(chat, None, StepClass::Read, &["a.txt"], None);
            case
        }

        fn step(
            &mut self,
            session: &str,
            parent: Option<&str>,
            class: StepClass,
            paths: &[&str],
            command: Option<&str>,
        ) {
            self.calls += 1;
            let at = chrono::Utc::now() + chrono::Duration::seconds(self.calls);
            let project = Project::from_origin(None, &text(&self.main), None);
            let row = Session {
                id: session.into(),
                agent: AgentId::Codex,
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
            let step = ToolStep {
                session_id: session.into(),
                call_id: format!("c{}", self.calls),
                turn_index: self.calls,
                started_at: at,
                ended_at: Some(at),
                class,
                tool_name: "tool".into(),
                paths: paths.iter().map(|path| (*path).to_owned()).collect(),
                command: command.map(str::to_owned),
                query: None,
                outcome: StepOutcome::Unknown,
                exit_code: None,
                test: None,
                error_line: None,
                todos: None,
                handle: None,
            };
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: "log".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "f".into(),
                last_ingested_at: at,
            };
            let mut db = self.db.try_lock().expect("free");
            db.commit_batch_with_ledger(
                &[project],
                &[row],
                &[],
                &[],
                &[],
                &checkpoint,
                &[],
                &[step],
            )
            .expect("commit");
            db.record_missing_session_cwd(session, &text(&self.main))
                .expect("cwd");
        }

        async fn folder(&self) -> PathBuf {
            shown(&self.db, &self.chat).await.expect("folder")
        }
    }

    #[tokio::test]
    async fn the_folder_follows_the_files_the_agent_changes() {
        let mut case = Case::new("codex:follow");
        let chat = case.chat.clone();
        assert_eq!(case.folder().await, case.main);

        let there = text(&case.tree.join("src/price.rs"));
        // Looking at another worktree is not working in it.
        case.step(&chat, None, StepClass::Read, &[&there], None);
        assert_eq!(case.folder().await, case.main);
        case.step(&chat, None, StepClass::Edit, &[&there], None);
        assert_eq!(case.folder().await, case.tree);

        // A file of no worktree says nothing, and a helper's own worktree is not the chat's.
        case.step(
            &chat,
            None,
            StepClass::Write,
            &["/elsewhere/notes.md"],
            None,
        );
        case.step(
            "codex:helper",
            Some(&chat),
            StepClass::Edit,
            &["a.txt"],
            None,
        );
        assert_eq!(case.folder().await, case.tree);

        case.step(&chat, None, StepClass::Edit, &["a.txt"], None);
        assert_eq!(case.folder().await, case.main);
    }

    #[tokio::test]
    async fn commands_that_add_a_worktree_or_commit_in_one_count_too() {
        let mut case = Case::new("codex:commands");
        let chat = case.chat.clone();
        let (main, tree) = (text(&case.main), text(&case.tree));
        let run = |case: &mut Case, command: &str| {
            case.step(&chat, None, StepClass::Shell, &[], Some(command));
        };
        run(
            &mut case,
            "git fetch && git worktree add ../shop-prices -b feat/prices origin/shop",
        );
        assert_eq!(case.folder().await, case.tree);
        run(
            &mut case,
            &format!("cd {main} && git commit -m 'fix prices'"),
        );
        assert_eq!(case.folder().await, case.main);
        run(
            &mut case,
            &format!("git -C \"{tree}\" commit -m 'main prices'"),
        );
        assert_eq!(case.folder().await, case.tree);
        // It does not say where.
        run(&mut case, "git commit --amend --no-edit");
        assert_eq!(case.folder().await, case.tree);

        git(&case.main, &["worktree", "remove", "--force", &tree]);
        assert_eq!(case.folder().await, case.main, "the worktree is gone");
    }

    #[tokio::test]
    async fn branch_and_changes_are_the_worktrees_and_an_action_lands_where_it_was_shown() {
        let mut case = Case::new("codex:shown");
        let chat = case.chat.clone();
        std::fs::write(case.tree.join("a.txt"), "two\n").expect("change");
        let there = text(&case.tree.join("a.txt"));
        case.step(&chat, None, StepClass::Edit, &[&there], None);

        let ask = |kind: &str| json!({"type": kind, "session_id": chat, "path": "a.txt"});
        let changes = crate::worktree_api::remote_command(&case.db, &ask("session_changes")).await;
        assert_eq!(changes["git_branch"]["name"], "feat/prices", "{changes}");
        assert_eq!(changes["files"][0]["path"], "a.txt");
        assert_eq!(changes["works_in"], "shop-prices");
        let file = crate::workspace_files::remote_command(&case.db, &ask("repo_file"), false).await;
        assert_eq!(file["content"], "two\n", "{file}");

        let main = text(&case.main);
        let draft = json!({"type": "pr_loop_draft", "session_id": chat, "workspace": main});
        let draft = crate::pr_loop::remote_command(&case.db, &draft).await;
        assert!(draft.to_string().contains("prices"), "{draft}");

        // The agent moves on while the person still looks at the worktree.
        std::fs::write(case.main.join("a.txt"), "three\n").expect("change");
        case.step(&chat, None, StepClass::Edit, &["a.txt"], None);
        let staged = crate::worktree_api::remote_command(
            &case.db,
            &json!({"type": "git_stage", "session_id": chat, "path": "a.txt"}),
        )
        .await;
        assert_eq!(staged["type"], "git_action_ack", "{staged}");
        let is_staged = |dir: &Path| {
            let out = std::process::Command::new("git")
                .args(["diff", "--cached", "--name-only"])
                .current_dir(dir)
                .output()
                .expect("git");
            !out.stdout.is_empty()
        };
        assert!(is_staged(&case.tree) && !is_staged(&case.main));

        let changes = crate::worktree_api::remote_command(&case.db, &ask("session_changes")).await;
        assert_eq!(changes["git_branch"]["name"], "main");
        assert!(changes["works_in"].is_null());
        // A file named by its whole path opens from the worktree it is in.
        let file = crate::workspace_files::remote_command(
            &case.db,
            &json!({"type": "repo_file", "session_id": chat, "path": text(&case.main.join("a.txt"))}),
            false,
        )
        .await;
        assert_eq!(file["content"], "three\n", "{file}");
    }
}
