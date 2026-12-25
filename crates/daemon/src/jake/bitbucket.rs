//! Bitbucket: pull requests of the person's projects that wait for their review, and pipelines of
//! their own pull requests and of the main branches. It has no list across repositories, so each
//! project is asked about by itself; tickets of Bitbucket teams are in Jira.

use super::github::default_branch;
use super::watch::{Polled, WatchError, answer, event, projects_on, time};
use crate::forge::{self, BitbucketConfig, ForgeAuth as _, encode_uri_component};
use noyce_core::jake::{EventKind, EventSource, JakeSettings, StateNow};
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Bitbucket allows about a thousand requests an hour.
const MOST_REPOS: usize = 15;

pub(super) async fn poll(
    db: &Arc<Mutex<Database>>,
    api: &str,
    settings: &JakeSettings,
) -> Result<Polled, WatchError> {
    let saved = tokio::task::spawn_blocking(|| {
        forge::load_bitbucket_config_for_profile(DEFAULT_PROFILE_ID)
    });
    let config = saved.await.ok().flatten();
    let config = config.ok_or(WatchError::NotSignedIn)?;
    let mut repos = projects_on(db, "bitbucket.org", settings).await?;
    repos.truncate(MOST_REPOS);
    ask(api, &config, settings, &repos).await
}

pub(super) async fn ask(
    api: &str,
    config: &BitbucketConfig,
    settings: &JakeSettings,
    repos: &[String],
) -> Result<Polled, WatchError> {
    let mut polled = Polled::default();
    if repos.is_empty() {
        return Ok(polled);
    }
    let api = api.trim_end_matches('/');
    let get = |path: String, query: &[(&str, &str)]| {
        let query: Vec<String> = query
            .iter()
            .map(|(key, value)| format!("{key}={}", encode_uri_component(value)))
            .collect();
        let url = format!("{api}{path}?{}", query.join("&"));
        let request = crate::bot_inbound::http().get(url);
        answer(request.bitbucket_auth(&config.username, &config.token))
    };
    let me = get("/user".to_owned(), &[]).await?;
    let me = me["uuid"].as_str().ok_or(WatchError::Failed(None))?;
    let on = |source| settings.sources.contains(&source);
    for repo in repos {
        let (workspace, slug) = repo.split_once('/').unwrap_or((repo, ""));
        let path = format!(
            "/repositories/{}/{}",
            encode_uri_component(workspace),
            encode_uri_component(slug)
        );
        let mine = format!(r#"state="OPEN" AND (reviewers.uuid="{me}" OR author.uuid="{me}")"#);
        let query = [
            ("q", mine.as_str()),
            ("pagelen", "50"),
            ("fields", "+values.participants"),
        ];
        let pulls = match get(format!("{path}/pullrequests"), &query).await {
            Ok(pulls) => pulls,
            // A project that was moved, or that this account cannot see, must not hide the others.
            Err(WatchError::Refused) => {
                polled.partial = true;
                continue;
            }
            Err(error) => return Err(error),
        };
        let (yours, asked): (Vec<&Value>, Vec<&Value>) =
            values(&pulls).partition(|it| it["author"]["uuid"] == me);
        if on(EventSource::Bitbucket) {
            // Who reviewed it stays one of its reviewers.
            let waits = |node: &&&Value| {
                let people = node["participants"].as_array();
                !people.is_some_and(|all| {
                    let mut all = all.iter();
                    all.any(|it| it["user"]["uuid"] == me && !it["state"].is_null())
                })
            };
            for node in asked.iter().filter(waits) {
                polled
                    .states
                    .extend(pull(repo, node, "review", Some("asked")));
            }
        }
        if !on(EventSource::Ci) {
            continue;
        }
        let latest = [("sort", "-created_on"), ("pagelen", "50")];
        let runs = match get(format!("{path}/pipelines/"), &latest).await {
            Ok(runs) => runs,
            // Pipelines are not turned on there, or the sign-in does not cover them.
            Err(WatchError::Refused) => {
                polled.partial = true;
                continue;
            }
            Err(error) => return Err(error),
        };
        for node in yours {
            let branch = node["source"]["branch"]["name"].as_str();
            let state = branch.and_then(|it| ended(last_run(&runs, it)?));
            polled.states.extend(pull(repo, node, "checks", state));
        }
        if pulls["values"].is_array() && pulls["next"].is_null() {
            polled.listed.push(format!("checks:{repo}#"));
        }
        let place = get(path, &[("fields", "mainbranch.name")]).await?;
        if let Some(main) = place["mainbranch"]["name"].as_str()
            && let Some(run) = last_run(&runs, main)
        {
            let number = &run["build_number"];
            polled.states.push(default_branch(
                &format!("bitbucket.org/{repo}"),
                main,
                ended(run),
                &[&format!("pipeline {number}")],
                run["target"]["commit"]["hash"].as_str().unwrap_or_default(),
                Some(format!(
                    "https://bitbucket.org/{repo}/pipelines/results/{number}"
                )),
            ));
        }
    }
    Ok(polled)
}

fn values(list: &Value) -> impl Iterator<Item = &Value> {
    list["values"].as_array().into_iter().flatten()
}

/// The newest pipeline of a branch, or of a pull request from it.
fn last_run<'a>(runs: &'a Value, branch: &str) -> Option<&'a Value> {
    values(runs).find(|it| {
        let target = &it["target"];
        target["ref_name"] == branch || target["source"] == branch
    })
}

fn ended(run: &Value) -> Option<&'static str> {
    match run["state"]["result"]["name"].as_str() {
        Some("FAILED" | "ERROR") => Some("failed"),
        Some("SUCCESSFUL") => Some("passed"),
        // Still running, or stopped by somebody: as it was.
        _ => None,
    }
}

fn pull(repo: &str, node: &Value, what: &str, state: Option<&'static str>) -> Option<StateNow> {
    let id = format!("{repo}#{}", node["id"].as_u64()?);
    let (source, kind) = match (what, state) {
        ("review", _) => (EventSource::Bitbucket, EventKind::ReviewRequested),
        (_, Some("failed")) => (EventSource::Ci, EventKind::ChecksFailed),
        _ => (EventSource::Ci, EventKind::ChecksPassed),
    };
    let title = node["title"].as_str().unwrap_or_default();
    let at = if what == "review" {
        time(&node["updated_on"])
    } else {
        chrono::Utc::now()
    };
    let mut event = event(source, kind, &id, title, at);
    event.repo = Some(format!("bitbucket.org/{repo}"));
    event.url = node["links"]["html"]["href"].as_str().map(str::to_owned);
    Some(StateNow {
        key: format!("{what}:{id}"),
        state,
        event,
    })
}
