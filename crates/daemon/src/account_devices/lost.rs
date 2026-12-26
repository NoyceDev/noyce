//! I lost a device: the computer's side. The step itself is one call to the account
//! (`noyce_lost_device`, `supabase/migrations/20261226020000_lost_device.sql`): it ends every
//! sign-in but the one that asks and empties the lists of Remote. This is what a computer makes
//! of it.
//!
//! - Every contact with the account starts with [`AccountDevices::learn`]. A step this computer
//!   has not seen closes every room at once and forgets every device it ever let in.
//! - From then on a device comes in only after a yes: at this computer
//!   ([`AccountDevices::let_in`]), or from one of Jake's devices that this computer is sure of
//!   ([`Vouch`]): it knew that one before the step, or the person let it in or confirmed it here.
//!   Having Jake's key is not enough, because the lost device has it. What the account stores, and
//!   what is said over a room, can make a computer ask and never make it let somebody in.
//! - A computer that cannot ask the account for [`unchecked_limit_seconds`] cannot know whether a
//!   device was lost since. It closes its rooms and says so, until the account answers again. That
//!   is an hour, and 15 minutes once a device of this account was lost.
//! - A step that did not reach the account is kept in Noyce's folder and sent again at the next
//!   contact, with the same `press`, so it counts once.
//!
//! Before anybody used the step, and in an account that does not know of it yet, Remote lets a
//! signed-in device in as it always did.

use super::{AccountDevices, Request, State, close_device, is_hex, save_state, uuid_owner};
use crate::jake::devices::{Standing, standing};
use crate::remote::RemoteError;
use crate::sync::CloudAuth;
use noyce_core::jake::lost::{
    Asking, Vouch, agent_words, device_code, is_code_of, unchecked_limit_seconds,
};
use noyce_core::jake::vault::TrustedDevice;
use noyce_core::notifications::{NotificationEventKind, RedactedNotificationPayload};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::sync::Mutex;

/// How long an account that does not know the step is not asked again.
const QUIET_SECONDS: i64 = 10 * 60;
/// Devices that ask and sign-ins that come one after another are told together: whoever has the
/// lost device could otherwise fill the person's screen.
const TELL_AGAIN_SECONDS: i64 = 10 * 60;

/// What this computer knows about lost devices. The first two are saved with the devices.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Known {
    /// The newest step this computer acted on; 0 before anybody used it.
    pub step: i64,
    /// Sign-ins up to this moment were told, in seconds since 1970.
    pub told: i64,
    /// When the account last answered, once it knows the step at all.
    #[serde(skip)]
    pub checked_at: Option<i64>,
    /// The rooms are closed because the account has not answered for too long.
    #[serde(skip)]
    pub unchecked: bool,
    #[serde(skip)]
    quiet_until: i64,
    #[serde(skip)]
    press: String,
    #[serde(skip)]
    jake_devices: Vec<String>,
    #[serde(skip)]
    told_asks: BTreeSet<String>,
    #[serde(skip)]
    asks_told_at: i64,
    #[serde(skip)]
    sign_ins_told_at: i64,
}

/// What the account says: `noyce_lost_state()`.
#[derive(Deserialize)]
struct Marker {
    step: i64,
    at: Option<chrono::DateTime<chrono::Utc>>,
    press: Option<String>,
    name: Option<String>,
    #[serde(default)]
    jake_devices: Vec<String>,
    #[serde(default)]
    sessions: Vec<SignIn>,
}

#[derive(Deserialize)]
struct SignIn {
    since: i64,
    agent: Option<String>,
    mine: bool,
}

enum Answer {
    Known(Box<Marker>),
    /// The owner of the account's database has not applied the step yet.
    NotSetUp,
    /// The sign-in of this computer was ended.
    SignedOut,
}

/// Whose yes lets a device in.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Yes {
    /// The person's, at this computer. Also what every signed-in device has before the first step.
    Here,
    /// One of Jake's devices', by its id among them.
    Vouched(String),
    NotYet,
}

async fn call(
    client: &reqwest::Client,
    auth: &CloudAuth,
    name: &str,
    body: &Value,
) -> Result<Answer, RemoteError> {
    let response = client
        .post(format!("{}/rest/v1/rpc/{name}", auth.base_url))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .json(body)
        .send()
        .await
        .map_err(|_| RemoteError::Relay)?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or_default();
    match status.as_u16() {
        404 => Ok(Answer::NotSetUp),
        // Any other 401, such as a wrong project key, says nothing about the sign-in.
        401 if body["message"] == "signed_out" => Ok(Answer::SignedOut),
        200 => serde_json::from_value(body)
            .map(|it| Answer::Known(Box::new(it)))
            .map_err(|_| RemoteError::Relay),
        _ => Err(RemoteError::Relay),
    }
}

/// This computer among Jake's devices. Reads a small file.
async fn jakes(owner: &str) -> Option<Standing> {
    let owner = owner.to_owned();
    tokio::task::spawn_blocking(move || standing(&owner))
        .await
        .ok()
        .flatten()
}

/// The computers a yes of this one is for: which of Jake's one in Remote is, only that one knows.
fn others(jake: &Standing) -> Vec<TrustedDevice> {
    let all = jake.members.iter();
    all.filter(|it| it.kind == "computer" && it.id != jake.id)
        .filter_map(|it| it.trusted().ok())
        .collect()
}

/// Whether a yes of this computer can count on another one.
fn may_vouch(jake: &Standing, marker: &Marker) -> bool {
    !marker.jake_devices.contains(&jake.id)
}

async fn tell(db: &Arc<Mutex<Database>>, id: &str, title: &str, message: &str) {
    let payload = RedactedNotificationPayload {
        event: NotificationEventKind::NeedsAttention,
        agent: "Noyce".to_owned(),
        session_title: String::new(),
    };
    let db = db.lock().await;
    if db
        .automation_notice_with_push(id, "", Some(title), message, &payload)
        .is_err()
    {
        tracing::warn!("could not save a notice about a lost device");
    }
}

impl State {
    /// Whether this device may come in, and by whose yes. `jake` is this computer among Jake's
    /// devices.
    pub(super) fn yes(&self, request: &Request, jake: Option<&Standing>) -> Yes {
        if self.lost.step == 0 {
            return Yes::Here;
        }
        let known = self
            .approved
            .get(&request.id)
            .filter(|it| it.public_key == request.public_key);
        // Until Jake's devices here have heard of this step they do not say whom to be sure of.
        let jake = jake.filter(|it| it.step >= self.lost.step);
        let sure = jake.map_or(&[] as &[TrustedDevice], |it| it.sure.as_slice());
        match known.map(|it| &it.vouched) {
            Some(None) => return Yes::Here,
            // Its yes holds for as long as the one that said it counts.
            Some(Some(by)) if sure.iter().any(|it| it.id() == by) => {
                return Yes::Vouched(by.clone());
            }
            _ => {}
        }
        let vouch = request
            .vouch
            .clone()
            .and_then(|it| serde_json::from_value::<Vouch>(it).ok());
        let asking = Asking {
            account: &self.owner,
            step: self.lost.step,
            computer: &self.desktop,
            request: &request.id,
            key: &request.public_key,
        };
        match (jake, vouch) {
            (Some(jake), Some(vouch)) if asking.vouched(&jake.me, sure, &vouch) => {
                Yes::Vouched(vouch.by)
            }
            _ => Yes::NotYet,
        }
    }

    /// The waiting devices as the app and `noyce host status` list them.
    pub(super) fn waiting_view(&self) -> Vec<Value> {
        self.waiting
            .values()
            .map(|it| json!({"id": it.id, "name": it.name, "code": device_code(&it.public_key)}))
            .collect()
    }
}

/// Whose yes counts here, or `None` when nobody has to be asked.
pub(super) async fn jake_for(state: &State) -> Option<Standing> {
    if state.lost.step == 0 {
        return None;
    }
    jakes(&state.owner).await
}

impl AccountDevices {
    /// Asks the account whether a device was lost, before anything else is asked. A step that is
    /// new here closes every room and forgets every device that was let in. `false` says that
    /// this computer's own sign-in was ended.
    pub(crate) async fn learn(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: &Arc<Mutex<Database>>,
    ) -> Result<bool, RemoteError> {
        if !uuid_owner(&auth.user_id) {
            return Err(RemoteError::NotPaired);
        }
        let now = chrono::Utc::now().timestamp();
        {
            let mut state = self.state.lock().await;
            super::switch_owner(&mut state, &auth.user_id).await?;
            if state.lost.step == 0 && now < state.lost.quiet_until {
                return Ok(true);
            }
        }
        let marker = match call(client, auth, "noyce_lost_state", &json!({})).await {
            Ok(Answer::Known(marker)) => marker,
            Ok(Answer::SignedOut) => return Ok(false),
            Ok(Answer::NotSetUp) => {
                let mut state = self.state.lock().await;
                state.lost.quiet_until = now + QUIET_SECONDS;
                return Ok(true);
            }
            Err(error) => {
                self.unanswered().await;
                return Err(error);
            }
        };
        self.heard(auth, *marker, db).await?;
        Ok(true)
    }

    async fn heard(
        &self,
        auth: &CloudAuth,
        marker: Marker,
        db: &Arc<Mutex<Database>>,
    ) -> Result<(), RemoteError> {
        let now = chrono::Utc::now().timestamp();
        let mut state = self.state.lock().await;
        if state.owner != auth.user_id {
            // Signed out while the account answered.
            return Err(RemoteError::NotPaired);
        }
        let mut notices: Vec<(String, &str, String)> = Vec::new();
        if marker.step > state.lost.step {
            let ids: BTreeSet<String> = state
                .approved
                .keys()
                .chain(state.rooms.keys())
                .cloned()
                .collect();
            let mut closed = Ok(());
            for id in &ids {
                // Every room is closed, also when the saved key of one could not be deleted.
                closed = close_device(&mut state, id).await.and(closed);
            }
            closed?;
            state.approved.clear();
            state.waiting.clear();
            state.lost.step = marker.step;
            state.lost.told = marker.at.map_or(now, |it| it.timestamp());
            save_state(&state).await?;
            // They have to hear of it before a yes of one of them counts.
            crate::jake::devices::look();
            crate::changes::notify(crate::changes::DEVICES, Vec::new());
            if state.account_access {
                notices.push((
                    format!("lost-device:step:{}", marker.step),
                    "A lost device was removed",
                    format!(
                        "“{}” was removed from your account. Phones and other computers can open this computer again only after you let them in, in Settings > Devices.",
                        marker.name.as_deref().unwrap_or("A device")
                    ),
                ));
            }
        }
        state.lost.checked_at = Some(now);
        if std::mem::take(&mut state.lost.unchecked) {
            crate::changes::notify(crate::changes::DEVICES, Vec::new());
        }
        state.lost.press = marker.press.unwrap_or_default();
        state.lost.jake_devices = marker.jake_devices;
        if state.lost.step > 0 {
            let new: Vec<&SignIn> = marker
                .sessions
                .iter()
                .filter(|it| !it.mine && it.since > state.lost.told)
                .collect();
            if let Some(last) = new.iter().max_by_key(|it| it.since)
                && now.saturating_sub(state.lost.sign_ins_told_at).abs() > TELL_AGAIN_SECONDS
            {
                let words = agent_words(last.agent.as_deref());
                let who = match new.len() {
                    1 => format!("There is a new sign-in to your Noyce account: {words}."),
                    n => format!(
                        "There are {n} new sign-ins to your Noyce account, the last one from {words}."
                    ),
                };
                notices.push((
                    format!("lost-device:sign-in:{}", last.since),
                    "New sign-in to your account",
                    format!(
                        "{who} If that was not you, end your GitHub or Google sign-in on the lost device, then use “Remove a device everywhere” in Settings > Devices again."
                    ),
                ));
                state.lost.told = last.since;
                state.lost.sign_ins_told_at = now;
                save_state(&state).await?;
            }
            let lost = state.lost.jake_devices.clone();
            let jake = jakes(&state.owner).await;
            let left = jake.as_ref().and_then(|it| {
                let mut members = it.members.iter();
                members.find(|it| lost.contains(&it.id))
            });
            if let Some(left) = left {
                notices.push((
                    format!("lost-device:jake:{}", state.lost.step),
                    "Still to do for the lost device",
                    format!(
                        "“{}” can still read Jake. Take it off in Settings > Devices, under “Remove a device everywhere”.",
                        left.name
                    ),
                ));
            }
            if let Some(by) = jake.and_then(|it| it.asks) {
                notices.push((
                    format!("lost-device:key:{}", by.id),
                    "Jake waits for your answer",
                    format!(
                        "“{}” made a new key for Jake, and this computer did not take it. Say whether that was you in Settings > Jake, under Computers and phones.",
                        by.name
                    ),
                ));
            }
        }
        drop(state);
        for (id, title, message) in notices {
            tell(db, &id, title, &message).await;
        }
        Ok(())
    }

    /// The account could not be asked. After a while this computer stops trusting the devices it
    /// let in: it cannot know whether one of them was lost since.
    pub(crate) async fn unanswered(&self) {
        let now = chrono::Utc::now().timestamp();
        let mut state = self.state.lock().await;
        let limit = unchecked_limit_seconds(state.lost.step);
        let too_long = state
            .lost
            .checked_at
            .is_some_and(|at| now.saturating_sub(at).abs() > limit);
        if !too_long || state.lost.unchecked {
            return;
        }
        for room in state.rooms.values() {
            room.suspend().await;
        }
        state.rooms.clear();
        state.lost.unchecked = true;
        drop(state);
        tracing::warn!("Remote is closed until the account answers again");
        crate::changes::notify(crate::changes::DEVICES, Vec::new());
    }

    /// Tells the person about devices that ask to be let in.
    pub(super) async fn tell_waiting(&self, db: &Arc<Mutex<Database>>) {
        let now = chrono::Utc::now().timestamp();
        let mut state = self.state.lock().await;
        let new: Vec<Request> = state
            .waiting
            .values()
            .filter(|it| !state.lost.told_asks.contains(&it.id))
            .cloned()
            .collect();
        let Some(first) = new.first() else {
            return;
        };
        if now.saturating_sub(state.lost.asks_told_at).abs() <= TELL_AGAIN_SECONDS {
            return;
        }
        state.lost.asks_told_at = now;
        state.lost.told_asks = state.waiting.keys().cloned().collect();
        drop(state);
        let others = match new.len() {
            1 => String::new(),
            2 => " One more device asks too.".to_owned(),
            n => format!(" {} more devices ask too.", n - 1),
        };
        let message = format!(
            "“{}” asks to use this computer. The code on its screen has to be {}.{others} Let it in or keep it out in Settings > Devices.",
            first.name,
            device_code(&first.public_key)
        );
        tell(
            db,
            &format!("lost-device:asks:{}", first.id),
            "A device asks to be let in",
            &message,
        )
        .await;
    }

    /// The person's yes at this computer. `code` is what they saw next to the name, so the yes is
    /// for the device that was shown and not for one that took its place. With no `device` the
    /// code alone finds it.
    pub(crate) async fn let_in(
        &self,
        device: Option<&str>,
        code: &str,
    ) -> Result<bool, RemoteError> {
        let mut state = self.state.lock().await;
        let found = state
            .waiting
            .values()
            .find(|it| device.is_none_or(|id| id == it.id) && is_code_of(code, &it.public_key))
            .cloned();
        let Some(request) = found else {
            return Ok(false);
        };
        state.waiting.remove(&request.id);
        state.approved.insert(
            request.id.clone(),
            Request {
                last_connected_at: Some(chrono::Utc::now().timestamp()),
                vouched: None,
                vouch: None,
                ..request
            },
        );
        save_state(&state).await?;
        drop(state);
        self.notify_changed();
        Ok(true)
    }

    /// Sends a step that did not reach the account again. It is dropped when another device used
    /// the step since: that ended every sign-in already, and this one would end the new ones.
    pub(crate) async fn settle(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: &Arc<Mutex<Database>>,
    ) -> Result<(), RemoteError> {
        let Some(owed) = Owed::load().filter(|it| it.owner == auth.user_id) else {
            return Ok(());
        };
        let (step, press) = {
            let state = self.state.lock().await;
            (state.lost.step, state.lost.press.clone())
        };
        if step > owed.step_before || press == owed.press {
            return Owed::done();
        }
        self.take_step(client, auth, db, &owed).await.map(|_| ())
    }

    /// The step. It is written down first, so a computer that is switched off finishes it later.
    async fn take_step(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: &Arc<Mutex<Database>>,
        owed: &Owed,
    ) -> Result<bool, RemoteError> {
        owed.save()?;
        let body = json!({
            "p_press": owed.press, "p_name": owed.name, "p_desktop": owed.desktop, "p_jake": owed.jake,
        });
        let answer = call(client, auth, "noyce_lost_device", &body).await;
        if answer.is_err() {
            // The device may be on a line to this computer right now, and that needs no account.
            // Nobody comes back in before the step is done: the poll waits for it.
            self.suspend_rooms().await;
        }
        match answer? {
            Answer::Known(marker) => {
                self.heard(auth, *marker, db).await?;
                Owed::done()?;
                Ok(true)
            }
            // Nothing to wait for: the account does not know the step, or this sign-in is over.
            Answer::NotSetUp | Answer::SignedOut => {
                Owed::done()?;
                Ok(false)
            }
        }
    }
}

/// A step the account has not answered.
#[derive(Clone, Serialize, Deserialize)]
struct Owed {
    owner: String,
    press: String,
    name: String,
    desktop: Option<String>,
    jake: Option<String>,
    step_before: i64,
}

impl Owed {
    fn path() -> PathBuf {
        noyce_platform::noyce_home().join("lost-device.json")
    }

    fn load() -> Option<Self> {
        let bytes = std::fs::read(Self::path()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn save(&self) -> Result<(), RemoteError> {
        let bytes = serde_json::to_vec(self).map_err(|_| RemoteError::Persistence)?;
        noyce_platform::write_private_file(&Self::path(), &bytes)
            .map_err(|_| RemoteError::Persistence)
    }

    fn done() -> Result<(), RemoteError> {
        match std::fs::remove_file(Self::path()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                Err(RemoteError::Persistence)
            }
            _ => Ok(()),
        }
    }
}

// What the app and `noyce host` show and ask.

const NOT_HERE: &str =
    "This is the computer you are using. Remove it from another device, or sign out here.";
const NO_NAME: &str = "Say which device you lost.";
const NOT_SET_UP: &str =
    "Your Noyce account cannot do this yet. Update Noyce on this computer, or try again later.";
const LATER: &str = "Your account could not be reached. Noyce does this as soon as it is online again. Keep this computer on, or press the button again.";
const NO_YES: &str = "The yes of this computer does not count on another one, because it does not read Jake or was reported lost. Let the device in at that computer.";
const GONE: &str = "That device is not waiting any more. Compare the code again.";

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value[key]
        .as_str()
        .map(str::trim)
        .filter(|it| !it.is_empty())
}

fn id(value: &Value, key: &str) -> Option<String> {
    text(value, key)
        .filter(|it| is_hex(it, 32))
        .map(str::to_owned)
}

async fn rows(
    client: &reqwest::Client,
    auth: &CloudAuth,
    query: &str,
) -> Result<Vec<Value>, RemoteError> {
    let sent = client
        .get(format!("{}/rest/v1/{query}", auth.base_url))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| RemoteError::Relay)?;
    sent.json().await.map_err(|_| RemoteError::Relay)
}

impl AccountDevices {
    /// What the step would act on and what is still to do: the account's computers, the devices
    /// that ask at another computer, and lost devices that still read Jake.
    pub(crate) async fn lost_view(&self, client: &reqwest::Client, auth: &CloudAuth) -> Value {
        let answer = call(client, auth, "noyce_lost_state", &json!({})).await;
        let (set_up, offline) = match &answer {
            Ok(Answer::Known(_)) => (true, false),
            Ok(_) => (false, false),
            Err(_) => {
                let state = self.state.lock().await;
                (state.lost.checked_at.is_some() || state.lost.step > 0, true)
            }
        };
        let marker = match answer {
            Ok(Answer::Known(marker)) => Some(marker),
            _ => None,
        };
        let me = self.snapshot_desktop_id(&auth.user_id).await.ok();
        let computers = rows(
            client,
            auth,
            &format!(
                "spawnt_desktops?user_id=eq.{}&select=id,name,last_seen_at&order=last_seen_at.desc.nullslast&limit=64",
                auth.user_id
            ),
        )
        .await
        .unwrap_or_default();
        let jake = jakes(&auth.user_id).await;
        let left: Vec<Value> = jake
            .iter()
            .flat_map(|it| &it.members)
            .filter(|it| {
                let lost = marker.as_ref().map(|marker| &marker.jake_devices);
                lost.is_some_and(|lost| lost.contains(&it.id))
            })
            .map(|it| json!({"id": it.id, "name": it.name}))
            .collect();
        let asking = match (&marker, &jake) {
            (Some(marker), Some(jake)) if marker.step > 0 && may_vouch(jake, marker) => {
                asking_elsewhere(client, auth, me.as_deref(), &computers).await
            }
            _ => Vec::new(),
        };
        let owed = Owed::load().filter(|it| it.owner == auth.user_id);
        json!({
            "type": "lost_device",
            "set_up": set_up,
            "offline": offline,
            "step": marker.as_ref().map(|it| it.step),
            "name": marker.as_ref().and_then(|it| it.name.clone()),
            "at": marker.as_ref().and_then(|it| it.at),
            "me": me,
            "computers": computers,
            "owed": owed.map(|it| json!({"name": it.name, "message": LATER})),
            "jake_left": left,
            "read_jake": marker.as_ref().is_some_and(|it| !it.jake_devices.is_empty()),
            "asking": asking,
        })
    }

    /// `POST /api/v1/remote/lost`: the step, or a yes for a device that asks at another computer.
    /// The error is one sentence for the person.
    pub(crate) async fn lost_command(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: &Arc<Mutex<Database>>,
        request: &Value,
    ) -> Result<Value, &'static str> {
        if request["type"] == "vouch" {
            self.vouch(client, auth, request).await?;
            return Ok(self.lost_view(client, auth).await);
        }
        let mut name = text(request, "name").ok_or(NO_NAME)?.to_owned();
        name.retain(|it| !it.is_control());
        let name: String = name.chars().take(80).collect();
        if name.trim().is_empty() {
            return Err(NO_NAME);
        }
        let me = self.snapshot_desktop_id(&auth.user_id).await.ok();
        let desktop = id(request, "desktop");
        if desktop.is_some() && desktop == me {
            return Err(NOT_HERE);
        }
        let step_before = self.state.lock().await.lost.step;
        // Pressed again while the first press is still owed: the same step, not a second one.
        let owed = Owed::load().filter(|it| it.owner == auth.user_id && it.name == name);
        let owed = match owed {
            Some(owed) => owed,
            None => {
                let mut press = [0; 16];
                getrandom::fill(&mut press).map_err(|_| LATER)?;
                Owed {
                    owner: auth.user_id.clone(),
                    press: id(request, "press").unwrap_or_else(|| crate::remote_trust::hex(&press)),
                    name,
                    desktop,
                    jake: id(request, "jake"),
                    step_before,
                }
            }
        };
        let taken = self.take_step(client, auth, db, &owed).await;
        if matches!(taken, Ok(false)) {
            return Err(NOT_SET_UP);
        }
        let mut view = self.lost_view(client, auth).await;
        view["done"] = json!(taken.is_ok());
        self.notify_changed();
        Ok(view)
    }

    async fn vouch(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        request: &Value,
    ) -> Result<(), &'static str> {
        let (Some(computer), Some(device), Some(code)) = (
            id(request, "computer"),
            id(request, "device_id"),
            text(request, "code"),
        ) else {
            return Err(GONE);
        };
        let marker = match call(client, auth, "noyce_lost_state", &json!({})).await {
            Ok(Answer::Known(marker)) => marker,
            Ok(_) => return Err(NOT_SET_UP),
            Err(_) => return Err(LATER),
        };
        let jake = jakes(&auth.user_id).await;
        let jake = jake.filter(|it| may_vouch(it, &marker)).ok_or(NO_YES)?;
        let which = format!(
            "spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{computer}&id=eq.{device}",
            auth.user_id
        );
        let found = rows(client, auth, &format!("{which}&select=public_key,revoked"))
            .await
            .map_err(|_| LATER)?;
        let key = found
            .first()
            .filter(|it| it["revoked"] == false)
            .and_then(|it| it["public_key"].as_str())
            .filter(|key| is_code_of(code, key))
            .ok_or(GONE)?;
        let asking = Asking {
            account: &auth.user_id,
            step: marker.step,
            computer: &computer,
            request: &device,
            key,
        };
        let vouch = asking.vouch(&jake.me, &others(&jake)).map_err(|_| GONE)?;
        client
            .patch(format!(
                "{}/rest/v1/{which}&public_key=eq.{key}",
                auth.base_url
            ))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .json(&json!({"vouch": vouch}))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map(|_| ())
            .map_err(|_| LATER)
    }
}

/// Devices that wait at the account's other computers.
async fn asking_elsewhere(
    client: &reqwest::Client,
    auth: &CloudAuth,
    me: Option<&str>,
    computers: &[Value],
) -> Vec<Value> {
    let query = format!(
        "spawnt_device_requests?user_id=eq.{}&state=eq.pending&revoked=eq.false&vouch=is.null&select=desktop_id,id,name,public_key&limit=64",
        auth.user_id
    );
    let waiting = rows(client, auth, &query).await.unwrap_or_default();
    waiting
        .iter()
        .filter(|it| it["desktop_id"].as_str() != me)
        .filter_map(|it| {
            let computer = computers.iter().find(|at| at["id"] == it["desktop_id"])?;
            Some(json!({
                "computer": it["desktop_id"], "computer_name": computer["name"],
                "id": it["id"], "name": it["name"], "code": device_code(it["public_key"].as_str()?),
            }))
        })
        .collect()
}

/// What lets this computer in at another one of the account.
pub(crate) enum Entry {
    /// Nobody has to say yes, or the account could not be asked.
    Open,
    /// Somebody has to. `own` is the yes this computer writes for itself when it is one of Jake's
    /// devices: it counts where that one is known, so nobody has to walk there. Elsewhere the
    /// person says yes, comparing `code`.
    Asks { own: Option<Value>, code: String },
}

/// Asks what a request of this computer at `computer` needs.
pub(crate) async fn entry(
    client: &reqwest::Client,
    auth: &CloudAuth,
    computer: &str,
    request: &str,
    key: &str,
) -> Entry {
    let Ok(Answer::Known(marker)) = call(client, auth, "noyce_lost_state", &json!({})).await else {
        return Entry::Open;
    };
    if marker.step == 0 {
        return Entry::Open;
    }
    let asking = Asking {
        account: &auth.user_id,
        step: marker.step,
        computer,
        request,
        key,
    };
    let jake = jakes(&auth.user_id).await;
    let own = jake
        .filter(|it| may_vouch(it, &marker))
        .and_then(|it| asking.vouch(&it.me, &others(&it)).ok())
        .and_then(|it| serde_json::to_value(it).ok());
    let code = device_code(key);
    Entry::Asks { own, code }
}

// A sign-in that was ended from another device.

fn ended_note(session: &Path) -> PathBuf {
    session.with_file_name("session-ended.json")
}

/// Writes down that this computer was signed out by the account and not by the person here, so
/// the app can say so.
pub(crate) fn note_ended(session: &Path) {
    let note = json!({"at": chrono::Utc::now().timestamp()});
    let _ = noyce_platform::write_private_file(&ended_note(session), note.to_string().as_bytes());
}

/// Forgets it: the person signed in again, or out by themselves.
pub(crate) fn clear_ended(session: &Path) {
    let _ = std::fs::remove_file(ended_note(session));
}

/// When this computer was signed out by the account, in seconds since 1970.
pub(crate) fn ended_at(session: &Path) -> Option<i64> {
    let bytes = std::fs::read(ended_note(session)).ok()?;
    serde_json::from_slice::<Value>(&bytes).ok()?["at"].as_i64()
}

/// Says once that this computer was signed out.
pub(crate) async fn tell_ended(session: &Path, db: &Arc<Mutex<Database>>) {
    let Some(at) = ended_at(session) else {
        return;
    };
    let message = "This computer was signed out of your Noyce account from another device, or its sign-in ran out. Phones cannot open it until you sign in again, in Settings > Account.";
    let _ = db
        .lock()
        .await
        .automation_notice(&format!("signed-out:{at}"), "", message);
}

#[cfg(test)]
#[path = "lost_tests.rs"]
mod tests;
