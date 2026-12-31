use noyce_core::notifications::{Notice, NotificationEventKind, sanitize_push_id, together};
use noyce_store::{AutomationNotice, Database};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::sync::Mutex;

// All new SQLite work runs off the async executor.
pub(crate) async fn store<T: Send + 'static>(
    db: &Arc<Mutex<Database>>,
    action: impl FnOnce(&Database) -> Result<T, noyce_store::Error> + Send + 'static,
) -> Result<T, String> {
    let guard = db.clone().lock_owned().await;
    tokio::task::spawn_blocking(move || action(&guard))
        .await
        .map_err(|_| "Local storage worker stopped".to_owned())?
        .inspect_err(|error| tracing::warn!("local storage: {error}"))
        .map_err(|_| "Could not access local automation storage".to_owned())
}

pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: Value) -> Value {
    match request_inner(db, request).await {
        Ok(reply) => reply,
        Err(message) => json!({"type":"error","message":message}),
    }
}

/// The request's scheduled-message ID: 1 to 128 letters, digits, `-` or `_`.
fn schedule_id(request: &Value) -> Result<String, String> {
    request["id"]
        .as_str()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        })
        .map(str::to_owned)
        .ok_or_else(|| "Invalid schedule ID: use 1 to 128 letters, digits, '-' or '_'.".to_owned())
}

async fn try_deliver_now(db: &Arc<Mutex<Database>>, conversation: &str, id: &str) {
    for attempt in 0..5 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        deliver_due_inner(db, Some(id)).await;
        let pending = store(db, {
            let conversation = conversation.to_owned();
            let id = id.to_owned();
            move |db| {
                Ok(db
                    .get_scheduled_message(&conversation, &id)?
                    .is_some_and(|m| m.status == "pending"))
            }
        })
        .await;
        if !matches!(pending, Ok(true)) {
            break;
        }
    }
}

/// Whether messages written earlier wait to go out now. A new one goes after them: between two
/// turns the agent is free for a moment, and it would go first. After a Stop they wait for it.
pub(crate) async fn others_go_first(db: &Arc<Mutex<Database>>, conversation: &str) -> bool {
    if is_held(db, conversation).await {
        return false;
    }
    let conversation = conversation.to_owned();
    let now = chrono::Utc::now().timestamp();
    store(db, move |db| db.scheduled_messages(&conversation))
        .await
        .is_ok_and(|all| {
            all.iter()
                .any(|it| it.status == "pending" && it.due_at <= now)
        })
}

/// Status of a scheduled message, or `None` when it is gone.
pub(crate) async fn message_status(
    db: &Arc<Mutex<Database>>,
    conversation: &str,
    id: &str,
) -> Option<String> {
    let conversation = conversation.to_owned();
    let id = id.to_owned();
    store(db, move |db| {
        Ok(db
            .get_scheduled_message(&conversation, &id)?
            .map(|m| m.status))
    })
    .await
    .ok()
    .flatten()
}

/// The receipt Send now returns: what was done, where the message is, and plain words for it.
fn send_now_ack(
    conversation: &str,
    id: &str,
    mode: &str,
    delivery: &str,
    interrupted: bool,
    needs_interrupt: bool,
) -> Value {
    let message = match (mode, delivery) {
        (_, "uncertain") => {
            "Could not confirm the agent received the message. It is kept in the queue to send again or dismiss."
        }
        ("steer", "delivered") => "Added to the running turn.",
        ("native_queue", "delivered") => {
            "In the agent's own queue. It goes in at the agent's next step, and shows here until then."
        }
        ("background", "delivered") => "Moved the running command to the background and sent.",
        ("background", _) => "Moved the running command to the background. The message goes next.",
        ("interrupt", "delivered") => "Stopped the turn and sent.",
        ("interrupt", _) if interrupted => "Stopped the turn. The message goes next.",
        (_, "delivered") => "Sent.",
        _ if needs_interrupt => {
            "Queued for when the agent finishes. Interrupt and send to stop it now."
        }
        _ => "Queued for when the agent is ready.",
    };
    json!({
        "type": "send_now_ack",
        "session_id": conversation,
        "id": id,
        "send_now_mode": mode,
        "delivery": delivery,
        "interrupted": interrupted,
        "needs_interrupt": needs_interrupt,
        "message": message,
    })
}

/// Sends a queued message now.
///
/// Order: the agent's native non-destructive path (background the running command, steer the
/// running turn, or type into the agent's own queue), else deliver if idle. A busy agent with no
/// such path is stopped when the person asked for it: `now` is their Send now, `interrupt` skips
/// the gentle paths. Without either (Send all, messages between chats) nothing is stopped: the
/// message stays queued and the reply says `needs_interrupt`. Runs outside the conversation lock
/// because the interrupt takes it.
/// Chats whose queued messages wait because the person pressed Stop. The agents' own CLIs keep
/// queued messages unsent after Esc; Noyce sent them about two seconds after the turn ended,
/// so Stop could not stop the work the person had lined up. Keyed by conversation root and
/// released by the person's next message, Send now or Send all. Kept in memory: a restarted
/// daemon delivers the queue as before.
static HELD_AFTER_STOP: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::LazyLock::new(Default::default);

/// Holds a chat's queue after the person stopped its turn.
pub(crate) fn hold_after_stop(root: &str) {
    if let Ok(mut held) = HELD_AFTER_STOP.lock() {
        held.insert(root.to_owned());
    }
}

/// Lets a chat's queue deliver again.
pub(crate) fn release_hold(root: &str) {
    if let Ok(mut held) = HELD_AFTER_STOP.lock() {
        held.remove(root);
    }
}

/// Messages Send now typed into a terminal agent's own queue (Claude Code shows them as
/// `Queued`), by conversation. The agent holds them until its next step, so the Queued panel
/// keeps showing them while the agent's screen shows its queue and the chat does not have them.
/// Each with where the chat ended when it was sent. Kept in memory: the agent's queue lives only
/// as long as its terminal does.
static IN_AGENT_QUEUE: std::sync::LazyLock<std::sync::Mutex<AgentQueues>> =
    std::sync::LazyLock::new(Default::default);

type AgentQueues = std::collections::HashMap<String, Vec<(i64, Value)>>;

/// Takes out what the chat has by now. The screen alone does not tell: it shows a queue for the
/// end of a background command too.
fn drop_taken(waiting: &mut Vec<(i64, Value)>, chat: &[(i64, noyce_core::ChatEvent)]) {
    let plain = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    // The same words sent twice are two messages.
    let mut after = 0;
    waiting.retain_mut(|(sent, item)| {
        *sent = after.max(*sent);
        let text = plain(item["text"].as_str().unwrap_or_default());
        let taken = chat.iter().find(|(seq, it)| {
            let said = plain(&it.content);
            *seq > *sent
                && it.role == noyce_core::ChatRole::User
                // Claude Code puts a paste in a tag.
                && (said == text || said.starts_with("<pasted_content") && said.contains(&text))
        });
        after = taken.map_or(after, |it| it.0);
        taken.is_none()
    });
}

fn in_agent_queue() -> std::sync::MutexGuard<'static, AgentQueues> {
    IN_AGENT_QUEUE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What still waits in the agent's own queue: not in the chat yet, and the agent's screen still
/// shows a queue (its host is not gone).
async fn agent_queue_items(db: &Arc<Mutex<Database>>, conversation: &str) -> Vec<Value> {
    let sent = in_agent_queue()
        .get(conversation)
        .and_then(|it| it.iter().map(|it| it.0).min());
    let Some(sent) = sent else {
        return Vec::new();
    };
    let id = conversation.to_owned();
    let chat = store(db, move |db| {
        db.conversation_chat_after_seq(&id, sent, 5000)
    })
    .await
    .unwrap_or_default();
    let host = store(db, {
        let conversation = conversation.to_owned();
        move |db| {
            let hosted = noyce_pty::list_active_sessions();
            let sessions = crate::remote::binding_sessions(db, &[&conversation], &hosted)?;
            Ok(crate::remote::conversation_host(db, &conversation, &sessions, &hosted)?.cloned())
        }
    })
    .await
    .ok()
    .flatten();
    let queued = match &host {
        Some(record) => noyce_pty::native_turn_controls(record)
            .await
            .map(|state| state.native_queue),
        None => Some(false),
    };
    let mut waiting = in_agent_queue();
    if let Some(items) = waiting.get_mut(conversation) {
        drop_taken(items, &chat);
    }
    match queued {
        // An unreachable host proves nothing either way: keep showing them.
        Some(true) | None => waiting
            .get(conversation)
            .map(|items| items.iter().map(|it| it.1.clone()).collect())
            .unwrap_or_default(),
        Some(false) => {
            waiting.remove(conversation);
            Vec::new()
        }
    }
}

/// Whether the person's Stop holds the queue of `conversation`.
pub(crate) async fn is_held(db: &Arc<Mutex<Database>>, conversation: &str) -> bool {
    let id = conversation.to_owned();
    store(db, move |db| db.conversation_id(&id))
        .await
        .is_ok_and(|root| held_after_stop(&root))
}

fn held_after_stop(root: &str) -> bool {
    HELD_AFTER_STOP.lock().is_ok_and(|held| held.contains(root))
}

/// Lets a chat's queue deliver again after the person acted in it.
pub(crate) async fn release_hold_for(db: &Arc<Mutex<Database>>, conversation: &str) {
    let id = conversation.to_owned();
    if let Ok(root) = store(db, move |db| db.conversation_id(&id)).await {
        release_hold(&root);
    }
}

/// Stops the running turn and sends the message as soon as the agent takes one. A question or
/// approval on screen is left alone, and the message then waits for its answer.
async fn stop_and_send(
    db: &Arc<Mutex<Database>>,
    conversation: &str,
    id: &str,
    hosted: bool,
) -> Value {
    let nanos = crate::unique_id::unique_nanos();
    let stop = crate::interrupt::command(
        db,
        json!({"session_id": conversation, "request_id": format!("now-{nanos}")}),
    )
    .await;
    let interrupted = stop["sent"].as_bool().unwrap_or(false);
    // That Stop held the queue, and with it the very message it was for.
    release_hold_for(db, conversation).await;
    let mut delivery = "queued";
    // An agent takes a moment to end its turn.
    for _ in 0..if interrupted { 6 } else { 1 } {
        if hosted {
            try_deliver_now(db, conversation, id).await;
        }
        delivery = delivery_of(message_status(db, conversation, id).await);
        if delivery != "queued" {
            break;
        }
    }
    send_now_ack(conversation, id, "interrupt", delivery, interrupted, false)
}

async fn send_now(
    db: &Arc<Mutex<Database>>,
    conversation: String,
    request: &Value,
) -> Result<Value, String> {
    let id = schedule_id(request)?;
    let interrupt = request["interrupt"].as_bool() == Some(true);
    let now = request["now"].as_bool() == Some(true);
    release_hold_for(db, &conversation).await;
    let moved = store(db, {
        let conversation = conversation.clone();
        let id = id.clone();
        move |db| db.send_message_now(&conversation, &id)
    })
    .await?;
    if !moved {
        return Err("That message was already sent.".into());
    }
    let host = store(db, {
        let conversation = conversation.clone();
        move |db| {
            let hosted = noyce_pty::list_active_sessions();
            let sessions = crate::remote::binding_sessions(db, &[&conversation], &hosted)?;
            Ok(crate::remote::conversation_host(db, &conversation, &sessions, &hosted)?.cloned())
        }
    })
    .await?;
    let controls = match &host {
        Some(record) => noyce_pty::native_turn_controls(record).await,
        None => None,
    };
    let busy = controls.as_ref().and_then(|c| c.busy);
    if interrupt {
        return Ok(stop_and_send(db, &conversation, &id, host.is_some()).await);
    }
    if let (Some(record), Some(controls)) = (&host, &controls) {
        if controls.can_background {
            noyce_pty::native_turn_action(record, "background", "")
                .await
                .map_err(|e| e.to_string())?;
            try_deliver_now(db, &conversation, &id).await;
            // Claude keeps working after backgrounding; its own queue takes the message.
            if message_status(db, &conversation, &id).await.as_deref() == Some("pending")
                && let Some(state) = noyce_pty::native_turn_controls(record).await
                && state.send_now_mode == "native_queue"
                && state.busy == Some(true)
            {
                let delivery = native_send(db, &conversation, &id, record, "native_queue").await?;
                return Ok(send_now_ack(
                    &conversation,
                    &id,
                    "background",
                    delivery,
                    false,
                    false,
                ));
            }
            let delivery = delivery_of(message_status(db, &conversation, &id).await);
            if delivery != "queued" || !now {
                return Ok(send_now_ack(
                    &conversation,
                    &id,
                    "background",
                    delivery,
                    false,
                    false,
                ));
            }
        }
        if busy == Some(true) && matches!(controls.send_now_mode.as_str(), "steer" | "native_queue")
        {
            let mode = controls.send_now_mode.clone();
            let delivery = native_send(db, &conversation, &id, record, &mode).await?;
            if delivery != "queued" {
                return Ok(send_now_ack(
                    &conversation,
                    &id,
                    &mode,
                    delivery,
                    false,
                    false,
                ));
            }
        }
    }
    // No non-destructive native path: deliver when the agent is at its prompt, else it waits.
    if host.is_some() {
        try_deliver_now(db, &conversation, &id).await;
    }
    let delivery = delivery_of(message_status(db, &conversation, &id).await);
    let mode = if delivery == "delivered" {
        "direct"
    } else {
        "queue"
    };
    let needs_interrupt = delivery == "queued" && busy != Some(false) && host.is_some();
    if needs_interrupt && now {
        return Ok(stop_and_send(db, &conversation, &id, true).await);
    }
    Ok(send_now_ack(
        &conversation,
        &id,
        mode,
        delivery,
        false,
        needs_interrupt,
    ))
}

/// Adds what still waits to the turn that runs now, in order and each as its own message. How
/// many the agent took; none where it takes nothing while it works.
async fn join_turn(db: &Arc<Mutex<Database>>, conversation: &str) -> usize {
    let read = store(db, {
        let conversation = conversation.to_owned();
        move |db| {
            let hosted = noyce_pty::list_active_sessions();
            let sessions = crate::remote::binding_sessions(db, &[&conversation], &hosted)?;
            let host = crate::remote::conversation_host(db, &conversation, &sessions, &hosted)?;
            Ok((host.cloned(), db.scheduled_messages(&conversation)?))
        }
    });
    let Ok((Some(record), waiting)) = read.await else {
        return 0;
    };
    // A turn that was just started takes a moment to show.
    let mut mode = None;
    for _ in 0..15 {
        let Some(controls) = noyce_pty::native_turn_controls(&record).await else {
            return 0;
        };
        if !matches!(
            controls.send_now_mode.as_str(),
            "steer" | "native_queue" | "background"
        ) {
            return 0;
        }
        if controls.busy == Some(true) && controls.send_now_mode != "background" {
            mode = Some(controls.send_now_mode);
            break;
        }
        // A command that can go to the background keeps running: the agent's queue is enough.
        if controls.busy == Some(true) && matches!(record.agent.as_str(), "claude" | "claude-code")
        {
            mode = Some("native_queue".to_owned());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    }
    let Some(mode) = mode else { return 0 };
    let mut taken = 0;
    // The newest is first in the list.
    for message in waiting.iter().rev().filter(|it| it.status == "pending") {
        match native_send(db, conversation, &message.id, &record, &mode).await {
            Ok("delivered") => taken += 1,
            _ => break,
        }
    }
    taken
}

/// Maps a stored status to the receipt's delivery state.
fn delivery_of(status: Option<String>) -> &'static str {
    match status.as_deref() {
        Some("delivered") => "delivered",
        Some("uncertain" | "failed") => "uncertain",
        _ => "queued",
    }
}

/// Hands a claimed message to the agent's native steer or queue. A refusal before anything
/// was sent returns it to the queue; an unknown outcome keeps its text as uncertain.
async fn native_send(
    db: &Arc<Mutex<Database>>,
    conversation: &str,
    id: &str,
    record: &noyce_pty::SessionRecord,
    action: &str,
) -> Result<&'static str, String> {
    let (sent, message) = store(db, {
        let conversation = conversation.to_owned();
        let id = id.to_owned();
        move |db| {
            let sent = db.last_chat_seq()?;
            let message = db.get_scheduled_message(&conversation, &id)?;
            let claimed = db.claim_message(&id)?;
            Ok((sent, message.filter(|_| claimed)))
        }
    })
    .await?;
    let message = message.ok_or("That message was already sent.")?;
    let id = id.to_owned();
    let Some(words) = message.deliverable_text() else {
        store(db, move |db| db.finish_message(&id, "failed")).await?;
        return Err(SECRET_GONE.into());
    };
    let result = noyce_pty::native_turn_action(record, action, &words).await;
    match result {
        Ok(()) => {
            if action == "native_queue" {
                in_agent_queue()
                    .entry(conversation.to_owned())
                    .or_default()
                    .push((sent, json!({"id": id, "text": message.text})));
            }
            store(db, move |db| db.finish_message(&id, "delivered")).await?;
            Ok("delivered")
        }
        Err(noyce_pty::Error::NotReady) => {
            store(db, move |db| db.release_message(&id)).await?;
            Ok("queued")
        }
        Err(_) => {
            store(db, move |db| db.finish_message(&id, "uncertain")).await?;
            Ok("uncertain")
        }
    }
}

async fn request_inner(db: &Arc<Mutex<Database>>, request: Value) -> Result<Value, String> {
    let kind = request["type"].as_str().unwrap_or("");
    if kind == "notices" {
        return Ok(
            json!({"type":"notices","notices":store(db,Database::automation_notices).await?}),
        );
    }
    if kind == "routing" {
        if let Some(value) = request["policy"].as_str() {
            let policy =
                noyce_core::RoutingPolicy::parse_policy(value).ok_or("Invalid routing policy")?;
            let _control = crate::CONVERSATION_CONTROL.lock().await;
            store(db, move |db| db.save_routing_policy(policy)).await?;
        }
        return Ok(
            json!({"type":"routing","policy":store(db,Database::get_routing_policy).await?.as_str()}),
        );
    }
    let conversation = match request["session_id"].as_str().filter(|id| !id.is_empty()) {
        Some(id) if id.len() <= 128 => id.to_owned(),
        Some(_) => return Err("Choose a conversation".into()),
        // `noyce schedule cancel --id` knows only the message: find the conversation it belongs to.
        None if kind == "cancel_schedule" => {
            let id = schedule_id(&request)?;
            store(db, move |db| db.scheduled_message_conversation(&id))
                .await?
                .ok_or("No scheduled message has that ID. Run `noyce schedule list --session <id>` to see the IDs.")?
        }
        None => return Err("Choose a conversation".into()),
    };
    if kind == "schedules" {
        let (messages, armed, held, resume, supported) = store(db, {
            let id = conversation.clone();
            move |db| {
                let root = db.conversation_id(&id)?;
                let mut armed = false;
                for entry in db.list_resume_queue()? {
                    if db.conversation_id(&entry.session_id)? == root {
                        armed = true;
                        break;
                    }
                }
                let native = db
                    .conversation_target(&id)?
                    .and_then(|(_, native, _)| native)
                    .unwrap_or_else(|| id.clone());
                let supported = db.conversation_launch(&id)?.is_some()
                    && db
                        .get_session_focus_target(&native)?
                        .is_some_and(|target| resume_supported(&target.agent));
                Ok((
                    db.scheduled_messages(&id)?,
                    armed,
                    held_after_stop(&root),
                    db.resume_feedback(&id)?,
                    supported,
                ))
            }
        })
        .await?;
        let native_queue = agent_queue_items(db, &conversation).await;
        return Ok(
            json!({"type":"schedules","session_id":conversation,"messages":messages,"reset_armed":armed,"held_after_stop":held,"native_queue":native_queue,"resume":resume,"resume_supported":supported}),
        );
    }
    if kind == "schedule" || (kind == "resume_on_reset" && request["enabled"] != false) {
        let id = conversation.clone();
        if !store(db, move |db| Ok(db.conversation_launch(&id)?.is_some())).await? {
            return Err("Imported provider sessions are view-only. Start a Noyce conversation to use automation.".into());
        }
    }
    if kind == "send_now" {
        return send_now(db, conversation, &request).await;
    }
    if kind == "send_all" {
        release_hold_for(db, &conversation).await;
        // The batch is durable: every waiting message becomes due now in its order. The first
        // goes through Send now (never stopping work), and the rest join the same turn as
        // messages of their own where the agent takes them while it works. What it does not take
        // goes one per turn as it finishes each.
        let total = store(db, {
            let conversation = conversation.clone();
            move |db| db.make_queue_due(&conversation)
        })
        .await?;
        let first = store(db, {
            let conversation = conversation.clone();
            move |db| db.scheduled_messages(&conversation)
        })
        .await?
        .into_iter()
        .rev()
        .find(|m| m.status == "pending");
        let first_ack = match first {
            Some(message) => {
                Some(send_now(db, conversation.clone(), &json!({"id": message.id})).await?)
            }
            None => None,
        };
        let mut delivered = usize::from(
            first_ack
                .as_ref()
                .is_some_and(|ack| ack["delivery"] == "delivered"),
        );
        if delivered > 0 && total > 1 {
            delivered += join_turn(db, &conversation).await;
        }
        return Ok(json!({
            "type": "send_all_ack",
            "session_id": conversation,
            "count": delivered,
            "total": total,
            "remaining": total.saturating_sub(delivered),
            "first": first_ack,
            "message": if total == 0 {
                "Nothing is waiting to send.".to_owned()
            } else if total == delivered {
                "Sent.".to_owned()
            } else if delivered == 0 {
                format!("This agent takes nothing while it works. All {total} go in order, one per turn, as soon as it is free.")
            } else {
                format!("Sent {delivered} of {total}. The rest go in order as the agent finishes each turn.")
            },
        }));
    }
    let _control = crate::CONVERSATION_CONTROL.lock().await;
    if kind == "resume_on_reset" {
        let id = conversation.clone();
        let current = store(db, {
            let id = id.clone();
            move |db| db.resume_feedback(&id)
        })
        .await?;
        if current["state"] == "resuming" {
            return Err(
                "Resume is already in progress. Check the chat before sending another message."
                    .into(),
            );
        }
        if request["enabled"].as_bool() == Some(false) {
            store(db, move |db| {
                db.save_resume_feedback(
                    &id,
                    "cancelled",
                    "Resume cancelled. Noyce will not continue this chat after reset.",
                )
            })
            .await?;
        } else {
            let by_routing = request["by"] == "routing";
            let refused = store(db, move |db| arm_resume_on_reset(db, &id, by_routing)).await?;
            if let Some(refused) = refused {
                return Err(refused.into());
            }
        }
        let resume = store(db, {
            let id = conversation.clone();
            move |db| db.resume_feedback(&id)
        })
        .await?;
        return Ok(json!({"type":"resume_on_reset_ack","session_id":conversation,"resume":resume}));
    }
    let id = schedule_id(&request)?;
    if kind == "requeue_message" || kind == "dismiss_message" {
        let id = schedule_id(&request)?;
        let requeue = kind == "requeue_message";
        let changed = store(db, {
            let conversation = conversation.clone();
            let id = id.clone();
            move |db| {
                if requeue {
                    db.requeue_message(&conversation, &id)
                } else {
                    db.dismiss_message(&conversation, &id)
                }
            }
        })
        .await?;
        if !changed {
            return Err("That message is no longer waiting for a decision.".into());
        }
        return Ok(json!({"type": format!("{kind}_ack"), "session_id": conversation, "id": id}));
    }
    if kind == "cancel_schedule" {
        let cancelled = store(db, {
            let conversation = conversation.clone();
            let id = id.clone();
            move |db| db.cancel_message(&conversation, &id)
        })
        .await?;
        if !cancelled {
            return Err("That message was already sent, cancelled or is being delivered now, so it can no longer be cancelled.".into());
        }
        notice(
            db,
            &format!("cancel:{id}"),
            &conversation,
            "Scheduled message cancelled.",
        )
        .await;
        return Ok(json!({"type":"cancel_schedule_ack","session_id":conversation}));
    }
    if kind == "update_schedule" {
        let text = request["text"]
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.len() <= 32 * 1024)
            .ok_or("Write a message first.")?
            .to_owned();
        // A scheduled message may also move to a new time, under the same limits as scheduling it.
        let due = match request.get("due_at").filter(|v| !v.is_null()) {
            None => None,
            Some(value) => {
                let due = value.as_i64().ok_or("Choose a delivery time")?;
                let now = chrono::Utc::now().timestamp();
                if due <= now || due > now + 366 * 86400 {
                    return Err("Choose a future time within one year.".into());
                }
                Some(due)
            }
        };
        let updated = store(db, {
            let conversation = conversation.clone();
            let id = id.clone();
            move |db| {
                Ok(db.update_scheduled_message(&conversation, &id, &text)?
                    && due.map_or(Ok(true), |due| {
                        db.reschedule_message(&conversation, &id, due)
                    })?)
            }
        })
        .await?;
        if !updated {
            return Err("That message was already sent and can no longer be edited.".into());
        }
        return Ok(json!({"type":"update_schedule_ack","session_id":conversation,"id":id}));
    }
    if kind != "schedule" {
        return Err("Unsupported automation request".into());
    }
    if !store(db, |db| {
        Ok(db.get_feature_toggles()?.scheduled_messages_enabled)
    })
    .await?
    {
        return Err("Scheduled messages are turned off in Settings.".into());
    }
    if crate::lead::is_own(&id) {
        return Err("That message ID is kept for Noyce's own messages. Use another one.".into());
    }
    let text = request["text"]
        .as_str()
        .ok_or("Missing message")?
        .trim()
        .to_owned();
    let due = request["due_at"].as_i64().ok_or("Choose a delivery time")?;
    let now = chrono::Utc::now().timestamp();
    if text.is_empty()
        || text.encode_utf16().count() > 4000
        || text.starts_with('/')
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        || due <= now
        || due > now + 366 * 86400
    {
        return Err("Write a message of 1 to 4000 characters (no leading '/' or control characters) and pick a delivery time in the future, within one year.".into());
    }
    let conversation_copy = conversation.clone();
    let new = store(db, move |db| {
        let known = db.conversation_launch(&conversation_copy)?.is_some()
            || db.get_session_focus_target(&conversation_copy)?.is_some();
        if !known {
            return Err(noyce_store::Error::Migration("Missing conversation".into()));
        }
        db.schedule_message(&id, &conversation_copy, &text, due)
    })
    .await?;
    if new {
        notice(
            db,
            &format!("saved:{}", request["id"].as_str().unwrap_or_default()),
            &conversation,
            "Scheduled message saved on this laptop.",
        )
        .await;
    }
    Ok(json!({"type":"schedule_ack","session_id":conversation,"id":request["id"]}))
}

pub(crate) async fn notice(
    db: &Arc<Mutex<Database>>,
    key: &str,
    conversation: &str,
    message: &str,
) {
    // The phone's delivery takes no other characters.
    let key = noyce_core::notifications::sanitize_push_id(key);
    let (conversation, message) = (conversation.to_owned(), message.to_owned());
    if store(db, move |db| {
        db.automation_notice(&key, &conversation, &message)
    })
    .await
    .is_err()
    {
        tracing::warn!("automation notification could not be recorded");
    }
}

pub(crate) fn provider(agent: &str) -> &str {
    match agent {
        "anthropic" | "claude" | "claude-code" => "claude-code",
        "openai" | "codex" => "codex",
        value => value,
    }
}

#[derive(Default, Clone)]
pub(crate) struct Observations {
    quota_checkpoint: Arc<std::sync::Mutex<Option<Value>>>,
    engine: Arc<std::sync::Mutex<noyce_core::notifications::NotificationEngine>>,
    watched: Arc<std::sync::Mutex<Option<Watched>>>,
}

/// What notifications are judged by. Reading it walks a thousand chats and every limit, which is
/// most of what an idle Noyce would do if it did so every second.
#[derive(Clone)]
struct Watched {
    mark: (i64, u64),
    read: std::time::Instant,
    managed_only: bool,
    sessions: Arc<Vec<noyce_core::Session>>,
    quotas: Arc<Vec<noyce_core::QuotaSnapshot>>,
}

/// The oldest a kept reading gets: whether an old limit error still counts depends on the time.
const WATCHED_FOR: std::time::Duration = std::time::Duration::from_secs(60);

/// The chats and limits, read again only when something in the database changed.
fn watched(
    db: &Database,
    kept: Option<Watched>,
    managed_only: bool,
) -> Result<Watched, noyce_store::Error> {
    // From before the reads: what is written meanwhile is read the next time.
    let mark = db.changes_mark()?;
    if let Some(kept) = kept
        && kept.mark == mark
        && kept.managed_only == managed_only
        && kept.read.elapsed() < WATCHED_FOR
    {
        return Ok(kept);
    }
    let mut sessions = db.list_active_sessions(1000)?;
    if managed_only {
        sessions.retain(|session| db.conversation_launch(&session.id).ok().flatten().is_some());
    }
    Ok(Watched {
        mark,
        read: std::time::Instant::now(),
        managed_only,
        sessions: Arc::new(sessions),
        quotas: Arc::new(db.get_latest_quota_snapshots()?),
    })
}

impl Observations {
    fn engine(&self) -> std::sync::MutexGuard<'_, noyce_core::notifications::NotificationEngine> {
        self.engine
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub(crate) fn shared_observations() -> Observations {
    static SHARED: std::sync::OnceLock<Observations> = std::sync::OnceLock::new();
    SHARED.get_or_init(Observations::default).clone()
}

/// Tells the person that an agent, or Jake, waits for their answer.
pub(crate) async fn notify_held_approval(db: &Arc<Mutex<Database>>, agent: &str, id: &str) {
    if agent == "Jake" {
        let asked = crate::approvals::global().pending();
        let asked = asked.into_iter().rev();
        let last = asked.filter(|it| it.agent == agent && it.session_id == id);
        let on = store(db, |db| Ok(db.get_notification_settings()?.jake)).await;
        if let Some(card) = last.take(1).next().filter(|_| on.unwrap_or(true)) {
            let key = format!("jake-asks:{}", card.id);
            notice(db, &key, noyce_store::JAKE, &card.summary).await;
        }
        return;
    }
    let Some(agent) = noyce_core::AgentId::parse(agent) else {
        return;
    };
    let id = id.to_owned();
    let lookup = id.clone();
    let session = store(db, move |db| {
        let native = db
            .conversation_target(&lookup)?
            .and_then(|(_, native, _)| native);
        let composite = noyce_core::Session::compose_id(agent, &lookup);
        Ok(db.list_active_sessions(1000)?.into_iter().find(|session| {
            session.id == lookup
                || session.id == composite
                || native.as_deref() == Some(session.id.as_str())
        }))
    })
    .await
    .ok()
    .flatten();
    let now = chrono::Utc::now();
    let session = session.unwrap_or_else(|| noyce_core::Session {
        id: if id.starts_with(&format!("{}:", agent.as_str())) {
            id
        } else {
            noyce_core::Session::compose_id(agent, &id)
        },
        agent,
        surface: noyce_core::Surface::Cli,
        project_id: String::new(),
        parent_session_id: None,
        model: None,
        title: None,
        state: noyce_core::SessionState::AwaitingApproval,
        pid: None,
        started_at: now,
        last_event_at: now,
    });
    notify_approval_waiting_hook(db, &mut shared_observations(), &session).await;
}

/// HOOK POINT (phone-approvals feature): External live approval hooks
/// (e.g. `PermissionRequest` hook handlers) should call this helper so desktop
/// and paired-phone notifications fire immediately, share burst grouping, and
/// deduplicate against subsequent polling.
pub(crate) async fn notify_approval_waiting_hook(
    db: &Arc<Mutex<Database>>,
    observations: &mut Observations,
    session: &noyce_core::Session,
) {
    let settings = store(db, Database::get_notification_settings)
        .await
        .unwrap_or_default();
    if settings.managed_only {
        let id = session.id.clone();
        if !store(db, move |db| Ok(db.conversation_launch(&id)?.is_some()))
            .await
            .unwrap_or(false)
        {
            return;
        }
    }
    let batch =
        observations
            .engine()
            .record_approval_waiting_hint(session, &settings, chrono::Utc::now());
    if let Some(batch) = batch {
        record_batch_notice(db, batch).await;
    }
}

/// Maps a notification decision to a Slack event kind. `NeedsAttention` is only
/// raised when a session enters the error state, so it is reported as "errored".
fn slack_kind(
    event: noyce_core::notifications::NotificationEventKind,
) -> Option<crate::slack::SlackEventKind> {
    use crate::slack::SlackEventKind as K;
    use noyce_core::notifications::NotificationEventKind as N;
    match event {
        N::ApprovalWaiting => Some(K::AgentNeedsInput),
        N::TurnFinished | N::SessionStopped => Some(K::AgentFinished),
        N::NeedsAttention => Some(K::AgentErrored),
        _ => None,
    }
}

/// What the agent wrote before this is not what it finished with.
pub(crate) const JUST_NOW: chrono::Duration = chrono::Duration::minutes(10);

async fn record_batch_notice(
    db: &Arc<Mutex<Database>>,
    mut batch: noyce_core::notifications::NotificationBatch,
) {
    // A worker reports to the chat that started it, and only that chat notifies the person. A
    // worker that cannot go on without the person's answer still asks, and opens where to give it.
    let chats: Vec<String> = batch
        .decisions
        .iter()
        .map(|it| it.conversation_id.clone())
        .collect();
    let leads = store(db, move |db| {
        let mut leads = std::collections::HashMap::new();
        for chat in chats {
            if let Some(lead) = crate::workers::lead_of(db, &chat)? {
                leads.insert(chat, lead);
            }
        }
        Ok(leads)
    })
    .await
    .unwrap_or_default();
    batch.decisions.retain(|it| {
        it.payload.event == NotificationEventKind::ApprovalWaiting
            || !leads.contains_key(&it.conversation_id)
    });
    for decision in &batch.decisions {
        let Some(kind) = slack_kind(decision.payload.event) else {
            continue;
        };
        let (project_name, project_key, _) =
            crate::slack::session_project(db, &decision.conversation_id).await;
        // Metadata only: the session title can echo prompt text, so it is never sent.
        crate::slack::dispatch(
            db.clone(),
            crate::slack::SlackEvent {
                kind,
                project_name,
                project_key,
                agent_name: decision.payload.agent.clone(),
                summary: None,
                link_url: None,
            },
        );
    }
    let recorded = store(db, move |db| {
        let his = db.jake_sessions()?;
        let preview = db.get_notification_settings()?.preview;
        for mut it in batch.decisions {
            let chat = &it.conversation_id;
            let ended = matches!(
                it.payload.event,
                NotificationEventKind::TurnFinished | NotificationEventKind::SessionStopped
            );
            if ended && his.contains(chat) {
                // Jake says himself how it went.
                continue;
            }
            if let Some(title) = db.chat_title(chat)? {
                it.payload.session_title = title;
            }
            let said = match it.payload.event {
                NotificationEventKind::TurnFinished if preview => {
                    db.finished_answer(chat, chrono::Utc::now() - JUST_NOW)?
                }
                NotificationEventKind::ApprovalWaiting if preview => asked_in(db, chat)?,
                NotificationEventKind::ApprovalWaiting => None,
                _ => it.detail,
            };
            let words = noyce_core::notifications::notice(&it.payload, said.as_deref());
            db.automation_notice_with_push(
                &sanitize_push_id(&it.dedup_id),
                chat,
                Some(&words.title),
                &words.body,
                &it.payload,
            )?;
        }
        Ok(())
    });
    if recorded.await.is_err() {
        tracing::warn!("automation notification could not be recorded");
    }
}

/// What the agent of a chat waits for, when Noyce holds the question.
fn asked_in(db: &Database, chat: &str) -> Result<Option<String>, noyce_store::Error> {
    let root = db.conversation_id(chat)?;
    for it in crate::approvals::global().pending().into_iter().rev() {
        let same = chat.ends_with(&format!(":{}", it.session_id))
            || db.conversation_id(&it.session_id)? == root;
        if same && it.agent != "Jake" {
            let question = it.questions.into_iter().next().map(|it| it.text);
            return Ok(Some(question.unwrap_or(it.summary)));
        }
    }
    Ok(None)
}

pub(crate) async fn notification_preferences(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    if let Some(value) = request.get("settings") {
        let read = serde_json::from_value::<noyce_core::notifications::NotificationSettings>;
        let settings = match read(value.clone()) {
            Ok(settings) => settings,
            Err(why) => {
                let message = format!("Invalid notification preferences: {why}.");
                return json!({"type":"error","message":message});
            }
        };
        if store(db, move |db| db.save_notification_settings(&settings))
            .await
            .is_err()
        {
            return json!({"type":"error","message":"Notification preferences could not be saved."});
        }
    }
    match store(db, Database::get_notification_settings).await {
        Ok(settings) => json!({"type":"notification_settings","settings":settings}),
        Err(_) => json!({"type":"error","message":"Notification preferences unavailable."}),
    }
}

pub(crate) async fn tick(db: &Arc<Mutex<Database>>, previous: &mut Observations) {
    let _ = store(db, Database::expire_automation_records).await;
    let settings = store(db, Database::get_notification_settings)
        .await
        .unwrap_or_default();
    let managed_only = settings.managed_only;
    let kept = previous.watched.lock().ok().and_then(|it| it.clone());
    let now = store(db, move |db| watched(db, kept, managed_only))
        .await
        .ok();
    let (sessions, quotas) = now
        .as_ref()
        .map(|it| (Arc::clone(&it.sessions), Arc::clone(&it.quotas)))
        .unwrap_or_default();
    if let Ok(mut kept) = previous.watched.lock() {
        *kept = now;
    }
    let needs_restore = previous
        .quota_checkpoint
        .lock()
        .map(|saved| saved.is_none())
        .unwrap_or(false);
    if needs_restore && let Ok(saved) = store(db, Database::quota_notification_checkpoint).await {
        previous.engine().restore_quota_checkpoint(saved.clone());
        if let Ok(mut cache) = previous.quota_checkpoint.lock() {
            *cache = Some(saved);
        }
    }
    let batch = previous
        .engine()
        .evaluate(&sessions, &quotas, &settings, chrono::Utc::now());
    let checkpoint = previous.engine().quota_checkpoint();
    let changed = previous
        .quota_checkpoint
        .lock()
        .map(|saved| saved.as_ref() != Some(&checkpoint))
        .unwrap_or(false);
    if changed {
        let value = checkpoint.clone();
        if store(db, move |db| db.save_quota_notification_checkpoint(&value))
            .await
            .is_ok()
            && let Ok(mut saved) = previous.quota_checkpoint.lock()
        {
            *saved = Some(checkpoint);
        }
    }
    if let Some(batch) = batch {
        record_batch_notice(db, batch).await;
    }
    end_exited_hosts(db).await;
    crate::host_watch::poll(db).await;
    deliver_due(db).await;
    route_limited(db).await;
    resume_due(db).await;
    crate::attachments::prune_if_due().await;
    crate::retention::prune_if_due(db).await;
    crate::tidy::tick(db).await;
    // A running desktop app collects notices itself (`claim_desktop_notices`); the system's own
    // helper shows them only when none has asked recently. Without a helper (Windows) they wait
    // for a desktop app until they expire.
    if !desktop_collects_notices(chrono::Utc::now().timestamp())
        && noyce_platform::has_notification_helper()
        && let Ok(notices) = store(db, claimed).await
    {
        tokio::task::spawn_blocking(move || {
            for it in notices {
                let _ = noyce_platform::send_desktop_notification(&it.title, &it.message);
            }
        });
    }
}

/// More at once than this are shown as one.
const MOST_AT_ONCE: usize = 3;

fn claimed(db: &Database) -> Result<Vec<AutomationNotice>, noyce_store::Error> {
    let mut all = db.claim_automation_notices()?;
    if all.len() > MOST_AT_ONCE {
        let words: Vec<Notice> = all.iter().map(words).collect();
        let one = together(&words);
        all.truncate(1);
        all[0].conversation_id.clear();
        (all[0].title, all[0].message) = (one.title, one.body);
    }
    Ok(all)
}

fn words(it: &AutomationNotice) -> Notice {
    Notice {
        title: it.title.clone(),
        body: it.message.clone(),
    }
}

/// How long after its last request a desktop app still counts as collecting notices. It asks
/// every 5 seconds.
const DESKTOP_CLAIM_FRESH_SECS: i64 = 15;
/// When (Unix seconds) a desktop app last collected notices.
static LAST_DESKTOP_CLAIM: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new(0);

fn desktop_claimed_recently(last: i64, now: i64) -> bool {
    last > 0 && now.saturating_sub(last) <= DESKTOP_CLAIM_FRESH_SECS
}

fn desktop_collects_notices(now: i64) -> bool {
    desktop_claimed_recently(
        LAST_DESKTOP_CLAIM.load(std::sync::atomic::Ordering::Relaxed),
        now,
    )
}

/// Hands pending notices to the desktop app, which shows them itself, and remembers that a
/// desktop app is collecting so the system helper stays quiet.
///
/// # Errors
/// Returns a message when local storage cannot be read.
pub(crate) async fn claim_desktop_notices(
    db: &Arc<Mutex<Database>>,
) -> Result<Vec<AutomationNotice>, String> {
    LAST_DESKTOP_CLAIM.store(
        chrono::Utc::now().timestamp(),
        std::sync::atomic::Ordering::Relaxed,
    );
    store(db, claimed).await
}

/// Ends sessions whose Noyce host process exited (SPEC 3.7). Fails open: a listing error, an
/// unreadable host record, a host the fresh process check still finds running, or a store error
/// ends nothing.
pub(crate) async fn end_exited_hosts(db: &Arc<Mutex<Database>>) {
    if !noyce_pty::sessions_dir().is_dir() {
        return;
    }
    // After a reboot every host is lost at once: restart a few per sweep, explain the rest.
    // Plain terminals have no conversation to resume; their exit reason is still recorded.
    // Session records are files and process checks: off the async workers, which answer /health.
    let lost = tokio::task::spawn_blocking(noyce_pty::take_lost_sessions)
        .await
        .unwrap_or_default()
        .into_iter()
        .filter(|lost| lost.agent != "terminal");
    let headless = crate::byovm::is_headless_mode();
    // The first look after Noyce started finds what went away while it was not running.
    static LOOKED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let at_start = !LOOKED.swap(true, std::sync::atomic::Ordering::Relaxed);
    for (index, lost) in lost.enumerate() {
        if headless {
            record_interrupted_headless_host(db, &lost).await;
        } else if at_start && crate::reopen::keep(db, &lost.session_id).await {
            // Reopening them all uses memory and maybe the limit, so the person is asked.
        } else {
            auto_resume_lost(db, &lost.session_id, index < AUTO_RESUME_PER_SWEEP).await;
        }
    }
    let Ok(Ok(records)) = tokio::task::spawn_blocking(noyce_pty::try_list_active_sessions).await
    else {
        return;
    };
    let live = records
        .into_iter()
        .map(|record| record.session_id)
        .collect();
    sweep_exited_hosts(db, live, |host| noyce_pty::host_is_running(host).ok()).await;
}

/// Ends bound sessions whose host is not in `live`, but only after `host_alive` (a fresh process
/// check, `None` when unknown) confirms every unlisted host is gone.
async fn sweep_exited_hosts(
    db: &Arc<Mutex<Database>>,
    live: Vec<String>,
    host_alive: impl Fn(&str) -> Option<bool> + Send + 'static,
) {
    let _ = store(db, move |db| {
        let mut known_alive = Vec::new();
        for host in db.unlisted_bound_hosts(&live)? {
            match host_alive(&host) {
                Some(true) => known_alive.push(host),
                Some(false) => {}
                None => return Ok(0),
            }
        }
        db.end_exited_hosted_sessions(&live, &known_alive)
    })
    .await;
}

/// How soon after an automatic restart attempt another loss is left for the user to resume.
const AUTO_RESUME_COOLDOWN_SECS: i64 = 600;

/// Most chats restarted automatically in one sweep.
const AUTO_RESUME_PER_SWEEP: usize = 3;

/// When each conversation was last restarted automatically (successful or not), kept on disk so
/// a daemon restart cannot reset the crash-loop guard.
fn auto_resume_log() -> std::path::PathBuf {
    noyce_platform::noyce_home().join("auto-resume.json")
}

fn read_auto_resume_log(path: &std::path::Path) -> std::collections::BTreeMap<String, String> {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Whether `conversation` was restarted automatically within the cooldown before `now`.
fn auto_resume_cooling(
    log: &std::collections::BTreeMap<String, String>,
    conversation: &str,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    log.get(conversation)
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .is_some_and(|at| {
            (now - at.with_timezone(&chrono::Utc)).num_seconds() < AUTO_RESUME_COOLDOWN_SECS
        })
}

/// Records an attempt and drops entries past the cooldown, so the file stays small.
fn note_auto_resume(
    path: &std::path::Path,
    conversation: &str,
    now: chrono::DateTime<chrono::Utc>,
) {
    let mut log = read_auto_resume_log(path);
    let previous = log.clone();
    log.retain(|id, _| auto_resume_cooling(&previous, id, now));
    log.insert(conversation.to_owned(), now.to_rfc3339());
    if let Ok(bytes) = serde_json::to_vec(&log) {
        let _ = noyce_platform::write_private_file(path, &bytes);
    }
}

async fn record_interrupted_headless_host_with(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
    agent: &str,
    write_exit: impl FnOnce(&str, &noyce_pty::ExitInfo),
) {
    let info = noyce_pty::ExitInfo {
        exit_code: None,
        reason: noyce_pty::ExitReason::HostLost,
        at: chrono::Utc::now().to_rfc3339(),
        resumed: false,
        resume_error: Some("Interrupted by host restart. Use Resume to continue safely.".into()),
        at_start: false,
    };
    let sid = session_id.to_owned();
    let ag = noyce_core::canonical_agent(agent).to_owned();
    let _ = store(db, move |db| {
        let conversation = db.conversation_id(&sid).unwrap_or_else(|_| sid.clone());
        let payload = noyce_core::notifications::RedactedNotificationPayload {
            event: noyce_core::notifications::NotificationEventKind::NeedsAttention,
            agent: ag,
            session_title: String::new(),
        };
        let _ = db.automation_notice_with_push(
            &format!("interrupted:{sid}"),
            &conversation,
            None,
            "Interrupted by host restart; use Resume to continue safely.",
            &payload,
        )?;
        Ok(())
    })
    .await;
    write_exit(session_id, &info);
}

async fn record_interrupted_headless_host(
    db: &Arc<Mutex<Database>>,
    lost: &noyce_pty::SessionRecord,
) {
    record_interrupted_headless_host_with(db, &lost.session_id, &lost.agent, |id, info| {
        noyce_pty::write_exit_info(id, info);
    })
    .await;
}

/// Restarts the conversation whose host vanished (app or daemon restart, host crash) through the
/// same path as Resume. Nobody asked for it, so it runs [`crate::project_trust::unwatched`]: a
/// Skip all chat comes back at Trust fully, without the skip flag, and Project trust lists it
/// for a Restart by hand. The agent of a scheduled task or bot run comes back with that run's
/// own access instead. Only the conversation's latest host is restarted; a deliberate stop, Ctrl+C or the agent's own exit never reaches here.
/// `NOYCE_AUTO_RESUME=0` turns it off. The outcome is recorded so the chat can say what
/// happened.
async fn auto_resume_lost(db: &Arc<Mutex<Database>>, host: &str, allowed: bool) {
    let mut info = noyce_pty::read_exit_info(host).unwrap_or(noyce_pty::ExitInfo {
        exit_code: None,
        reason: noyce_pty::ExitReason::HostLost,
        at: chrono::Utc::now().to_rfc3339(),
        resumed: false,
        resume_error: None,
        at_start: false,
    });
    if noyce_core::env::var_os("AUTO_RESUME").is_some_and(|v| v == "0") {
        info.resume_error = Some("Automatic restart is turned off (NOYCE_AUTO_RESUME=0).".into());
        noyce_pty::write_exit_info(host, &info);
        return;
    }
    let lost = host.to_owned();
    let conversation = store(db, move |db| {
        let conversation = db.conversation_id(&lost)?;
        let latest = db
            .conversation_target(&conversation)?
            .map(|(host, _, _)| host);
        let run_env = crate::automation_runs::env_for_host(db, &lost);
        Ok(
            (latest.is_none() || latest.as_deref() == Some(lost.as_str()))
                .then_some((conversation, run_env)),
        )
    })
    .await;
    let (conversation, run_env) = match conversation {
        Ok(Some(found)) => found,
        // A newer host already runs this chat: nothing to restart or explain.
        Ok(None) => return,
        Err(error) => {
            info.resume_error = Some(format!(
                "Noyce could not look up this chat to restart it ({error}). Use Resume."
            ));
            noyce_pty::write_exit_info(host, &info);
            return;
        }
    };
    let log = auto_resume_log();
    let now = chrono::Utc::now();
    if !allowed {
        info.resume_error = Some(format!(
            "Several chats stopped at once; Noyce restarts at most {AUTO_RESUME_PER_SWEEP} automatically. Use Resume."
        ));
    } else if auto_resume_cooling(&read_auto_resume_log(&log), &conversation, now) {
        info.resume_error = Some(
            "It stopped again within 10 minutes of the last automatic restart, so Noyce did not restart it again.".into(),
        );
    } else {
        // Counted before trying, so a restart that fails also waits out the cooldown.
        note_auto_resume(&log, &conversation, now);
        let _control = crate::CONVERSATION_CONTROL.lock().await;
        let restart = crate::ensure_conversation_running(db, &conversation);
        let restarted = match run_env {
            Some(env) => crate::project_trust::unwatched_run(env, restart).await,
            None => crate::project_trust::unwatched(restart).await,
        };
        match restarted {
            Ok(_) => info.resumed = true,
            Err(error) => {
                info.resume_error = Some(format!(
                    "Automatic restart failed: {error}. Use Resume to try again."
                ));
            }
        }
    }
    noyce_pty::write_exit_info(host, &info);
}

static KEEP_AWAKE_HOLDS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Returns the daemon's current sleep-inhibitor hold count.
pub(crate) fn keep_awake_holds() -> usize {
    KEEP_AWAKE_HOLDS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Holds one sleep inhibition while a hosted agent is busy or scheduled work is pending
/// (SPEC 3.14.3). `NOYCE_KEEP_AWAKE=0` disables it; any lookup failure counts as no demand.
pub(crate) async fn sync_keep_awake(
    db: &Arc<Mutex<Database>>,
    awake: &mut noyce_platform::keepawake::SleepInhibitor,
) {
    use noyce_core::SessionState::{AwaitingApproval, Thinking, Tool};
    let wanted = noyce_core::env::var_os("KEEP_AWAKE").is_none_or(|v| v != "0")
        && store(db, |db| {
            let limit =
                chrono::Duration::milliseconds(noyce_core::presence::APPROVAL_WAIT_LIMIT_MS);
            let busy = !noyce_pty::list_active_sessions().is_empty()
                && db.list_active_sessions(1000)?.iter().any(|s| {
                    matches!(s.state, Thinking | Tool | AwaitingApproval)
                        && chrono::Utc::now() - s.last_event_at <= limit
                });
            Ok(busy
                || crate::jake::working(db)?
                || db.get_feature_toggles()?.keep_awake_for_remote
                || !db.due_messages(i64::MAX)?.is_empty()
                || !db.list_resume_queue()?.is_empty())
        })
        .await
        .unwrap_or(false);
    match (wanted, awake.holds()) {
        (true, 0) => awake.acquire(),
        (false, 1) => awake.release(),
        _ => {}
    }
    KEEP_AWAKE_HOLDS.store(awake.holds(), std::sync::atomic::Ordering::Relaxed);
}

/// How long a conversation waits for visible evidence that the agent reacted to its last
/// scheduled message before the next one may be delivered.
const REACTION_GRACE_MS: i64 = 60_000;

/// How long an agent that reports its turns itself has to start the one a message began.
const TURN_START_MS: i64 = 2_000;

/// The last scheduled message each chat's agent was seen working after, as when it was sent.
static SEEN_WORKING: std::sync::Mutex<BTreeMap<String, i64>> =
    std::sync::Mutex::new(BTreeMap::new());

/// Whether the agent is done with the message sent at `attempt`: it was seen working since and is
/// free again, or it reports its turns itself and none runs. What it wrote about it can reach the
/// transcript much later, and the next message waited for that with the agent idle.
async fn turn_over(conversation: &str, host: &noyce_pty::SessionRecord, attempt: i64) -> bool {
    let seen = |working: bool| {
        let mut all = SEEN_WORKING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if working {
            all.insert(conversation.to_owned(), attempt);
        }
        all.get(conversation) == Some(&attempt)
    };
    match noyce_pty::turn_busy(host).await {
        Some(false) if seen(false) => true,
        Some(false) => {
            chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub(attempt)
                >= TURN_START_MS
                && noyce_pty::is_protocol(host).await == Some(true)
        }
        Some(true) => {
            seen(true);
            false
        }
        None => false,
    }
}

pub(crate) async fn deliver_due(db: &Arc<Mutex<Database>>) {
    deliver_due_inner(db, None).await;
}

async fn deliver_due_inner(db: &Arc<Mutex<Database>>, forced: Option<&str>) {
    let Ok(enabled) = store(db, |db| {
        Ok(db.get_feature_toggles()?.scheduled_messages_enabled)
    })
    .await
    else {
        return;
    };
    let Ok(messages) = store(db, move |db| {
        db.due_messages(chrono::Utc::now().timestamp())
    })
    .await
    else {
        return;
    };
    // Each chat receives one user turn per pass; later messages remain pending.
    let mut batches: Vec<(String, Vec<noyce_store::ScheduledMessage>)> = Vec::new();
    for message in messages {
        // The switch is about the person's messages; what goes between a main chat and its
        // workers is part of the workers.
        if forced.is_some_and(|id| id != message.id)
            || (!enabled && !crate::lead::is_own(&message.id))
        {
            continue;
        }
        match batches
            .iter_mut()
            .find(|(chat, _)| *chat == message.conversation_id)
        {
            Some((_, batch)) => batch.push(message),
            None => batches.push((message.conversation_id.clone(), vec![message])),
        }
    }
    for (conversation, mut batch) in batches {
        // Stop held this chat's queue; only the person's own action sends it now.
        if forced.is_none() && is_held(db, &conversation).await {
            continue;
        }
        if batch.iter().any(|it| crate::lead::is_message(&it.id)) {
            let id = conversation.clone();
            let sendable = store(db, move |db| {
                batch.retain(|it| crate::lead::may_send(db, &id, &it.id));
                Ok(batch)
            })
            .await;
            batch = sendable.unwrap_or_default();
            if batch.is_empty() {
                continue;
            }
        }
        if crate::lead::is_own(&batch[0].id) && crate::lead::is_typed(db, &conversation).await {
            crate::lead::type_in(db, &conversation, batch.remove(0)).await;
            continue;
        }
        let Ok(_control) = crate::CONVERSATION_CONTROL.try_lock() else {
            break;
        };
        // A hibernated chat has no terminal to accept the message, so it would wait forever
        // (and Send now had nothing to interrupt). Wake it; delivery follows once it is ready.
        match crate::project_trust::unwatched_chat(
            db,
            &conversation,
            crate::hibernation::wake_for_queue_locked(db, &conversation),
        )
        .await
        {
            Ok(true) => continue,
            Ok(false) => {}
            Err(reason) => {
                let key = format!("wake:{}", batch[0].id);
                let text =
                    format!("This chat could not be woken to send the queued message: {reason}");
                notice(db, &key, &conversation, &text).await;
                continue;
            }
        }
        let id = conversation.clone();
        let force = forced.is_some();
        let ready = store(db, move |db| {
            let sessions = db.list_active_sessions(1000)?;
            let hosted = noyce_pty::list_active_sessions();
            let native = crate::remote::active_conversation_id(db, &id, &sessions, &hosted)?;
            if let Some(attempt) = db.last_scheduled_attempt(&id)? {
                let observed = sessions.iter().find(|s| s.id == native);
                let host = crate::remote::conversation_host(db, &id, &sessions, &hosted)?;
                let restarted = host.is_some_and(|host| {
                    chrono::DateTime::parse_from_rfc3339(&host.started_at)
                        .is_ok_and(|time| time.timestamp_millis() > attempt)
                });
                let reacted = observed
                    .is_some_and(|session| session.last_event_at.timestamp_millis() > attempt);
                let waited = chrono::Utc::now()
                    .timestamp_millis()
                    .saturating_sub(attempt);
                // Give the agent time to react to the previous scheduled message before
                // sending another, but never wait on it forever: a conversation whose
                // transcript Noyce cannot observe would otherwise keep every later
                // message pending for good. Once the wait is over, the agent's own
                // readiness decides, and a refusal returns the message to the queue.
                if !force && !restarted && !reacted && waited < REACTION_GRACE_MS {
                    return Ok(Err(host.cloned().map(|host| (host, attempt))));
                }
            }
            Ok(Ok(()))
        })
        .await;
        let ready = match ready {
            Ok(Ok(())) => true,
            Ok(Err(Some((host, attempt)))) => turn_over(&conversation, &host, attempt).await,
            _ => false,
        };
        if !ready
            || !matches!(
                crate::conversation_accepts_prompt(db, &conversation).await,
                Ok(true)
            )
        {
            continue;
        }
        let mut claimed = Vec::new();
        for message in batch.into_iter().take(1) {
            let id = message.id.clone();
            if matches!(store(db, move |db| db.claim_message(&id)).await, Ok(true)) {
                claimed.push(message);
            }
        }
        let Some(first) = claimed.first() else {
            continue;
        };
        // Notices that start with worker-ping are for the main chat, not for the person.
        let notice_key = if crate::lead::is_own(&first.id) {
            format!("worker-ping:outcome:{}", first.id)
        } else {
            format!("outcome:{}", first.id)
        };
        let Some(text) = first.deliverable_text() else {
            let id = first.id.clone();
            if store(db, move |db| db.finish_message(&id, "failed"))
                .await
                .is_err()
            {
                tracing::warn!("scheduled delivery outcome could not be saved");
            }
            notice(db, &notice_key, &conversation, SECRET_GONE).await;
            continue;
        };
        let before = crate::lead::Before::message(db, &conversation, &first.id, false).await;
        let result = crate::project_trust::unwatched_chat(
            db,
            &conversation,
            crate::deliver_conversation_prompt_locked(db, &conversation, &text, false),
        )
        .await;
        if result.is_ok() {
            before.delivered(db).await;
        }
        if matches!(
            result,
            Err(crate::HandoffError::Busy
                | crate::HandoffError::NotReady
                | crate::HandoffError::OrphanBusy)
        ) {
            // The agent refused the messages before any of them was sent, so they are still
            // unsent: queue them again rather than burning them as an uncertain delivery.
            for message in &claimed {
                let id = message.id.clone();
                if store(db, move |db| db.release_message(&id)).await.is_err() {
                    tracing::warn!("scheduled message could not be returned to the queue");
                }
            }
            continue;
        }
        let status = match &result {
            Ok(()) => "delivered",
            Err(crate::HandoffError::MissingSession | crate::HandoffError::UnsupportedTarget) => {
                "failed"
            }
            Err(_) => "uncertain",
        };
        for message in &claimed {
            let id = message.id.clone();
            if store(db, move |db| db.finish_message(&id, status))
                .await
                .is_err()
            {
                tracing::warn!("scheduled delivery outcome could not be saved");
            }
        }
        // One that went out is in the chat, and its answer notifies. Only trouble is news.
        if result.is_err() {
            let trouble = "Scheduled delivery could not be confirmed. Check the agent terminal before retrying; it will not be replayed.";
            notice(db, &notice_key, &conversation, trouble).await;
        }
    }
}

fn resume_supported(agent: &str) -> bool {
    matches!(
        noyce_core::AgentId::parse(agent),
        Some(noyce_core::AgentId::ClaudeCode | noyce_core::AgentId::Codex)
    )
}

/// Arms chat `id` to resume when its limit resets, the way the console and `noyce resume` do:
/// only a Claude Code or Codex chat with its own folder and a fresh reading at its limit, eligible
/// from that limit's reset. `by_routing` arms it to be reopened only, with no message. Returns
/// the reason when the chat cannot be armed, an unknown chat included.
///
/// # Errors
/// Returns [`noyce_store::Error`] when the store fails.
pub fn arm_resume_on_reset(
    db: &Database,
    id: &str,
    by_routing: bool,
) -> Result<Option<&'static str>, noyce_store::Error> {
    let native = db
        .conversation_target(id)?
        .and_then(|(_, native, _)| native)
        .unwrap_or_else(|| id.to_owned());
    let Some(target) = db.get_session_focus_target(&native)? else {
        return Ok(Some(NO_CHAT));
    };
    if !resume_supported(&target.agent) {
        return Ok(Some(NOT_QUEUED));
    }
    if db.resume_feedback(id)?["state"] == "resuming" {
        return Ok(Some(
            "Resume is already in progress. Check the chat before trying again.",
        ));
    }
    let Some(agent) = noyce_core::AgentId::parse(&target.agent) else {
        return Ok(Some(NOT_QUEUED));
    };
    // Never guess a folder: without the session's own, there is nothing safe to resume in.
    let Some(cwd) = target
        .repo_root
        .clone()
        .filter(|cwd| !cwd.trim().is_empty())
    else {
        return Ok(Some(NO_FOLDER));
    };
    // The session's own account: a WSL distro can be signed in to another one.
    let quotas = noyce_core::quota::prefer_origin(
        &db.get_quota_snapshots_everywhere()?,
        &noyce_core::quota::workspace_origin(&cwd),
    );
    let now = chrono::Utc::now();
    let limited: Vec<_> = quotas
        .iter()
        .filter(|q| {
            provider(&q.provider) == provider(&target.agent)
                && q.used_pct >= 100.0
                && q.used_pct.is_finite()
                && q.basis != noyce_core::TrustLevel::Unknown
                // Either way round: a clock that is set back a little (WSL does it, and so does a time
                // sync) must not make the reading that was just stored look like none.
                && (now - q.observed_at).abs() <= chrono::Duration::minutes(5)
        })
        .collect();
    if limited.is_empty() {
        return Ok(Some(NO_FRESH_LIMIT));
    }
    let eligible = limited
        .iter()
        .filter_map(|q| q.resets_at)
        .max()
        .unwrap_or(now);
    db.arm_resume_queue(&noyce_core::rules::ResumeQueueEntry {
        session_id: id.to_owned(),
        agent,
        cwd,
        // Routing arms a chat on its own: that one is only reopened, never written to.
        resume_prompt: if by_routing { "reconnect" } else { "message" }.into(),
        max_runs: 1,
        runs_completed: 0,
        eligible_after: eligible,
    })?;
    Ok(None)
}

/// Said when auto-resume is asked for a chat it cannot queue (Antigravity, other CLIs).
const NOT_QUEUED: &str = "Auto-resume works only for Claude Code and Codex chats. For this chat, send a message yourself after the limit resets.";
const NO_FRESH_LIMIT: &str = "No fresh known exhausted quota is available. Refresh Limits after the agent reports its limit, then retry.";
const NO_CHAT: &str = "That chat is no longer in Noyce. Open it from the sidebar and try again.";
const NO_FOLDER: &str = "Noyce does not know which folder this chat works in, so it cannot reopen it there. Send a message yourself after the limit resets.";

/// Said when a queued message held a secret and Noyce restarted before sending it: the store
/// keeps only the copy with the secret removed, which is not what was written.
const SECRET_GONE: &str = "A queued message was not sent: it contained a secret, and Noyce restarted before sending it, so only a copy with the secret removed is left. Write it again in the chat.";

async fn resume_due(db: &Arc<Mutex<Database>>) {
    // This runs every second: read the limits only when a chat is waiting for a reset.
    let Ok(entries) = store(db, Database::list_resume_queue).await else {
        return;
    };
    if entries.is_empty() {
        return;
    }
    let Ok(quotas) = store(db, Database::get_quota_snapshots_everywhere).await else {
        return;
    };
    let quotas = noyce_core::quota::current_pools(&quotas);
    let now = chrono::Utc::now();
    for entry in entries {
        // Judge the reset by the account the session runs on (Windows or its WSL distro).
        let own = noyce_core::quota::prefer_origin(
            &quotas,
            &noyce_core::quota::workspace_origin(&entry.cwd),
        );
        let matching: Vec<_> = own
            .iter()
            .filter(|q| provider(&q.provider) == provider(entry.agent.as_str()))
            .collect();
        if matching.is_empty()
            || !matching.iter().all(|q| {
                noyce_core::rules::is_resume_eligible(&entry, now, Some(q))
                    && now - q.observed_at <= chrono::Duration::minutes(5)
            })
        {
            continue;
        }
        let Ok(control) = crate::CONVERSATION_CONTROL.try_lock() else {
            continue;
        };
        let expected = entry.clone();
        if !matches!(
            store(db, move |db| Ok(db
                .list_resume_queue()?
                .contains(&expected)))
            .await,
            Ok(true)
        ) {
            continue;
        }
        let state_id = entry.session_id.clone();
        let busy = store(db, move |db| {
            let sessions = db.list_active_sessions(1000)?;
            let native = crate::remote::active_conversation_id(
                db,
                &state_id,
                &sessions,
                &noyce_pty::list_active_sessions(),
            )?;
            Ok(sessions.iter().any(|s| {
                s.id == native
                    && matches!(
                        s.state,
                        noyce_core::SessionState::Thinking
                            | noyce_core::SessionState::Tool
                            | noyce_core::SessionState::AwaitingApproval
                    )
            }))
        })
        .await;
        if !matches!(busy, Ok(false)) {
            continue;
        }
        // Claim by disarming first: a process crash must never repeat a continuation.
        let id = entry.session_id.clone();
        if store(db, move |db| {
            db.save_resume_feedback(
                &id,
                "resuming",
                "Quota reset confirmed. Resuming the chat; delivery is not yet confirmed.",
            )
        })
        .await
        .is_err()
        {
            continue;
        }
        let mut result = crate::project_trust::unwatched_chat(
            db,
            &entry.session_id,
            crate::ensure_conversation_running(db, &entry.session_id),
        )
        .await;
        // A chat still open at Skip all permissions restarts below it before Noyce writes to it
        // (invariant 7). One that only needs reconnecting gets no message, so it keeps running.
        if let Ok(record) = &result
            && entry.resume_prompt == "message"
            && crate::project_trust::started_skipping_all(&record.session_id)
        {
            result = match noyce_pty::stop_session(&record.session_id).await {
                Ok(()) => {
                    crate::project_trust::unwatched_chat(
                        db,
                        &entry.session_id,
                        crate::ensure_conversation_running(db, &entry.session_id),
                    )
                    .await
                }
                Err(error) => Err(crate::HandoffError::Launch(error.to_string())),
            };
        }
        if result.is_ok() {
            let id = entry.session_id.clone();
            let _ = store(db, move |db| {
                let sessions = db.list_active_sessions(1000)?;
                let native = crate::remote::active_conversation_id(
                    db,
                    &id,
                    &sessions,
                    &noyce_pty::list_active_sessions(),
                )?;
                if let Some(s) = sessions
                    .iter()
                    .find(|s| s.id == native && s.state == noyce_core::SessionState::Error)
                {
                    db.automation_notice(
                        &format!("reset-ready:{}:{}", s.id, s.last_event_at.to_rfc3339()),
                        &id,
                        "Quota reset confirmed for the observed error.",
                    )?;
                }
                Ok(())
            })
            .await;
        }
        // Sending takes the chat's own lock, the way a message from the console does.
        drop(control);
        let key = format!(
            "reset:{}:{}",
            entry.session_id,
            entry.eligible_after.timestamp()
        );
        let held_back = match &result {
            Ok(record) => crate::project_trust::held_back(&*db.lock().await, record),
            Err(_) => false,
        };
        let succeeded = result.is_ok();
        let text = match result {
            Err(_) => {
                "Quota reset confirmed, but the chat could not be reopened, so nothing was sent. Check the agent login on your laptop, then send a message to continue."
            }
            Ok(_) if entry.resume_prompt != "message" => {
                "Quota reset confirmed. Conversation reconnected and ready for your next message."
            }
            Ok(_) => {
                // Waiting for a reopened chat's prompt must not hold up this loop.
                let db = db.clone();
                tokio::spawn(async move {
                    let sent = send_continue(&db, &entry.session_id).await;
                    let succeeded = matches!(sent, Ok(true));
                    let (text, held_back) = match sent {
                        Ok(true) => (
                            "Quota reset confirmed. Noyce asked the agent to continue where it stopped.",
                            held_back,
                        ),
                        // Restarted at Skip all meanwhile: no longer held back.
                        Ok(false) => (
                            "Quota reset confirmed, but the chat now runs with Skip all permissions, so Noyce did not write to it. Send a message to continue; Noyce will not try again.",
                            false,
                        ),
                        Err(_) => (
                            "Quota reset confirmed and the chat reopened, but it was not ready for a message, so nothing was sent. Send a message to continue; Noyce will not try again.",
                            held_back,
                        ),
                    };
                    save_resume_outcome(
                        &db,
                        &entry.session_id,
                        succeeded,
                        &with_held_back(text, held_back),
                    )
                    .await;
                    notice(
                        &db,
                        &key,
                        &entry.session_id,
                        &with_held_back(text, held_back),
                    )
                    .await;
                });
                continue;
            }
        };
        save_resume_outcome(
            db,
            &entry.session_id,
            succeeded,
            &with_held_back(text, held_back),
        )
        .await;
        notice(
            db,
            &key,
            &entry.session_id,
            &with_held_back(text, held_back),
        )
        .await;
    }
}

async fn save_resume_outcome(db: &Arc<Mutex<Database>>, id: &str, succeeded: bool, message: &str) {
    let id = id.to_owned();
    let message = message.to_owned();
    if store(db, move |db| {
        db.save_resume_feedback(&id, if succeeded { "resumed" } else { "failed" }, &message)
    })
    .await
    .is_err()
    {
        tracing::warn!("resume outcome could not be saved");
    }
}

/// Adds, when an agent Noyce started on its own is held below the project's level
/// (see [`crate::project_trust::held_back`]), how the person gets that level back.
fn with_held_back(text: &str, held_back: bool) -> String {
    if held_back {
        format!("{text} {HELD_BACK}")
    } else {
        text.to_owned()
    }
}

/// Said when Noyce started an agent on its own below its project's level (invariant 7).
const HELD_BACK: &str = "Noyce started it below the project's trust level, without the skip flag, because nobody was watching. Restart it from Project trust to use the project's level.";

/// The one message auto-resume sends after a reset.
const CONTINUE_AFTER_RESET: &str =
    "The usage limit has reset. Continue the task from where you stopped.";

/// Sends [`CONTINUE_AFTER_RESET`] the way the console sends a chat message: a chat that was just
/// reopened gets a few seconds to show its prompt, and one that is working or waiting for an
/// approval gets nothing. A chat that stopped meanwhile is reopened the auto-resume way. A chat
/// now running at Skip all (the person restarted it from Project trust meanwhile) is not written
/// to: `Ok(false)`.
async fn send_continue(db: &Arc<Mutex<Database>>, id: &str) -> Result<bool, crate::HandoffError> {
    let mut sent = Err(crate::HandoffError::NotReady);
    for attempt in 0..=20 {
        if attempt > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        }
        let _control = crate::CONVERSATION_CONTROL.for_conversation(db, id).await;
        // Nobody is watching: whatever starts the chat here never gets Skip all.
        sent = crate::project_trust::unwatched_chat(db, id, async {
            let record = crate::ensure_conversation_running(db, id).await?;
            if crate::project_trust::started_skipping_all(&record.session_id) {
                return Ok(false);
            }
            crate::deliver_conversation_prompt_locked(db, id, CONTINUE_AFTER_RESET, false).await?;
            Ok(true)
        })
        .await;
        if !matches!(sent, Err(crate::HandoffError::NotReady)) {
            break;
        }
    }
    sent
}

fn automatic_switch_allowed(
    db: &Database,
    id: &str,
    expected_selection: Option<&str>,
    source: &str,
    target: &str,
) -> Result<bool, noyce_store::Error> {
    let sessions = db.list_active_sessions(1000)?;
    let hosted = noyce_pty::list_active_sessions();
    if crate::remote::active_conversation_id(db, id, &sessions, &hosted)? != id {
        return Ok(false);
    }
    if db
        .conversation_launch(id)?
        .and_then(|launch| launch.model)
        .as_deref()
        != expected_selection
    {
        return Ok(false);
    }
    Ok(db
        .get_routing_policy()?
        .allows_automatic(Some(provider(source)), Some(provider(target))))
}

fn quota_needs_handoff(
    quota: &noyce_core::QuotaSnapshot,
    now: chrono::DateTime<chrono::Utc>,
) -> bool {
    use noyce_core::{TrustLevel, quota};
    matches!(quota.basis, TrustLevel::Exact | TrustLevel::Api)
        && quota.observed_at <= now
        && !quota::is_stale(quota, now)
        && quota.resets_at.is_some_and(|reset| reset > now)
        && (95.0..=100.0).contains(&quota.used_pct)
}

fn early_handoff_events(
    db: &Database,
    hosted: &[noyce_pty::SessionRecord],
    quotas: &[noyce_core::QuotaSnapshot],
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<(String, String, String, String)>, noyce_store::Error> {
    let mut events = Vec::new();
    if !quotas.iter().any(|quota| quota_needs_handoff(quota, now)) {
        return Ok(events);
    }
    let sessions = db.list_active_sessions(1000)?;
    for record in hosted {
        let id = crate::remote::active_conversation_id(db, &record.session_id, &sessions, hosted)?;
        let Some(session) = sessions.iter().find(|session| session.id == id) else {
            continue;
        };
        if session.state != noyce_core::SessionState::Idle
            || session.parent_session_id.is_some()
            || db.conversation_launch(&id)?.is_none()
            || db
                .conversation_profile(&id)?
                .is_some_and(|p| p != noyce_core::profiles::DEFAULT_PROFILE_ID)
        {
            continue;
        }
        let agent = provider(&record.agent);
        let pool = session
            .model
            .as_deref()
            .map(|model| db.quota_pool_for_model(agent, model))
            .transpose()?
            .flatten();
        let origin = noyce_core::quota::workspace_origin(&record.repo_path);
        if let Some(quota) = quotas.iter().find(|quota| {
            provider(&quota.provider) == agent
                && quota.origin == origin
                && (provider(&quota.limit_id) == agent || pool.as_ref() == Some(&quota.limit_id))
                && quota_needs_handoff(quota, now)
        }) {
            let key = format!(
                "early:{}:{}",
                record.session_id,
                quota.observed_at.timestamp()
            );
            events.push((key, id, "quota_low".into(), now.to_rfc3339()));
        }
    }
    Ok(events)
}

async fn early_handoff_still_ready(db: &Arc<Mutex<Database>>, id: &str, event: &str) -> bool {
    let lookup = id.to_owned();
    let event = event.to_owned();
    let Ok(Some(record)) = store(db, move |db| {
        let hosted = noyce_pty::try_list_active_sessions().unwrap_or_default();
        let sessions = db.list_active_sessions(1000)?;
        let Some(host) = crate::remote::conversation_host(db, &lookup, &sessions, &hosted)? else {
            return Ok(None);
        };
        let current = early_handoff_events(
            db,
            std::slice::from_ref(host),
            &db.get_latest_quota_snapshots()?,
            chrono::Utc::now(),
        )?;
        Ok(current
            .iter()
            .any(|(key, id, _, _)| key == &event && id == &lookup)
            .then(|| host.clone()))
    })
    .await
    else {
        return false;
    };
    !crate::approvals::global().pending().iter().any(|approval| {
        approval.session_id == id
            || approval.session_id == record.session_id
            || id
                .split_once(':')
                .is_some_and(|(_, native)| approval.session_id == native)
    }) && noyce_pty::turn_busy(&record).await != Some(true)
        && noyce_pty::setup_blocker(&record).await.is_none()
}

async fn route_limited(db: &Arc<Mutex<Database>>) {
    let hosted = tokio::task::spawn_blocking(noyce_pty::list_active_sessions)
        .await
        .unwrap_or_default();
    route_limited_with(db, &hosted).await;
}

async fn route_limited_with(db: &Arc<Mutex<Database>>, hosted: &[noyce_pty::SessionRecord]) {
    let normalize_quotas = |quotas: &mut Vec<noyce_core::QuotaSnapshot>| {
        for q in quotas.iter_mut() {
            let old = q.provider.clone();
            q.provider = provider(&old).to_owned();
            if q.limit_id == old || provider(&q.limit_id) == q.provider {
                q.limit_id = q.provider.clone();
            }
        }
    };
    // This runs every second: read the limits only when there is an event to route.
    let Ok((events, policy)) = store(db, |db| {
        Ok((db.automation_events()?, db.get_routing_policy()?))
    })
    .await
    else {
        return;
    };
    if policy != noyce_core::RoutingPolicy::Automatic
        && events.iter().all(|(_, _, kind, _)| kind == "approval_wait")
    {
        return;
    }
    let Ok(mut quotas) = store(db, Database::get_latest_quota_snapshots).await else {
        return;
    };
    let mut events: Vec<_> = events
        .into_iter()
        .map(|(event, id, kind, timestamp)| (event.to_string(), id, kind, timestamp))
        .collect();
    if policy == noyce_core::RoutingPolicy::Automatic
        && quotas
            .iter()
            .any(|quota| quota_needs_handoff(quota, chrono::Utc::now()))
    {
        let hosted = hosted.to_vec();
        let samples = quotas.clone();
        if let Ok(early) = store(db, move |db| {
            early_handoff_events(db, &hosted, &samples, chrono::Utc::now())
        })
        .await
        {
            events.extend(early);
        }
    }
    normalize_quotas(&mut quotas);
    let mut refreshed_limits = false;
    for (event, id, kind, timestamp) in events {
        if kind == "approval_wait" {
            continue;
        }
        let early = kind == "quota_low";
        let key = format!("event:{event}");
        if !early {
            notice(
                db,
                &key,
                &id,
                match kind.as_str() {
                    "rate_limited" => {
                        "Agent reached a rate limit. Choose another model or reconnect after reset."
                    }
                    "approval_wait" => "Agent needs approval. Review it on your laptop.",
                    _ => "Agent reported an error. Check the conversation on your laptop.",
                },
            )
            .await;
        }
        if !early && (kind != "rate_limited" || policy == noyce_core::RoutingPolicy::AskFirst) {
            continue;
        }
        let key = format!("route:{event}");
        if !matches!(
            store(db, {
                let key = key.clone();
                move |db| db.has_automation_notice(&key)
            })
            .await,
            Ok(false)
        ) {
            continue;
        }
        let source_id = id.clone();
        let hosted_snapshot = hosted.to_vec();
        let Ok(Some(source)) = store(db, move |db| {
            let sessions = db.list_active_sessions(1000)?;
            crate::remote::sync_conversation_bindings(db, &sessions, &hosted_snapshot)?;
            let Some(record) =
                crate::remote::conversation_host(db, &source_id, &sessions, &hosted_snapshot)?
            else {
                return Ok(None);
            };
            if crate::remote::active_conversation_id(db, &source_id, &sessions, &hosted_snapshot)?
                != source_id
            {
                return Ok(None);
            }
            let Some(session) = sessions.iter().find(|s| s.id == source_id) else {
                return Ok(None);
            };
            if (early && session.state != noyce_core::SessionState::Idle)
                || !matches!(
                    session.state,
                    noyce_core::SessionState::Error | noyce_core::SessionState::Idle
                )
                || (!early
                    && chrono::DateTime::parse_from_rfc3339(&timestamp).is_ok_and(|time| {
                        time < session.started_at
                            || session.last_event_at.signed_duration_since(time)
                                > chrono::Duration::seconds(10)
                    }))
            {
                return Ok(None);
            }
            Ok(Some((
                record.agent.clone(),
                session.model.clone().unwrap_or_default(),
                db.conversation_launch(&source_id)?
                    .and_then(|launch| launch.model),
                noyce_core::quota::workspace_origin(&record.repo_path),
            )))
        })
        .await
        else {
            continue;
        };
        if !early && !refreshed_limits {
            refreshed_limits = true;
            if crate::vendor_limits::refresh_if_stale(db, &quotas, chrono::Duration::minutes(2))
                .await
                && let Ok(mut latest) = store(db, Database::get_latest_quota_snapshots).await
            {
                normalize_quotas(&mut latest);
                quotas = latest;
            }
        }
        let catalogs = crate::model_catalog::discover().await;
        // An agent with a chosen switch model only offers that model (Settings, Fallback order).
        let preferred = store(db, |db| db.get_fallback_models())
            .await
            .unwrap_or_default();
        let choices: Vec<_> = catalogs
            .iter()
            .filter(|p| matches!(p.status.as_str(), "authenticated" | "configured"))
            .flat_map(|p| p.models.iter())
            .filter(|m| matches!(provider(&m.agent), "codex" | "claude-code" | "antigravity"))
            .filter(|m| {
                preferred
                    .get(provider(&m.agent))
                    .is_none_or(|want| *want == m.model)
            })
            .collect();
        let candidate_labels: Vec<(String, String, String)> = store(db, {
            let pairs: Vec<(String, String, String)> = choices
                .iter()
                .map(|c| {
                    (
                        provider(&c.agent).to_owned(),
                        c.model.clone(),
                        c.display_name.clone(),
                    )
                })
                .collect();
            move |db| {
                Ok(pairs
                    .into_iter()
                    .map(|(agent, model, display_name)| {
                        let pool = if agent == "antigravity" {
                            db.quota_pool_for_model(&agent, &display_name)
                                .ok()
                                .flatten()
                                .or_else(|| db.quota_pool_for_model(&agent, &model).ok().flatten())
                        } else {
                            None
                        };
                        (agent, display_name, pool.unwrap_or(model))
                    })
                    .collect())
            }
        })
        .await
        .unwrap_or_else(|_| {
            choices
                .iter()
                .map(|c| {
                    (
                        provider(&c.agent).to_owned(),
                        c.display_name.clone(),
                        c.model.clone(),
                    )
                })
                .collect()
        });
        let candidate_labels: Vec<(String, String)> = candidate_labels
            .into_iter()
            .map(|(agent, display_name, label)| {
                let resolved = if agent == "antigravity"
                    && !quotas.iter().any(|q| {
                        q.provider == "antigravity"
                            && (q.limit_id == label || q.limit_id == "antigravity")
                    }) {
                    quotas
                        .iter()
                        .find(|q| {
                            q.provider == "antigravity"
                                && (noyce_core::quota::model_matches_pool_name(
                                    &display_name,
                                    &q.limit_id,
                                ) || noyce_core::quota::model_matches_pool_name(
                                    &label,
                                    &q.limit_id,
                                ))
                        })
                        .map(|q| q.limit_id.clone())
                        .unwrap_or(label)
                } else {
                    label
                };
                (agent, resolved)
            })
            .collect();
        let candidates: Vec<_> = candidate_labels
            .iter()
            .map(|(agent, label)| (agent.as_str(), label.as_str()))
            .collect();
        let now = chrono::Utc::now();
        let selected = if early {
            let safe_quotas: Vec<_> = quotas
                .iter()
                .filter(|q| q.origin == source.3)
                .cloned()
                .map(|mut q| {
                    if !matches!(
                        q.basis,
                        noyce_core::TrustLevel::Exact | noyce_core::TrustLevel::Api
                    ) || !q.resets_at.is_some_and(|reset| reset > now)
                        || q.used_pct > 100.0 - noyce_core::quota::FALLBACK_MIN_LEFT_PCT
                    {
                        q.basis = noyce_core::TrustLevel::Unknown;
                    }
                    q
                })
                .collect();
            let order = store(db, Database::get_fallback_order)
                .await
                .unwrap_or_default();
            order
                .iter()
                .filter(|agent| agent.as_str() != provider(&source.0))
                .find_map(|agent| {
                    let matching: Vec<_> = candidates
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, (name, _))| name == agent)
                        .collect();
                    let options: Vec<_> =
                        matching.iter().map(|(_, candidate)| *candidate).collect();
                    noyce_core::routing::select_failover(
                        (provider(&source.0), &source.1),
                        policy,
                        &options,
                        &safe_quotas,
                        now,
                    )
                    .map(|index| matching[index].0)
                })
                .or_else(|| {
                    let matching: Vec<_> = candidates
                        .iter()
                        .copied()
                        .enumerate()
                        .filter(|(_, (name, _))| *name != provider(&source.0))
                        .collect();
                    let options: Vec<_> =
                        matching.iter().map(|(_, candidate)| *candidate).collect();
                    noyce_core::routing::select_failover(
                        (provider(&source.0), &source.1),
                        policy,
                        &options,
                        &safe_quotas,
                        now,
                    )
                    .map(|index| matching[index].0)
                })
        } else {
            noyce_core::routing::select_failover(
                (provider(&source.0), &source.1),
                policy,
                &candidates,
                &quotas,
                now,
            )
        };
        let message = if selected.is_some() {
            "Automatic model switch requested. Activation is pending agent confirmation."
        } else {
            "No eligible model with fresh known quota. Reconnect after quota reset or select a model manually."
        };
        if !matches!(
            store(db, {
                let key = key.clone();
                let id = id.clone();
                move |db| db.automation_notice(&key, &id, message)
            })
            .await,
            Ok(true)
        ) {
            continue;
        }
        if let Some(index) = selected {
            let choice = choices[index];
            let _control = crate::CONVERSATION_CONTROL.lock().await;
            let allowed = store(db, {
                let source_selection = source.2.clone();
                let source = source.0.clone();
                let target = choice.agent.clone();
                let id = id.clone();
                move |db| {
                    automatic_switch_allowed(db, &id, source_selection.as_deref(), &source, &target)
                }
            })
            .await;
            if !matches!(allowed, Ok(true)) {
                continue;
            }
            if early && !early_handoff_still_ready(db, &id, &event).await {
                continue;
            }
            let result = crate::project_trust::unwatched_chat(db, &id, async {
                let prepared =
                    crate::prepare_model_change(db, &id, &choice.model, Some(&choice.agent))
                        .await?;
                let record = crate::execute_switch(prepared).await?;
                crate::remote::persist_model_change(db, &id, &record).await?;
                Ok::<_, crate::HandoffError>(record)
            })
            .await;
            let held_back = match &result {
                Ok(record) => crate::project_trust::held_back(&*db.lock().await, record),
                Err(_) => false,
            };
            let text = if result.is_ok() {
                "Automatic switch accepted by the terminal. Send your next message to continue; the previous task was not replayed."
            } else {
                "Automatic switch failed. Check the target agent installation and login on your laptop."
            };
            notice(
                db,
                &format!("route-outcome:{event}"),
                &id,
                &with_held_back(text, held_back),
            )
            .await;
        } else if !early {
            let result = command(
                db,
                json!({"type":"resume_on_reset","session_id":id,"enabled":true,"by":"routing"}),
            )
            .await;
            if result["type"] == "error" {
                notice(db,&format!("route-reset:{event}"),&id,"Reset reconnection needs fresh known exhausted quota. Check Limits and arm reconnection when the provider reports it.").await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    /// Issue #1007: an idle Noyce read a thousand chats and every limit again each second.
    #[test]
    fn chats_and_limits_are_read_again_only_after_a_change() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("state.db");
        let db = Database::open(&path).expect("db");
        let other = Database::open_migrated(&path).expect("the ingester's own connection");
        let look = |kept: &Watched, managed: bool| {
            let now = watched(&db, Some(kept.clone()), managed).expect("read");
            let again = !Arc::ptr_eq(&now.sessions, &kept.sessions);
            assert_eq!(again, !Arc::ptr_eq(&now.quotas, &kept.quotas));
            (now, again)
        };
        let first = watched(&db, None, false).expect("read");
        let (same, again) = look(&first, false);
        assert!(!again, "nothing changed");
        other
            .conn_execute_pref("a", "1")
            .expect("written elsewhere");
        let (next, again) = look(&same, false);
        assert!(again, "another connection wrote");
        db.conn_execute_pref("a", "2").expect("written here");
        let (next, again) = look(&next, false);
        assert!(again, "this connection wrote");
        assert!(look(&next, true).1, "only chats Noyce started");
        let mut old = next;
        old.read -= WATCHED_FOR;
        assert!(look(&old, false).1, "the clock counts too");
    }

    #[test]
    fn a_desktop_that_collected_recently_keeps_the_system_helper_quiet() {
        assert!(!super::desktop_claimed_recently(0, 1_000));
        assert!(super::desktop_claimed_recently(1_000, 1_000));
        assert!(super::desktop_claimed_recently(985, 1_000));
        assert!(!super::desktop_claimed_recently(984, 1_000));
    }

    #[test]
    fn preemptive_handoff_requires_fresh_unreset_quota_at_five_percent() {
        let now = chrono::Utc::now();
        let quota = noyce_core::QuotaSnapshot {
            provider: "claude-code".into(),
            limit_id: "claude-code".into(),
            window: noyce_core::QuotaWindow::FiveHour,
            used_pct: 95.0,
            resets_at: Some(now + chrono::Duration::minutes(15)),
            plan: None,
            basis: noyce_core::TrustLevel::Exact,
            observed_at: now,
            origin: String::new(),
        };
        assert!(super::quota_needs_handoff(&quota, now));
        assert!(!super::quota_needs_handoff(
            &quota,
            now + chrono::Duration::minutes(3)
        ));
        assert!(!super::quota_needs_handoff(
            &quota,
            now + chrono::Duration::minutes(16)
        ));
        assert!(!super::quota_needs_handoff(
            &noyce_core::QuotaSnapshot {
                used_pct: 94.9,
                ..quota.clone()
            },
            now
        ));
        assert!(!super::quota_needs_handoff(
            &noyce_core::QuotaSnapshot {
                basis: noyce_core::TrustLevel::Estimated,
                ..quota
            },
            now
        ));
    }

    #[test]
    fn slack_events_map_from_decisions_without_title_text() {
        use crate::slack::SlackEventKind as K;
        use noyce_core::notifications::NotificationEventKind as N;
        assert_eq!(slack_kind(N::ApprovalWaiting), Some(K::AgentNeedsInput));
        assert_eq!(slack_kind(N::TurnFinished), Some(K::AgentFinished));
        assert_eq!(slack_kind(N::SessionStopped), Some(K::AgentFinished));
        assert_eq!(slack_kind(N::NeedsAttention), Some(K::AgentErrored));
        assert_eq!(slack_kind(N::LimitLow), None);
        assert_eq!(slack_kind(N::BudgetExceeded), None);
        // The Slack event type has no field that could carry a session title.
        let event = crate::slack::SlackEvent {
            kind: K::AgentFinished,
            project_name: "app".to_owned(),
            project_key: None,
            agent_name: "Codex".to_owned(),
            summary: None,
            link_url: None,
        };
        assert!(!crate::slack::format_event_message(&event).contains('|'));
    }

    #[test]
    fn auto_resume_cooldown_survives_on_disk_and_expires() {
        let dir = tempfile::tempdir().expect("temp");
        let path = dir.path().join("auto-resume.json");
        let now = chrono::Utc::now();
        assert!(!auto_resume_cooling(
            &read_auto_resume_log(&path),
            "c1",
            now
        ));
        note_auto_resume(&path, "c1", now);
        assert!(auto_resume_cooling(
            &read_auto_resume_log(&path),
            "c1",
            now + chrono::Duration::seconds(599)
        ));
        assert!(!auto_resume_cooling(
            &read_auto_resume_log(&path),
            "c1",
            now + chrono::Duration::seconds(601)
        ));
        note_auto_resume(&path, "c2", now + chrono::Duration::seconds(700));
        assert!(
            !read_auto_resume_log(&path).contains_key("c1"),
            "expired entries are dropped"
        );
    }

    use super::*;
    #[tokio::test]
    async fn approval_hint_shares_poll_dedup_redaction_and_disabled_preference() {
        use noyce_core::{AgentId, Session, SessionState, Surface};
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let now = chrono::Utc::now();
        let session = Session {
            id: "codex:notification-fixture".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: "fixture".into(),
            parent_session_id: None,
            model: None,
            title: Some("Release STAGING_API_KEY=sk-live-evalfixture0123456789".into()),
            state: SessionState::AwaitingApproval,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        db.lock()
            .await
            .save_notification_settings(&noyce_core::notifications::NotificationSettings {
                managed_only: true,
                ..Default::default()
            })
            .expect("managed settings");
        let mut filtered = Observations::default();
        notify_approval_waiting_hook(&db, &mut filtered, &session).await;
        assert!(
            db.lock()
                .await
                .pending_push_notices_with_meta()
                .expect("quiet imports")
                .is_empty()
        );
        {
            let database = db.lock().await;
            database
                .save_conversation_launch("managed-host", "codex", "fixture", None)
                .expect("managed launch");
            database
                .bind_conversation_host("managed-host", &session.id)
                .expect("binding");
        }
        notify_approval_waiting_hook(&db, &mut filtered, &session).await;
        assert_eq!(
            db.lock()
                .await
                .pending_push_notices_with_meta()
                .expect("managed alert")
                .len(),
            1
        );
        db.lock()
            .await
            .save_notification_settings(&Default::default())
            .expect("restore settings");
        let session = Session {
            id: "codex:baseline-notification-fixture".into(),
            ..session
        };
        let mut hook = Observations::default();
        let poll = hook.clone();
        notify_approval_waiting_hook(&db, &mut hook, &session).await;
        notify_approval_waiting_hook(&db, &mut hook, &session).await;
        let notices = db
            .lock()
            .await
            .pending_push_notices_with_meta()
            .expect("push notices");
        assert_eq!(notices.len(), 2);
        let payload = notices[0].payload.as_ref().expect("structured payload");
        assert!(
            !serde_json::to_string(payload)
                .expect("payload")
                .contains("sk-live-evalfixture0123456789")
        );
        assert!(
            poll.engine()
                .evaluate(
                    std::slice::from_ref(&session),
                    &[],
                    &Default::default(),
                    now
                )
                .is_none()
        );
        db.lock()
            .await
            .save_notification_settings(&noyce_core::notifications::NotificationSettings {
                approval_waiting: false,
                ..Default::default()
            })
            .expect("settings");
        let disabled = Session {
            id: "codex:disabled-notification".into(),
            ..session
        };
        notify_approval_waiting_hook(&db, &mut hook, &disabled).await;
        assert_eq!(
            db.lock()
                .await
                .pending_push_notices_with_meta()
                .expect("push notices")
                .len(),
            2
        );
    }

    /// The person follows the chat they started; its workers report to that chat, not to them.
    #[tokio::test]
    async fn only_the_lead_chat_notifies_except_a_worker_that_waits_for_an_answer() {
        use noyce_core::notifications as n;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        {
            let db = db.lock().await;
            let plans = json!([
                {"lead_id":"lead","workers":[{"id":"w","session_id":"worker"}]},
                {"lead_id":null,"workers":[{"id":"w","session_id":"without-lead"}]},
            ]);
            db.conn_execute_pref(crate::orchestration::PLANS_KEY, &plans.to_string())
                .expect("plans");
            let single = json!([{"lead_id":"lead","session_id":"single","state":"finished"}]);
            db.conn_execute_pref("agent_workers", &single.to_string())
                .expect("workers");
            // The agent's own id of the worker's chat counts as the worker too.
            db.save_conversation_launch("worker", "codex", "fixture", None)
                .expect("launch");
            db.bind_conversation_host("worker", "codex:native")
                .expect("binding");
        }
        let decision = |chat: &str, event| n::NotificationDecision {
            dedup_id: format!("{event:?}:{chat}"),
            conversation_id: chat.into(),
            payload: n::RedactedNotificationPayload {
                event,
                agent: "Codex".into(),
                session_title: "Fixture".into(),
            },
            detail: None,
        };
        use n::NotificationEventKind as K;
        let mut decisions = Vec::new();
        for chat in ["worker", "codex:native", "single"] {
            for event in [K::TurnFinished, K::SessionStopped, K::NeedsAttention] {
                decisions.push(decision(chat, event));
            }
        }
        record_batch_notice(&db, n::NotificationBatch { decisions }).await;
        assert!(
            db.lock()
                .await
                .claim_automation_notices()
                .expect("notices")
                .is_empty()
        );
        let decisions = vec![
            decision("codex:native", K::ApprovalWaiting),
            decision("lead", K::TurnFinished),
            decision("without-lead", K::TurnFinished),
        ];
        record_batch_notice(&db, n::NotificationBatch { decisions }).await;
        let notices = db.lock().await.claim_automation_notices().expect("notices");
        let chats: Vec<&str> = notices.iter().map(|it| &*it.conversation_id).collect();
        assert_eq!(chats, ["worker", "lead", "without-lead"]);
    }

    #[tokio::test]
    async fn a_notice_keeps_what_the_agent_said_to_itself_when_asked() {
        use noyce_core::notifications as n;
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, "/work/shop", None);
        let session = noyce_core::Session {
            id: "codex:said".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Empty carts".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let read = noyce_store::SourceCheckpoint {
            file_path: "said".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: String::new(),
            last_ingested_at: now,
        };
        let said = noyce_core::ChatEvent {
            event_id: "said:1".into(),
            session_id: session.id.clone(),
            turn_index: 1,
            role: noyce_core::ChatRole::Assistant,
            content: "The cart keeps its items.".into(),
            tool_name: None,
            status: None,
            created_at: now,
        };
        db.lock()
            .await
            .commit_batch_with_chat(&[project], &[session], &[], &[], &[], &read, &[said])
            .expect("chat");
        for (preview, body) in [
            (true, "The cart keeps its items."),
            (false, "Codex is done."),
        ] {
            db.lock()
                .await
                .save_notification_settings(&n::NotificationSettings {
                    preview,
                    ..Default::default()
                })
                .expect("settings");
            let decision = n::NotificationDecision {
                dedup_id: format!("completed:said:{preview}"),
                conversation_id: "codex:said".into(),
                payload: n::RedactedNotificationPayload {
                    event: n::NotificationEventKind::TurnFinished,
                    agent: "Codex".into(),
                    session_title: "Empty carts".into(),
                },
                detail: None,
            };
            record_batch_notice(
                &db,
                n::NotificationBatch {
                    decisions: vec![decision],
                },
            )
            .await;
            let notices = db.lock().await.claim_automation_notices().expect("notices");
            assert_eq!(notices.len(), 1);
            assert_eq!(notices[0].message, body);
        }
    }

    #[tokio::test]
    async fn editing_a_scheduled_message_can_move_its_time_but_never_into_the_past() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let later = chrono::Utc::now().timestamp() + 3600;
        db.lock()
            .await
            .schedule_message("one", "chat", "hello", later)
            .expect("schedule");
        let edit = |text: &str, due: Value| json!({"type":"update_schedule","session_id":"chat","id":"one","text":text,"due_at":due});
        let reply = command(&db, edit("hello again", json!(later + 600))).await;
        assert_eq!(reply["type"], "update_schedule_ack");
        let saved = db.lock().await.scheduled_messages("chat").expect("list");
        assert_eq!(
            (saved[0].text.as_str(), saved[0].due_at),
            ("hello again", later + 600)
        );
        let past = command(&db, edit("too late", json!(1))).await;
        assert_eq!(past["type"], "error");
        // A text-only edit keeps the time.
        let reply = command(&db, edit("just text", Value::Null)).await;
        assert_eq!(reply["type"], "update_schedule_ack");
        assert_eq!(
            db.lock().await.scheduled_messages("chat").expect("list")[0].due_at,
            later + 600
        );
    }

    #[tokio::test]
    async fn nobody_can_schedule_a_message_under_an_id_of_noyce() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        db.lock()
            .await
            .save_conversation_launch("chat", "codex", "/work", None)
            .expect("chat");
        let due = chrono::Utc::now().timestamp() + 600;
        for (id, refused) in [
            ("worker-lead-1", true),
            ("worker-ping-one-finished", true),
            ("mine-1", false),
        ] {
            let reply = command(
                &db,
                json!({"type": "schedule", "session_id": "chat", "id": id, "text": "Hello", "due_at": due}),
            )
            .await;
            assert_eq!(reply["type"] == "error", refused, "{id}: {reply}");
        }
    }

    #[tokio::test]
    async fn send_now_steers_only_on_the_agents_acknowledgment() {
        const CHILD: &str = "NOYCE_SEND_NOW_STEER_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "automation::tests::send_now_steers_only_on_the_agents_acknowledgment",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("NOYCE_HOME", home.path())
                .status()
                .expect("isolated process");
            assert!(status.success());
            return;
        }
        use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
        let steer_status = Arc::new(AtomicU16::new(409));
        let interrupts = Arc::new(AtomicUsize::new(0));
        let (answer, stops) = (Arc::clone(&steer_status), Arc::clone(&interrupts));
        let app = axum::Router::new()
            .route("/health", axum::routing::get(|| async {
                axum::Json(json!({"protocol":true,"busy":true,"can_background":false,"native_queue":false,
                    "background_tasks":[],"send_now_mode":"steer"}))
            }))
            .route("/steer", axum::routing::post(move || {
                let answer = Arc::clone(&answer);
                async move { axum::http::StatusCode::from_u16(answer.load(Ordering::SeqCst)).expect("status") }
            }))
            .route("/interrupt", axum::routing::post(move || {
                let stops = Arc::clone(&stops);
                async move { stops.fetch_add(1, Ordering::SeqCst); axum::http::StatusCode::OK }
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
        let repo = tempfile::tempdir().expect("repo");
        let host_id = format!("steer-{port}");
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: host_id.clone(),
            agent: "codex".into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        })
        .expect("host");
        let database = Database::open_in_memory().expect("db");
        database
            .save_conversation_launch(&host_id, "codex", &repo.path().to_string_lossy(), None)
            .expect("launch");
        database
            .set_feature_toggles(&noyce_core::FeatureToggles {
                scheduled_messages_enabled: true,
                ..Default::default()
            })
            .expect("queue on");
        let now = chrono::Utc::now().timestamp();
        database
            .schedule_message("m1", &host_id, "steer me", now + 600)
            .expect("queue");
        let db = Arc::new(Mutex::new(database));
        let status = |db: Arc<Mutex<Database>>, host: String| async move {
            db.lock().await.scheduled_messages(&host).expect("list")[0]
                .status
                .clone()
        };

        // The turn ended before the steer landed: Codex refused, so the message stays queued.
        let reply = command(
            &db,
            json!({"type":"send_now","session_id":host_id,"id":"m1"}),
        )
        .await;
        assert_eq!(reply["delivery"], "queued", "{reply}");
        assert_eq!(reply["interrupted"], false);
        assert_eq!(status(Arc::clone(&db), host_id.clone()).await, "pending");

        // Accepted by Codex: delivered, and nothing was stopped at any point.
        steer_status.store(200, Ordering::SeqCst);
        let reply = command(
            &db,
            json!({"type":"send_now","session_id":host_id,"id":"m1"}),
        )
        .await;
        assert_eq!(reply["delivery"], "delivered", "{reply}");
        assert_eq!(reply["send_now_mode"], "steer");
        assert_eq!(status(Arc::clone(&db), host_id.clone()).await, "delivered");
        assert_eq!(interrupts.load(Ordering::SeqCst), 0);

        // An unknown outcome keeps the text for the person to resend or dismiss.
        database_message(&db, &host_id, "m2", "maybe lost", now + 600).await;
        steer_status.store(504, Ordering::SeqCst);
        let reply = command(
            &db,
            json!({"type":"send_now","session_id":host_id,"id":"m2"}),
        )
        .await;
        assert_eq!(reply["delivery"], "uncertain", "{reply}");
        let kept = db
            .lock()
            .await
            .get_scheduled_message(&host_id, "m2")
            .expect("get")
            .expect("row");
        assert_eq!(
            (kept.status.as_str(), kept.text.as_str()),
            ("uncertain", "maybe lost")
        );
        let again = command(
            &db,
            json!({"type":"requeue_message","session_id":host_id,"id":"m2"}),
        )
        .await;
        assert_eq!(again["type"], "requeue_message_ack");
        assert_eq!(interrupts.load(Ordering::SeqCst), 0);
    }

    /// Issue: Send now typed the message into Claude Code's own queue and Noyce's Queued panel
    /// went empty while Claude still held it. It now shows there until the agent takes it.
    #[tokio::test]
    async fn send_now_into_the_agents_own_queue_stays_listed_until_the_agent_takes_it() {
        const CHILD: &str = "NOYCE_SEND_NOW_NATIVE_QUEUE_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args([
                    "--exact",
                    "automation::tests::send_now_into_the_agents_own_queue_stays_listed_until_the_agent_takes_it",
                    "--nocapture",
                ])
                .env(CHILD, "1")
                .env("NOYCE_HOME", home.path())
                .status()
                .expect("isolated process");
            assert!(status.success());
            return;
        }
        use std::sync::atomic::{AtomicBool, Ordering};
        let shows_queue = Arc::new(AtomicBool::new(true));
        let screen = Arc::clone(&shows_queue);
        let app = axum::Router::new()
            .route("/health", axum::routing::get(move || {
                let queued = screen.load(Ordering::SeqCst);
                async move {
                    axum::Json(json!({"protocol":false,"busy":true,"can_background":false,"native_queue":queued,
                        "background_tasks":[],"send_now_mode":"native_queue"}))
                }
            }))
            .route("/input", axum::routing::post(|| async { axum::http::StatusCode::OK }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        tokio::spawn(async move { axum::serve(listener, app).await.expect("server") });
        let repo = tempfile::tempdir().expect("repo");
        let host_id = format!("native-queue-{port}");
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: host_id.clone(),
            agent: "claude-code".into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        })
        .expect("host");
        let database = Database::open_in_memory().expect("db");
        database
            .save_conversation_launch(
                &host_id,
                "claude-code",
                &repo.path().to_string_lossy(),
                None,
            )
            .expect("launch");
        database
            .set_feature_toggles(&noyce_core::FeatureToggles {
                scheduled_messages_enabled: true,
                ..Default::default()
            })
            .expect("queue on");
        let now = chrono::Utc::now().timestamp();
        database
            .schedule_message("m1", &host_id, "check the subagent", now + 600)
            .expect("queue");
        let db = Arc::new(Mutex::new(database));

        let reply = command(
            &db,
            json!({"type":"send_now","session_id":host_id,"id":"m1"}),
        )
        .await;
        assert_eq!(reply["delivery"], "delivered", "{reply}");
        assert_eq!(reply["interrupted"], false);
        assert!(
            reply["message"]
                .as_str()
                .is_some_and(|m| m.contains("agent's own queue")),
            "{reply}"
        );
        let listed = command(&db, json!({"type":"schedules","session_id":host_id})).await;
        assert_eq!(
            listed["native_queue"],
            json!([{"id":"m1","text":"check the subagent"}]),
            "{listed}"
        );

        // The agent took this one. Its screen still shows a queue: something else waits there,
        // a second message or the end of a background command.
        let now = chrono::Utc::now().timestamp();
        db.lock()
            .await
            .schedule_message("m2", &host_id, "and the logo", now + 600)
            .expect("queue");
        let send = json!({"type":"send_now","session_id":host_id,"id":"m2"});
        assert_eq!(command(&db, send).await["delivery"], "delivered");
        let at = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, &repo.path().to_string_lossy(), None);
        let session = noyce_core::Session {
            id: host_id.clone(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: at,
            last_event_at: at,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: at,
        };
        db.lock()
            .await
            .commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("session");
        db.lock()
            .await
            .insert_chat_event(&noyce_core::ChatEvent {
                event_id: "taken".into(),
                session_id: host_id.clone(),
                turn_index: 1,
                role: noyce_core::ChatRole::User,
                content: "<pasted_content id=\"a1\">\ncheck the  subagent\n</pasted_content>"
                    .into(),
                tool_name: None,
                status: None,
                created_at: chrono::Utc::now(),
            })
            .expect("chat");
        let listed = command(&db, json!({"type":"schedules","session_id":host_id})).await;
        assert_eq!(
            listed["native_queue"],
            json!([{"id":"m2","text":"and the logo"}]),
            "{listed}"
        );

        // The agent took it at its next step: its screen no longer shows a queue.
        shows_queue.store(false, Ordering::SeqCst);
        let listed = command(&db, json!({"type":"schedules","session_id":host_id})).await;
        assert_eq!(listed["native_queue"], json!([]), "{listed}");
    }

    async fn database_message(
        db: &Arc<Mutex<Database>>,
        chat: &str,
        id: &str,
        text: &str,
        due: i64,
    ) {
        db.lock()
            .await
            .schedule_message(id, chat, text, due)
            .expect("queue");
    }

    #[tokio::test]
    async fn send_now_delivers_after_protocol_interrupt_with_stale_running_transcript() {
        const CHILD: &str = "NOYCE_SEND_NOW_TEST";
        if std::env::var_os(CHILD).is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let status = std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact", "automation::tests::send_now_delivers_after_protocol_interrupt_with_stale_running_transcript", "--nocapture"])
                .env(CHILD, "1").env("NOYCE_HOME", home.path()).status().expect("isolated process");
            assert!(status.success());
            return;
        }
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        use std::sync::atomic::{AtomicBool, Ordering};
        for agent in [AgentId::Codex, AgentId::ClaudeCode, AgentId::Antigravity] {
            for model in [None, Some("fixture-model")] {
                let busy = Arc::new(AtomicBool::new(true));
                let inputs = Arc::new(Mutex::new(Vec::<u8>::new()));
                let health_busy = Arc::clone(&busy);
                let stop_busy = Arc::clone(&busy);
                let captured = Arc::clone(&inputs);
                let app = axum::Router::new()
                    .route(
                        "/health",
                        axum::routing::get(move || {
                            let busy = Arc::clone(&health_busy);
                            async move {
                                axum::Json(
                                    json!({"protocol":true,"busy":busy.load(Ordering::SeqCst)}),
                                )
                            }
                        }),
                    )
                    .route(
                        "/interrupt",
                        axum::routing::post(move || {
                            let busy = Arc::clone(&stop_busy);
                            async move {
                                busy.store(false, Ordering::SeqCst);
                                axum::http::StatusCode::OK
                            }
                        }),
                    )
                    .route(
                        "/input",
                        axum::routing::post(
                            move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                                let captured = Arc::clone(&captured);
                                async move {
                                    assert_eq!(headers["authorization"], "Bearer fixture");
                                    captured.lock().await.extend_from_slice(&body);
                                    axum::http::StatusCode::OK
                                }
                            },
                        ),
                    );
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
                    .await
                    .expect("listener");
                let port = listener.local_addr().expect("address").port();
                let server = tokio::spawn(async move {
                    axum::serve(listener, app).await.expect("server");
                });
                let repo = tempfile::tempdir().expect("repo");
                let now = chrono::Utc::now();
                let host_id = format!("send-now-{}-{}", agent.as_str(), port);
                let project = Project::from_origin(None, &repo.path().to_string_lossy(), None);
                let session = Session {
                    id: format!("{}:fixture-{port}", agent.as_str()),
                    agent,
                    surface: Surface::Cli,
                    project_id: project.id.clone(),
                    parent_session_id: None,
                    model: model.map(str::to_owned),
                    title: None,
                    state: SessionState::Thinking,
                    pid: Some(std::process::id()),
                    started_at: now,
                    last_event_at: now,
                };
                noyce_pty::save_session_record(&noyce_pty::SessionRecord {
                    session_id: host_id.clone(),
                    agent: agent.as_str().into(),
                    repo_path: repo.path().to_string_lossy().into_owned(),
                    model: model.map(str::to_owned),
                    host_pid: std::process::id(),
                    child_pid: std::process::id(),
                    port,
                    token: "fixture".into(),
                    started_at: now.to_rfc3339(),
                    native_id: None,
                    first_input_at: None,
                })
                .expect("host");
                let mut database = Database::open_in_memory().expect("db");
                let checkpoint = noyce_store::SourceCheckpoint {
                    file_path: "fixture".into(),
                    last_read_offset: 0,
                    file_size: 0,
                    fingerprint: "fixture".into(),
                    last_ingested_at: now,
                };
                database
                    .commit_batch(
                        &[project],
                        std::slice::from_ref(&session),
                        &[],
                        &[],
                        &[],
                        &checkpoint,
                    )
                    .expect("session");
                database
                    .record_session_cwd(&session.id, &repo.path().to_string_lossy())
                    .expect("cwd");
                database
                    .bind_conversation_host(&host_id, &session.id)
                    .expect("bind");
                database
                    .save_conversation_launch(
                        &host_id,
                        agent.as_str(),
                        &repo.path().to_string_lossy(),
                        model,
                    )
                    .expect("launch");
                database
                    .set_feature_toggles(&noyce_core::FeatureToggles {
                        scheduled_messages_enabled: true,
                        ..Default::default()
                    })
                    .expect("enable queue");
                database
                    .schedule_message("queued", &host_id, "send this now", now.timestamp())
                    .expect("queue");
                let db = Arc::new(Mutex::new(database));
                deliver_due(&db).await;
                assert!(
                    inputs.lock().await.is_empty(),
                    "running agents receive no queued input"
                );
                // Unknown native capability never becomes a stop: the message waits.
                let reply = command(
                    &db,
                    json!({"type":"send_now","session_id":host_id,"id":"queued"}),
                )
                .await;
                assert_eq!(reply["interrupted"], false, "{} {model:?}", agent.as_str());
                assert_eq!(reply["delivery"], "queued");
                assert_eq!(reply["needs_interrupt"], true);
                assert!(
                    busy.load(Ordering::SeqCst),
                    "the running turn was not stopped"
                );
                assert!(inputs.lock().await.is_empty());
                // The person's Send now stops the turn when the agent has no gentler way in.
                let how = if model.is_some() { "now" } else { "interrupt" };
                let reply = command(
                    &db,
                    json!({"type":"send_now","session_id":host_id,"id":"queued",how:true}),
                )
                .await;
                assert!(
                    !is_held(&db, &host_id).await,
                    "its own stop does not hold the queue"
                );
                assert_eq!(reply["interrupted"], true, "{} {model:?}", agent.as_str());
                assert_eq!(reply["send_now_mode"], "interrupt");
                deliver_due(&db).await;
                assert!(
                    !inputs.lock().await.is_empty(),
                    "{} {model:?}: stopped live protocol overrides stale transcript",
                    agent.as_str()
                );
                assert_eq!(
                    db.lock()
                        .await
                        .scheduled_messages(&host_id)
                        .expect("messages")[0]
                        .status,
                    "delivered"
                );
                let delivered = inputs.lock().await.clone();
                deliver_due(&db).await;
                assert_eq!(*inputs.lock().await, delivered, "never delivers twice");
                // The next one goes when the turn is over, also when the transcript says nothing.
                database_message(&db, &host_id, "next", "and this", now.timestamp()).await;
                let left = async || {
                    let all = db.lock().await.scheduled_messages(&host_id);
                    let all = all.expect("messages");
                    all.iter().any(|it| it.status == "pending")
                };
                busy.store(true, Ordering::SeqCst);
                deliver_due(&db).await;
                assert!(left().await, "the agent works");
                busy.store(false, Ordering::SeqCst);
                deliver_due(&db).await;
                assert!(!left().await, "{} {model:?}: it is free", agent.as_str());
                for state in [SessionState::AwaitingApproval, SessionState::Error] {
                    let mut blocked_session = session.clone();
                    blocked_session.state = state;
                    db.lock()
                        .await
                        .commit_batch(&[], &[blocked_session], &[], &[], &[], &checkpoint)
                        .expect("blocked session");
                    assert!(
                        !crate::conversation_accepts_prompt(&db, &host_id)
                            .await
                            .expect("readiness"),
                        "live idle never bypasses approvals or unresolved errors"
                    );
                }
                server.abort();
            }
        }
    }

    #[tokio::test]
    async fn send_now_puts_a_queued_message_first_and_refuses_one_already_gone() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        {
            let guard = db.lock().await;
            guard
                .schedule_message("one", "chat", "first", 0)
                .expect("queue");
            guard
                .schedule_message("two", "chat", "second", 0)
                .expect("queue");
        }
        let reply = command(
            &db,
            json!({"type":"send_now","session_id":"chat","id":"two"}),
        )
        .await;
        assert_eq!(reply["type"], "send_now_ack");
        // Nothing is running here, so there was no turn to stop.
        assert_eq!(reply["interrupted"], false);
        let next = db
            .lock()
            .await
            .due_messages(chrono::Utc::now().timestamp())
            .expect("due");
        assert_eq!(next[0].text, "second");
        db.lock()
            .await
            .cancel_message("chat", "one")
            .expect("cancel");
        let gone = command(
            &db,
            json!({"type":"send_now","session_id":"chat","id":"one"}),
        )
        .await;
        assert_eq!(gone["type"], "error");
    }

    #[tokio::test]
    async fn automation_api_requires_loopback_authentication_and_rejects_cross_origin() {
        use axum::{body::Body, http::Request};
        use tower::ServiceExt;
        let app = crate::api::build_router(crate::api::AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("db"))),
            bearer_token: "fixture".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        for (token, origin, expected) in [
            (None, None, 401),
            (
                Some("Bearer fixture"),
                Some("https://untrusted.example"),
                403,
            ),
            (Some("Bearer fixture"), None, 200),
        ] {
            let mut request = Request::builder()
                .method("POST")
                .uri("/api/v1/automation")
                .header("Host", "127.0.0.1")
                .header("Content-Type", "application/json");
            if let Some(token) = token {
                request = request.header("Authorization", token);
            }
            if let Some(origin) = origin {
                request = request.header("Origin", origin);
            }
            let response = app
                .clone()
                .oneshot(
                    request
                        .body(Body::from(r#"{"type":"notices"}"#))
                        .expect("request"),
                )
                .await
                .expect("response");
            assert_eq!(response.status().as_u16(), expected);
        }
    }
    #[test]
    fn a_limit_read_just_before_the_clock_was_set_back_still_counts() {
        use noyce_core::{
            AgentId, Project, QuotaSnapshot, QuotaWindow, Session, SessionState, Surface,
            TrustLevel,
        };
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/work/shop", None);
        let session = Session {
            id: "codex:clock".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Error,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let mut limit = QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: QuotaWindow::FiveHour,
            used_pct: 100.0,
            resets_at: None,
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now + chrono::Duration::minutes(20),
            origin: String::new(),
        };
        let armed = |limit: &QuotaSnapshot| {
            let mut db = Database::open_in_memory().expect("db");
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: "fixture".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: "fixture".into(),
                last_ingested_at: now,
            };
            db.commit_batch(
                std::slice::from_ref(&project),
                std::slice::from_ref(&session),
                &[],
                &[],
                std::slice::from_ref(limit),
                &checkpoint,
            )
            .expect("batch");
            arm_resume_on_reset(&db, &session.id, false).expect("arm")
        };
        assert_eq!(
            armed(&limit),
            Some(NO_FRESH_LIMIT),
            "far off is not a reading"
        );
        limit.observed_at = now + chrono::Duration::seconds(20);
        assert_eq!(armed(&limit), None);
    }

    #[tokio::test]
    async fn scheduler_waits_for_idle_delivers_once_and_continues_once_after_reset() {
        const CHILD: &str = "NOYCE_SCHEDULER_TEST";
        if std::env::var_os(CHILD).is_none() {
            let root = tempfile::tempdir().expect("root");
            let status=std::process::Command::new(std::env::current_exe().expect("test binary"))
                .args(["--exact","automation::tests::scheduler_waits_for_idle_delivers_once_and_continues_once_after_reset","--nocapture"])
                .env(CHILD,"1").env("NOYCE_HOME",root.path()).status().expect("isolated test");
            assert!(status.success());
            return;
        }
        use noyce_core::{
            AgentId, Project, QuotaSnapshot, QuotaWindow, Session, SessionState, Surface,
            TrustLevel,
        };
        let inputs = Arc::new(Mutex::new(Vec::<Vec<u8>>::new()));
        let captured = inputs.clone();
        let app = axum::Router::new().route(
            "/input",
            axum::routing::post(
                move |headers: axum::http::HeaderMap, body: axum::body::Bytes| {
                    let captured = captured.clone();
                    async move {
                        assert_eq!(headers["authorization"], "Bearer fixture");
                        captured.lock().await.push(body.to_vec());
                        axum::http::StatusCode::OK
                    }
                },
            ),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.expect("server");
        });
        let repo = tempfile::tempdir().expect("repo");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, &repo.path().to_string_lossy(), None);
        let mut session = Session {
            id: "codex:fixture".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-fixture".into()),
            title: None,
            state: SessionState::Thinking,
            pid: Some(std::process::id()),
            started_at: now,
            last_event_at: now,
        };
        noyce_pty::save_session_record(&noyce_pty::SessionRecord {
            session_id: "test-host".into(),
            agent: "codex".into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port,
            token: "fixture".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        })
        .expect("host");
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        let mut database = Database::open_in_memory().expect("db");
        database
            .commit_batch(
                &[project],
                std::slice::from_ref(&session),
                &[],
                &[],
                &[],
                &checkpoint,
            )
            .expect("session");
        database
            .record_session_cwd(&session.id, &repo.path().to_string_lossy())
            .expect("session folder");
        database
            .bind_conversation_host("test-host", &session.id)
            .expect("bind");
        database
            .save_conversation_launch(
                "test-host",
                "codex",
                &repo.path().to_string_lossy(),
                Some("catalog-alias"),
            )
            .expect("saved selection");
        database
            .save_routing_policy(noyce_core::RoutingPolicy::Automatic)
            .expect("automatic policy");
        assert!(
            automatic_switch_allowed(
                &database,
                &session.id,
                Some("catalog-alias"),
                "codex",
                "claude-code"
            )
            .expect("unchanged alias is eligible even when native model IDs differ")
        );
        database
            .save_conversation_launch(
                "test-host",
                "codex",
                &repo.path().to_string_lossy(),
                Some("replacement"),
            )
            .expect("user changed model");
        assert!(
            !automatic_switch_allowed(
                &database,
                &session.id,
                Some("catalog-alias"),
                "codex",
                "claude-code"
            )
            .expect("changed selection invalidates the pending automatic switch")
        );
        database
            .set_feature_toggles(&noyce_core::FeatureToggles {
                scheduled_messages_enabled: true,
                ..Default::default()
            })
            .expect("enable scheduled messages for test");
        database
            .schedule_message("one", &session.id, "first", now.timestamp())
            .expect("save");
        database
            .schedule_message("two", &session.id, "second", now.timestamp())
            .expect("save");
        let db = Arc::new(Mutex::new(database));
        deliver_due(&db).await;
        assert!(
            inputs.lock().await.is_empty(),
            "busy agents receive no input"
        );
        session.state = SessionState::Idle;
        db.lock()
            .await
            .commit_batch(
                &[],
                std::slice::from_ref(&session),
                &[],
                &[],
                &[],
                &checkpoint,
            )
            .expect("idle");
        deliver_due(&db).await;
        let first = inputs.lock().await.concat();
        assert_eq!(
            first, b"\x1b[200~first\x1b[201~\x1b[F\r",
            "only the first queued message starts a turn"
        );
        assert!(
            db.lock()
                .await
                .automation_notices()
                .expect("notices")
                .is_empty(),
            "a message that went out is no news"
        );
        db.lock()
            .await
            .schedule_message("three", &session.id, "third", now.timestamp())
            .expect("save");
        deliver_due(&db).await;
        assert_eq!(
            inputs.lock().await.concat(),
            first,
            "stale idle evidence cannot deliver a second message"
        );
        assert_eq!(
            db.lock()
                .await
                .scheduled_messages(&session.id)
                .expect("list")
                .iter()
                .filter(|message| message.status == "pending")
                .count(),
            2,
            "the undelivered message stays queued instead of being burned"
        );
        session.last_event_at = chrono::Utc::now() + chrono::Duration::seconds(1);
        db.lock()
            .await
            .commit_batch(
                &[],
                std::slice::from_ref(&session),
                &[],
                &[],
                &[],
                &checkpoint,
            )
            .expect("fresh idle");
        deliver_due(&db).await;
        assert_eq!(
            db.lock()
                .await
                .scheduled_messages(&session.id)
                .expect("list")
                .iter()
                .filter(|m| m.status == "delivered" && m.text.is_empty())
                .count(),
            2
        );
        let reply = command(&db, json!({"type":"send_all","session_id":session.id})).await;
        assert_eq!(reply["type"], "send_all_ack");
        assert_eq!(reply["count"], 1);
        let delivered = inputs.lock().await.concat();
        assert_eq!(delivered, b"\x1b[200~first\x1b[201~\x1b[F\r\x1b[200~second\x1b[201~\x1b[F\r\x1b[200~third\x1b[201~\x1b[F\r");
        let mut quota = QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: QuotaWindow::FiveHour,
            used_pct: 100.0,
            resets_at: Some(now - chrono::Duration::seconds(1)),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now,
            origin: String::new(),
        };
        quota.used_pct = 10.0;
        db.lock()
            .await
            .commit_batch(&[], &[], &[], &[], &[quota.clone()], &checkpoint)
            .expect("available quota");
        assert_eq!(
            command(
                &db,
                json!({"type":"resume_on_reset","session_id":session.id,"enabled":true})
            )
            .await["type"],
            "error",
            "available quota is not evidence of a reset"
        );
        quota.used_pct = 100.0;
        session.state = SessionState::Error;
        db.lock()
            .await
            .commit_batch(
                &[],
                std::slice::from_ref(&session),
                &[],
                &[],
                &[quota.clone()],
                &checkpoint,
            )
            .expect("limited");
        assert_eq!(
            command(
                &db,
                json!({"type":"resume_on_reset","session_id":session.id,"enabled":true})
            )
            .await["type"],
            "resume_on_reset_ack"
        );
        resume_due(&db).await;
        assert_eq!(db.lock().await.list_resume_queue().expect("queue").len(), 1);
        assert_eq!(
            command(
                &db,
                json!({"type":"resume_on_reset","session_id":"test-host","enabled":false})
            )
            .await["type"],
            "resume_on_reset_ack"
        );
        assert!(
            db.lock()
                .await
                .list_resume_queue()
                .expect("cancelled by host identity")
                .is_empty()
        );
        let feedback = command(&db, json!({"type":"schedules","session_id":session.id})).await;
        assert_eq!(
            feedback["resume"]["state"], "cancelled",
            "cancellation survives a fresh status read"
        );
        let set_quota = |used: f64| {
            let db = db.clone();
            let mut quota = quota.clone();
            let checkpoint = checkpoint.clone();
            async move {
                quota.used_pct = used;
                quota.observed_at = chrono::Utc::now();
                db.lock()
                    .await
                    .commit_batch(&[], &[], &[], &[], &[quota], &checkpoint)
                    .expect("quota");
            }
        };
        let set_state = |state: SessionState| {
            let db = db.clone();
            let mut session = session.clone();
            let checkpoint = checkpoint.clone();
            async move {
                session.state = state;
                db.lock()
                    .await
                    .commit_batch(&[], &[session], &[], &[], &[], &checkpoint)
                    .expect("state");
            }
        };
        let arm = || {
            command(
                &db,
                json!({"type":"resume_on_reset","session_id":session.id,"enabled":true}),
            )
        };
        let sent = || async { inputs.lock().await.concat() };
        // A chat nobody armed gets nothing when the limit resets.
        set_quota(10.0).await;
        resume_due(&db).await;
        assert_eq!(
            sent().await,
            delivered,
            "a chat that was not armed gets no message"
        );

        set_quota(100.0).await;
        assert_eq!(arm().await["type"], "resume_on_reset_ack");
        set_quota(10.0).await;
        let mut retired = quota.clone();
        retired.limit_id = "retired_pool".into();
        retired.observed_at = now - chrono::Duration::days(30);
        retired.used_pct = 100.0;
        db.lock()
            .await
            .commit_batch(&[], &[], &[], &[], &[retired], &checkpoint)
            .expect("retired pool");
        // Working or waiting for an approval: no message, and the chat stays armed.
        for state in [SessionState::AwaitingApproval, SessionState::Thinking] {
            set_state(state).await;
            resume_due(&db).await;
            assert_eq!(db.lock().await.list_resume_queue().expect("queue").len(), 1);
            assert_eq!(sent().await, delivered, "no message while {state:?}");
        }
        // In a Skip all permissions project the chat reopens at the unattended level, with no
        // skip or bypass flag, and still gets its one message.
        let folder = repo.path().to_string_lossy().into_owned();
        let trust = crate::project_trust::remote_command(
            &db,
            &json!({"type":"set_project_trust","folder":folder,"level":"skip_all"}),
        )
        .await;
        assert_eq!(trust["level"], "skip_all", "{trust}");
        assert_eq!(
            crate::project_trust::unwatched(async {
                crate::project_trust::unwatched_env("probe-host", "codex", repo.path())
            })
            .await,
            vec![(noyce_pty::PROJECT_TRUST_ENV.to_owned(), "full".to_owned())]
        );
        set_state(SessionState::Error).await;
        resume_due(&db).await;
        assert!(
            db.lock()
                .await
                .list_resume_queue()
                .expect("queue")
                .is_empty()
        );
        assert!(
            db.lock()
                .await
                .quota_reset_ready(&session.id, session.last_event_at)
                .expect("ready")
        );
        let mut once = delivered.clone();
        once.extend_from_slice(
            format!("\x1b[200~{CONTINUE_AFTER_RESET}\x1b[201~\x1b[F\r").as_bytes(),
        );
        let latest = || async {
            let notices = db.lock().await.automation_notices().expect("notices");
            notices
                .first()
                .map_or_else(String::new, |it| it.message.clone())
        };
        // The message goes out beside the loop, which does not wait for the chat's prompt.
        for _ in 0..100 {
            if latest().await.contains("asked the agent to continue") {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
        assert_eq!(sent().await, once, "one continue message after the reset");
        assert!(latest().await.contains("asked the agent to continue"));
        assert!(!latest().await.contains(HELD_BACK));
        // The arming was used up before the message went out: a restart or a crash finds
        // nothing to send again.
        set_quota(10.0).await;
        resume_due(&db).await;
        assert_eq!(sent().await, once, "never a second message");
        // A chat routing armed on its own, for another reset, is only reopened.
        let mut routed = quota.clone();
        routed.resets_at = quota.resets_at.map(|at| at - chrono::Duration::minutes(1));
        for used in [100.0, 10.0] {
            routed.used_pct = used;
            routed.observed_at = chrono::Utc::now();
            db.lock()
                .await
                .commit_batch(&[], &[], &[], &[], &[routed.clone()], &checkpoint)
                .expect("routed limit");
            if used == 100.0 {
                let by_routing = json!({"type":"resume_on_reset","session_id":session.id,"enabled":true,"by":"routing"});
                assert_eq!(
                    command(&db, by_routing).await["type"],
                    "resume_on_reset_ack"
                );
                // This host started at Trust fully in the Skip all project: the notice says
                // how to get Skip all back.
                std::fs::write(
                    noyce_pty::sessions_dir().join("test-host.trust"),
                    "full\nunwatched",
                )
                .expect("launched held back");
            }
        }
        resume_due(&db).await;
        assert!(
            db.lock()
                .await
                .list_resume_queue()
                .expect("queue")
                .is_empty()
        );
        assert_eq!(sent().await, once, "a chat routing armed gets no message");
        assert!(latest().await.contains("reconnected"));
        assert!(latest().await.contains(HELD_BACK));
        // Reconnecting writes nothing, so a chat still open at Skip all is left running.
        let mut reconnect = quota.clone();
        reconnect.resets_at = quota.resets_at.map(|at| at - chrono::Duration::minutes(2));
        for used in [100.0, 10.0] {
            reconnect.used_pct = used;
            reconnect.observed_at = chrono::Utc::now();
            db.lock()
                .await
                .commit_batch(&[], &[], &[], &[], &[reconnect.clone()], &checkpoint)
                .expect("reconnect limit");
            if used == 100.0 {
                let by_routing = json!({"type":"resume_on_reset","session_id":session.id,"enabled":true,"by":"routing"});
                assert_eq!(
                    command(&db, by_routing).await["type"],
                    "resume_on_reset_ack"
                );
                std::fs::write(
                    noyce_pty::sessions_dir().join("test-host.trust"),
                    "skip_all",
                )
                .expect("launched at skip all");
            }
        }
        resume_due(&db).await;
        assert!(latest().await.contains("reconnected"), "{}", latest().await);
        assert!(!latest().await.contains(HELD_BACK));
        assert_eq!(sent().await, once, "reconnecting sends nothing");

        // A chat still open at Skip all permissions is never written to: it must restart at
        // the unattended level first, and this host cannot be restarted.
        let mut later = quota.clone();
        later.resets_at = Some(chrono::Utc::now());
        for used in [100.0, 10.0] {
            later.used_pct = used;
            later.observed_at = chrono::Utc::now();
            db.lock()
                .await
                .commit_batch(&[], &[], &[], &[], &[later.clone()], &checkpoint)
                .expect("next limit");
            if used == 100.0 {
                assert_eq!(arm().await["type"], "resume_on_reset_ack");
                std::fs::write(
                    noyce_pty::sessions_dir().join("test-host.trust"),
                    "skip_all",
                )
                .expect("launched at skip all");
            }
        }
        resume_due(&db).await;
        assert!(latest().await.contains("could not be reopened"));
        assert!(
            db.lock()
                .await
                .list_resume_queue()
                .expect("queue")
                .is_empty()
        );
        assert_eq!(sent().await, once, "a Skip all host gets no message");
        server.abort();
    }
    /// `noyce resume` and the console arm the same way: only a chat at a fresh limit reading,
    /// and routing never takes back the message the person asked for.
    #[test]
    fn a_chat_is_armed_only_at_a_fresh_limit_and_routing_keeps_the_persons_message() {
        use noyce_core::{
            AgentId, Project, QuotaSnapshot, QuotaWindow, Session, SessionState, Surface,
            TrustLevel,
        };
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/work/app", None);
        let session = Session {
            id: "codex:armed".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Error,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        let mut db = Database::open_in_memory().expect("db");
        db.commit_batch(
            &[project],
            std::slice::from_ref(&session),
            &[],
            &[],
            &[],
            &checkpoint,
        )
        .expect("session");
        assert_eq!(
            arm_resume_on_reset(&db, "codex:unknown", false).expect("unknown chat"),
            Some(NO_CHAT)
        );
        let loose = Project::from_origin(None, "", None);
        let unplaced = Session {
            id: "codex:unplaced".into(),
            project_id: loose.id.clone(),
            ..session.clone()
        };
        db.commit_batch(&[loose], &[unplaced], &[], &[], &[], &checkpoint)
            .expect("chat with no folder");
        assert_eq!(
            arm_resume_on_reset(&db, "codex:unplaced", false).expect("no folder"),
            Some(NO_FOLDER)
        );
        db.record_session_cwd("codex:armed", "/work/app")
            .expect("folder");
        // No reading at the limit: nothing to wait for, so nothing is armed.
        assert_eq!(
            arm_resume_on_reset(&db, "codex:armed", false).expect("arm"),
            Some(NO_FRESH_LIMIT)
        );
        assert!(db.list_resume_queue().expect("queue").is_empty());
        let resets = now + chrono::Duration::hours(1);
        let quota = QuotaSnapshot {
            provider: "codex".into(),
            limit_id: "codex".into(),
            window: QuotaWindow::FiveHour,
            used_pct: 100.0,
            resets_at: Some(resets),
            plan: None,
            basis: TrustLevel::Exact,
            observed_at: now,
            origin: String::new(),
        };
        db.commit_batch(&[], &[], &[], &[], &[quota], &checkpoint)
            .expect("limited");
        assert_eq!(
            arm_resume_on_reset(&db, "codex:armed", false).expect("arm"),
            None
        );
        let queued = || db.list_resume_queue().expect("queue");
        assert_eq!(queued()[0].resume_prompt, "message");
        assert_eq!(queued()[0].eligible_after, resets);
        assert_eq!(
            arm_resume_on_reset(&db, "codex:armed", true).expect("routing"),
            None
        );
        assert_eq!(queued()[0].resume_prompt, "message");
    }

    #[tokio::test]
    async fn acknowledged_schedule_is_stored_and_duplicate_key_is_not_replaced() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        db.lock()
            .await
            .reattach_conversation("conversation", "host", None)
            .expect("bind");
        db.lock()
            .await
            .set_feature_toggles(&noyce_core::FeatureToggles {
                scheduled_messages_enabled: true,
                ..Default::default()
            })
            .expect("enable scheduled messages for test");
        db.lock()
            .await
            .save_conversation_launch("host", "codex", "fixture", None)
            .expect("launch");
        let request = json!({"type":"schedule","session_id":"conversation","id":"one","text":"hello","due_at":chrono::Utc::now().timestamp()+60});
        assert_eq!(command(&db, request.clone()).await["type"], "schedule_ack");
        assert_eq!(command(&db, request).await["type"], "schedule_ack");
        let guard = db.lock().await;
        let messages = guard.scheduled_messages("conversation").expect("list");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text, "hello");
    }

    /// Stop held the queue (live run: a queued message went out two seconds after Stop). The
    /// queue panel says so, and the person's own Send all lets it go again.
    #[tokio::test]
    async fn a_stop_holds_the_queue_until_the_person_sends_it() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let root = {
            let guard = db.lock().await;
            guard
                .reattach_conversation("held-chat", "held-host", None)
                .expect("bind");
            guard
                .save_conversation_launch("held-host", "codex", "fixture", None)
                .expect("launch");
            guard.conversation_id("held-chat").expect("root")
        };
        let listed = command(&db, json!({"type":"schedules","session_id":"held-chat"})).await;
        assert_eq!(listed["held_after_stop"], false, "{listed}");
        hold_after_stop(&root);
        assert!(held_after_stop(&root));
        let listed = command(&db, json!({"type":"schedules","session_id":"held-chat"})).await;
        assert_eq!(listed["held_after_stop"], true, "{listed}");
        let _ = command(&db, json!({"type":"send_all","session_id":"held-chat"})).await;
        assert!(!held_after_stop(&root));
    }

    #[tokio::test]
    async fn cli_schedule_requests_are_accepted_and_cancel_finds_the_conversation() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        {
            let guard = db.lock().await;
            guard
                .reattach_conversation("conversation", "host", None)
                .expect("bind");
            guard
                .set_feature_toggles(&noyce_core::FeatureToggles {
                    scheduled_messages_enabled: true,
                    ..Default::default()
                })
                .expect("enable scheduled messages for test");
            guard
                .save_conversation_launch("host", "codex", "fixture", None)
                .expect("launch");
        }
        // The shape `noyce schedule create` sends.
        let id = "cli-18f2a3b4c5d6e7f8-1a2b";
        let created = command(
            &db,
            json!({"type":"schedule","session_id":"conversation","id":id,
            "text":"run the tests","due_at":chrono::Utc::now().timestamp()+60}),
        )
        .await;
        assert_eq!(created["type"], "schedule_ack", "{created}");
        assert_eq!(created["id"], id);

        // `noyce schedule cancel --id` sends no conversation: it is found from the message.
        let unknown = command(&db, json!({"type":"cancel_schedule","id":"cli-missing"})).await;
        assert_eq!(unknown["type"], "error");
        assert!(
            unknown["message"]
                .as_str()
                .expect("message")
                .contains("noyce schedule list")
        );
        let cancelled = command(&db, json!({"type":"cancel_schedule","id":id})).await;
        assert_eq!(cancelled["type"], "cancel_schedule_ack", "{cancelled}");
        let again = command(&db, json!({"type":"cancel_schedule","id":id})).await;
        assert_eq!(again["type"], "error");
        assert!(
            again["message"]
                .as_str()
                .expect("message")
                .contains("can no longer be cancelled")
        );
        let listed = db
            .lock()
            .await
            .scheduled_messages("conversation")
            .expect("list");
        assert_eq!(listed[0].status, "cancelled");
        // Other requests still need the conversation.
        let list = command(&db, json!({"type":"schedules"})).await;
        assert_eq!(list["message"], "Choose a conversation");
    }

    #[tokio::test]
    async fn rejects_invalid_or_missing_conversation_before_saving() {
        let db = std::sync::Arc::new(tokio::sync::Mutex::new(
            noyce_store::Database::open_in_memory().expect("db"),
        ));
        let result=command(&db,serde_json::json!({"type":"schedule","session_id":"missing","id":"one","text":"hello","due_at":chrono::Utc::now().timestamp()+60})).await;
        assert_eq!(result["type"], "error");
        assert!(
            db.lock()
                .await
                .due_messages(i64::MAX)
                .expect("list")
                .is_empty()
        );
    }
    #[tokio::test]
    async fn scheduling_works_unless_the_person_turns_it_off() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        db.lock()
            .await
            .reattach_conversation("conversation", "host", None)
            .expect("bind");
        db.lock()
            .await
            .save_conversation_launch("host", "codex", "fixture", None)
            .expect("launch");
        let request = |id: &str| json!({"type":"schedule","session_id":"conversation","id":id,"text":"hello","due_at":chrono::Utc::now().timestamp()+60});
        assert_eq!(
            command(&db, request("one")).await["type"],
            "schedule_ack",
            "scheduling is available without turning anything on first"
        );
        db.lock()
            .await
            .set_feature_toggles(&noyce_core::FeatureToggles {
                scheduled_messages_enabled: false,
                ..Default::default()
            })
            .expect("turn off");
        let refused = command(&db, request("two")).await;
        assert_eq!(refused["type"], "error");
        assert!(
            refused["message"]
                .as_str()
                .unwrap_or_default()
                .contains("turned off in Settings"),
            "the refusal names where to turn it back on: {refused}"
        );
    }

    async fn busy_hosted_database() -> Arc<Mutex<Database>> {
        use noyce_core::{AgentId, Project, Session, SessionState, Surface};
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/sweep", None);
        let session = Session {
            id: "codex:swept".into(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: SessionState::Tool,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "sweep".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "sweep".into(),
            last_ingested_at: now,
        };
        let mut database = Database::open_in_memory().expect("db");
        database
            .commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("session");
        database
            .bind_conversation_host("sweep-host", "codex:swept")
            .expect("bind");
        Arc::new(Mutex::new(database))
    }

    async fn swept_state(db: &Arc<Mutex<Database>>) -> String {
        let guard = db.lock().await;
        let (rows, _) = guard
            .list_sessions_paginated(None, None, 0, 10)
            .expect("sessions");
        rows.iter()
            .find(|row| row.id == "codex:swept")
            .expect("row")
            .state
            .clone()
    }

    #[tokio::test]
    async fn host_sweep_ends_nothing_unless_the_listing_is_complete() {
        // An unreadable record leaves liveness unknown: nothing ends.
        let db = busy_hosted_database().await;
        sweep_exited_hosts(&db, Vec::new(), |_| None).await;
        assert_eq!(swept_state(&db).await, "tool");

        // The listing came back empty but the process check finds the host running: nothing ends.
        sweep_exited_hosts(&db, Vec::new(), |_| Some(true)).await;
        assert_eq!(swept_state(&db).await, "tool");

        // Listing and process check agree the host is gone: the stale session ends.
        sweep_exited_hosts(&db, Vec::new(), |_| Some(false)).await;
        assert_eq!(swept_state(&db).await, "ended");
    }

    #[tokio::test]
    async fn host_sweep_keeps_a_listed_host() {
        let db = busy_hosted_database().await;
        sweep_exited_hosts(&db, vec!["sweep-host".into()], |_| Some(false)).await;
        assert_eq!(swept_state(&db).await, "tool");
    }

    #[tokio::test]
    async fn route_limited_processes_rate_limited_error_session_under_automatic_policy() {
        let repo = tempfile::tempdir().expect("repo");
        let now = chrono::Utc::now();
        let project = noyce_core::Project::from_origin(None, &repo.path().to_string_lossy(), None);
        let session = noyce_core::Session {
            id: "antigravity:auto-route".into(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("claude-sonnet-4-5".into()),
            title: None,
            state: noyce_core::SessionState::Error,
            pid: None,
            started_at: now - chrono::Duration::minutes(2),
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "auto-route.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "auto-route".into(),
            last_ingested_at: now,
        };
        let mut database = Database::open_in_memory().expect("db");
        database
            .commit_batch(
                &[project],
                &[session],
                &[],
                &[noyce_core::ActivityEvent {
                    session_id: "antigravity:auto-route".into(),
                    timestamp: now,
                    kind: noyce_core::ActivityKind::RateLimited,
                    tool_name: None,
                    summary_redacted: Some("Individual quota reached".into()),
                    duration_ms: None,
                }],
                &[],
                &checkpoint,
            )
            .expect("commit");
        database
            .save_routing_policy(noyce_core::RoutingPolicy::Automatic)
            .expect("automatic policy");
        database
            .bind_conversation_host("auto-route-host", "antigravity:auto-route")
            .expect("bind");
        database
            .save_conversation_launch(
                "auto-route-host",
                "antigravity",
                &repo.path().to_string_lossy(),
                None,
            )
            .expect("launch");
        let events = database.automation_events().expect("events");
        let rate_event_id = events
            .iter()
            .find(|(_, sid, kind, _)| sid == "antigravity:auto-route" && kind == "rate_limited")
            .map(|(id, _, _, _)| *id)
            .expect("rate_limited event");
        let db = Arc::new(Mutex::new(database));
        let hosted = vec![noyce_pty::SessionRecord {
            session_id: "auto-route-host".into(),
            agent: "antigravity".into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: Some("claude-sonnet-4-5".into()),
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port: 0,
            token: "test-token".into(),
            started_at: (now - chrono::Duration::minutes(2)).to_rfc3339(),
            first_input_at: None,
            native_id: Some("antigravity:auto-route".into()),
        }];
        route_limited_with(&db, &hosted).await;
        let guard = db.lock().await;
        assert!(
            guard
                .has_automation_notice(&format!("route:{rate_event_id}"))
                .expect("notice"),
            "route_limited must process rate_limited event under Automatic policy"
        );
    }

    #[tokio::test]
    async fn headless_reboot_records_interrupted_notice_without_auto_resuming() {
        let database = Database::open_in_memory().expect("db");
        database
            .save_conversation_launch("headless-host-1", "codex", "/srv/app", None)
            .expect("launch");
        database
            .bind_conversation_host("headless-host-1", "codex:sess-1")
            .expect("bind");
        let db = Arc::new(Mutex::new(database));
        let recorded = Arc::new(std::sync::Mutex::new(None::<noyce_pty::ExitInfo>));
        let recorded_clone = Arc::clone(&recorded);
        record_interrupted_headless_host_with(&db, "headless-host-1", "codex", move |_, info| {
            *recorded_clone.lock().expect("lock") = Some(info.clone());
        })
        .await;
        let info = recorded.lock().expect("lock").clone().expect("exit info");
        assert!(!info.resumed);
        assert!(
            info.resume_error
                .as_deref()
                .is_some_and(|m| m.contains("Interrupted by host restart"))
        );
        let guard = db.lock().await;
        assert!(
            guard
                .has_automation_notice("interrupted:headless-host-1")
                .expect("notice")
        );
    }
}
