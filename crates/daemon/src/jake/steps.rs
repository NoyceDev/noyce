//! A task as a list of steps, as Jake's agent writes it down from what the person said, and what
//! it can do with one that is on.

use super::control::find;
use super::engine::{self, Next};
use super::guest::{Ask, Said};
use super::tools::{text, word};
use chrono::Utc;
use noyce_core::jake::{
    Answer, StepState, TaskStatus, WaitReason, WantedStep, answer_of, list_trouble,
};
use noyce_core::redact::redact_chat_content;
use noyce_store::{Database, JakeStepRow, JakeTask};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Longest part of one report in an answer, in characters.
const MAX_REPORT: usize = 2_500;

pub(super) fn definition() -> Value {
    let word = json!({ "type": "string" });
    json!({
        "name": "noyce_steps",
        "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false },
        "description": "A task for several agents or computers, one after the other. start (project or ticket, what, steps): one step for each thing they asked for, in their order; add none. Each gets the code and the last report. A check that wants changes goes back to who made it, twice at most, then the person is asked. again (one more round), anyway (go on without it): their answer. hand (task, step, agent or on): a step to somebody else, only when they say who. To stop it, cancel in noyce_jake.",
        "inputSchema": {
            "type": "object",
            "required": ["op"],
            "properties": {
                "op": { "type": "string", "enum": ["start", "again", "anyway", "hand"] },
                "project": word, "ticket": word, "task": word,
                "what": { "type": "string", "description": "All they said, in their words." },
                "steps": { "type": "array", "items": {
                    "type": "object",
                    "required": ["what", "changes"],
                    "properties": {
                        "what": word, "agent": word, "model": word, "effort": word,
                        "on": { "type": "string", "description": "Computer they named" },
                        "changes": { "type": "boolean", "description": "false: only reads" },
                        "checks": { "type": "integer", "description": "Number of the step it checks" },
                        "from_chat": { "type": "string", "description": "Chat with the plan or answer it needs" }
                    }
                } },
                "step": { "type": "integer" },
                "agent": word, "model": word, "effort": word, "on": word
            },
            "additionalProperties": false
        }
    })
}

/// The steps in `args`, checked against what is there. None when there are none.
pub(super) async fn read(
    db: &Arc<Mutex<Database>>,
    args: &Value,
) -> Result<Vec<WantedStep>, String> {
    let given = match &args["steps"] {
        Value::Null => return Ok(Vec::new()),
        Value::Array(all) if !all.is_empty() => all,
        _ => return Err("Pass steps as a list with at least one step.".to_owned()),
    };
    let mut list = Vec::new();
    for (step, number) in given.iter().zip(1..) {
        let of = |why: String| format!("Step {number}: {why}");
        let who = super::tools::wanted(step).await.map_err(of)?;
        let who = who.unwrap_or_default();
        let from_chat = match word(step, "from_chat") {
            Some(chat) => {
                let chat = super::chats::find(db, &json!({"chat": chat})).await;
                chat.map_err(of)?["id"].as_str().map(str::to_owned)
            }
            None => None,
        };
        let changes = step["changes"].as_bool();
        list.push(WantedStep {
            what: redact_chat_content(word(step, "what").unwrap_or_default()),
            agent: who.agent,
            model: who.model,
            effort: who.effort,
            on: word(step, "on").map(str::to_owned),
            changes: changes.ok_or_else(|| {
                of("pass changes: true when it may edit, false when it only reads.".to_owned())
            })?,
            checks: step["checks"]
                .as_u64()
                .map(|it| u32::try_from(it).unwrap_or(u32::MAX)),
            from_chat,
            ..WantedStep::default()
        });
    }
    match list_trouble(&list) {
        Some(why) => Err(why),
        None => Ok(list),
    }
}

/// `again` and `anyway`: the person's answer about a check. `hand`: a step to somebody else.
pub(super) async fn work(
    db: &Arc<Mutex<Database>>,
    op: &str,
    args: &Value,
) -> Result<String, String> {
    let name = word(args, "task").ok_or("Pass task: which one.")?;
    let mut other = if op == "hand" {
        let who = super::tools::wanted(args).await?.unwrap_or_default();
        let other = WantedStep {
            agent: who.agent,
            model: who.model,
            effort: who.effort,
            on: word(args, "on").map(str::to_owned),
            ..WantedStep::default()
        };
        if other.agent.is_none() && other.on.is_none() {
            return Err("Pass agent or on: who does it, or where.".to_owned());
        }
        Some(other)
    } else {
        None
    };
    if let Some(on) = other.as_mut().and_then(|it| it.on.as_mut()) {
        let task = find(&*db.lock().await, name)?;
        let all = super::tools::projects(&*db.lock().await).map_err(text)?;
        let home = all.into_iter().find(|it| it.id == task.project_id);
        let home = home.ok_or("The project of that task is no longer in Noyce.")?;
        if let Some(machine) = super::spot::at(db, home, on).await?.machine() {
            *on = machine.name;
        }
    }
    let guard = db.lock().await;
    let task = find(&guard, name)?;
    let now = Utc::now();
    match &other {
        Some(other) => {
            let step = args["step"].as_u64().and_then(|it| u32::try_from(it).ok());
            engine::name_another(&guard, &task.id, step, other, now)?;
        }
        None => engine::go_on(&guard, &task.id, op == "again", now)?,
    }
    let task = guard.jake_task(&task.id).map_err(text)?.unwrap_or(task);
    let steps = guard.jake_steps(&task.id).map_err(text)?;
    Ok(format!("It goes on.{}", told(&guard, &task, &steps)))
}

/// The list as the message in the conversation shows it: who, where, and how each step stands.
pub(super) fn shown(db: &Database, task: &JakeTask, steps: &[JakeStepRow]) -> Vec<Value> {
    let list = engine::list(task);
    if list.is_empty() {
        return Vec::new();
    }
    let me = super::hop::own_id();
    let known = db.jake_settings().unwrap_or_default().machines;
    let own = known.iter().find(|it| it.id == me);
    let own = own.map_or_else(crate::bot_lease::machine_name, |it| it.name.clone());
    let next = engine::next(task, steps);
    let rows = list.iter().zip(1..).map(|(step, place)| {
        let row = steps.iter().rfind(|it| it.place == Some(place));
        let agent = row.and_then(|it| it.agent.as_ref()).or(step.agent.as_ref());
        let machine = row.and_then(|it| it.machine_id.as_ref());
        json!({
            "place": place,
            "what": step.what,
            "agent": agent,
            "who": agent.map_or_else(
                || "An agent".to_owned(),
                |it| crate::commit_writer::agent_name(db, it),
            ),
            "on": step.on.as_ref().unwrap_or(&own),
            "machine": machine.filter(|it| known.iter().any(|one| one.id == **it)),
            "step": row.map(|it| &it.id),
            "chat": row.and_then(|it| it.chat.as_ref().or(it.run_id.as_ref())),
            "round": row.map_or(1, |it| it.round),
            "how": how(task, row, &next, place),
        })
    });
    rows.collect()
}

fn how(task: &JakeTask, row: Option<&JakeStepRow>, next: &Next, place: u32) -> &'static str {
    match row {
        _ if *next == (Next::Ask { place }) => return "asks",
        Some(row) if row.finished_at.is_none() => {
            return match row.state {
                StepState::Sending => "sending",
                StepState::Back => "back",
                _ => "working",
            };
        }
        Some(row) if engine::is_done(row) => {
            let check = list_step(task, place).is_some_and(|it| it.checks.is_some());
            let said = row.report.as_deref().map(answer_of);
            return if check && said == Some(Answer::Changes) {
                "changes"
            } else {
                "done"
            };
        }
        _ => {}
    }
    let turn = matches!(next, Next::Step { place: Some(it), .. } if *it == place);
    match task.status {
        TaskStatus::Cancelled | TaskStatus::Failed | TaskStatus::Discarded => "stopped",
        TaskStatus::Waiting if turn && task.wait == Some(WaitReason::Approval) => "asks",
        TaskStatus::Waiting if turn => "waits",
        _ => "next",
    }
}

fn list_step(task: &JakeTask, place: u32) -> Option<&WantedStep> {
    engine::list(task).get(place as usize - 1)
}

/// The chat of a step, wherever it is: what was said, after the person's `text` was sent to it.
pub(super) async fn chat(
    db: &Arc<Mutex<Database>>,
    reach: &super::far::Reach,
    id: &str,
    text: Option<&str>,
) -> Result<Value, String> {
    let (step, settings) = {
        let db = db.lock().await;
        let mut found = None;
        for task in db.jake_tasks(false).map_err(self::text)? {
            let steps = db.jake_steps(&task.id).map_err(self::text)?;
            found = found.or_else(|| steps.into_iter().find(|it| it.id == id));
        }
        let step = found.ok_or("That step is gone.")?;
        (step, db.jake_settings().map_err(self::text)?)
    };
    let machine = step.machine_id.as_ref();
    let machine = machine.and_then(|id| settings.machines.iter().find(|it| it.id == *id));
    let (on, messages, busy) = match machine {
        Some(machine) => {
            let ask = Ask::Chat {
                id: step.id,
                text: text.map(str::to_owned),
            };
            match reach(machine.clone(), ask).await? {
                Said::Chat { messages, busy } => (Some(&machine.name), messages, busy),
                Said::No { why } => return Err(why),
                _ => return Err(format!("{} does not have that chat.", machine.name)),
            }
        }
        None => {
            let chat = step.chat.or(step.run_id).ok_or("It has no chat yet.")?;
            let messages = super::chats::talk(db, &chat, text).await?;
            (None, messages, step.finished_at.is_none())
        }
    };
    Ok(json!({"type": "jake", "on": on, "messages": messages, "busy": busy}))
}

/// The list with how each step stands, for his agent.
pub(super) fn told(db: &Database, task: &JakeTask, steps: &[JakeStepRow]) -> String {
    let mut out = String::new();
    let next = engine::next(task, steps);
    for (step, place) in engine::list(task).iter().zip(1..) {
        let row = steps.iter().rfind(|it| it.place == Some(place));
        let agent = row.and_then(|it| it.agent.as_ref()).or(step.agent.as_ref());
        let agent = agent.map_or_else(
            || "any agent".to_owned(),
            |it| crate::commit_writer::agent_name(db, it),
        );
        let on = step.on.as_ref().map(|it| format!(" on {it}"));
        let how = match row {
            _ if next == (Next::Ask { place }) => "waits for the person's answer",
            Some(it) => it.verdict.as_deref().unwrap_or("running"),
            None => "not begun",
        };
        let round = row.filter(|it| it.round > 1);
        let round = round.map(|it| format!(", round {}", it.round));
        let _ = write!(
            out,
            "\n{place}. {} ({agent}{}): {how}{}",
            step.what,
            on.unwrap_or_default(),
            round.unwrap_or_default()
        );
    }
    let last = steps.iter().rfind(|it| it.report.is_some());
    if let Some((place, report)) = last.and_then(|it| Some((it.place?, it.report.as_ref()?))) {
        let report: String = report.chars().take(MAX_REPORT).collect();
        let _ = write!(out, "\n\n[step {place} reported]\n{report}");
    }
    out
}
