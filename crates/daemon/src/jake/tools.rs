//! What an agent can do for Jake: `noyce_jake` in his own chat, `noyce_memory` in every chat.

use super::control::{find, find_named, listed};
use super::engine::{cancel_task, start_task};
use super::intake::{offer, today};
use super::memory::{self, ME};
use crate::automation::store;
use crate::integration_tools::{Apis, Tool, run_approved};
use chrono::Utc;
use noyce_core::jake::{
    EventKind, EventSource, JakeEvent, MemorySection, OutboxState, TaskStatus, Template,
    branch_for, forget, map_project, memory_items, news_line, remember, search_memory,
};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, JakeTask, ListItem};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Longest answer, in characters.
const MAX_ANSWER: usize = 8_000;
/// Characters of a file in one answer.
pub(super) const MAX_PAGE: usize = 7_500;
const ONLY_JAKE: &str = "Only Jake's own chat can do this.";

pub(crate) fn definitions() -> Vec<Value> {
    let word = json!({ "type": "string" });
    // They change only what Noyce keeps for the person; sending is a yes of its own.
    let own = json!({ "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false });
    let mut all = vec![
        json!({
            "name": "noyce_memory",
            "annotations": own,
            "description": "What is remembered about this project (or, in Jake's chat, about the person). search (query); add one lasting fact in a sentence: a convention, a decision, work in progress or a gotcha; forget (text). No secrets, nothing that only matters now.",
            "inputSchema": {
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["search", "add", "forget"] },
                    "about": { "type": "string", "enum": ["project", "person"] },
                    "project": { "type": "string", "description": "Name of the project; needed in Jake's chat." },
                    "section": { "type": "string", "enum": ["conventions", "decisions", "in_progress", "gotchas"] },
                    "text": word, "query": word
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "noyce_jake",
            "annotations": own,
            "description": "Jake's work, lists and reminders. status: everything going on. task: one task with its drafts. start: work on a ticket (key or address), or on what the person asked for (project and what). cancel. edit: new wording of a draft (part, text). list, add, done, undo, remove: the person's lists. remind (text, and at or in_minutes; repeat; act), reminders, unremind (text): timers, reminders and anything for later. read (file, page): a file or picture they sent. react (text: one emoji): on their last message.",
            "inputSchema": {
                "type": "object",
                "required": ["op"],
                "properties": {
                    "op": { "type": "string", "enum": ["status", "task", "start", "cancel", "edit", "list", "add", "done", "undo", "remove", "remind", "reminders", "unremind", "read", "react"] },
                    "task": { "type": "string", "description": "Ticket key or task name." },
                    "ticket": { "type": "string", "description": "NOY-42, owner/repo#7 or its address (GitHub, GitLab, Linear, Jira)." },
                    "project": { "type": "string", "description": "Name of the project." },
                    "what": { "type": "string", "description": "What to do, complete and in the person's words." },
                    "how": { "type": "string", "enum": ["fix", "implement_only", "investigate_only"], "description": "fix has a second agent check it (default); investigate_only changes nothing." },
                    "part": { "type": "string", "enum": ["pull_request", "comment"] },
                    "list": { "type": "string", "description": "Name of the list; to-do when left out." },
                    "file": word,
                    "page": { "type": "integer", "minimum": 1 },
                    "text": word,
                    "at": { "type": "string", "description": "Their local time: YYYY-MM-DD HH:MM." },
                    "in_minutes": { "type": "integer", "minimum": 1 },
                    "repeat": { "type": "string", "enum": ["daily", "weekdays", "weekly", "monthly"] },
                    "act": { "type": "boolean", "description": "true: text is a request you carry out then. Otherwise it is said to them as it stands." }
                },
                "additionalProperties": false
            }
        }),
    ];
    all.extend(super::desk::definitions());
    all
}

/// Whether only Jake's own chat has a tool.
pub(crate) fn only_his(tool: &str) -> bool {
    matches!(tool, "noyce_jake" | "noyce_calendar" | "noyce_mail")
}

/// Whether the agent that speaks as Jake needs a tool. Fewer tools, less to read.
pub(crate) fn needs(tool: &str) -> bool {
    matches!(
        tool,
        "noyce_memory"
            | "noyce_automation"
            | "noyce_quota_status"
            | "noyce_session_status"
            | "noyce_pr_status"
            | "noyce_running"
    ) || only_his(tool)
        || Tool::from_tool_name(tool).is_some()
}

/// Answers `{"type":"jake_agent"}`: a tool call an agent on this computer makes.
pub(crate) async fn call(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let word = |key: &str| request[key].as_str().unwrap_or_default();
    match run(db, word("session_id"), word("tool"), &request["args"]).await {
        Ok(text) => {
            crate::changes::notify(&["jake"], Vec::new());
            let picture = picture(word("tool"), &request["args"]).await;
            json!({"type": "jake_agent", "text": text, "picture": picture})
        }
        Err(message) => json!({"type": "error", "message": message}),
    }
}

/// Runs a call of the chat `host`. `Err` is said to the agent in plain words.
pub(super) async fn run(
    db: &Arc<Mutex<Database>>,
    host: &str,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let id = host.to_owned();
    let (his, launch) = store(db, move |db| {
        Ok((db.jake_speaks_in(&id)?, db.conversation_launch(&id)?))
    })
    .await?;
    let answer = if tool == "noyce_memory" {
        let agent = match &launch {
            _ if his => "Jake".to_owned(),
            Some(launch) => crate::commit_writer::agent_name(&*db.lock().await, &launch.agent),
            None => return Err("This agent was not started from a Noyce chat.".to_owned()),
        };
        let folder = launch.filter(|_| !his).map(|it| it.repo);
        remembering(db, args, his, folder, agent).await?
    } else if his && tool != "noyce_jake" {
        super::desk::work(db, tool, args).await?
    } else if his {
        work(db, args, &Apis::live()).await?
    } else {
        return Err(ONLY_JAKE.to_owned());
    };
    let mut answer = redact_chat_content(&answer);
    if let Some((end, _)) = answer.char_indices().nth(MAX_ANSWER) {
        answer.truncate(end);
        answer.push_str("\n(There is more.)");
    }
    Ok(answer)
}

pub(super) fn word<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args[key]
        .as_str()
        .map(str::trim)
        .filter(|it| !it.is_empty())
}

async fn remembering(
    db: &Arc<Mutex<Database>>,
    args: &Value,
    his: bool,
    folder: Option<String>,
    agent: String,
) -> Result<String, String> {
    let name = if word(args, "about") == Some("person") {
        if !his {
            return Err(ONLY_JAKE.to_owned());
        }
        ME.to_owned()
    } else if let Some(folder) = folder {
        tokio::task::spawn_blocking(move || memory::project_of(&folder))
            .await
            .map_err(|_| "Noyce could not find this project.")?
    } else {
        project(&*db.lock().await, word(args, "project"))?.id
    };
    let args = args.clone();
    tokio::task::spawn_blocking(move || match word(&args, "op").unwrap_or_default() {
        "search" => {
            let items = memory_items(&memory::read(&name)?);
            let found = search_memory(&items, word(&args, "query").unwrap_or_default(), 20);
            let line = |it: &noyce_core::jake::MemoryItem| match &it.by {
                Some(by) => format!("- {by} noted: \u{201c}{}\u{201d}", it.text),
                None => format!("- {}", it.text),
            };
            let lines: Vec<String> = found.iter().map(line).collect();
            Ok(if lines.is_empty() {
                "Nothing is remembered about that.".to_owned()
            } else {
                lines.join("\n")
            })
        }
        "add" => {
            let text = word(&args, "text").ok_or("Pass text: what to remember.")?;
            let section = word(&args, "section").and_then(MemorySection::parse);
            let section = section.unwrap_or(MemorySection::Conventions);
            memory::change(&name, |before| {
                let after = remember(before, section, text, Some(&agent));
                let answer = match &after {
                    Some(after) => {
                        let said = memory_items(after);
                        let new = said.iter().find(|it| !memory_items(before).contains(it));
                        format!("Noted: {}", new.map_or(text, |it| it.text.as_str()))
                    }
                    None => "That is remembered already.".to_owned(),
                };
                Ok((after, answer))
            })
        }
        "forget" => {
            if !his {
                return Err("Only the person takes something out of the memory: in Settings, or by telling Jake.".to_owned());
            }
            let text = word(&args, "text").ok_or("Pass text: what to forget.")?;
            memory::change(&name, |before| match forget(before, text) {
                Ok((after, gone)) => Ok((Some(after), format!("Forgotten: {gone}"))),
                Err(several) if several.is_empty() => Err("Nothing like that is remembered.".to_owned()),
                Err(several) => Err(format!("Which one? {}", several.join(" / "))),
            })
        }
        _ => Err("Pass op: search, add or forget.".to_owned()),
    })
    .await
    .map_err(|_| "Noyce could not read the memory. Try again.")?
}

/// A file the person sent Jake. Only what is in his own folder has a name here.
async fn sent(args: &Value) -> Result<Value, String> {
    let name = word(args, "file").ok_or("Pass file: which one.")?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let name = name.to_owned();
    let file = tokio::task::spawn_blocking(move || {
        crate::workspace_files::preview_workspace_file(&super::chat::folder(), &name)
    });
    file.await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| "They sent no file with that name.".to_owned())
}

async fn read_sent(args: &Value) -> Result<String, String> {
    let file = sent(args).await?;
    if picture_in(&file).is_some() {
        return Ok("The picture:".to_owned());
    }
    let text = file["content"].as_str().filter(|_| file["lossy"] != true);
    let text = text.ok_or("That kind of file cannot be read here.")?;
    let page = args["page"].as_u64().unwrap_or(1).max(1);
    let skip = usize::try_from(page - 1).unwrap_or(usize::MAX);
    let mut rest = text.chars().skip(skip.saturating_mul(MAX_PAGE));
    let mut out: String = rest.by_ref().take(MAX_PAGE).collect();
    if rest.next().is_some() {
        let _ = write!(out, "\n(Goes on: page {}.)", page + 1);
    }
    Ok(if out.is_empty() {
        "There is nothing more in it.".to_owned()
    } else {
        out
    })
}

fn picture_in(file: &Value) -> Option<Value> {
    let url = file["data_url"].as_str()?.strip_prefix("data:")?;
    let (kind, data) = url.split_once(";base64,")?;
    let is = kind.starts_with("image/") && kind != "image/svg+xml";
    is.then(|| json!({"data": data, "kind": kind}))
}

/// What `read` found, when it is a picture.
async fn picture(tool: &str, args: &Value) -> Option<Value> {
    if tool != "noyce_jake" || word(args, "op") != Some("read") {
        return None;
    }
    picture_in(&sent(args).await.ok()?)
}

/// `noyce_jake`.
pub(super) async fn work(
    db: &Arc<Mutex<Database>>,
    args: &Value,
    apis: &Apis,
) -> Result<String, String> {
    let named = || word(args, "task").ok_or("Pass task: which one.");
    let list = word(args, "list").unwrap_or("to-do");
    match word(args, "op").unwrap_or_default() {
        "status" => store(db, overview).await,
        "read" => read_sent(args).await,
        "task" => {
            let name = named()?;
            let guard = db.lock().await;
            let task = find(&guard, name)?;
            let steps = guard.jake_steps(&task.id).map_err(text)?;
            let items = guard.jake_outbox(&task.id).map_err(text)?;
            let mut out = line(&task);
            for step in steps {
                let agent = step.agent.unwrap_or_default();
                let agent = crate::commit_writer::agent_name(&guard, &agent);
                let how = step.verdict.unwrap_or_else(|| "running".to_owned());
                let _ = write!(out, "\n- {} by {agent}: {how}", step.kind.as_str());
            }
            for item in items {
                let (what, how) = (item.kind.as_str(), item.state.as_str());
                let _ = write!(out, "\n\n[{what}, {how}]\n{}", item.body);
                if let Some(error) = item.error {
                    let _ = write!(out, "\nNot sent: {error}");
                }
            }
            Ok(out)
        }
        "start" => start(db, args, apis).await,
        "cancel" => {
            let guard = db.lock().await;
            let task = find(&guard, named()?)?;
            cancel_task(&guard, &task.id, Utc::now())?;
            Ok(format!("Cancelled: {}", task.title))
        }
        "edit" => {
            let new = word(args, "text").ok_or("Pass text: the new wording, all of it.")?;
            let guard = db.lock().await;
            let task = find(&guard, named()?)?;
            let comment = word(args, "part") == Some("comment");
            let items = guard.jake_outbox(&task.id).map_err(text)?;
            let is = |it: &noyce_store::OutboxRow| it.kind.as_str().ends_with("comment") == comment;
            let item = items
                .iter()
                .find(|it| it.state == OutboxState::Draft && is(it));
            let item = item.ok_or("There is no such draft waiting.")?;
            super::desk::may_say(item, new)?;
            if !guard
                .jake_edit_outbox(&item.id, &redact_chat_content(new))
                .map_err(text)?
            {
                return Err("It is on its way already.".to_owned());
            }
            drop(guard);
            super::outbox::Outbox::shared(db).withdraw(&task.id);
            Ok("Changed. The person sees the new draft and sends it with the button.".to_owned())
        }
        "list" => {
            let only = word(args, "list").map(str::to_owned);
            let items = store(db, move |db| db.jake_lists(only.as_deref())).await?;
            Ok(lists(&items))
        }
        "add" => {
            let new = word(args, "text").ok_or("Pass text: what to put on the list.")?;
            let added = db
                .lock()
                .await
                .jake_list_add(list, new, Utc::now())
                .map_err(text)?;
            let how = if added { "Added to" } else { "Already on" };
            Ok(format!("{how} {list}: {new}"))
        }
        op @ ("done" | "undo" | "remove") => {
            let wanted = word(args, "text").ok_or("Pass text: which thing.")?;
            let guard = db.lock().await;
            let mut items = guard.jake_lists(word(args, "list")).map_err(text)?;
            items.retain(|it| op == "remove" || it.done_at.is_some() == (op == "undo"));
            let item = one(items, wanted, |it| &it.text)?;
            match op {
                "remove" => guard.jake_list_remove(item.id),
                "done" => guard.jake_list_done(item.id, Some(Utc::now())),
                _ => guard.jake_list_done(item.id, None),
            }
            .map_err(text)?;
            Ok(format!("{op}: {} ({})", item.text, item.list))
        }
        "remind" => super::remind::add(&*db.lock().await, args),
        "reminders" => super::remind::list(&*db.lock().await),
        "unremind" => super::remind::cancel(&*db.lock().await, args),
        "react" => {
            super::chat::react_back(&*db.lock().await, word(args, "text").unwrap_or_default())
        }
        _ => Err("Pass op: one of those listed.".to_owned()),
    }
}

pub(super) fn text(error: noyce_store::Error) -> String {
    error.to_string()
}

/// The one thing a person means by `wanted`: what is called that, else the only one with it in
/// its name.
pub(super) fn one<T>(
    mut from: Vec<T>,
    wanted: &str,
    name: impl Fn(&T) -> &String,
) -> Result<T, String> {
    let wanted = wanted.to_lowercase();
    if let Some(at) = from.iter().position(|it| name(it).to_lowercase() == wanted) {
        return Ok(from.swap_remove(at));
    }
    let all: Vec<String> = from.iter().take(20).map(|it| name(it).clone()).collect();
    from.retain(|it| name(it).to_lowercase().contains(&wanted));
    match from.len() {
        1 => from.pop().ok_or_else(String::new),
        0 => Err(format!(
            "There is nothing called {wanted}. There is: {}",
            all.join(", ")
        )),
        _ => {
            let names: Vec<&str> = from.iter().map(|it| name(it).as_str()).collect();
            Err(format!("Which one? {}", names.join(" / ")))
        }
    }
}

/// Projects there can be work in.
fn projects(db: &Database) -> Result<Vec<noyce_core::Project>, noyce_store::Error> {
    let mut all = db.list_projects()?;
    all.retain(|it| !it.is_unassigned() && !it.is_scratch());
    Ok(all)
}

fn project(db: &Database, name: Option<&str>) -> Result<noyce_core::Project, String> {
    let all = projects(db).map_err(text)?;
    let Some(name) = name else {
        let names: Vec<String> = all.into_iter().map(|it| it.name).collect();
        return Err(format!("Pass project. There is: {}", names.join(", ")));
    };
    one(all, name, |it| &it.name)
}

fn line(task: &JakeTask) -> String {
    let wait = match (&task.status, &task.wait) {
        (TaskStatus::Drafted, _) => "finished; waits for the person's yes".to_owned(),
        (TaskStatus::Waiting, Some(wait)) => format!(
            "waiting: {}",
            serde_json::to_string(wait).unwrap_or_default()
        ),
        (status, _) => status.as_str().to_owned(),
    };
    format!("{}: {} ({wait})", task.ticket_key, task.title)
}

/// Everything going on, for the agent that speaks as Jake.
fn overview(db: &Database) -> Result<String, noyce_store::Error> {
    let settings = db.jake_settings()?;
    let mut out = format!(
        "Watching for tickets and working on tasks: {}\nTasks:\n",
        match (settings.enabled, settings.paused) {
            (false, _) => "off; the person turns it on in Jake's settings",
            (true, true) => "paused",
            (true, false) => "on",
        }
    );
    let now = Utc::now();
    for task in db.jake_tasks(false)? {
        if listed(&task, now) {
            let _ = writeln!(out, "- {}", line(&task));
        }
    }
    out.push_str("News, newest first:\n");
    for item in db.jake_brief_items(false)?.iter().take(20) {
        let at = item.created_at.with_timezone(&chrono::Local);
        let said = news_line(item.kind, &item.event.title, &item.event.payload_redacted);
        let _ = writeln!(out, "- {}: {said}", at.format("%a %-d %b %H:%M"));
    }
    let used = db.jake_usage(None, today(now))?.input_tokens;
    let _ = writeln!(out, "Used today: {used} input tokens");
    out.push_str("Projects and where they are:\n");
    for project in projects(db)?.iter().take(40) {
        let _ = writeln!(out, "- {}: {}", project.name, project.repo_root);
    }
    Ok(out)
}

fn lists(items: &[ListItem]) -> String {
    let mut out = String::new();
    let mut last = "";
    for item in items {
        if item.list != last {
            last = &item.list;
            let _ = writeln!(out, "{last}:");
        }
        let mark = if item.done_at.is_some() { "x" } else { " " };
        let _ = writeln!(out, "- [{mark}] {}", item.text);
    }
    if out.is_empty() {
        out.push_str("There is nothing on it.");
    }
    out
}

/// Which ticket is meant, as `(source, id)`: `NOY-42`, `owner/repo#7`, or an address.
fn ticket(said: &str) -> Option<(Option<EventSource>, String)> {
    let said = said.trim().trim_end_matches('/');
    if let Some(path) = said.split("github.com/").nth(1) {
        let mut parts = path.split(['/', '#', '?']);
        let (owner, repo) = (parts.next()?, parts.next()?);
        let number: u64 = parts.find_map(|it| it.parse().ok())?;
        return Some((
            Some(EventSource::Github),
            format!("{owner}/{repo}#{number}"),
        ));
    }
    if let Some((project, page)) = said.split_once("/-/") {
        let mut parts = page.split(['/', '#', '?']);
        let issue = matches!(parts.next()?, "issues" | "work_items");
        let number: u64 = parts.next().filter(|_| issue)?.parse().ok()?;
        let place = super::gitlab::place(project);
        let path = place.split_once('/')?.1;
        return Some((Some(EventSource::Gitlab), format!("{path}#{number}")));
    }
    if let Some((repo, number)) = said.split_once('#') {
        // GitLab has groups in groups.
        let source = match repo.split('/').count() {
            0 | 1 => return None,
            2 => EventSource::Github,
            _ => EventSource::Gitlab,
        };
        let good = number.parse::<u64>().is_ok();
        return good.then(|| (Some(source), said.to_owned()));
    }
    let source = if said.contains("linear.app/") {
        Some(EventSource::Linear)
    } else if said.contains("atlassian.net/") {
        Some(EventSource::Jira)
    } else {
        None
    };
    let is_key = |it: &&str| {
        it.split_once('-').is_some_and(|(team, number)| {
            team.starts_with(|c: char| c.is_ascii_alphabetic())
                && team.chars().all(|c| c.is_ascii_alphanumeric())
                && number.parse::<u64>().is_ok()
        })
    };
    let key = said.split(['/', '?', '#', '=']).find(is_key)?;
    Some((source, key.to_ascii_uppercase()))
}

/// Puts work on: a ticket Jake knows, one he looks up, or what the person asked for.
async fn start(db: &Arc<Mutex<Database>>, args: &Value, apis: &Apis) -> Result<String, String> {
    let how = word(args, "how").and_then(Template::parse);
    let begun = |task: &JakeTask| Ok(format!("Started: {}", line(task)));
    let (event, given) = if let Some(said) = word(args, "ticket") {
        let (source, key) =
            ticket(said).ok_or("That is no ticket. Pass NOY-42, owner/repo#7 or its address.")?;
        {
            let guard = db.lock().await;
            if let Some(mut task) = find_named(&guard, &key)?.filter(|it| it.status.is_active()) {
                if let Some(how) = how.filter(|_| task.status == TaskStatus::Proposed) {
                    task.template = how;
                    guard.jake_save_task(&task).map_err(text)?;
                }
                if start_task(&guard, &task.id, Utc::now()).is_err() {
                    return Ok(format!("It is on already. {}", line(&task)));
                }
                return begun(&find(&guard, &task.id)?);
            }
        }
        (
            look_up(db, source, &key, apis).await?,
            word(args, "project"),
        )
    } else {
        let what = word(args, "what").ok_or("Pass ticket, or project and what.")?;
        let name = word(args, "project");
        let name = Some(name.ok_or("Pass project: where the work is.")?);
        let title: String = what
            .lines()
            .next()
            .unwrap_or(what)
            .chars()
            .take(80)
            .collect();
        let short: Vec<&str> = title.split_whitespace().take(5).collect();
        let mut key = branch_for(&short.join(" "))
            .trim_start_matches("jake/")
            .to_owned();
        key.truncate(40);
        let now = Utc::now();
        let mut event =
            super::watch::event(EventSource::Local, EventKind::Assigned, &key, &title, now);
        event.payload_redacted = redact_chat_content(what);
        (event, name)
    };
    let guard = db.lock().await;
    let settings = guard.jake_settings().map_err(text)?;
    let place = match given {
        Some(name) => project(&guard, Some(name))?.id,
        None => {
            let repos = super::intake::repos(&guard).map_err(text)?;
            let mapped = map_project(&event, &settings, &repos);
            match mapped {
                Some(id) => id,
                None => project(&guard, None).map(|it| it.id)?,
            }
        }
    };
    let how = how.unwrap_or_else(|| settings.template_for(&place));
    if find_named(&guard, &event.external_id)?.is_some_and(|it| it.status.is_active()) {
        return Err(
            "Something with that name is being worked on. Say it in other words.".to_owned(),
        );
    }
    let task = offer(&guard, &event, place, how, Utc::now()).map_err(text)?;
    start_task(&guard, &task.id, Utc::now())?;
    let note = if settings.enabled && !settings.paused {
        ""
    } else {
        " Jake is off or paused, so it waits until the person turns him on."
    };
    Ok(begun(&find(&guard, &task.id)?)? + note)
}

/// Reads a ticket with the person's own sign-in.
async fn look_up(
    db: &Arc<Mutex<Database>>,
    source: Option<EventSource>,
    key: &str,
    apis: &Apis,
) -> Result<JakeEvent, String> {
    let sources = match source {
        Some(source) => vec![source],
        None => vec![EventSource::Linear, EventSource::Jira],
    };
    let mut why = String::new();
    for source in sources {
        let (tool, args) = match source {
            EventSource::Github => {
                let (repo, number) = key.split_once('#').unwrap_or_default();
                let number: u64 = number.parse().map_err(|_| "That is no GitHub issue.")?;
                (
                    Tool::Github,
                    json!({"action":"get_issue","repo":repo,"number":number}),
                )
            }
            EventSource::Gitlab => {
                let (project, iid) = key.split_once('#').unwrap_or_default();
                let iid: u64 = iid.parse().map_err(|_| "That is no GitLab issue.")?;
                (
                    Tool::Gitlab,
                    json!({"action":"get_issue","project":project,"iid":iid}),
                )
            }
            EventSource::Linear => (Tool::Linear, json!({"action":"get_issue","id":key})),
            _ => (Tool::Jira, json!({"action":"get_issue","key":key})),
        };
        let profile = noyce_core::profiles::DEFAULT_PROFILE_ID;
        match run_approved(db, profile, tool, &args, apis).await {
            Ok(found) => {
                let of = |key: &str| found[key].as_str().unwrap_or_default().to_owned();
                let at = super::watch::time(&found["updated_at"]);
                let mut event =
                    super::watch::event(source, EventKind::Assigned, key, &of("title"), at);
                let body = [of("description"), of("body")].concat();
                event.payload_redacted = redact_chat_content(&body);
                event.url = found["url"].as_str().map(str::to_owned);
                event.repo = key.split_once('#').map(|it| it.0.to_owned());
                event.project_key = key.split_once('-').map(|it| it.0.to_owned());
                if source.has_repos() {
                    event.project_key = None;
                }
                if source == EventSource::Gitlab {
                    event.repo = event.url.as_deref().map(super::gitlab::place);
                }
                return Ok(event);
            }
            Err(error) => {
                why.push_str(&error);
                why.push(' ');
            }
        }
    }
    Err(format!("The ticket could not be read. {}", why.trim()))
}

#[cfg(test)]
mod ticket_tests {
    use super::*;

    #[test]
    fn a_ticket_is_known_by_its_name_or_its_page() {
        let github = Some(EventSource::Github);
        let gitlab = Some(EventSource::Gitlab);
        for (said, meant) in [
            ("acme/shop#7", Some((github, "acme/shop#7"))),
            (
                "https://github.com/acme/shop/issues/7",
                Some((github, "acme/shop#7")),
            ),
            ("shop/web/cart#7", Some((gitlab, "shop/web/cart#7"))),
            (
                "https://git.acme.dev/shop/cart/-/issues/7",
                Some((gitlab, "shop/cart#7")),
            ),
            (
                "https://gitlab.com/shop/cart/-/work_items/7#note_1",
                Some((gitlab, "shop/cart#7")),
            ),
            ("https://gitlab.com/shop/cart/-/merge_requests/7", None),
            ("noy-42", Some((None, "NOY-42"))),
            ("shop#7", None),
        ] {
            let meant = meant.map(|(source, id)| (source, id.to_owned()));
            assert_eq!(ticket(said), meant, "{said}");
        }
    }
}
