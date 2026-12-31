//! Turns events into brief items and tasks, as the rules say.

use noyce_core::jake::{
    BriefKind, DUE, EventKind, EventSource, JakeAction, JakeEvent, JakeSettings, LOOK, ProjectRepo,
    Seen, TOO_OLD, TaskStatus, Template, TrustedAction, WAITS, branch_for, decide, map_project,
};
use noyce_store::{Database, Error, JakeTask};
use std::collections::HashSet;

type Time = chrono::DateTime<chrono::Utc>;

/// Longer than a source takes to answer.
const OPENED: chrono::Duration = chrono::Duration::minutes(2);

/// Stores new events and does what the rules say about each. True when anything was new.
pub(super) fn apply(
    db: &Database,
    settings: &JakeSettings,
    news: Vec<JakeEvent>,
    now: Time,
) -> Result<bool, Error> {
    if news.is_empty() {
        return Ok(false);
    }
    let repos = repos(db)?;
    let mut changed = false;
    for mut event in news {
        let mut kept = event.clone();
        for label in &mut kept.labels {
            *label = noyce_core::redact::redact_chat_content(label);
        }
        let Some(id) = db.jake_insert_event(&kept)? else {
            continue;
        };
        event.id = id;
        changed = true;
        act(db, settings, &repos, &event, now)?;
    }
    Ok(changed)
}

/// Does what the rules say about a stored event.
fn act(
    db: &Database,
    settings: &JakeSettings,
    repos: &[ProjectRepo],
    event: &JakeEvent,
    now: Time,
) -> Result<(), Error> {
    let used = db.jake_usage(None, today(now, db.zone()?))?.input_tokens;
    let state = db.jake_state(today(now, db.zone()?), used)?;
    let project = map_project(event, settings, repos);
    let mut task_id = None;
    for action in decide(event, project.as_deref(), settings, &state) {
        match action {
            JakeAction::ProposeTask {
                project_id,
                template,
            } => task_id = Some(offer(db, event, project_id, template, now)?.id),
            JakeAction::StartTask {
                project_id,
                template,
            } => {
                // The person has not looked at his wording of it yet.
                if let Some(id) = &task_id
                    && let Some(mut task) = db.jake_task(id)?
                    && task.status == TaskStatus::Proposed
                    && task.wanted.as_ref().is_some_and(|it| it.refined.is_some())
                {
                    refresh(&mut task, event, now);
                    db.jake_save_task(&task)?;
                    continue;
                }
                let mut task = offer(db, event, project_id, template, now)?;
                task.status = TaskStatus::Queued;
                task.auto_started_at = Some(now);
                task.started_at = Some(now);
                db.jake_save_task(&task)?;
            }
            JakeAction::UpdateTask { task_id } => {
                if let Some(mut task) = db.jake_task(&task_id)? {
                    refresh(&mut task, event, now);
                    db.jake_save_task(&task)?;
                }
            }
            JakeAction::CancelTask { task_id } => {
                if let Some(mut task) = db.jake_task(&task_id)? {
                    task.status = TaskStatus::Cancelled;
                    task.wait = None;
                    task.updated_at = now;
                    db.jake_save_task(&task)?;
                }
            }
            // Whether that still waits for something is for his agent to say.
            JakeAction::BriefItem {
                kind: BriefKind::Promised,
            } => db.jake_add_own(&format!("{LOOK}{}", event.id), DUE, &look(event), now)?,
            JakeAction::BriefItem { kind } => {
                let id = db.jake_add_brief_item(event.id, kind, task_id.as_deref(), now)?;
                if kind == BriefKind::CiRed && !settings.tells_checks {
                    db.jake_hush(id)?;
                }
            }
            JakeAction::Ignore => {}
        }
    }
    Ok(())
}

/// What his agent is asked about the person's own last comment somewhere.
fn look(event: &JakeEvent) -> String {
    let said: String = event.payload_redacted.chars().take(1_000).collect();
    format!(
        "Two days ago or longer the person wrote this on \u{201c}{}\u{201d} ({}), and nothing came \
         after it:\n> {}\nIf it leaves something for them to do, remind them in a sentence and \
         offer to help. If not, there is nothing to tell them.",
        event.title,
        event.url.as_deref().unwrap_or(&event.external_id),
        said.trim().replace('\n', "\n> ")
    )
}

/// Takes up the tickets whose project was not known and is now. Answers how many.
pub(super) fn placed(db: &Database, now: Time) -> Result<usize, Error> {
    let settings = db.jake_settings()?;
    let repos = repos(db)?;
    let mut open = 0;
    for it in db.jake_brief_items(false)? {
        if it.kind != BriefKind::Unmapped || map_project(&it.event, &settings, &repos).is_none() {
            continue;
        }
        db.jake_dismiss_brief_item(it.id, now)?;
        let cursor = db.jake_cursor(it.event.source)?;
        let seen: Option<Seen> =
            cursor.and_then(|cursor| serde_json::from_str(cursor.cursor.as_deref()?).ok());
        // One that was closed since then is no work any more.
        if seen.is_some_and(|seen| seen.has_ticket(&it.event.external_id)) {
            act(db, &settings, &repos, &it.event, now)?;
            open += 1;
        }
    }
    Ok(open)
}

/// Reviews asked of the person a day ago or longer that still wait. Each is told once.
pub(super) fn still_asked(
    db: &Database,
    seen: &Seen,
    source: EventSource,
    now: Time,
) -> Result<Vec<JakeEvent>, Error> {
    let mut known = HashSet::new();
    let asked = db.jake_brief_items(true)?.into_iter().filter(|it| {
        it.kind == BriefKind::ReviewRequested
            && it.event.source == source
            // The newest comes first: asked again, it waits from then.
            && known.insert(it.event.external_id.clone())
            && (WAITS..TOO_OLD).contains(&(now - it.created_at))
            && seen.names(&format!("review:{}", it.event.external_id))
    });
    Ok(asked
        .map(|it| JakeEvent {
            id: 0,
            kind: EventKind::ReviewWaiting,
            updated_at: it.created_at,
            seen_at: now,
            ..it.event
        })
        .collect())
}

/// Takes back the reviews he offered that nobody asks of the person any more.
pub(super) fn withdraw(
    db: &Database,
    seen: &Seen,
    source: EventSource,
    now: Time,
) -> Result<(), Error> {
    for mut task in db.jake_tasks(true)? {
        let offered = task.template == Template::Review && task.status == TaskStatus::Proposed;
        let asked = || seen.state(&format!("review:{}", task.external_id));
        if offered && task.source == source && asked().is_none() {
            task.status = TaskStatus::Cancelled;
            task.updated_at = now;
            db.jake_save_task(&task)?;
        }
    }
    Ok(())
}

/// Puts away what he said about failed checks once they pass or the pull request is closed, and
/// about a merge conflict once it is solved or the pull request is closed, and all but the newest
/// about one of them. True when anything was put away.
pub(super) fn settle(
    db: &Database,
    seen: &Seen,
    source: EventSource,
    now: Time,
) -> Result<bool, Error> {
    let mut known = HashSet::new();
    let mut settled = false;
    for it in db.jake_brief_items(false)? {
        let key = match it.kind {
            BriefKind::CiRed if forge(&it.event) == source => {
                format!("checks:{}", it.event.external_id)
            }
            BriefKind::MergeConflict => it.event.external_id.clone(),
            _ => continue,
        };
        let over = seen.state(&key) == Some("passed")
            || seen.gone(&key)
            || it.kind == BriefKind::MergeConflict && closed(db, seen, source, &key, now)?;
        if over || !known.insert(key) {
            db.jake_dismiss_brief_item(it.id, now)?;
            settled = true;
        }
    }
    Ok(settled)
}

/// Whether `source` says that the pull request he opened from a branch is closed or merged.
fn closed(
    db: &Database,
    seen: &Seen,
    source: EventSource,
    conflict: &str,
    now: Time,
) -> Result<bool, Error> {
    if !source.has_repos() {
        return Ok(false);
    }
    let branch = conflict.trim_start_matches("conflict:");
    for task in db.jake_tasks(false)? {
        if task.branch.as_deref() != Some(branch) {
            continue;
        }
        let over = db.jake_outbox(&task.id)?.iter().any(|it| {
            // One opened a moment ago may be newer than the source's answer.
            let known = it.published_at.is_some_and(|at| now - at > OPENED);
            let pull = it.external_ref.as_deref().and_then(super::tools::ticket);
            let there = |(at, id): (Option<EventSource>, String)| {
                at == Some(source) && seen.gone(&format!("checks:{id}"))
            };
            it.kind == TrustedAction::PrReady && known && pull.is_some_and(there)
        });
        if over {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Where the pull request is whose checks failed. All of them are news of [`EventSource::Ci`].
fn forge(event: &JakeEvent) -> EventSource {
    let repo = event.repo.as_deref().unwrap_or_default();
    if event.external_id.contains('!') {
        EventSource::Gitlab
    } else if repo.starts_with("bitbucket.org/") {
        EventSource::Bitbucket
    } else {
        EventSource::Github
    }
}

/// The projects, with the repository each is of.
pub(super) fn repos(db: &Database) -> Result<Vec<ProjectRepo>, Error> {
    let mut projects = db.list_projects()?;
    // What happens in a repository goes to one project: the clone without a token in its address,
    // when there is another one with it.
    projects.sort_by_key(|it| it.address() != it.canonical_key);
    let mut seen = HashSet::new();
    let repo = |project: noyce_core::Project| {
        let address = project.address();
        let slug = address.strip_prefix("github.com/").unwrap_or(address);
        ProjectRepo {
            slug: seen.insert(slug.to_owned()).then(|| slug.to_owned()),
            project_id: project.id,
        }
    };
    Ok(projects.into_iter().map(repo).collect())
}

/// The ticket's task, offered: a new one, or the one it had before.
pub(super) fn offer(
    db: &Database,
    event: &JakeEvent,
    project_id: String,
    template: Template,
    now: Time,
) -> Result<JakeTask, Error> {
    let before = db.jake_task_for_source(event.source, &event.external_id)?;
    let mut task = JakeTask {
        id: before.as_ref().map_or_else(
            || format!("{}:{}", event.source.as_str(), event.external_id),
            |it| it.id.clone(),
        ),
        source: event.source,
        external_id: event.external_id.clone(),
        project_id,
        repo: event.repo.clone(),
        ticket_key: event.external_id.clone(),
        title: String::new(),
        body: String::new(),
        url: None,
        template,
        status: TaskStatus::Proposed,
        wait: None,
        branch: Some(branch_for(&event.external_id)),
        auto_started_at: None,
        started_at: None,
        wanted: None,
        created_at: before.map_or(now, |it| it.created_at),
        updated_at: now,
    };
    refresh(&mut task, event, now);
    // Offered again, it is new work.
    db.jake_clear_steps(&task.id)?;
    db.jake_save_task(&task)?;
    Ok(task)
}

fn refresh(task: &mut JakeTask, event: &JakeEvent, now: Time) {
    task.title.clone_from(&event.title);
    task.body.clone_from(&event.payload_redacted);
    task.url.clone_from(&event.url);
    task.updated_at = now;
}

/// When the person's day began.
pub(super) fn today(now: Time, zone: noyce_store::Zone) -> Time {
    now.with_timezone(&zone)
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|midnight| midnight.and_local_timezone(zone).earliest())
        .map_or(now, |midnight| midnight.to_utc())
}
