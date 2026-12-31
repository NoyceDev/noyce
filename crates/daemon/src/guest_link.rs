//! The connection of a guest: somebody the owner lets see chosen chats.
//!
//! A guest never reaches `remote`'s dispatcher. What they may ask is the closed list in
//! [`noyce_core::guest::Ask`]; each request is checked against the guest's row as it is at that
//! moment, before and after the work, and what goes out is picked field by field. Each guest has
//! a room of their own at the relay, which sees only sealed frames.

use futures_util::{SinkExt, StreamExt};
use hmac::{Hmac, KeyInit, Mac};
use noyce_core::EncryptedRemoteFrame;
use noyce_core::guest::{self, Ask, Level};
use noyce_core::remote_crypto::{PeerRole, RemoteChannel, RemoteKeyPair};
use noyce_store::{Database, Guest, GuestState, Refused};
use serde_json::{Value, json};
use sha2::Sha256;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify, mpsc};
use tokio_tungstenite::tungstenite::Message;

/// What changed for the owner: a guest came, left or suggested something.
pub(crate) const GUESTS: &[&str] = &["guests"];
/// Largest frame the relay carries.
const MAX_FRAME: usize = 65_536;
/// Requests of one guest that are worked on at a time.
const AT_ONCE: usize = 6;
/// Most messages one answer holds.
const MESSAGES: u64 = 200;

type Db = Arc<Mutex<Database>>;
type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// What the owner's screens and a guest's connection tell each other.
#[derive(Default)]
struct Link {
    /// Something about the guest changed: look at their row again.
    look: Notify,
    /// The browser that is connected now, with the code both sides show.
    here: StdMutex<Option<(String, String)>>,
}

static LINKS: LazyLock<StdMutex<HashMap<String, Arc<Link>>>> = LazyLock::new(StdMutex::default);

fn links() -> std::sync::MutexGuard<'static, HashMap<String, Arc<Link>>> {
    LINKS.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    fn here(&self) -> std::sync::MutexGuard<'_, Option<(String, String)>> {
        self.here.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn random_hex(bytes: usize) -> Option<String> {
    let mut data = vec![0; bytes];
    getrandom::fill(&mut data).ok()?;
    Some(crate::remote_trust::hex(&data))
}

/// The key of this computer in one guest's room. All come from one private file, so a copy of
/// the database opens no room.
fn room_key(home: &Path, room: &str) -> Option<RemoteKeyPair> {
    static ONE: StdMutex<()> = StdMutex::new(());
    let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    let path = home.join("guest-key");
    let secret = match std::fs::read(&path) {
        Ok(bytes) => <[u8; 32]>::try_from(bytes).ok()?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let mut fresh = [0; 32];
            getrandom::fill(&mut fresh).ok()?;
            noyce_platform::write_private_file(&path, &fresh).ok()?;
            fresh
        }
        Err(_) => return None,
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret).ok()?;
    mac.update(b"noyce-guest-room-v1:");
    mac.update(room.as_bytes());
    Some(RemoteKeyPair::from_private(
        mac.finalize().into_bytes().into(),
    ))
}

/// Opens the rooms of every guest who still has access. Called once, at start.
pub async fn restore(db: Db) {
    let guests = {
        let guard = db.lock().await;
        if let Err(error) = guard.recover_suggestions() {
            tracing::warn!(%error, "guests' suggestions were not recovered");
        }
        guard.guests().unwrap_or_default()
    };
    for guest in guests {
        if open_until(&guest) {
            start(&db, crate::remote::default_relay_url(), guest);
        }
    }
}

/// Whether a guest's room is open: they have access or can still use their link.
pub(crate) fn open_until(guest: &Guest) -> bool {
    guest.state != GuestState::Ended && now() < guest.ends_at
}

/// Keeps a guest's room open until their access ends.
fn start(db: &Db, relay: String, guest: Guest) {
    let link = Arc::new(Link::default());
    links().insert(guest.id.clone(), Arc::clone(&link));
    let db = Arc::clone(db);
    tokio::spawn(async move {
        let home = noyce_platform::noyce_home();
        let room = guest.room.clone();
        let keys = tokio::task::spawn_blocking(move || room_key(&home, &room)).await;
        if let Ok(Some(keys)) = keys {
            serve(&db, &relay, &guest, &keys, &link).await;
        } else {
            tracing::warn!("the key for guests could not be read");
        }
        *link.here() = None;
        links().remove(&guest.id);
        crate::changes::notify(GUESTS, Vec::new());
    });
}

/// The guest's row as it is now, while it still opens anything.
async fn current(db: &Db, id: &str) -> Option<Guest> {
    db.lock().await.guest(id).ok().flatten().filter(open_until)
}

async fn serve(db: &Db, relay: &str, guest: &Guest, keys: &RemoteKeyPair, link: &Link) {
    let url = crate::remote::desktop_url(relay, &guest.room);
    let mut wait = 0;
    while current(db, &guest.id).await.is_some() {
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(wait)) => {}
            () = link.look.notified() => continue,
        }
        wait = (wait * 2).clamp(1, 30);
        let connect = tokio_tungstenite::connect_async(&url);
        let Ok(Ok((socket, _))) = tokio::time::timeout(Duration::from_secs(10), connect).await
        else {
            continue;
        };
        let since = tokio::time::Instant::now();
        let mut open = Some(socket);
        while let Some(socket) = open {
            open = talk(db, guest, keys, link, socket).await;
            if link.here().take().is_some() {
                crate::changes::notify(GUESTS, Vec::new());
            }
        }
        if since.elapsed() >= Duration::from_secs(10) {
            wait = 0;
        }
    }
}

/// What a guest is told about themselves.
fn state_of(guest: &Guest) -> Value {
    json!({
        "type": "guest_state",
        "state": guest.state.word(),
        "level": guest.level.word(),
        "ends_at": guest.ends_at,
        "name": guest.name,
    })
}

struct Sealed {
    channel: RemoteChannel,
    /// The key of the browser at the other end.
    peer: String,
    /// It showed that it belongs to this guest.
    known: bool,
}

/// Sends one answer in frames the relay carries. `false` when the connection is over.
async fn send<S>(writer: &mut S, sealed: &mut Sealed, value: &Value) -> bool
where
    S: SinkExt<Message> + Unpin,
{
    let Ok(parts) = crate::remote::chunk_response(value) else {
        return false;
    };
    for part in parts {
        let frame = serde_json::to_vec(&part)
            .ok()
            .and_then(|data| sealed.channel.seal(&data).ok())
            .and_then(|frame| serde_json::to_vec(&frame).ok());
        let Some(frame) = frame else { return false };
        if writer.send(Message::Binary(frame.into())).await.is_err() {
            return false;
        }
    }
    true
}

/// One connection. Gives the socket back when the guest left it and the next one may use it.
async fn talk(
    db: &Db,
    guest: &Guest,
    keys: &RemoteKeyPair,
    link: &Link,
    socket: Socket,
) -> Option<Socket> {
    let (mut writer, mut reader) = socket.split();
    let mut sealed: Option<Sealed> = None;
    let mut told = Value::Null;
    let mut timer = tokio::time::interval(Duration::from_secs(5));
    let mut ticks = 0u8;
    let mut changes = crate::changes::subscribe();
    let mut heard = suggested(db, guest).await;
    let (reply, mut replies) = mpsc::channel::<Value>(AT_ONCE);
    let slots = Arc::new(tokio::sync::Semaphore::new(AT_ONCE));
    loop {
        // Whatever woke this up: what the owner decided meanwhile counts first.
        let Some(row) = current(db, &guest.id).await else {
            if let Some(sealed) = sealed.as_mut().filter(|it| it.known) {
                let _ = send(
                    &mut writer,
                    sealed,
                    &json!({"type":"guest_state","state":"ended"}),
                )
                .await;
            }
            break;
        };
        if let Some(sealed) = sealed.as_mut().filter(|it| it.known) {
            let state = state_of(&row);
            if state != told {
                if !send(&mut writer, sealed, &state).await {
                    break;
                }
                told = state;
            }
        }
        tokio::select! {
            () = link.look.notified() => {}
            _ = timer.tick() => {
                ticks = ticks.wrapping_add(1);
                if ticks.is_multiple_of(6)
                    && writer.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    return None;
                }
            }
            changed = changes.recv() => {
                let Some(sealed) = sealed.as_mut().filter(|it| it.known && row.is_in(now())) else {
                    continue;
                };
                // Only that one of their chats has news, never which other chats do.
                let concerns = match changed {
                    Ok(change) if change.topics.contains(&"guests") => {
                        let before = std::mem::replace(&mut heard, suggested(db, &row).await);
                        before != heard
                    }
                    Ok(change) => {
                        change.topics.contains(&"chats")
                            || theirs(db, &row, change.chats).await
                    }
                    Err(_) => true,
                };
                if concerns && !send(&mut writer, sealed, &json!({"type":"guest_changed"})).await {
                    break;
                }
            }
            Some(answer) = replies.recv() => {
                // Asked before the owner took it away, answered after: it stays here.
                if let Some(sealed) = sealed.as_mut().filter(|it| it.known)
                    && !send(&mut writer, sealed, &answer).await
                {
                    break;
                }
            }
            inbound = reader.next() => {
                let bytes = match inbound {
                    Some(Ok(Message::Binary(bytes))) if bytes.len() <= MAX_FRAME => bytes,
                    Some(Ok(Message::Text(text))) if text.as_str() == crate::remote::PHONE_LEFT => {
                        writer.send(Message::Text(crate::remote::PHONE_LEFT.into())).await.ok()?;
                        return reader.reunite(writer).ok();
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
                    _ => break,
                };
                // A browser says hello until it is heard, and starts over when its page was reloaded.
                if let (Some(at), Some(peer)) = (&sealed, said_hello(&bytes)) {
                    if at.peer == peer && !at.known {
                        continue;
                    }
                    sealed = None;
                    told = Value::Null;
                    // The code of the browser before is no longer one to compare.
                    if link.here().take().is_some() {
                        crate::changes::notify(GUESTS, Vec::new());
                    }
                }
                let Some(at) = sealed.as_mut() else {
                    let Some((next, challenge)) = hello(&bytes, &guest.room, keys) else { break };
                    if writer.send(Message::Binary(challenge.into())).await.is_err() { break; }
                    sealed = Some(next);
                    continue;
                };
                let request = serde_json::from_slice::<EncryptedRemoteFrame>(&bytes)
                    .ok()
                    .and_then(|frame| at.channel.open(&frame).ok())
                    .and_then(|plain| serde_json::from_slice::<Value>(&plain).ok());
                let Some(request) = request else { break };
                if !at.known {
                    if !introduce(db, &row, at, &request).await {
                        // The same words whatever was wrong: used, run out, never was one.
                        let no = json!({"type":"guest_state","state":"refused"});
                        let _ = send(&mut writer, at, &no).await;
                        break;
                    }
                    at.known = true;
                    *link.here() = Some((at.peer.clone(), at.channel.verify_code().to_owned()));
                    crate::changes::notify(GUESTS, Vec::new());
                    continue;
                }
                let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
                    let busy = refusal(&request, "Too many requests at once. Try again.");
                    if !send(&mut writer, at, &busy).await { break; }
                    continue;
                };
                let (db, id, reply) = (Arc::clone(db), guest.id.clone(), reply.clone());
                tokio::spawn(async move {
                    let answer = answer(&db, &id, &request).await;
                    let _ = reply.send(answer).await;
                    drop(slot);
                });
            }
        }
    }
    let _ = writer.send(Message::Close(None)).await;
    None
}

/// The guest's own suggestions and what became of each: when this changes they have news.
async fn suggested(db: &Db, guest: &Guest) -> Vec<(String, &'static str)> {
    let guard = db.lock().await;
    guest
        .chats
        .iter()
        .flat_map(|chat| guard.suggestions_of(&guest.id, chat).unwrap_or_default())
        .map(|it| (it.id, it.state.word()))
        .collect()
}

/// Whether one of the chats with news is one this guest sees.
async fn theirs(db: &Db, guest: &Guest, chats: Vec<String>) -> bool {
    if chats.is_empty() {
        return false;
    }
    let guard = db.lock().await;
    chats.iter().any(|chat| {
        guard
            .conversation_id(chat)
            .is_ok_and(|root| guest.chats.contains(&root))
    })
}

/// The key a browser names in a hello, the only frame that is not sealed.
fn said_hello(bytes: &[u8]) -> Option<String> {
    let value: Value = serde_json::from_slice(bytes).ok()?;
    let peer = value["public_key"].as_str()?;
    (value["type"] == "hello").then(|| peer.to_owned())
}

/// The first, open frame: the key of the browser. The answer is a fresh nonce for the channel.
fn hello(bytes: &[u8], room: &str, keys: &RemoteKeyPair) -> Option<(Sealed, Vec<u8>)> {
    let peer = said_hello(bytes)?;
    let public = RemoteKeyPair::parse_public_hex(&peer).ok()?;
    let nonce = random_hex(16)?;
    let context = format!("{room}:{nonce}");
    let channel = RemoteChannel::new(keys, public, &context, PeerRole::Desktop).ok()?;
    let challenge = serde_json::to_vec(&json!({"type":"challenge","nonce":nonce})).ok()?;
    let sealed = Sealed {
        channel,
        peer,
        known: false,
    };
    Some((sealed, challenge))
}

/// The first sealed frame: the one-time secret of the link, or nothing from the browser that
/// used it before. That it could seal the frame shows that it has the key it named.
async fn introduce(db: &Db, guest: &Guest, sealed: &Sealed, request: &Value) -> bool {
    match request["type"].as_str() {
        Some("guest_join") => {
            let secret = request["secret"].as_str().and_then(guest::hash_secret);
            let name = request["name"].as_str().unwrap_or("");
            let Some(secret) = secret else { return false };
            // Who used the link and never heard back asks again with the same key: they are in.
            guest.peer_key.as_deref() == Some(sealed.peer.as_str())
                || db
                    .lock()
                    .await
                    .join_guest(&guest.id, &secret, &sealed.peer, name, now())
                    .unwrap_or(false)
        }
        Some("guest_back") => guest.peer_key.as_deref() == Some(sealed.peer.as_str()),
        _ => false,
    }
}

fn reply_to(request: &Value, mut answer: Value) -> Value {
    if let Some(id) = request["request_id"].as_str().filter(|id| id.len() <= 64) {
        answer["request_id"] = id.into();
    }
    answer
}

fn refusal(request: &Value, why: &str) -> Value {
    reply_to(request, json!({"type":"error","message":why}))
}

const NOT_SHARED: &str = "This is not shared with you.";

/// Answers one request of a guest who is in.
async fn answer(db: &Db, id: &str, request: &Value) -> Value {
    let ask = request["type"].as_str().and_then(Ask::parse);
    let chat = request["chat"].as_str().unwrap_or("");
    let allowed = |guest: &Guest, ask: Ask| {
        guest.is_in(now())
            && ask.allowed(guest.level)
            && (ask == Ask::Chats || guest.sees(chat, now()))
    };
    let guest = current(db, id).await;
    let (Some(ask), Some(guest)) = (ask, guest) else {
        return refusal(request, NOT_SHARED);
    };
    if !allowed(&guest, ask) {
        return refusal(request, NOT_SHARED);
    }
    let answer = match ask {
        Ask::Chats => chats(db, &guest).await,
        Ask::Chat => messages(db, chat, request).await,
        Ask::Writing => writing(db, chat, request).await,
        Ask::Suggest => suggest(db, &guest, chat, request).await,
        Ask::Suggestions => suggestions(db, &guest, chat).await,
        Ask::TakeBack => take_back(db, &guest, chat, request).await,
    };
    // Reading takes time, and waiting for a reply takes longer: what was taken away meanwhile
    // does not go out.
    match current(db, id).await {
        Some(guest) if allowed(&guest, ask) => reply_to(request, answer),
        _ => refusal(request, NOT_SHARED),
    }
}

async fn chats(db: &Db, guest: &Guest) -> Value {
    let wanted = guest.chats.clone();
    let rows = crate::reads::read(db, move |db| {
        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        let hosted = noyce_pty::list_active_sessions();
        let rows = crate::remote::conversation_sessions_readonly(db, &sessions, &hosted)
            .unwrap_or_default();
        wanted
            .into_iter()
            .map(|id| {
                let row = rows.iter().find(|row| row["id"] == id.as_str());
                let state = row.and_then(|row| row["state"].as_str());
                json!({
                    "id": id,
                    "title": crate::conversation_title(db, &id),
                    "agent": row.map(|row| row["agent"].clone()),
                    "working": matches!(state, Some("thinking" | "tool" | "awaiting_approval")),
                })
            })
            .collect::<Vec<_>>()
    })
    .await;
    json!({"type":"guest_chats","chats":rows.unwrap_or_default()})
}

/// One message as a guest sees it: what was said, and of a tool only its name.
fn message(event: &Value) -> Option<Value> {
    let role = event["role"].as_str()?;
    let said = matches!(role, "user" | "assistant");
    if !said && role != "tool" {
        return None;
    }
    Some(json!({
        "id": event["event_id"],
        "role": role,
        "at": event["created_at"],
        "text": event["content"].as_str().filter(|_| said).map(guest::without_folders),
        "tool": event["tool_name"],
    }))
}

async fn messages(db: &Db, chat: &str, request: &Value) -> Value {
    let limit = request["limit"].as_u64().unwrap_or(100).clamp(1, MESSAGES);
    let mut ask = json!({"type":"chat","session_id":chat,"limit":limit});
    if let Some(before) = request["before"].as_str().filter(|it| it.len() <= 256) {
        ask["before"] = before.into();
    }
    let reply = crate::remote::dispatch(db, ask).await;
    let Some(events) = reply["events"].as_array() else {
        return json!({"type":"error","message":"This chat could not be read. Try again."});
    };
    let first = events.first().and_then(|event| event["event_id"].as_str());
    let more = match first {
        Some(first) => {
            let earlier = db
                .lock()
                .await
                .conversation_chat(chat, Some(1), Some(first));
            earlier.is_ok_and(|it| !it.is_empty())
        }
        None => false,
    };
    json!({
        "type": "guest_chat",
        "chat": chat,
        "messages": events.iter().filter_map(message).collect::<Vec<_>>(),
        // Where the page before this one ends.
        "before": first,
        "more": more,
    })
}

async fn writing(db: &Db, chat: &str, request: &Value) -> Value {
    let ask = json!({
        "session_id": chat,
        "after": request["after"].as_u64().unwrap_or(0),
        "wait": request["wait"] != false,
    });
    let reply = crate::writing::command(db, &ask).await;
    json!({
        "type": "guest_writing",
        "chat": chat,
        "hosted": reply["hosted"],
        "at": reply["at"],
        "text": reply["text"],
        "stored": reply["stored"],
        "last": reply["last"],
    })
}

/// The name a suggestion is kept under: the guest's own word for it, with theirs in front, so it
/// can be nobody else's.
fn suggestion_id(guest: &Guest, request: &Value) -> Option<String> {
    let id = crate::api::valid_message_id(request["id"].as_str()?)?;
    let id = format!("guest:{}:{id}", guest.id);
    crate::api::valid_message_id(&id).map(str::to_owned)
}

fn shown(it: &noyce_store::Suggestion) -> Value {
    json!({
        "id": it.id,
        "guest": it.guest,
        "name": it.name,
        "chat": it.chat,
        "text": it.text,
        "state": it.state.word(),
        "at": it.created_at,
    })
}

async fn suggest(db: &Db, guest: &Guest, chat: &str, request: &Value) -> Value {
    let error = |why: &str| json!({"type":"error","message":why});
    let Some(id) = suggestion_id(guest, request) else {
        return error("This could not be sent. Reload the page and try again.");
    };
    let text = match guest::check_suggestion(request["text"].as_str().unwrap_or("")) {
        Ok(text) => text,
        Err(why) => return error(why),
    };
    let kept = db.lock().await.suggest(&guest.id, chat, &id, &text, now());
    match kept {
        Ok(Ok(())) => {
            crate::changes::notify(GUESTS, Vec::new());
            json!({"type":"guest_suggested","chat":chat,"id":id})
        }
        Ok(Err(Refused::NoAccess)) => error(NOT_SHARED),
        Ok(Err(Refused::TooMany)) => {
            error("20 of your suggestions are waiting. Take one back, or wait for an answer.")
        }
        Err(_) => error("This could not be saved. Try again."),
    }
}

async fn suggestions(db: &Db, guest: &Guest, chat: &str) -> Value {
    let list = db.lock().await.suggestions_of(&guest.id, chat);
    let list = list.unwrap_or_default();
    json!({
        "type": "guest_suggestions",
        "chat": chat,
        "suggestions": list.iter().map(shown).collect::<Vec<_>>(),
    })
}

async fn take_back(db: &Db, guest: &Guest, chat: &str, request: &Value) -> Value {
    let id = request["id"].as_str().unwrap_or("");
    let done = db.lock().await.take_back_suggestion(&guest.id, id);
    if done.unwrap_or(false) {
        crate::changes::notify(GUESTS, Vec::new());
        json!({"type":"guest_taken_back","chat":chat,"id":id})
    } else {
        json!({"type":"error","message":"The answer to this came first."})
    }
}

// ---------- The owner's side ----------

/// What the owner's screens show: who was let in, who waits with which code, and what they
/// suggested. Of one chat, by any id it goes by, or of all.
pub(crate) async fn list(db: &Db, chat: Option<&str>) -> Value {
    let (guests, waiting, root) = {
        let guard = db.lock().await;
        (
            guard.guests().unwrap_or_default(),
            guard.waiting_suggestions(now()).unwrap_or_default(),
            chat.map(|chat| {
                guard
                    .conversation_id(chat)
                    .unwrap_or_else(|_| chat.to_owned())
            }),
        )
    };
    let asked = |chat: &String| root.as_ref().is_none_or(|root| root == chat);
    let guests: Vec<Value> = guests
        .iter()
        .filter(|guest| guest.chats.iter().any(asked))
        .map(|guest| {
            let link = links().get(&guest.id).cloned();
            let here = link.and_then(|link| link.here().clone());
            let state = if open_until(guest) {
                guest.state
            } else {
                GuestState::Ended
            };
            json!({
                "id": guest.id,
                "name": guest.name,
                "level": guest.level.word(),
                "state": state.word(),
                "chats": guest.chats,
                "created_at": guest.created_at,
                "ends_at": guest.ends_at,
                "here": here.is_some(),
                "code": here.filter(|_| state == GuestState::Asking).map(|(_, code)| code),
            })
        })
        .collect();
    json!({
        "guests": guests,
        "suggestions": waiting.iter().filter(|it| asked(&it.chat)).map(shown).collect::<Vec<_>>(),
    })
}

type Said = Result<Value, String>;

fn text_of<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request[key]
        .as_str()
        .filter(|it| !it.is_empty())
        .ok_or_else(|| "Something is missing. Reload Noyce and try again.".to_owned())
}

const NOT_SAVED: &str = "Noyce could not save this. Check free disk space, then try again.";
const GONE: &str = "This guest has no access any more.";

/// What the owner does with guests. Only the console on this computer gets here, with its token.
pub(crate) async fn command(db: &Db, request: &Value) -> Said {
    let done = |ok: Result<bool, noyce_store::Error>, no: &str| match ok {
        Ok(true) => Ok(json!({"ok": true})),
        Ok(false) => Err(no.to_owned()),
        Err(_) => Err(NOT_SAVED.to_owned()),
    };
    let id = request["id"].as_str().unwrap_or("");
    let said = match request["op"].as_str() {
        Some("invite") => invite(db, request, crate::remote::default_relay_url()).await,
        Some("admit") => {
            // The code the owner compared must be that of the browser that is connected now.
            let code = text_of(request, "code")?;
            let link = links().get(id).cloned();
            let peer = link
                .and_then(|link| link.here().clone())
                .filter(|(_, now)| now == code)
                .map(|(peer, _)| peer)
                .ok_or("The code changed. Compare it again.")?;
            let ok = db.lock().await.admit_guest(id, &peer, now());
            done(ok, "The code changed. Compare it again.")
        }
        Some("level") => {
            let level =
                Level::parse(text_of(request, "level")?).ok_or("Choose View or Suggest.")?;
            let ok = db.lock().await.set_guest_level(id, level);
            done(ok, GONE)
        }
        Some("end") => {
            let ok = db.lock().await.end_guest(id, now());
            done(ok, GONE)
        }
        Some("decline") => {
            let ok = db.lock().await.decline_suggestion(id);
            done(ok, "This suggestion no longer waits.")
        }
        Some("accept") => accept(db, id, text_of(request, "text")?).await,
        _ => Err("Noyce does not know this request.".to_owned()),
    };
    // A connection looks at its guest's row again at once, so what was taken away is gone now.
    if let Some(link) = links().get(id) {
        link.look.notify_one();
    }
    crate::changes::notify(GUESTS, Vec::new());
    said
}

async fn invite(db: &Db, request: &Value, relay: String) -> Said {
    let level = Level::parse(text_of(request, "level")?).ok_or("Choose View or Suggest.")?;
    let created_at = now();
    let ends_at = request["hours"]
        .as_i64()
        .and_then(|hours| guest::ends_at(created_at, hours))
        .ok_or("Choose how long, up to 30 days.")?;
    let chat = text_of(request, "chat")?;
    let no_random = || "Noyce could not make a safe link. Try again.".to_owned();
    let (id, room, secret) = (
        random_hex(8).ok_or_else(no_random)?,
        random_hex(16).ok_or_else(no_random)?,
        random_hex(32).ok_or_else(no_random)?,
    );
    let hash = guest::hash_secret(&secret).ok_or_else(no_random)?;
    let home = noyce_platform::noyce_home();
    let of = room.clone();
    let keys = tokio::task::spawn_blocking(move || room_key(&home, &of))
        .await
        .ok()
        .flatten()
        .ok_or(NOT_SAVED)?;
    let website = noyce_core::branding::branding().map_or("", |it| it.base_url.as_str());
    let link =
        guest::link(website, &room, &keys.public_key_hex(), &secret).ok_or_else(no_random)?;
    let guest = Guest {
        id: id.clone(),
        room,
        name: String::new(),
        level,
        state: GuestState::Invited,
        peer_key: None,
        created_at,
        ends_at,
        chats: vec![shareable(db, chat).await?],
    };
    let kept = db.lock().await.invite_guest(&guest, &hash);
    match kept {
        Ok(true) => {}
        Ok(false) => {
            return Err(format!(
                "{} guests have access. End one of them first.",
                guest::MAX_GUESTS
            ));
        }
        Err(_) => return Err(NOT_SAVED.to_owned()),
    }
    start(db, relay, guest);
    Ok(json!({"id": id, "link": link, "ends_at": ends_at}))
}

/// The conversation `chat` belongs to, if it may be shown to somebody else. Jake's may not.
async fn shareable(db: &Db, chat: &str) -> Result<String, String> {
    let guard = db.lock().await;
    let root = guard.conversation_id(chat).map_err(|_| NOT_SAVED)?;
    let his = guard.jake_chats().map_err(|_| NOT_SAVED)?;
    let sessions = guard.jake_sessions().map_err(|_| NOT_SAVED)?;
    if his.contains(&root) || sessions.contains(&root) || sessions.contains(chat) {
        return Err("Jake's conversation cannot be shared.".to_owned());
    }
    let known = guard
        .conversation_target(&root)
        .is_ok_and(|it| it.is_some())
        || guard
            .conversation_chat(&root, Some(1), None)
            .is_ok_and(|it| !it.is_empty());
    if known {
        Ok(root)
    } else {
        Err("This chat is not on this computer.".to_owned())
    }
}

/// Sends what the owner read and said yes to as their own message, once.
async fn accept(db: &Db, id: &str, text: &str) -> Said {
    let claimed = db.lock().await.claim_suggestion(id, text, now());
    let Some(suggestion) = claimed.map_err(|_| NOT_SAVED)? else {
        return Err("This suggestion changed or no longer waits.".to_owned());
    };
    let prompt = json!({
        "type": "prompt",
        "session_id": suggestion.chat,
        "text": suggestion.text,
        "id": suggestion.id,
        "queue_if_busy": true,
    });
    // On its own task: closing the window must not leave it half sent.
    let (task_db, id) = (Arc::clone(db), suggestion.id);
    let sent = tokio::spawn(async move {
        let reply = crate::remote::dispatch(&task_db, prompt).await;
        // One that may have arrived is never offered again, or it could arrive twice.
        let unsure = reply["code"] == crate::receipts::UNCERTAIN;
        let ok = reply["type"] == "prompt_ack" || unsure;
        if let Err(error) = task_db.lock().await.finish_suggestion(&id, ok) {
            tracing::warn!(%error, "a suggestion's outcome was not saved");
        }
        reply
    })
    .await
    .map_err(|_| "The message could not be sent. Try again.".to_owned())?;
    if sent["type"] == "prompt_ack" {
        Ok(json!({"ok": true, "status": sent["status"]}))
    } else {
        let why = sent["message"].as_str();
        Err(why
            .unwrap_or("The message could not be sent. Try again.")
            .to_owned())
    }
}

#[cfg(test)]
#[path = "guest_link_tests.rs"]
mod tests;
