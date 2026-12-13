//! What a finished bot run changed, and its draft pull request.
//!
//! When a bot run finishes, Noyce (not the agent) lists the files it changed. When the
//! request asked for a pull request, or the bot always opens one, Noyce commits what is
//! left, pushes only the run's own branch and opens a draft pull request against the branch
//! the worktree was cut from. A follow-up in the same thread pushes to that pull request.
//! Merging always stays with people.

use crate::automation_runs::{AutomationRun, RunStatus};
use crate::bots::BotTask;
use crate::worktree_session as wt;
use noyce_store::Database;
use std::{path::Path, sync::Arc};
use tokio::sync::Mutex;

/// Marker in [`BotTask::notified`] once the run's changes were looked at.
pub(crate) const PUBLISHED: &str = "published";
const MAX_LISTED: usize = 8;
static PUBLISHING: Mutex<()> = Mutex::const_new(());

/// Whether a finished run still waits for Noyce to look at its changes.
pub(crate) fn due(task: &BotTask, run: &AutomationRun) -> bool {
    run.status == RunStatus::Completed
        && run.launched
        && !run.request.agent.starts_with("cli:")
        && !task.notified.iter().any(|done| done == PUBLISHED)
}

/// What publishing found: a line for the answer, and the pull request when there is one.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Published {
    pub outcome: Option<String>,
    pub pr_url: Option<String>,
}

/// Looks at every finished bot run's changes once, opening or updating pull requests.
pub(crate) async fn publish_tick(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let Ok(_one) = PUBLISHING.try_lock() else {
        return Ok(());
    };
    struct DuePublish {
        profile_id: String,
        task_id: String,
        task: BotTask,
        worktree_key: String,
        summary: String,
        profile_name: String,
    }
    let due: Vec<DuePublish> = {
        let guard = db.lock().await;
        let runs = crate::automation_runs::load(&guard)?;
        let mut items = Vec::new();
        for profile_id in crate::bots::all_profile_ids(&guard) {
            let tasks: Vec<BotTask> =
                crate::bots::load_json_for_profile(&guard, &profile_id, crate::bots::INBOX_KEY)?;
            let profile_name = crate::profiles::profile_display_name(&guard, &profile_id);
            for task in tasks {
                let Some(run) = runs
                    .iter()
                    .find(|run| Some(run.id.as_str()) == task.run_id.as_deref())
                else {
                    continue;
                };
                if !due(&task, run) {
                    continue;
                }
                let summary = crate::bot_inbound::run_answer(&guard, run).unwrap_or_default();
                items.push(DuePublish {
                    profile_id: profile_id.clone(),
                    task_id: task.id.clone(),
                    task,
                    worktree_key: crate::automation_runs::worktree_key(&runs, run),
                    summary,
                    profile_name: profile_name.clone(),
                });
            }
        }
        items
    };
    for item in due {
        let published = match wt::load_record(&wt::managed_root(), &item.worktree_key) {
            Some(record) => {
                publish_for_profile(
                    &record,
                    &item.task,
                    &item.summary,
                    "gh",
                    &item.profile_id,
                    &item.profile_name,
                )
                .await
            }
            None => Published {
                outcome: item.task.wants_pr.then(|| {
                    "Could not open a pull request: the project folder is not a Git repository, so the run had no branch of its own.".to_owned()
                }),
                pr_url: None,
            },
        };
        let guard = db.lock().await;
        let mut tasks: Vec<BotTask> =
            crate::bots::load_json_for_profile(&guard, &item.profile_id, crate::bots::INBOX_KEY)?;
        if let Some(task) = tasks.iter_mut().find(|task| task.id == item.task_id) {
            task.outcome = published.outcome;
            if let Some(url) = published.pr_url {
                task.pr_number = pr_number(&url);
                task.pr_url = Some(url);
            }
            task.notified.push(PUBLISHED.to_owned());
            crate::bots::save_json_for_profile(
                &guard,
                &item.profile_id,
                crate::bots::INBOX_KEY,
                &tasks,
            )?;
        }
    }
    Ok(())
}

/// Lists the run's changes and, when wanted, commits, pushes and opens or updates the PR.
/// `gh` is the GitHub CLI to use; tests pass one that does not exist.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn publish(
    record: &wt::WorktreeRecord,
    task: &BotTask,
    summary: &str,
    gh: &str,
) -> Published {
    publish_for_profile(
        record,
        task,
        summary,
        gh,
        noyce_core::profiles::DEFAULT_PROFILE_ID,
        noyce_core::profiles::DEFAULT_PROFILE_NAME,
    )
    .await
}

/// [`publish`] scoped strictly to `profile_id` (fail closed).
pub(crate) async fn publish_for_profile(
    record: &wt::WorktreeRecord,
    task: &BotTask,
    summary: &str,
    gh: &str,
    profile_id: &str,
    profile_name: &str,
) -> Published {
    let files = match changed_files(record).await {
        Ok(files) => files,
        Err(error) => {
            return Published {
                outcome: Some(format!("Could not list the changed files: {error}.")),
                pr_url: None,
            };
        }
    };
    if files.is_empty() {
        return Published {
            outcome: task
                .wants_pr
                .then(|| "No files changed, so no pull request was opened.".to_owned()),
            pr_url: None,
        };
    }
    let listed = describe(&files);
    if !task.wants_pr {
        return Published {
            outcome: Some(format!(
                "{listed} The changes are on branch {} for the owner to review in Noyce.",
                record.branch
            )),
            pr_url: None,
        };
    }
    match push_and_open_for_profile(record, task, summary, gh, profile_id, profile_name).await {
        Ok(url) => {
            let said = if task.pr_url.as_deref() == Some(url.as_str()) {
                "Updated the pull request:"
            } else {
                "Opened a draft pull request:"
            };
            Published {
                outcome: Some(format!("{listed}\n{said} {url}")),
                pr_url: Some(url),
            }
        }
        Err(error) => Published {
            outcome: Some(format!(
                "{listed}\nCould not open a pull request: {}. The changes are kept on branch {}.",
                error.trim_end_matches('.'),
                record.branch
            )),
            pr_url: None,
        },
    }
}

async fn git_lines(dir: &Path, args: &[&str]) -> Result<Vec<String>, String> {
    let out = wt::run("git", dir, args)
        .await
        .map_err(|error| error.to_string())?;
    if !out.ok {
        return Err(out.stderr.lines().last().unwrap_or("git failed").to_owned());
    }
    Ok(out
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(ToOwned::to_owned)
        .collect())
}

/// Files the run changed: committed since the worktree was cut, changed, or new.
pub(crate) async fn changed_files(record: &wt::WorktreeRecord) -> Result<Vec<String>, String> {
    let dir = Path::new(&record.path);
    let range = format!("{}..HEAD", record.base_commit);
    let mut files = Vec::new();
    for args in [
        &["-c", "core.quotepath=off", "diff", "--name-only", &range][..],
        &["-c", "core.quotepath=off", "diff", "--name-only", "HEAD"],
        &[
            "-c",
            "core.quotepath=off",
            "ls-files",
            "--others",
            "--exclude-standard",
        ],
    ] {
        for file in git_lines(dir, args).await? {
            if !files.contains(&file) {
                files.push(file);
            }
        }
    }
    Ok(files)
}

fn describe(files: &[String]) -> String {
    let shown: Vec<&str> = files.iter().take(MAX_LISTED).map(String::as_str).collect();
    let more = files.len().saturating_sub(MAX_LISTED);
    let tail = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    let noun = if files.len() == 1 { "file" } else { "files" };
    format!(
        "Changed {} {noun}: {}{tail}.",
        files.len(),
        shown.join(", ")
    )
}

/// The pull request title: the request itself, on one short line.
pub(crate) fn title(task: &BotTask) -> String {
    let flat = task
        .untrusted_summary
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut title: String = flat.chars().take(72).collect();
    if flat.chars().count() > 72 {
        title.push('…');
    }
    if title.is_empty() {
        format!("{}: requested change", task.bot_name)
    } else {
        title
    }
}

/// The pull request description: what the agent said it did, and who asked where.
/// `on_github` adds the hidden marker the GitHub bot skips; other hosts would show it as text.
pub(crate) fn body(task: &BotTask, summary: &str, on_github: bool) -> String {
    let summary: String = noyce_core::redact::redact_chat_content(summary.trim())
        .chars()
        .take(4000)
        .collect();
    let asked = task.origin.as_ref().map_or_else(String::new, |origin| {
        let who = if origin.user_name.is_empty() {
            origin.user_id.as_str()
        } else {
            origin.user_name.as_str()
        };
        format!(
            "Requested by @{} in {}.",
            who.trim_start_matches('@'),
            origin.place_label
        )
    });
    let text = format!(
        "{summary}\n\n{asked}\n\nOpened by the {} bot in Noyce. Review before merging.",
        task.bot_name
    );
    // On GitHub, the hidden marker keeps the bot from reading its own pull request (which
    // names the person who asked) as a new request.
    if on_github {
        format!("{}\n\n{}", text.trim(), crate::github_bot::MARKER)
    } else {
        text.trim().to_owned()
    }
}

async fn push_and_open_for_profile(
    record: &wt::WorktreeRecord,
    task: &BotTask,
    summary: &str,
    gh: &str,
    profile_id: &str,
    profile_name: &str,
) -> Result<String, String> {
    let dir = Path::new(&record.path);
    let head = git_lines(dir, &["symbolic-ref", "--short", "-q", "HEAD"])
        .await?
        .pop()
        .unwrap_or_default();
    // Only the run's own branch is ever pushed, and never the branch it was cut from.
    if head != record.branch
        || !record.branch.starts_with("automation/")
        || head == record.base_branch
    {
        return Err("the run's worktree is no longer on its own branch".into());
    }
    wt::commit_all(record)
        .await
        .map_err(|error| error.to_string())?;
    wt::git_push(dir).await.map_err(|error| error.to_string())?;
    let on_github = git_lines(dir, &["remote", "get-url", "origin"])
        .await
        .unwrap_or_default()
        .iter()
        .any(|url| url.to_lowercase().contains("github.com"));
    wt::git_open_pr_as_for_profile(
        dir,
        gh,
        Some(&title(task)),
        Some(&body(task, summary, on_github)),
        Some(&record.base_branch),
        true,
        profile_id,
        profile_name,
    )
    .await
    .map_err(|error| error.to_string())
}

/// The number at the end of a pull request link (GitHub, GitLab or Bitbucket).
pub(crate) fn pr_number(url: &str) -> Option<String> {
    let last = url.trim_end_matches('/').rsplit('/').next()?;
    (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())).then(|| last.to_owned())
}

#[cfg(test)]
#[path = "bot_publish_tests.rs"]
mod tests;
