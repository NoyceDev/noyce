//! Asks each source for news when it is due, and turns what changed into events.

use super::talks::{Talk, nudges};
use super::{bitbucket, github, gitlab, intake, jira, linear, local};
use crate::automation::store;
use crate::connections::Endpoints;
use noyce_core::jake::{
    EventKind, EventSource, JakeEvent, JakeSettings, PowerState, Seen, StateNow,
    backoff_after_error, next_poll_delay,
};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, JakeCursor};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::Instant;

/// How often what this computer already knows is looked at.
const LOCAL_EVERY: Duration = Duration::from_secs(60);
/// How often the person's conversations are read. What is brought up waited for a day or more.
const TALKS_EVERY: Duration = Duration::from_secs(60 * 60);

/// Default branches asked about at a time.
const MOST_REPOS: usize = 50;

/// What a source shows now.
#[derive(Default)]
pub(super) struct Polled {
    /// The person's open tickets, and whether that is all of them. `None` when not asked for.
    pub(super) tickets: Option<(Vec<JakeEvent>, bool)>,
    /// Things that are news when their state changes.
    pub(super) states: Vec<StateNow>,
    /// Conversations the person takes part in, when they were asked for.
    pub(super) talks: Vec<Talk>,
    /// Some states may be missing from the answer.
    pub(super) partial: bool,
    /// Beginnings of the keys of which `states` has everything: what is not there is closed.
    pub(super) listed: Vec<String>,
}

/// Why a source gave no answer.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum WatchError {
    /// The person is not signed in to it: nothing was sent.
    NotSignedIn,
    /// It has no such thing, or not for this sign-in.
    Refused,
    /// It failed; its own `Retry-After`, if it gave one.
    Failed(Option<Duration>),
}

/// Builds an event from a service's own text, which is redacted here.
pub(super) fn event(
    source: EventSource,
    kind: EventKind,
    external_id: &str,
    title: &str,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> JakeEvent {
    JakeEvent {
        id: 0,
        source,
        kind,
        external_id: external_id.to_owned(),
        repo: None,
        project_key: None,
        title: redact_chat_content(title.trim()),
        url: None,
        labels: Vec::new(),
        payload_redacted: String::new(),
        updated_at,
        seen_at: chrono::Utc::now(),
    }
}

/// A time as services write it; now when it cannot be read.
pub(super) fn time(value: &Value) -> chrono::DateTime<chrono::Utc> {
    value
        .as_str()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map_or_else(chrono::Utc::now, |at| at.to_utc())
}

/// Sends a GraphQL query. The second value is false when the service answered only in part.
pub(super) async fn graphql(
    url: &str,
    token: &str,
    query: &str,
) -> Result<(Value, bool), WatchError> {
    let request = crate::bot_inbound::http()
        .post(url)
        .bearer_auth(token)
        .json(&json!({ "query": query }));
    let mut body = match answer(request).await {
        // Every question goes to this one address, so it is the sign-in that was refused.
        Err(WatchError::Refused) => return Err(WatchError::Failed(None)),
        other => other?,
    };
    if !body["data"].is_object() {
        return Err(WatchError::Failed(None));
    }
    let whole = body["errors"].as_array().is_none_or(Vec::is_empty);
    Ok((body["data"].take(), whole))
}

/// Sends a request and reads its JSON answer.
pub(super) async fn answer(request: reqwest::RequestBuilder) -> Result<Value, WatchError> {
    let response = request.send().await.map_err(|_| WatchError::Failed(None))?;
    let retry = response
        .headers()
        .get("retry-after")
        .and_then(|value| value.to_str().ok()?.trim().parse().ok())
        .map(Duration::from_secs);
    match response.status().as_u16() {
        200..300 => {}
        403 | 404 if retry.is_none() => return Err(WatchError::Refused),
        _ => return Err(WatchError::Failed(retry)),
    }
    response.json().await.map_err(|_| WatchError::Failed(retry))
}

/// The person's projects whose repository is on `host`, by their path there: those they set up
/// for him first, and no more than one question should ask about.
pub(super) async fn projects_on(
    db: &Arc<Mutex<Database>>,
    host: &str,
    settings: &JakeSettings,
) -> Result<Vec<String>, WatchError> {
    if !settings.sources.contains(&EventSource::Ci)
        && !settings.sources.contains(&EventSource::Bitbucket)
    {
        return Ok(Vec::new());
    }
    let projects = store(db, Database::list_projects)
        .await
        .map_err(|_| WatchError::Failed(None))?;
    let mapped = |path: &str| {
        let whole = format!("{host}/{path}");
        let is_it = |key: &str| key.eq_ignore_ascii_case(path) || key.eq_ignore_ascii_case(&whole);
        settings.mappings.iter().any(|it| is_it(&it.key))
    };
    let mut repos: Vec<String> = projects
        .iter()
        .filter_map(|it| it.address().strip_prefix(host)?.strip_prefix('/'))
        .map(str::to_owned)
        .collect();
    // Clones with and without a token are projects of their own, of one repository.
    let mut seen = HashSet::new();
    repos.retain(|repo| seen.insert(repo.clone()));
    repos.sort_by_key(|repo| !mapped(repo));
    repos.truncate(MOST_REPOS);
    Ok(repos)
}

/// Watches the sources the person turned on.
pub(crate) struct Watcher {
    db: Arc<Mutex<Database>>,
    endpoints: Endpoints,
    asked: HashMap<EventSource, Instant>,
    backoff: HashMap<EventSource, Duration>,
    talked: HashMap<EventSource, Instant>,
}

impl Watcher {
    pub(crate) fn new(db: Arc<Mutex<Database>>, endpoints: Endpoints) -> Self {
        Self {
            db,
            endpoints,
            asked: HashMap::new(),
            backoff: HashMap::new(),
            talked: HashMap::new(),
        }
    }

    /// Asks every source that is due.
    pub(crate) async fn tick(&mut self) -> Result<(), String> {
        for source in [
            EventSource::Github,
            EventSource::Gitlab,
            EventSource::Bitbucket,
            EventSource::Linear,
            EventSource::Jira,
            EventSource::Quota,
            EventSource::Local,
        ] {
            // Read each time: he can be paused while a service is slow to answer.
            let settings = store(&self.db, Database::jake_settings).await?;
            if !settings.enabled || settings.paused {
                return Ok(());
            }
            let on = |source| settings.sources.contains(&source);
            // Checks come with the answers about pull requests.
            let wanted = on(source) || source.has_repos() && on(EventSource::Ci);
            if wanted && self.due(source).await? {
                self.asked.insert(source, Instant::now());
                self.ask(source, &settings).await?;
            }
        }
        Ok(())
    }

    /// Lets `time` go by for a test.
    #[cfg(test)]
    pub(super) fn pass(&mut self, time: Duration) {
        for asked in self.asked.values_mut() {
            *asked -= time;
        }
    }

    async fn due(&self, source: EventSource) -> Result<bool, String> {
        let since = self.asked.get(&source).map(Instant::elapsed);
        // Nothing is asked more often than this, so the rest is looked at only then.
        if since.is_some_and(|since| since < LOCAL_EVERY) {
            return Ok(false);
        }
        if matches!(source, EventSource::Quota | EventSource::Local) {
            return Ok(true);
        }
        let cursor = store(&self.db, move |db| db.jake_cursor(source)).await?;
        let now = chrono::Utc::now();
        if let Some(until) = cursor.as_ref().and_then(|it| it.backoff_until)
            && until > now
        {
            return Ok(false);
        }
        let Some(since) = since else {
            return Ok(true);
        };
        let on_battery = tokio::task::spawn_blocking(noyce_platform::power::power)
            .await
            .map_err(|error| error.to_string())?
            .on_battery;
        let power = PowerState {
            on_battery,
            asleep: false,
        };
        let changed = cursor.and_then(|it| it.last_change_at);
        Ok(next_poll_delay(changed, now, power, false, None).is_some_and(|wait| since >= wait))
    }

    async fn ask(&mut self, source: EventSource, settings: &JakeSettings) -> Result<(), String> {
        let talked = self.talked.get(&source).map(Instant::elapsed);
        let talks = settings.nudges
            && settings.sources.contains(&source)
            && talked.is_none_or(|since| since >= TALKS_EVERY);
        if talks {
            self.talked.insert(source, Instant::now());
        }
        let answer = match source {
            EventSource::Github | EventSource::Ci => {
                github::poll(&self.db, &self.endpoints.github_api, settings, talks).await
            }
            EventSource::Gitlab => {
                gitlab::poll(&self.db, &self.endpoints.gitlab_api, settings, talks).await
            }
            EventSource::Bitbucket => {
                bitbucket::poll(&self.db, &self.endpoints.bitbucket_api, settings).await
            }
            EventSource::Linear => linear::poll(&self.endpoints.linear_api, talks).await,
            EventSource::Jira => jira::poll(&self.db, talks).await,
            EventSource::Quota => return local::quotas(&self.db, settings).await,
            EventSource::Local => local::poll(&self.db).await,
        };
        match answer {
            Ok(polled) => {
                self.backoff.remove(&source);
                let settings = settings.clone();
                save(&self.db, source, settings, move |seen| {
                    news(seen, source, polled)
                })
                .await
            }
            Err(WatchError::NotSignedIn) => Ok(()),
            Err(error) => {
                let retry_after = match error {
                    WatchError::Failed(after) => after,
                    _ => None,
                };
                let wait = backoff_after_error(self.backoff.get(&source).copied(), retry_after);
                self.backoff.insert(source, wait);
                tracing::debug!(
                    source = source.as_str(),
                    ?wait,
                    "Jake's source did not answer"
                );
                store(&self.db, move |db| {
                    let mut cursor = db.jake_cursor(source)?.unwrap_or(JakeCursor {
                        source,
                        cursor: None,
                        last_change_at: None,
                        backoff_until: None,
                    });
                    cursor.backoff_until = Some(chrono::Utc::now() + wait);
                    db.jake_save_cursor(&cursor)
                })
                .await
            }
        }
    }
}

pub(super) fn news(seen: &mut Seen, source: EventSource, polled: Polled) -> Vec<JakeEvent> {
    seen.lists(polled.listed);
    let mut news = seen.states(polled.states, !polled.partial);
    news.extend(nudges(polled.talks));
    if let Some((tickets, complete)) = polled.tickets {
        news.extend(seen.tickets(source, tickets, complete, chrono::Utc::now()));
    }
    news
}

/// Compares what a source shows with last time, acts on what changed and remembers it, all in
/// one step: if Noyce stops in between, the same news comes again.
pub(super) async fn save(
    db: &Arc<Mutex<Database>>,
    source: EventSource,
    settings: JakeSettings,
    news: impl FnOnce(&mut Seen) -> Vec<JakeEvent> + Send + 'static,
) -> Result<(), String> {
    let changed = store(db, move |db| {
        db.atomically(|db| {
            let before = db.jake_cursor(source)?;
            let mut seen: Seen = before
                .as_ref()
                .and_then(|it| serde_json::from_str(it.cursor.as_deref()?).ok())
                .unwrap_or_default();
            let mut news = news(&mut seen);
            let now = chrono::Utc::now();
            if settings.nudges && source.has_repos() {
                news.extend(intake::still_asked(db, &seen, source, now)?);
            }
            let changed = intake::apply(db, &settings, news, now)?;
            let settled = intake::settle(db, &seen, source, now)?;
            if source.has_repos() {
                intake::withdraw(db, &seen, source, now)?;
            }
            let last = before.and_then(|it| it.last_change_at);
            db.jake_save_cursor(&JakeCursor {
                source,
                cursor: Some(serde_json::to_string(&seen)?),
                last_change_at: if changed { Some(now) } else { last },
                backoff_until: None,
            })?;
            Ok::<_, noyce_store::Error>(changed || settled)
        })
    })
    .await?;
    if changed {
        crate::changes::notify(&["jake"], Vec::new());
    }
    Ok(())
}
