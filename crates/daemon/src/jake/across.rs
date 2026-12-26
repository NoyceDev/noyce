//! What Jake does on another computer of the person: the same as on the one he is on. That computer
//! does it itself, with what it allows. What needs the person's yes is asked where he is.

use super::chats::{self, Follow};
use super::tools::word;
use crate::automation::store;
use chrono::{DateTime, Utc};
use futures_util::future::{BoxFuture, join_all};
use noyce_core::jake::JakeMachine;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::Mutex;

/// How long a computer may take to say what it has.
const SOON: Duration = Duration::from_secs(12);
/// How long it may take to do something. The line gives up a little later.
const DONE: Duration = Duration::from_secs(80);
/// How often one call can need the person's yes.
const YESES: usize = 3;
/// Between the id of a chat and the computer it is on.
const ON: &str = "?on=";

/// What a computer is, for a person who says "my laptop".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kind {
    pub(super) system: String,
    pub(super) laptop: bool,
}

impl Kind {
    /// This computer. A Mac runs a program to tell about its battery.
    async fn here() -> Self {
        // Not the one the tests run on.
        if cfg!(test) {
            return Self {
                system: "linux".to_owned(),
                laptop: false,
            };
        }
        let power = tokio::task::spawn_blocking(noyce_platform::power::power).await;
        Self {
            system: std::env::consts::OS.to_owned(),
            laptop: power.is_ok_and(|it| it.has_battery),
        }
    }

    /// Whether each of `words` that says what a computer is fits this one. None when none does.
    fn fits(&self, words: &[&str]) -> Option<bool> {
        let fit = words.iter().filter_map(|word| match *word {
            "laptop" | "notebook" | "macbook" if !self.laptop => Some(false),
            "laptop" | "notebook" => Some(true),
            "mac" | "macos" | "macbook" | "imac" => Some(self.system == "macos"),
            // WSL is a part of Windows.
            "windows" | "wsl" => Some(self.system == "windows"),
            "linux" => Some(self.system == "linux"),
            _ => None,
        });
        fit.reduce(|all, it| all && it)
    }

    fn told(&self) -> String {
        let system = match self.system.as_str() {
            "macos" => "Mac",
            "windows" => "Windows",
            "linux" => "Linux",
            other => other,
        };
        let laptop = if self.laptop { " laptop" } else { "" };
        format!("{system}{laptop}")
    }
}

/// Which computer the person means.
pub(super) enum Where {
    Here,
    Peer(JakeMachine),
    /// None by that name. Says which there are.
    Unknown(String),
}

/// Something the person has to say yes to first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Wants {
    pub(super) question: String,
    pub(super) detail: String,
    /// The chat, by id and title, that he may write in from then on.
    pub(super) writes: Option<(String, String)>,
}

/// The person's yes during one call.
#[derive(Default)]
pub(super) struct Asking {
    /// What they were asked and did not say no to.
    pub(super) what: Option<String>,
    /// Set on a computer he is not on: it has nobody to ask.
    far: Option<Far>,
}

#[derive(Default)]
struct Far {
    given: Vec<Wants>,
    wants: Option<Wants>,
    follow: Option<Follow>,
}

impl Asking {
    /// Whether the person said yes to exactly this where he is. None when he is here, so they are
    /// asked here.
    pub(super) fn far(&mut self, wants: Wants) -> Option<Result<(), String>> {
        let far = self.far.as_mut()?;
        if far.given.contains(&wants) {
            return Some(Ok(()));
        }
        far.wants = Some(wants);
        Some(Err("The person has to say yes first.".to_owned()))
    }

    /// Leaves it to the computer he is on to wait for the answer of a chat. Gives it back when
    /// that is this one.
    pub(super) fn leave(&mut self, follow: Follow) -> Option<Follow> {
        match &mut self.far {
            Some(far) => {
                far.follow = Some(follow);
                None
            }
            None => Some(follow),
        }
    }
}

/// The tools that can be asked of another computer, besides his chats and the app.
pub(crate) const REACHES: [&str; 5] = [
    "noyce_running",
    "noyce_targets",
    "noyce_quota_status",
    "noyce_pr_status",
    "noyce_automation",
];

/// What `on` means, for an agent.
pub(crate) fn on_field() -> Value {
    json!({ "type": "string", "description": "The computer, when they name one." })
}

/// The id of a chat with the computer it is on, for somewhere that may be on another one later.
pub(super) fn with_computer(chat: &str, on: Option<&str>) -> String {
    let me = super::hop::own_id();
    let on = on.or(Some(me.as_str())).filter(|it| !it.is_empty());
    on.map_or_else(|| chat.to_owned(), |on| format!("{chat}{ON}{on}"))
}

/// The other way round. No computer when it is this one.
pub(super) fn apart(chat: &str) -> (&str, Option<&str>) {
    match chat.rsplit_once(ON) {
        Some((chat, on)) => (chat, Some(on).filter(|on| *on != super::hop::own_id())),
        None => (chat, None),
    }
}

/// His other computers.
async fn others(db: &Arc<Mutex<Database>>) -> Result<Vec<JakeMachine>, String> {
    let mut all = store(db, |db| Ok(db.jake_settings()?.machines)).await?;
    let me = super::hop::own_id();
    let own = |it: &JakeMachine| {
        it.id == me || me.is_empty() && it.name == crate::bot_lease::machine_name()
    };
    all.retain(|it| !own(it));
    Ok(all)
}

/// Asks one computer. Whatever goes wrong is said with its name.
async fn ask(machine: &JakeMachine, what: &str, mut request: Value) -> Result<Value, String> {
    request["type"] = json!("jake_peer");
    request["op"] = json!("across");
    request["do"] = json!(what);
    let wait = if what == "tool" { DONE + SOON } else { SOON };
    #[cfg(not(test))]
    let reply = super::hop::ask(machine, request, wait).await;
    #[cfg(test)]
    let reply = tokio::time::timeout(wait, line::ask(machine, request))
        .await
        .map_err(|_| String::new())
        .flatten();
    reply.map_err(|why| {
        if why == super::hop::NEW {
            format!(
                "{} has an older Noyce that cannot do this for Jake. Update it there.",
                machine.name
            )
        } else {
            why
        }
    })
}

/// Asks all his other computers at once.
async fn everyone(
    machines: Vec<JakeMachine>,
    what: &'static str,
    request: Value,
) -> Vec<(JakeMachine, Result<Value, String>)> {
    let all = machines.into_iter().map(|machine| {
        let request = request.clone();
        async move {
            let said = ask(&machine, what, request).await;
            (machine, said)
        }
    });
    join_all(all).await
}

/// What his other computers are. It does not change, so each is asked once.
async fn kinds(machines: &[JakeMachine]) -> HashMap<String, Kind> {
    static KNOWN: StdMutex<Option<HashMap<String, Kind>>> = StdMutex::new(None);
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = known().clone().unwrap_or_default();
    let new = machines.iter().filter(|it| !all.contains_key(&it.id));
    let new: Vec<_> = new.cloned().collect();
    for (machine, said) in everyone(new, "what", json!({})).await {
        let kind = said.map(|mut it| serde_json::from_value(it["kind"].take()));
        if let Ok(Ok(kind)) = kind {
            all.insert(machine.id, kind);
        }
    }
    known().get_or_insert_default().extend(all.clone());
    all
}

/// The computer the person calls `named`: by its name, or by what it is.
pub(super) async fn which(db: &Arc<Mutex<Database>>, named: &str) -> Result<Where, String> {
    let others = others(db).await?;
    if others.is_empty() {
        return Ok(Where::Here);
    }
    let asked = named.trim().to_lowercase();
    let own = super::spot::own_name(&*db.lock().await);
    let calls = |it: &str| !it.is_empty() && asked.contains(&it.to_lowercase());
    if asked == own.to_lowercase() {
        return Ok(Where::Here);
    }
    // The longest name: "Mac mini 2" is not "Mac mini".
    let peer = others.iter().filter(|it| calls(&it.name));
    if let Some(peer) = peer.max_by_key(|it| it.name.len()) {
        return Ok(Where::Peer(peer.clone()));
    }
    let words = asked.split(|it: char| !it.is_alphanumeric());
    let words: Vec<&str> = words.filter(|it| !it.is_empty()).collect();
    if calls(&own) || words.iter().any(|it| matches!(*it, "here" | "this")) {
        return Ok(Where::Here);
    }
    let (me, kinds) = tokio::join!(Kind::here(), kinds(&others));
    let here = me.fits(&words) == Some(true);
    let fits = |it: &&JakeMachine| kinds.get(&it.id).and_then(|it| it.fits(&words)) == Some(true);
    let mut fit = others.iter().filter(fits);
    match (here, fit.next(), fit.next()) {
        (true, None, _) => return Ok(Where::Here),
        (false, Some(one), None) => return Ok(Where::Peer(one.clone())),
        // Their own WSL, unless they say whose.
        (true, _, _) if words.contains(&"wsl") => return Ok(Where::Here),
        _ => {}
    }
    let mut all = vec![format!("{own} (the one you are on, {})", me.told())];
    all.extend(others.iter().map(|it| {
        let kind = kinds.get(&it.id).map(Kind::told);
        format!(
            "{} ({})",
            it.name,
            kind.as_deref().unwrap_or("does not answer now")
        )
    }));
    Ok(Where::Unknown(format!(
        "There is no computer called {named}, or more than one. There is: {}. Pass its name, or ask them.",
        all.join(", ")
    )))
}

/// What his computers say about chats.
#[derive(Default)]
struct Found {
    /// Each with the computer it is on, when that is another one.
    chats: Vec<(Option<JakeMachine>, chats::Row)>,
    more: usize,
    /// Why a computer did not say.
    silent: Vec<String>,
}

/// Looks for chats here (`own`) and on `machines`.
async fn look_for(
    db: &Arc<Mutex<Database>>,
    own: bool,
    machines: Vec<JakeMachine>,
    looked: &chats::Looked,
) -> Result<Found, String> {
    let mut found = Found::default();
    let request = json!({"looked": looked});
    let here = async {
        if own {
            chats::rows(db, looked).await
        } else {
            Ok(chats::Rows::default())
        }
    };
    let (here, there) = tokio::join!(here, everyone(machines, "chats", request));
    let here = here?;
    found.more = here.more;
    found
        .chats
        .extend(here.chats.into_iter().map(|it| (None, it)));
    for (machine, said) in there {
        let rows = said.and_then(|mut it| {
            serde_json::from_value::<chats::Rows>(it["rows"].take())
                .map_err(|_| format!("{} gave an answer Jake does not know.", machine.name))
        });
        match rows {
            Ok(rows) => {
                found.more += rows.more;
                let its = rows.chats.into_iter();
                found
                    .chats
                    .extend(its.map(|it| (Some(machine.clone()), it)));
            }
            Err(why) => found.silent.push(why),
        }
    }
    // The words of a chat count only when no chat is called so.
    if found.chats.iter().any(|it| !it.1.by_words) {
        found.chats.retain(|it| !it.1.by_words);
    }
    let at = |it: &chats::Row| DateTime::parse_from_rfc3339(&it.at).ok();
    found.chats.sort_by_key(|it| std::cmp::Reverse(at(&it.1)));
    Ok(found)
}

/// `noyce_chat` list: the chats of all his computers, or of the one they named.
pub(super) async fn list(db: &Arc<Mutex<Database>>, args: &Value) -> Result<String, String> {
    let (own, machines) = match word(args, "on") {
        None => (true, others(db).await?),
        Some(on) => match which(db, on).await? {
            Where::Here => (true, Vec::new()),
            Where::Peer(machine) => (false, vec![machine]),
            Where::Unknown(why) => return Err(why),
        },
    };
    let looked = chats::Looked {
        text: word(args, "text").map(str::to_owned),
        project: word(args, "project").map(str::to_owned),
        chat: None,
    };
    let mut found = look_for(db, own, machines, &looked).await?;
    found.more += found.chats.len().saturating_sub(chats::MOST);
    found.chats.truncate(chats::MOST);
    let zone = store(db, Database::zone).await?;
    let mut lines: Vec<String> = found.chats.iter().map(|it| it.1.line(&zone)).collect();
    if lines.is_empty() {
        lines.push("There is no such chat.".to_owned());
    }
    if found.more > 0 {
        lines.push(format!("{} more.", found.more));
    }
    for why in found.silent {
        lines.push(format!("{why} Its chats are missing in this list."));
    }
    Ok(lines.join("\n"))
}

/// Where a call belongs.
#[derive(Default)]
struct Goes {
    /// The computer, and the call as it is made there. None: here.
    to: Option<(JakeMachine, Value)>,
    /// Computers that could not be asked for the chat it names.
    silent: Vec<String>,
}

/// Finds the chat called `named` on any of his computers. None when only this one can tell.
async fn find(
    db: &Arc<Mutex<Database>>,
    named: &str,
) -> Result<(Option<(JakeMachine, chats::Row)>, Vec<String>), String> {
    let machines = others(db).await?;
    if machines.is_empty() || chats::is_here(db, named).await? {
        return Ok((None, Vec::new()));
    }
    let looked = chats::Looked {
        chat: Some(named.to_owned()),
        ..chats::Looked::default()
    };
    let mut found = look_for(db, true, machines, &looked).await?;
    let exact = |it: &chats::Row| it.id == named || it.title.eq_ignore_ascii_case(named);
    if found.chats.iter().any(|it| exact(&it.1)) {
        found.chats.retain(|it| exact(&it.1));
    }
    if found.chats.iter().all(|it| it.0.is_none()) {
        return Ok((None, found.silent));
    }
    if found.chats.len() > 1 {
        let own = super::spot::own_name(&*db.lock().await);
        let names = found.chats.iter().map(|(on, it)| {
            let on = on.as_ref().map_or(own.as_str(), |it| it.name.as_str());
            format!("{} on {on} (id {})", it.title, it.id)
        });
        let names: Vec<_> = names.collect();
        return Err(format!("Which one? {}", names.join(" / ")));
    }
    let one = found.chats.pop().and_then(|(on, it)| Some((on?, it)));
    Ok((one, found.silent))
}

async fn goes(db: &Arc<Mutex<Database>>, tool: &str, args: &Value) -> Result<Goes, String> {
    let (chat, app) = (tool == "noyce_chat", tool == super::app::TOOL);
    let op = word(args, "op").unwrap_or_default();
    // It asks all of them by itself; and what is Jake's own is where he is.
    if chat && op == "list" || app && super::app::is_his(args) {
        return Ok(Goes::default());
    }
    let mut args = args.clone();
    if let Some(on) = word(&args, "on").map(str::to_owned) {
        return Ok(match which(db, &on).await? {
            Where::Here => Goes::default(),
            // One reached over SSH, which is known to the computer he is on.
            Where::Unknown(_) if chat && op == "open" => Goes::default(),
            Where::Unknown(why) => return Err(why),
            Where::Peer(machine) => {
                // That computer knows which WSL is meant.
                if !(chat && on.to_lowercase().contains("wsl")) {
                    args.as_object_mut().map(|it| it.remove("on"));
                }
                Goes {
                    to: Some((machine, args)),
                    ..Goes::default()
                }
            }
        });
    }
    // Some agents hand an object over as text.
    if let Some(with) = args["with"].as_str() {
        args["with"] = serde_json::from_str(with).unwrap_or_default();
    }
    let place = match (chat, app) {
        (true, _) => "/chat",
        (_, true) => "/with/session_id",
        _ => return Ok(Goes::default()),
    };
    let named = args.pointer(place).and_then(Value::as_str);
    let Some(named) = named.map(str::trim).filter(|it| !it.is_empty()) else {
        return Ok(Goes::default());
    };
    let (found, silent) = find(db, named).await?;
    let to = found.map(|(machine, row)| {
        if let Some(chat) = args.pointer_mut(place) {
            *chat = json!(row.id);
        }
        (machine, args)
    });
    Ok(Goes { to, silent })
}

/// Runs a call of his where it belongs.
pub(super) async fn run(
    db: &Arc<Mutex<Database>>,
    host: &str,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let goes = goes(db, tool, args).await?;
    let mut asking = Asking::default();
    let said = match goes.to {
        Some((machine, args)) => there(db, host, &machine, tool, args, &mut asking).await,
        None => here(db, host, tool, args, &mut asking).await,
    };
    if let Some(what) = asking.what {
        chats::late(db, host, &what, said.as_ref().err().map(String::as_str)).await;
    }
    let silent = goes.silent.join(" ");
    let said = said.map_err(|why| format!("{why} {silent}").trim_end().to_owned())?;
    let app = tool == super::app::TOOL && !super::app::is_his(args);
    let everywhere = args["with"]["session_id"].is_string() || args["on"].is_string();
    if !(app || REACHES.contains(&tool)) || everywhere {
        return Ok(said);
    }
    // What one computer has is not all the person has.
    let others = others(db).await?;
    let names: Vec<_> = others.into_iter().map(|it| it.name).collect();
    if names.is_empty() {
        return Ok(said);
    }
    let own = super::spot::own_name(&*db.lock().await);
    Ok(format!(
        "This is about {own} only. For another computer pass on: {}.\n{said}",
        names.join(", ")
    ))
}

/// Does a call on this computer.
fn here<'a>(
    db: &'a Arc<Mutex<Database>>,
    host: &'a str,
    tool: &'a str,
    args: &'a Value,
    asking: &'a mut Asking,
) -> BoxFuture<'a, Result<String, String>> {
    Box::pin(async move {
        match tool {
            "noyce_chat" => chats::run(db, host, args, asking).await,
            super::app::TOOL => super::app::run(db, host, args, asking).await,
            tool if REACHES.contains(&tool) => {
                let mut args = args.clone();
                args.as_object_mut().map(|it| it.remove("on"));
                crate::mcp_server::said(db, tool, &args).await
            }
            _ => Err(super::hop::NEW.to_owned()),
        }
    })
}

/// Has another computer do a call. It says what needs a yes, the person is asked here, and it is
/// told what they agreed to: that and nothing else.
async fn there(
    db: &Arc<Mutex<Database>>,
    host: &str,
    machine: &JakeMachine,
    tool: &str,
    args: Value,
    asking: &mut Asking,
) -> Result<String, String> {
    let mut given: Vec<Wants> = Vec::new();
    for _ in 0..=YESES {
        let request = json!({"tool": tool, "args": args, "given": given});
        let mut reply = ask(machine, "tool", request).await?;
        if let Ok(wants) = serde_json::from_value::<Wants>(reply["wants"].take()) {
            let known = store(db, |db| Ok(db.jake_settings()?.writes_in)).await?;
            let may = |(id, _): &(String, String)| known.iter().any(|it| it.chat == *id);
            if !wants.writes.as_ref().is_some_and(may) {
                let detail = format!("On {}.\n{}", machine.name, wants.detail);
                super::app::yes(db, host, &wants.question, &detail, asking).await?;
                if let Some((id, title)) = &wants.writes {
                    chats::let_write(db, id, title).await?;
                }
            }
            given.push(wants);
            continue;
        }
        if let Some(why) = reply["no"].as_str() {
            return Err(super::guest::told_of(&machine.name, why));
        }
        if let Ok(it) = serde_json::from_value::<Follow>(reply["follow"].take()) {
            chats::follow(db, &it.chat, Some(&machine.id), &it.title, &it.agent).await?;
        }
        return Ok(reply["text"].as_str().unwrap_or_default().to_owned());
    }
    Err("That needs too many answers at once. The person does it there.".to_owned())
}

/// Lists shared chats on the person's other computers, using their Remote visibility.
pub(super) async fn shared_chats(request: &Value) -> Value {
    let Some((_, machines)) = super::hop::computers() else {
        return json!({"type": "jake", "hosts": []});
    };
    let query = json!({
        "page": request["page"],
        "search": request["search"],
        "agent": request["agent"],
    });
    let hosts: Vec<_> = everyone(machines, "shared_chats", query)
        .await
        .into_iter()
        .map(|(machine, result)| match result {
            Ok(reply) => json!({"machine": machine, "list": reply["list"]}),
            Err(error) => json!({"machine": machine, "error": error}),
        })
        .collect();
    json!({"type": "jake", "hosts": hosts})
}

/// Answers the computer he is on.
pub(super) async fn asked(db: &Arc<Mutex<Database>>, request: &Value) -> Result<Value, String> {
    let read = |key: &str| request[key].clone();
    let odd = |_| super::hop::NEW.to_owned();
    match request["do"].as_str().unwrap_or_default() {
        "what" => Ok(json!({"kind": Kind::here().await})),
        "chats" => {
            let looked = serde_json::from_value(read("looked")).map_err(odd)?;
            Ok(json!({"rows": chats::rows(db, &looked).await?}))
        }
        "words" => {
            let chat = word(request, "chat").unwrap_or_default();
            Ok(json!({"text": chats::last_words(db, chat).await?}))
        }
        "answers" => {
            let waits: Vec<Waits> = serde_json::from_value(read("chats")).map_err(odd)?;
            Ok(json!({"said": chats::stand(db, waits).await?}))
        }
        "trust_folder" => {
            let chat = word(request, "chat").unwrap_or_default();
            trust_folder(db, chat, None).await?;
            Ok(json!({}))
        }
        "shared_chats" => {
            let query = json!({
                "type": "sessions",
                "page": read("page"),
                "search": read("search"),
                "agent": read("agent"),
            });
            let list = Box::pin(crate::remote::dispatch_with_origin(
                db,
                query,
                crate::remote::CommandOrigin::Remote,
            ))
            .await;
            if list["type"] != "sessions" {
                return Err(word(&list, "message")
                    .unwrap_or("Shared chats are unavailable.")
                    .to_owned());
            }
            Ok(json!({"list": list}))
        }
        "screen" => {
            let chat = word(request, "chat").unwrap_or_default();
            chats::shared(db, chat).await?;
            Ok(json!({"reply": chats::over(db, chat, read("request")).await?}))
        }
        "tool" => {
            let given = serde_json::from_value(read("given")).map_err(odd)?;
            let (db, tool, args) = (Arc::clone(db), read("tool"), read("args"));
            // It goes on when the answer takes too long.
            let job = tokio::spawn(async move {
                let mut asking = Asking {
                    far: Some(Far {
                        given,
                        ..Far::default()
                    }),
                    ..Asking::default()
                };
                let tool = tool.as_str().unwrap_or_default();
                let said = here(&db, "", tool, &args, &mut asking).await;
                (said, asking.far.unwrap_or_default())
            });
            let Ok(done) = tokio::time::timeout(DONE, job).await else {
                return Ok(json!({"text": "It is still at it there. Look again in a moment."}));
            };
            let (said, far) = done.map_err(|_| "That did not work there.".to_owned())?;
            if let (Err(_), Some(wants)) = (&said, far.wants) {
                return Ok(json!({"wants": wants}));
            }
            // What could not be done there is told with the name of that computer.
            Ok(match said {
                Ok(text) => json!({"text": text, "follow": far.follow}),
                Err(why) => json!({"no": why}),
            })
        }
        _ => Err(super::hop::NEW.to_owned()),
    }
}

/// A chat whose answer he waits for.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Waits {
    pub(super) chat: String,
    pub(super) since: DateTime<Utc>,
}

/// The computer with this id, when it is another one of his.
async fn machine(db: &Arc<Mutex<Database>>, id: &str) -> Result<JakeMachine, String> {
    let mut all = others(db).await?.into_iter();
    let found = all.find(|it| it.id == id);
    found.ok_or_else(|| "That computer is not one of Jake's any more.".to_owned())
}

/// The last words of a chat, on whichever computer it is.
pub(super) async fn last_words(db: &Arc<Mutex<Database>>, chat: &str) -> Result<String, String> {
    let (chat, Some(on)) = apart(chat) else {
        return chats::last_words(db, apart(chat).0).await;
    };
    let machine = machine(db, on).await?;
    let mut reply = ask(&machine, "words", json!({"chat": chat})).await?;
    match reply["text"].take() {
        Value::String(text) => Ok(text),
        _ => Err(format!(
            "{} gave an answer Jake does not know.",
            machine.name
        )),
    }
}

/// The id of the chat called `named` with the computer it is on.
pub(super) async fn chat_id(db: &Arc<Mutex<Database>>, named: &str) -> Result<String, String> {
    let (found, silent) = find(db, named).await?;
    if let Some((machine, row)) = found {
        return Ok(with_computer(&row.id, Some(&machine.id)));
    }
    let chat = chats::find(db, &json!({"chat": named})).await;
    let chat = chat.map_err(|why| format!("{why} {}", silent.join(" ")).trim_end().to_owned())?;
    Ok(with_computer(chat["id"].as_str().unwrap_or_default(), None))
}

/// What the app's chat screen asks about a chat on the computer `on`.
pub(super) async fn screen(
    db: &Arc<Mutex<Database>>,
    on: &str,
    chat: &str,
    request: Value,
    phone: bool,
) -> Result<Value, String> {
    let reply = if on == super::hop::own_id() {
        if phone {
            chats::shared(db, chat).await?;
        }
        chats::over(db, chat, request).await?
    } else {
        let machine = machine(db, on).await?;
        let request = json!({"chat": chat, "request": request});
        ask(&machine, "screen", request).await?["reply"].take()
    };
    Ok(json!({"type": "jake", "reply": reply}))
}

/// Says yes to the folder of a chat, on its computer.
pub(super) async fn trust_folder(
    db: &Arc<Mutex<Database>>,
    chat: &str,
    on: Option<&str>,
) -> Result<(), String> {
    let Some(on) = on else {
        let done = crate::session_setup::trust_folder(db, chat).await;
        return done
            .map(drop)
            .map_err(|()| "The agent could not be told that its folder is fine.".to_owned());
    };
    let machine = machine(db, on).await?;
    ask(&machine, "trust_folder", json!({"chat": chat})).await?;
    Ok(())
}

/// Asks the other computers for the answers he waits for, and tells them.
pub(super) async fn answers(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    let waiting = store(db, |db| chats::waiting(db, true)).await?;
    let mut by: BTreeMap<String, Vec<chats::Waiting>> = BTreeMap::new();
    for it in waiting {
        if let Some(on) = &it.on {
            by.entry(on.clone()).or_default().push(it);
        }
    }
    if by.is_empty() {
        return Ok(());
    }
    let all = others(db).await?;
    let asked = by.into_iter().filter_map(|(on, chats)| {
        let machine = all.iter().find(|it| it.id == on)?.clone();
        Some(async move {
            let of = chats.iter().map(|it| Waits {
                chat: it.chat.clone(),
                since: it.since,
            });
            let of: Vec<_> = of.collect();
            let said = ask(&machine, "answers", json!({"chats": of})).await;
            let said = said.map(|mut it| serde_json::from_value(it["said"].take()));
            // One that is away is asked again.
            let said: Vec<chats::Stand> = said.ok()?.ok()?;
            Some((chats, said))
        })
    });
    for (chats, said) in join_all(asked).await.into_iter().flatten() {
        for (it, stand) in chats.iter().zip(said) {
            chats::tell(db, it, stand).await?;
        }
    }
    Ok(())
}

/// Looks for those answers from time to time, beside everything else: a computer that is away
/// must hold nothing up.
pub(super) fn look(db: &Arc<Mutex<Database>>) {
    static LAST: StdMutex<Option<std::time::Instant>> = StdMutex::new(None);
    static BUSY: Mutex<()> = Mutex::const_new(());
    fn last() -> MutexGuard<'static, Option<std::time::Instant>> {
        LAST.lock().unwrap_or_else(PoisonError::into_inner)
    }
    if last().is_some_and(|at| at.elapsed() < Duration::from_secs(8)) {
        return;
    }
    let Ok(one) = BUSY.try_lock() else { return };
    let db = Arc::clone(db);
    tokio::spawn(async move {
        if let Err(error) = answers(&db).await {
            tracing::warn!("Jake could not look into a chat on another computer: {error}");
        }
        *last() = Some(std::time::Instant::now());
        drop(one);
    });
}

#[cfg(test)]
pub(super) use line::{Line, stand_in};

/// Stands in for the line to another computer.
#[cfg(test)]
mod line {
    use super::{
        Arc, BoxFuture, Database, HashMap, JakeMachine, Kind, Mutex, StdMutex, Value, json,
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(in crate::jake) enum Line {
        Up,
        Down,
        /// It has a Noyce from before this.
        Old,
    }

    type There = (Arc<Mutex<Database>>, Line, Kind);
    static THERE: StdMutex<Option<HashMap<String, There>>> = StdMutex::new(None);

    pub(in crate::jake) fn stand_in(id: &str, db: &Arc<Mutex<Database>>, line: Line, kind: Kind) {
        let mut all = THERE.lock().unwrap();
        let all = all.get_or_insert_default();
        all.insert(id.to_owned(), (Arc::clone(db), line, kind));
    }

    /// Boxed: the other computer runs in the same process here, so it could ask on and on.
    pub(super) fn ask(
        machine: &JakeMachine,
        request: Value,
    ) -> BoxFuture<'static, Result<Value, String>> {
        let there = THERE.lock().unwrap().clone().unwrap_or_default();
        let there = there.get(&machine.id).cloned();
        let away = format!("{} does not answer.", machine.name);
        // As it comes over the line.
        let request: Value = serde_json::from_str(&request.to_string()).unwrap();
        Box::pin(async move {
            let (db, line, kind) = there.ok_or_else(|| away.clone())?;
            match line {
                Line::Down => Err(away),
                Line::Old => Err(crate::jake::hop::NEW.to_owned()),
                Line::Up if request["do"] == "what" => Ok(json!({"kind": kind})),
                Line::Up => {
                    let reply = super::asked(&db, &request).await?;
                    Ok(serde_json::from_str(&reply.to_string()).unwrap())
                }
            }
        })
    }
}
