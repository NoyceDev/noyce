//! Reviews: what a pull request is, and a folder to read it in.

use super::engine::new_name;
use crate::integration_tools::{Apis, Tool, run_approved};
use crate::worktree_session::{self as worktrees, BaseRef, WorktreeRecord};
use noyce_core::jake::{CHANGES, EventKind, EventSource, JakeEvent};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_core::redact::redact_chat_content;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Most of the changes an agent gets to read, in bytes.
const MAX_CHANGES: usize = 1_000_000;
/// Most of one file. What is larger is generated, as a rule, and would crowd out the rest.
const MAX_FILE: usize = 100_000;

/// The pull request a run reads.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Review {
    /// The ref its commits are under, at the project's remote.
    pub head: String,
    /// The branch it goes into.
    pub base: String,
    /// Its newest commit.
    pub commit: String,
}

/// The connected service a pull request is in, and how a call names it there. `id` is
/// `owner/repo#7`, or `group/app!7` in GitLab.
pub(super) fn place(source: EventSource, id: &str) -> Result<(Tool, Value, u64), String> {
    let named = id.rsplit_once(['#', '!']);
    let named = named.and_then(|(repo, number)| Some((repo, number.parse::<u64>().ok()?)));
    let (repo, number) = named.ok_or("That is no pull request.")?;
    let (tool, args) = match source {
        EventSource::Github => (Tool::Github, json!({"repo": repo, "number": number})),
        EventSource::Gitlab => (Tool::Gitlab, json!({"project": repo, "iid": number})),
        EventSource::Bitbucket => (Tool::Bitbucket, json!({"repo": repo, "id": number})),
        _ => return Err("That is no pull request.".to_owned()),
    };
    Ok((tool, args, number))
}

/// Reads an open pull request with the person's own sign-in.
pub(super) async fn look_up(
    db: &Arc<Mutex<Database>>,
    apis: &Apis,
    source: EventSource,
    id: &str,
) -> Result<(JakeEvent, Review), String> {
    let (tool, mut args, number) = place(source, id)?;
    args["action"] = json!(match tool {
        Tool::Gitlab => "get_merge_request",
        _ => "get_pull_request",
    });
    let found = run_approved(db, DEFAULT_PROFILE_ID, tool, &args, apis).await;
    let found = found.map_err(|why| format!("The pull request could not be read. {why}"))?;
    let of = |keys: &[&str]| {
        let mut values = keys.iter().filter_map(|key| found[*key].as_str());
        values.next().unwrap_or_default().to_owned()
    };
    let state = of(&["state"]).to_ascii_lowercase();
    if !matches!(state.as_str(), "open" | "opened") {
        return Err("That pull request is not open any more.".to_owned());
    }
    let review = Review {
        head: match tool {
            Tool::Github => format!("refs/pull/{number}/head"),
            Tool::Gitlab => format!("refs/merge-requests/{number}/head"),
            _ => format!("refs/heads/{}", of(&["source_branch"])),
        },
        base: of(&["base", "target_branch", "destination_branch"]),
        commit: of(&["head_commit"]),
    };
    let at = super::watch::time(&json!(of(&["updated_at", "updated_on"])));
    let kind = EventKind::ReviewRequested;
    let mut event = super::watch::event(source, kind, id, &of(&["title"]), at);
    event.payload_redacted = redact_chat_content(&of(&["body", "description"]));
    event.url = found["url"].as_str().map(str::to_owned);
    let repo = id.rsplit_once(['#', '!']).map(|it| it.0);
    event.repo = match source {
        EventSource::Gitlab => event.url.as_deref().map(super::gitlab::place),
        EventSource::Bitbucket => repo.map(|it| format!("bitbucket.org/{it}")),
        _ => repo.map(str::to_owned),
    };
    Ok((event, review))
}

/// The changes without what is too large to read. Each file left out is named with its reason.
fn readable(diff: &str) -> String {
    let mut out = String::new();
    let mut left_out = Vec::new();
    // Every line of a file's own begins with a space or a sign, so this is always a new file.
    let diff = format!("\n{diff}");
    for file in diff.split("\ndiff --git ").skip(1) {
        let name = file.lines().next().unwrap_or_default();
        if file.len() > MAX_FILE || out.len() + file.len() > MAX_CHANGES {
            left_out.push(name);
        } else {
            out.push_str("diff --git ");
            out.push_str(file);
            out.push('\n');
        }
    }
    if !left_out.is_empty() {
        out.push_str("\n[These changed too, but are too large to show here. Name them as not reviewed, unless they are generated:]\n");
        out.push_str(&left_out.join("\n"));
        out.push('\n');
    }
    out
}

/// Makes the folder for a review: the code as it was before the pull request, and what the pull
/// request changes in a file. Its own files are never checked out, because an agent can start
/// what a project's settings name, and anybody may have written these.
pub(crate) async fn worktree(
    repo: &Path,
    session: &str,
    branch: &str,
    review: &Review,
) -> Result<WorktreeRecord, String> {
    let git = async |args: &[&str]| {
        // Nobody is there to sign in.
        let quiet = [("GIT_TERMINAL_PROMPT", "0"), ("GCM_INTERACTIVE", "never")];
        let limit = std::time::Duration::from_secs(120);
        let out = tokio::time::timeout(limit, worktrees::run_env("git", repo, args, &quiet)).await;
        let out = out.map_err(|_| "it took too long".to_owned())?;
        let out = out.map_err(|error| error.to_string())?;
        if out.ok {
            Ok(out.stdout)
        } else {
            Err(out.stderr)
        }
    };
    let (base, kept) = (&review.base, format!("refs/noyce/review/{session}"));
    let from = format!("refs/remotes/origin/{base}");
    let fetched = git(&[
        "fetch",
        "--quiet",
        "--no-tags",
        "origin",
        &format!("+{}:{kept}", review.head),
        &format!("+refs/heads/{base}:{from}"),
    ])
    .await;
    let read = async {
        fetched.map_err(|why| format!("The pull request could not be fetched: {why}"))?;
        // A number means another pull request in another copy of the repository.
        let commit = &review.commit;
        git(&["merge-base", "--is-ancestor", commit, &kept])
            .await
            .map_err(|_| {
                "This project's remote does not have that pull request as it is now.".to_owned()
            })?;
        let before = git(&["merge-base", commit, &from]).await?;
        let diff = [
            "diff",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "-U20",
        ];
        let changes = git(&[&diff[..], &[&before, commit]].concat()).await?;
        if changes.is_empty() {
            return Err("That pull request changes nothing.".to_owned());
        }
        Ok((before, changes))
    }
    .await;
    let _ = git(&["update-ref", "-d", &kept]).await;
    let (before, changes) = read?;
    let changes = readable(&changes);
    let start = BaseRef {
        branch: base,
        commit: &before,
    };
    let tree = new_name(repo, session, branch, Some(start)).await?;
    let folder = Path::new(&tree.cwd);
    let written = match crate::automation_runs::prepare_report(folder).await {
        Ok(()) => tokio::fs::write(folder.join(CHANGES), changes)
            .await
            .map_err(|error| error.to_string()),
        Err(why) => Err(why),
    };
    if let Err(why) = written {
        crate::worktree_api::abort_launch(&tree).await;
        return Err(why);
    }
    Ok(tree)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_file_does_not_crowd_out_the_others() {
        let file =
            |name: &str, line: &str| format!("diff --git a/{name} b/{name}\n@@ -1 +1 @@\n+{line}");
        let bundle = file("bundle.js", &"x".repeat(MAX_FILE));
        let small = file("cart.rs", "fn total() {}\n+diff --git is only a word here");
        let read = readable(&format!("{bundle}\n{small}"));
        assert!(read.starts_with(&small), "{read}");
        assert!(read.contains("not reviewed"));
        assert!(read.ends_with("a/bundle.js b/bundle.js\n"), "{read}");
        assert_eq!(readable(&small), small + "\n");

        let part = "y".repeat(MAX_FILE - 100);
        let many: Vec<String> = (0..20).map(|n| file(&format!("{n}.rs"), &part)).collect();
        let read = readable(&many.join("\n"));
        assert!(read.len() < MAX_CHANGES + 1_000);
        assert!(read.contains("\na/19.rs b/19.rs\n"));
    }
}
