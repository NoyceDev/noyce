//! GitHub intake for bots and pull request triggers, by polling (Noyce has no public URL).
//!
//! Requests: new issue and pull request comments (and new issue bodies) in watched repositories
//! that mention the bot account or contain the bot's phrase. Replies are issue comments carrying
//! a hidden marker so the bot never answers itself. Triggers: pull request opened, review
//! requested from the signed-in account, and failed checks start their scheduled tasks.

use crate::bot_inbound::{Creds, Endpoints, Inbound, Intake};
use crate::bots::{BotConnector, BotOrigin, ConnectorKind};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Hidden marker on every comment the bot posts.
pub(crate) const MARKER: &str = "<!-- noyce-bot -->";
const CURSOR_KEY: &str = "bot_github_cursor";
const TRIGGER_CURSOR_KEY: &str = "bot_trigger_cursor";
/// Seconds between pull request trigger checks.
pub(crate) const TRIGGER_POLL_SECS: u64 = 120;

/// How long the GitHub CLI may take to say its token. Every bot waits for this answer before it
/// shows how it connects, so a `gh` that hangs must not take the two minutes a command may run.
const TOKEN_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

/// The GitHub CLI's token for github.com, if `gh auth login` was done.
pub(crate) async fn gh_cli_token() -> Option<String> {
    let home = noyce_platform::noyce_home();
    let dir = if home.is_dir() {
        home
    } else {
        std::env::temp_dir()
    };
    token_from("gh", &dir).await
}

async fn token_from(gh: &str, dir: &std::path::Path) -> Option<String> {
    let args = ["auth", "token", "--hostname", "github.com"];
    let asked = crate::worktree_session::run(gh, dir, &args);
    let out = tokio::time::timeout(TOKEN_WAIT, asked).await.ok()?.ok()?;
    let token = out.stdout.trim().to_owned();
    (out.ok && !token.is_empty()).then_some(token)
}

fn request(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: &str,
    token: &str,
) -> reqwest::RequestBuilder {
    client
        .request(method, url)
        .bearer_auth(token.trim())
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
}

fn explain(status: reqwest::StatusCode, what: &str) -> String {
    match status.as_u16() {
        401 => "GitHub rejected the sign-in.|Run gh auth login in a terminal, or paste a fresh token in the bot's setup, then choose Test.".into(),
        403 => format!("GitHub refused access to {what} (or the rate limit was reached).|Check that the account can read {what}. If you hit the rate limit, wait a few minutes or raise the check interval."),
        404 => format!("GitHub could not find {what}.|Check the repository name (owner/name) and that the signed-in account can see it."),
        code => format!("GitHub returned an error ({code}) for {what}.|Noyce retries on the next check. If it keeps failing, choose Test."),
    }
}

async fn get_json(
    client: &reqwest::Client,
    url: &str,
    token: &str,
    what: &str,
) -> Result<Value, String> {
    let response = request(client, reqwest::Method::GET, url, token)
        .send()
        .await
        .map_err(|_| "GitHub could not be reached.|Check this computer's internet connection. Noyce retries on its own.".to_owned())?;
    if !response.status().is_success() {
        return Err(explain(response.status(), what));
    }
    response.json().await.map_err(|_| {
        "GitHub sent an unexpected answer.|Noyce retries on the next check.".to_owned()
    })
}

/// The signed-in account's login.
pub(crate) async fn whoami(
    client: &reqwest::Client,
    api: &str,
    token: &str,
) -> Result<String, String> {
    let user = get_json(
        client,
        &format!("{}/user", api.trim_end_matches('/')),
        token,
        "the account",
    )
    .await?;
    user["login"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "GitHub sent no account name.|Choose Test again.".to_owned())
}

/// Posts a comment and returns its ID.
pub(crate) async fn post_comment(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    repo: &str,
    number: &str,
    text: &str,
) -> Result<u64, String> {
    let url = format!(
        "{}/repos/{repo}/issues/{number}/comments",
        api.trim_end_matches('/')
    );
    let response = request(client, reqwest::Method::POST, &url, token)
        .json(&json!({"body": format!("{text}\n\n{MARKER}")}))
        .send()
        .await
        .map_err(|_| "GitHub could not be reached.".to_owned())?;
    if !response.status().is_success() {
        let message = explain(response.status(), repo);
        return Err(message.split('|').next().unwrap_or_default().to_owned()
            + " The account needs permission to comment on issues.");
    }
    let body: Value = response.json().await.unwrap_or_default();
    Ok(body["id"].as_u64().unwrap_or_default())
}

/// Replaces the text of a comment the bot posted.
pub(crate) async fn update_comment(
    client: &reqwest::Client,
    api: &str,
    token: &str,
    repo: &str,
    id: &str,
    text: &str,
) -> Result<(), String> {
    let url = format!(
        "{}/repos/{repo}/issues/comments/{id}",
        api.trim_end_matches('/')
    );
    let response = request(client, reqwest::Method::PATCH, &url, token)
        .json(&json!({"body": format!("{text}\n\n{MARKER}")}))
        .send()
        .await
        .map_err(|_| "GitHub could not be reached.".to_owned())?;
    if !response.status().is_success() {
        let message = explain(response.status(), repo);
        return Err(message.split('|').next().unwrap_or_default().to_owned()
            + " The account needs permission to edit its comments.");
    }
    Ok(())
}

/// Removes the phrase that asked the bot; `None` when the text does not ask it.
pub(crate) fn asks_bot(text: &str, login: &str, phrase: &str) -> Option<String> {
    let lower = text.to_lowercase();
    let mention = format!("@{}", login.to_lowercase());
    let phrase = phrase.trim().to_lowercase();
    let hit = [phrase.as_str(), mention.as_str()]
        .into_iter()
        .filter(|needle| !needle.is_empty() && needle.len() > 1)
        .find_map(|needle| {
            lower
                .match_indices(needle)
                .find(|(at, _)| {
                    // A mention must not run into a longer login (@noyce vs @noyce-dev).
                    let end = at + needle.len();
                    !lower[end..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
                })
                .map(|(at, _)| (at, needle.len()))
        })?;
    let (at, len) = hit;
    let cleaned = format!("{}{}", &text[..at], &text[at + len..]);
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(if cleaned.is_empty() {
        "(asked without a question)".into()
    } else {
        cleaned
    })
}

/// A cursor time GitHub accepts in a query string: whole seconds and `Z`, so no `+` that would
/// decode as a space.
fn stamp(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

fn load_cursors(db: &Database, profile_id: &str, key: &str) -> HashMap<String, String> {
    db.get_profile_pref(profile_id, key)
        .ok()
        .flatten()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

fn save_cursors(
    db: &Database,
    profile_id: &str,
    key: &str,
    cursors: &HashMap<String, String>,
) -> Result<(), String> {
    let raw = serde_json::to_string(cursors).map_err(|e| e.to_string())?;
    db.set_profile_pref(profile_id, key, &raw)
        .map_err(|e| e.to_string())
}

fn issue_number(item: &Value) -> Option<String> {
    item["number"].as_u64().map(|n| n.to_string()).or_else(|| {
        item["issue_url"]
            .as_str()
            .and_then(|url| url.rsplit('/').next())
            .map(str::to_owned)
    })
}

/// Checks each watched repository once for new requests in the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn poll(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    configs: &[&BotConnector],
    token: &str,
) -> Result<(), String> {
    poll_for_profile(db, endpoints, creds, DEFAULT_PROFILE_ID, configs, token).await
}

/// Checks each watched repository once for new requests scoped to `profile_id`.
pub(crate) async fn poll_for_profile(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    creds: &Creds,
    profile_id: &str,
    configs: &[&BotConnector],
    token: &str,
) -> Result<(), String> {
    let client = crate::bot_inbound::http();
    let api = endpoints.github_api.trim_end_matches('/');
    let login = whoami(&client, api, token).await?;
    let started = chrono::Utc::now();
    let clean = |repo: &str| {
        repo.trim()
            .trim_start_matches("https://github.com/")
            .trim_end_matches('/')
            .to_owned()
    };
    let mut repos: Vec<String> = Vec::new();
    for config in configs {
        for repo in &config.authorized_targets {
            let repo = clean(repo);
            if !repos.iter().any(|seen| seen.eq_ignore_ascii_case(&repo)) {
                repos.push(repo);
            }
        }
    }
    for repo in &repos {
        let repo = repo.as_str();
        if repo.split('/').count() != 2 {
            return Err(format!(
                "\"{repo}\" is not a repository name.|Enter repositories as owner/name."
            ));
        }
        let cursor = load_cursors(&*db.lock().await, profile_id, CURSOR_KEY)
            .get(repo)
            .cloned();
        let Some(since) = cursor else {
            // First check: start from now, never from old history.
            let guard = db.lock().await;
            let mut cursors = load_cursors(&guard, profile_id, CURSOR_KEY);
            cursors.insert(repo.to_owned(), stamp(started));
            save_cursors(&guard, profile_id, CURSOR_KEY, &cursors)?;
            continue;
        };
        let since_at = chrono::DateTime::parse_from_rfc3339(&since)
            .map_or(started, |at| at.with_timezone(&chrono::Utc));
        let comments = get_json(
            &client,
            &format!("{api}/repos/{repo}/issues/comments?since={since}&sort=created&direction=asc&per_page=100"),
            token,
            repo,
        )
        .await?;
        let issues = get_json(
            &client,
            &format!("{api}/repos/{repo}/issues?since={since}&state=open&sort=created&direction=asc&per_page=50"),
            token,
            repo,
        )
        .await?;
        let mut found = Vec::new();
        for (kind, items) in [("comment", &comments), ("issue", &issues)] {
            for item in items.as_array().into_iter().flatten() {
                let created = item["created_at"]
                    .as_str()
                    .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok());
                // Only new posts: edits of older comments do not start work.
                if created.is_none_or(|at| {
                    at.with_timezone(&chrono::Utc) < since_at - chrono::Duration::seconds(5)
                }) {
                    continue;
                }
                let body = item["body"].as_str().unwrap_or_default();
                if body.contains(MARKER) {
                    continue;
                }
                // A bot's own phrase picks that bot; a mention of the account reaches them all.
                let watching = configs.iter().filter(|config| {
                    config
                        .authorized_targets
                        .iter()
                        .any(|target| clean(target).eq_ignore_ascii_case(repo))
                });
                let by_phrase = watching.clone().find_map(|config| {
                    let phrase = config.trigger.trim();
                    (!phrase.is_empty())
                        .then(|| asks_bot(body, "", phrase))
                        .flatten()
                        .map(|text| (text, Some(config.bot_id())))
                });
                let Some((text, bot_hint)) =
                    by_phrase.or_else(|| asks_bot(body, &login, "").map(|text| (text, None)))
                else {
                    continue;
                };
                let (Some(id), Some(number)) = (item["id"].as_u64(), issue_number(item)) else {
                    continue;
                };
                let text = if kind == "issue" {
                    format!("{}\n\n{text}", item["title"].as_str().unwrap_or_default())
                } else {
                    text
                };
                found.push(Inbound {
                    kind: ConnectorKind::Github,
                    event_id: format!("github:{kind}:{id}"),
                    origin: BotOrigin {
                        user_id: item["user"]["login"]
                            .as_str()
                            .unwrap_or_default()
                            .to_owned(),
                        user_name: format!(
                            "@{}",
                            item["user"]["login"].as_str().unwrap_or_default()
                        ),
                        place: repo.to_owned(),
                        place_label: format!("{repo}#{number}"),
                        thread: number,
                    },
                    text,
                    bot_hint,
                    posted_at: created.map(|at| at.with_timezone(&chrono::Utc)),
                    caught_up: false,
                });
            }
        }
        for inbound in found {
            let outcome = crate::bot_inbound::receive_for_profile(
                db, profile_id, endpoints, creds, inbound, None,
            )
            .await?;
            if matches!(outcome, Intake::Accepted(_)) {
                tracing::info!("github bot request staged for approval");
            }
        }
        let guard = db.lock().await;
        let mut cursors = load_cursors(&guard, profile_id, CURSOR_KEY);
        cursors.insert(
            repo.to_owned(),
            stamp(started - chrono::Duration::seconds(30)),
        );
        save_cursors(&guard, profile_id, CURSOR_KEY, &cursors)?;
    }
    Ok(())
}

/// `owner/name` from a GitHub remote URL.
pub(crate) fn repo_slug(remote: &str) -> Option<String> {
    let remote = remote.trim().trim_end_matches('/').trim_end_matches(".git");
    let rest = remote
        .strip_prefix("git@github.com:")
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))
        .or_else(|| remote.strip_prefix("https://github.com/"))
        .or_else(|| remote.strip_prefix("http://github.com/"))?;
    let rest = rest.rsplit('@').next().unwrap_or(rest);
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (parts.next().is_none() && !owner.is_empty() && !name.is_empty())
        .then(|| format!("{owner}/{name}"))
}

async fn folder_repo(folder: &str) -> Option<String> {
    let out = crate::worktree_session::run(
        "git",
        std::path::Path::new(folder),
        &["remote", "get-url", "origin"],
    )
    .await
    .ok()?;
    if out.ok { repo_slug(&out.stdout) } else { None }
}

/// Fires scheduled tasks waiting for pull request events in the default profile.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn poll_triggers(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    token: &str,
) -> Result<(), String> {
    poll_triggers_for_profile(db, endpoints, DEFAULT_PROFILE_ID, token).await
}

/// Fires scheduled tasks waiting for pull request events scoped to `profile_id`.
pub(crate) async fn poll_triggers_for_profile(
    db: &Arc<Mutex<Database>>,
    endpoints: &Endpoints,
    profile_id: &str,
    token: &str,
) -> Result<(), String> {
    use crate::repo_triggers::TriggerKind;
    let jobs: Vec<_> = crate::repo_triggers::load_jobs(&*db.lock().await)?
        .into_iter()
        .filter(|job| {
            !job.paused
                && !job.cancelled
                && job.trigger_kind != TriggerKind::Interval
                && job.profile_id.as_deref().unwrap_or(DEFAULT_PROFILE_ID) == profile_id
        })
        .collect();
    if jobs.is_empty() {
        return Ok(());
    }
    let client = crate::bot_inbound::http();
    let api = endpoints.github_api.trim_end_matches('/');
    let login = whoami(&client, api, token).await?;
    let started = chrono::Utc::now();
    let mut pulls_by_repo: HashMap<String, Value> = HashMap::new();
    for job in jobs {
        let repo = match &job.machine_id {
            None => folder_repo(&job.repo).await,
            // The project folder is on an SSH machine: its origin is read there.
            Some(machine) => {
                let target = crate::ssh::load_targets(&*db.lock().await)
                    .into_iter()
                    .find(|target| &target.id == machine);
                match target {
                    Some(target) => {
                        let runner = crate::ssh_host::HostRunner {
                            target,
                            folder: job.repo.clone(),
                            session_id: String::new(),
                            worktree: None,
                            busy: false,
                        };
                        crate::ssh_host::in_scope(runner, folder_repo(&job.repo)).await
                    }
                    None => None,
                }
            }
        };
        let Some(repo) = repo else {
            tracing::warn!(
                "pull request trigger skipped: no GitHub origin remote could be read for the project"
            );
            continue;
        };
        let since = load_cursors(&*db.lock().await, profile_id, TRIGGER_CURSOR_KEY)
            .get(&job.id)
            .cloned();
        let Some(since) = since else {
            let guard = db.lock().await;
            let mut cursors = load_cursors(&guard, profile_id, TRIGGER_CURSOR_KEY);
            cursors.insert(job.id.clone(), stamp(started));
            save_cursors(&guard, profile_id, TRIGGER_CURSOR_KEY, &cursors)?;
            continue;
        };
        let since_at = chrono::DateTime::parse_from_rfc3339(&since)
            .map_or(started, |at| at.with_timezone(&chrono::Utc));
        let after = |value: &Value| {
            value
                .as_str()
                .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                .is_some_and(|at| {
                    at.with_timezone(&chrono::Utc) >= since_at - chrono::Duration::seconds(5)
                })
        };
        if !pulls_by_repo.contains_key(&repo) {
            let pulls = get_json(
                &client,
                &format!(
                    "{api}/repos/{repo}/pulls?state=open&sort=updated&direction=desc&per_page=30"
                ),
                token,
                &repo,
            )
            .await?;
            pulls_by_repo.insert(repo.clone(), pulls);
        }
        let pulls = pulls_by_repo[&repo].as_array().cloned().unwrap_or_default();
        let mut events: Vec<(String, String)> = Vec::new();
        // Check results do not change a pull request's update time, so the ten most recently
        // updated ones are checked each time.
        for (index, pull) in pulls.iter().enumerate() {
            let number = pull["number"].as_u64().unwrap_or_default();
            let title = pull["title"].as_str().unwrap_or_default();
            let sha = pull["head"]["sha"].as_str().unwrap_or_default();
            match job.trigger_kind {
                TriggerKind::PrOpened if after(&pull["created_at"]) => {
                    events.push((
                        format!("pr_opened:{repo}#{number}"),
                        format!("PR #{number} opened: {title}"),
                    ));
                }
                TriggerKind::PrReviewRequested
                    if after(&pull["updated_at"])
                        && pull["requested_reviewers"]
                            .as_array()
                            .is_some_and(|people| {
                                people.iter().any(|person| {
                                    person["login"]
                                        .as_str()
                                        .is_some_and(|l| l.eq_ignore_ascii_case(&login))
                                })
                            }) =>
                {
                    events.push((
                        format!("review_requested:{repo}#{number}:{sha}"),
                        format!("Review requested on PR #{number}: {title}"),
                    ));
                }
                TriggerKind::PrCheckFailed if index < 10 && !sha.is_empty() => {
                    let checks = get_json(
                        &client,
                        &format!("{api}/repos/{repo}/commits/{sha}/check-runs?per_page=100"),
                        token,
                        &repo,
                    )
                    .await?;
                    let failed: Vec<&str> = checks["check_runs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|check| {
                            matches!(check["conclusion"].as_str(), Some("failure" | "timed_out"))
                                && after(&check["completed_at"])
                        })
                        .filter_map(|check| check["name"].as_str())
                        .collect();
                    if !failed.is_empty() {
                        events.push((
                            format!("ci_failed:{repo}#{number}:{sha}"),
                            format!(
                                "Checks failed on PR #{number} ({}): {title}",
                                failed.join(", ")
                            ),
                        ));
                    }
                }
                _ => {}
            }
        }
        for (key, summary) in events {
            let key: String = key.chars().take(128).collect();
            let reply = crate::repo_triggers::remote_command(
                db,
                &json!({"type":"automation_job_trigger", "id": job.id, "event_key": key, "event_summary": summary}),
            )
            .await;
            if reply["type"] == "error" {
                tracing::warn!("pull request trigger not staged: {}", reply["message"]);
            }
        }
        let guard = db.lock().await;
        let mut cursors = load_cursors(&guard, profile_id, TRIGGER_CURSOR_KEY);
        cursors.insert(
            job.id.clone(),
            stamp(started - chrono::Duration::seconds(30)),
        );
        save_cursors(&guard, profile_id, TRIGGER_CURSOR_KEY, &cursors)?;
    }
    Ok(())
}

/// Checks the sign-in and that each repository is readable.
pub(crate) async fn test(
    endpoints: &Endpoints,
    token: &str,
    repos: &[String],
) -> Result<Value, String> {
    let client = crate::bot_inbound::http();
    let api = endpoints.github_api.trim_end_matches('/');
    let login = whoami(&client, api, token).await?;
    let mut checked = Vec::new();
    for repo in repos {
        let repo = repo.trim();
        let info = get_json(&client, &format!("{api}/repos/{repo}"), token, repo).await?;
        checked.push(info["full_name"].as_str().unwrap_or(repo).to_owned());
    }
    let message = if checked.is_empty() {
        format!("Signed in to GitHub as @{login}. Add a repository to watch.")
    } else {
        format!(
            "Signed in to GitHub as @{login}. Can read {}.",
            checked.join(", ")
        )
    };
    Ok(json!({"ok": true, "login": login, "repos": checked, "message": message}))
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt as _;

    fn stand_in(dir: &std::path::Path, script: &str) -> String {
        let path = dir.join("gh");
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).expect("gh");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn a_github_cli_that_hangs_does_not_keep_the_bots_waiting() {
        let dir = tempfile::tempdir().expect("dir");
        let quick = stand_in(dir.path(), "echo a-token");
        assert_eq!(
            token_from(&quick, dir.path()).await.as_deref(),
            Some("a-token")
        );
        let hangs = stand_in(dir.path(), "exec sleep 20");
        let began = std::time::Instant::now();
        assert_eq!(token_from(&hangs, dir.path()).await, None);
        assert!(began.elapsed() < std::time::Duration::from_secs(10));
    }
}
