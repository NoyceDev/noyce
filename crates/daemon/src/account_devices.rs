//! Explicit native consent grants Remote to authenticated devices on the same account.

use crate::remote::{RemoteError, RemoteManager};
use crate::remote_trust::TRUST_IDLE_SECONDS;
use crate::sync::CloudAuth;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

pub(crate) mod lost;

#[derive(Clone, Deserialize, Serialize)]
struct Request {
    id: String,
    public_key: String,
    name: String,
    #[serde(default)]
    revoked: bool,
    #[serde(default, skip_serializing)]
    offer: Option<Value>,
    #[serde(default, skip_serializing)]
    state: String,
    /// Unix time the device last connected. Kept only in the saved approved record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_connected_at: Option<i64>,
    /// The yes of a device with Jake's key, as the account has it (`lost`).
    #[serde(default, skip_serializing)]
    vouch: Option<Value>,
    /// The generation of the key of Jake's that yes was made with. Absent when the person said yes
    /// here, or when nobody had to be asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vouched: Option<i64>,
}

impl Request {
    fn valid(&self) -> bool {
        is_hex(&self.id, 32)
            && is_hex(&self.public_key, 64)
            && (1..=80).contains(&self.name.len())
            && !self.name.chars().any(char::is_control)
    }
}

pub(crate) fn is_hex(value: &str, length: usize) -> bool {
    value.len() == length
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Default)]
struct State {
    owner: String,
    desktop: String,
    approved: BTreeMap<String, Request>,
    account_access: bool,
    remote_enabled: bool,
    rooms: BTreeMap<String, Arc<RemoteManager>>,
    directory_error: bool,
    /// What this computer knows about lost devices.
    lost: lost::Known,
    /// Devices that ask to be let in and have no yes yet.
    waiting: BTreeMap<String, Request>,
}

impl State {
    fn admit(&mut self, request: &Request) -> bool {
        if !self.account_access || !self.remote_enabled || request.revoked || !request.valid() {
            return false;
        }
        // The directory row never carries the connection time: keep the saved one.
        let last_connected_at = self
            .approved
            .get(&request.id)
            .and_then(|approved| approved.last_connected_at)
            .unwrap_or_else(|| chrono::Utc::now().timestamp());
        self.approved.insert(
            request.id.clone(),
            Request {
                last_connected_at: Some(last_connected_at),
                ..request.clone()
            },
        );
        true
    }

    /// Approved devices that have not connected within the trust window.
    fn idle_devices(&self, now: i64) -> Vec<String> {
        self.approved
            .iter()
            .filter(|(_, request)| {
                request
                    .last_connected_at
                    .is_some_and(|at| now.saturating_sub(at) > TRUST_IDLE_SECONDS)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }
}

#[derive(Default)]
pub(crate) struct AccountDevices {
    state: Mutex<State>,
    changed: tokio::sync::Notify,
}

fn root(owner: &str) -> PathBuf {
    noyce_platform::noyce_home()
        .join("remote-devices")
        .join(owner)
}

/// Ends a device's Remote trust: closes its room, or deletes its saved key when no room is open.
async fn close_device(state: &mut State, device_id: &str) -> Result<(), RemoteError> {
    if let Some(room) = state.rooms.remove(device_id) {
        room.revoke().await?;
        return Ok(());
    }
    crate::remote::clear_trust_at(root(&state.owner).join(format!("{device_id}.json"))).await
}

async fn write_json(path: PathBuf, value: Value) -> Result<(), RemoteError> {
    tokio::task::spawn_blocking(move || {
        let bytes = serde_json::to_vec(&value).map_err(|_| RemoteError::Persistence)?;
        noyce_platform::write_private_file(&path, &bytes).map_err(|_| RemoteError::Persistence)
    })
    .await
    .map_err(|_| RemoteError::Persistence)?
}

async fn load_state(owner: &str) -> Result<State, RemoteError> {
    let path = root(owner).join("devices.json");
    let value = tokio::task::spawn_blocking(move || match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<Value>(&bytes).map_err(|_| RemoteError::Persistence),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
        Err(_) => Err(RemoteError::Persistence),
    })
    .await
    .map_err(|_| RemoteError::Persistence)??;
    let desktop = match value["desktop"].as_str().filter(|id| is_hex(id, 32)) {
        Some(id) => id.to_owned(),
        None if value.is_null() => {
            let mut bytes = [0; 16];
            getrandom::fill(&mut bytes).map_err(|_| RemoteError::Persistence)?;
            crate::remote_trust::hex(&bytes)
        }
        None => return Err(RemoteError::Persistence),
    };
    let mut approved: BTreeMap<String, Request> = if value.is_null() {
        BTreeMap::new()
    } else {
        serde_json::from_value(value["approved"].clone()).map_err(|_| RemoteError::Persistence)?
    };
    if approved
        .iter()
        .any(|(id, request)| id != &request.id || !request.valid())
    {
        return Err(RemoteError::Persistence);
    }
    // Records saved before connection times were kept count from now, never as already idle.
    let now = chrono::Utc::now().timestamp();
    for request in approved.values_mut() {
        request.last_connected_at.get_or_insert(now);
    }
    let state = State {
        owner: owner.to_owned(),
        desktop,
        approved,
        account_access: value["account_access"].as_bool().unwrap_or(false),
        lost: serde_json::from_value(value["lost"].clone()).unwrap_or_default(),
        ..State::default()
    };
    save_state(&state).await?;
    Ok(state)
}

async fn save_state(state: &State) -> Result<(), RemoteError> {
    write_json(
        root(&state.owner).join("devices.json"),
        json!({"desktop":state.desktop,"approved":state.approved,"account_access":state.account_access,"lost":state.lost}),
    )
    .await
}

/// Reads what belongs to this account, after closing the rooms of the one before.
async fn switch_owner(state: &mut State, owner: &str) -> Result<(), RemoteError> {
    if state.owner != owner {
        for room in state.rooms.values() {
            room.revoke().await?;
        }
        *state = load_state(owner).await?;
    }
    Ok(())
}

impl AccountDevices {
    pub(crate) async fn snapshot_desktop_id(&self, owner: &str) -> Result<String, RemoteError> {
        if !uuid_owner(owner) {
            return Err(RemoteError::NotPaired);
        }
        let state = self.state.lock().await;
        if state.owner == owner {
            return Ok(state.desktop.clone());
        }
        drop(state);
        Ok(load_state(owner).await?.desktop)
    }

    pub(crate) async fn enable_account_access(&self, owner: &str) -> Result<(), RemoteError> {
        if !uuid_owner(owner) {
            return Err(RemoteError::NotPaired);
        }
        let mut state = self.state.lock().await;
        if state.owner != owner {
            for room in state.rooms.values() {
                room.suspend().await;
            }
            *state = load_state(owner).await?;
        }
        state.account_access = true;
        save_state(&state).await?;
        self.changed.notify_one();
        Ok(())
    }

    pub(crate) async fn disconnect_owner(&self, owner: &str) -> Result<(), RemoteError> {
        if !uuid_owner(owner) {
            return Err(RemoteError::NotPaired);
        }
        let mut state = self.state.lock().await;
        for room in state.rooms.values() {
            room.suspend().await;
        }
        let mut saved = load_state(owner).await?;
        saved.account_access = false;
        save_state(&saved).await?;
        *state = saved;
        self.changed.notify_one();
        Ok(())
    }

    /// Records that an approved device just connected, so it keeps its trust.
    pub(crate) async fn device_connected(&self, device_id: &str) {
        let mut state = self.state.lock().await;
        let now = chrono::Utc::now().timestamp();
        let Some(request) = state.approved.get_mut(device_id) else {
            return;
        };
        if request
            .last_connected_at
            .is_some_and(|at| (0..60).contains(&now.saturating_sub(at)))
        {
            return;
        }
        request.last_connected_at = Some(now);
        if save_state(&state).await.is_err() {
            tracing::warn!("could not save when a paired device last connected");
        }
    }

    /// Whether this computer has phone access through the account (the Remote switch's consent).
    pub(crate) async fn account_access(&self) -> bool {
        self.state.lock().await.account_access
    }

    pub(crate) async fn changed(&self) {
        self.changed.notified().await;
    }

    pub(crate) fn notify_changed(&self) {
        self.changed.notify_one();
    }

    /// Suspends open device E2EE relay rooms without altering paired device trust.
    pub(crate) async fn suspend_rooms(&self) {
        let mut state = self.state.lock().await;
        for room in state.rooms.values() {
            room.suspend().await;
        }
        state.rooms.clear();
    }

    pub(crate) async fn disconnect(&self) -> Result<(), RemoteError> {
        let mut state = self.state.lock().await;
        for room in state.rooms.values() {
            room.suspend().await;
        }
        *state = State::default();
        Ok(())
    }

    pub(crate) async fn command(&self, value: Value) -> Value {
        if value["type"] == "devices" {
            return self.view().await;
        }
        json!({"type":"error","message":"Manage account access in Profile > Devices."})
    }

    /// Whether any approved phone's room is trusted with the desktop online.
    pub(crate) async fn any_reachable(&self) -> bool {
        let rooms: Vec<Arc<RemoteManager>> =
            self.state.lock().await.rooms.values().cloned().collect();
        for room in rooms {
            if room.reachable_room_only().await {
                return true;
            }
        }
        false
    }

    pub(crate) async fn view(&self) -> Value {
        let state = self.state.lock().await;
        let mut devices = Vec::new();
        for request in state.approved.values() {
            let connected = if let Some(room) = state.rooms.get(&request.id) {
                room.status().await.paired
            } else {
                false
            };
            let last_seen_at = request
                .last_connected_at
                .and_then(|at| chrono::DateTime::from_timestamp(at, 0))
                .map(|at| at.to_rfc3339());
            devices.push(json!({"id":request.id,"name":request.name,"state":"account","connected":connected,"last_seen_at":last_seen_at}));
        }
        json!({"type":"devices","desktop_id":state.desktop,"account_access":state.account_access,"remote_enabled":state.remote_enabled,"devices":devices,"directory_error":state.directory_error,
            // After a device was lost, others come in only when the person lets them in.
            "asks":state.lost.step > 0,"waiting":state.waiting_view(),"unchecked":state.lost.unchecked})
    }

    pub(crate) async fn set_account_access(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        enabled: bool,
    ) -> Result<(), RemoteError> {
        if enabled {
            self.enable_account_access(&auth.user_id).await?;
        } else {
            self.disconnect_owner(&auth.user_id).await?;
        }
        let state = self.state.lock().await;
        let desktop = state.desktop.clone();
        drop(state);
        let published: Result<(), RemoteError> = async {
            client.post(format!("{}/rest/v1/spawnt_desktops?on_conflict=user_id,id",auth.base_url))
                .header("apikey",&auth.public_key).bearer_auth(&auth.access_token)
                .header("Prefer","resolution=ignore-duplicates,return=minimal")
                .json(&json!({"user_id":auth.user_id,"id":desktop,"name":format!("Desktop {}",&desktop[28..]),"remote_enabled":false}))
                .send().await.map_err(|_|RemoteError::Relay)?.error_for_status().map_err(|_|RemoteError::Relay)?;
            client
                .patch(format!(
                    "{}/rest/v1/spawnt_desktops?user_id=eq.{}&id=eq.{desktop}",
                    auth.base_url, auth.user_id
                ))
                .header("apikey", &auth.public_key)
                .bearer_auth(&auth.access_token)
                .json(&json!({"remote_enabled":enabled}))
                .send()
                .await
                .map_err(|_| RemoteError::Relay)?
                .error_for_status()
                .map_err(|_| RemoteError::Relay)?;
            Ok(())
        }
        .await;
        if let Err(error) = published {
            // Phones cannot connect until the account says Remote is on: do not show it as on here.
            if enabled {
                self.disconnect_owner(&auth.user_id).await?;
            }
            return Err(error);
        }
        let mut state = self.state.lock().await;
        if state.owner == auth.user_id && state.desktop == desktop {
            state.remote_enabled = enabled;
            save_state(&state).await?;
        }
        Ok(())
    }

    pub(crate) async fn remove_device(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        device_id: &str,
    ) -> Result<(), RemoteError> {
        // The directory row is what admits a device, so it goes first, under the state lock: a
        // poll that read the row while it still existed would otherwise admit the device again
        // right after it left the list. If the delete fails, nothing changes and the caller says so.
        let mut state = self.state.lock().await;
        client
            .delete(format!(
                "{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{}&id=eq.{}",
                auth.base_url, auth.user_id, state.desktop, device_id
            ))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|_| RemoteError::Relay)?;
        let _ = close_device(&mut state, device_id).await;
        state.approved.remove(device_id);
        state.waiting.remove(device_id);
        save_state(&state).await?;
        drop(state);
        self.changed.notify_one();
        Ok(())
    }

    pub(crate) async fn poll(
        self: &Arc<Self>,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: Arc<Mutex<Database>>,
    ) -> Result<(), RemoteError> {
        let seen = |state: &State| {
            let keys: Vec<String> = state.approved.keys().cloned().collect();
            let waiting: Vec<String> = state.waiting.keys().cloned().collect();
            (keys, waiting, state.account_access)
        };
        let before = seen(&*self.state.lock().await);
        let result = self.poll_inner(client, auth, db.clone()).await;
        self.tell_waiting(&db).await;
        let mut state = self.state.lock().await;
        state.directory_error = result.is_err();
        let after = seen(&state);
        drop(state);
        // A device paired, revoked on the account or timed out, or this computer's phone access
        // was read for the first time: open device lists and Remote switches update at once.
        if before != after {
            crate::changes::notify(crate::changes::DEVICES, Vec::new());
        }
        result
    }

    async fn poll_inner(
        self: &Arc<Self>,
        client: &reqwest::Client,
        auth: &CloudAuth,
        db: Arc<Mutex<Database>>,
    ) -> Result<(), RemoteError> {
        if !uuid_owner(&auth.user_id) {
            return Err(RemoteError::NotPaired);
        }
        let mut state = self.state.lock().await;
        switch_owner(&mut state, &auth.user_id).await?;
        let desktop = state.desktop.clone();
        // `accepting` tells phones whether this computer's Remote switch lets them in right now, so
        // a phone shows where to turn it on instead of retrying a pairing for good.
        let accepting =
            state.account_access && crate::remote_scope::effective_enabled(&*db.lock().await);
        let mut heartbeat = heartbeat_body(state.account_access, accepting);
        heartbeat["name"] = json!(heartbeat_name(state.account_access, &desktop));
        state.remote_enabled = match beat(client, auth, &desktop, &heartbeat).await {
            Some(enabled) => enabled,
            None => register(client, auth, &desktop, heartbeat).await?,
        };
        if !state.account_access || !state.remote_enabled {
            for room in state.rooms.values() {
                room.suspend().await;
            }
            state.rooms.clear();
            state.waiting.clear();
            return Ok(());
        }
        // An account that never had a lost device may not have the column for the yes yet.
        let vouch = if state.lost.step > 0 { ",vouch" } else { "" };
        let response=client.get(format!("{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{desktop}&select=id,public_key,name,revoked,offer,state{vouch}&limit=65",auth.base_url,auth.user_id))
            .header("apikey",&auth.public_key).bearer_auth(&auth.access_token)
            .send().await.map_err(|_|RemoteError::Relay)?.error_for_status().map_err(|_|RemoteError::Relay)?
            .json::<Vec<Request>>().await.map_err(|_|RemoteError::Relay)?;
        if response.len() > 64 || response.iter().any(|request| !request.valid()) {
            state.directory_error = true;
            return Err(RemoteError::Relay);
        }
        let mut requests: BTreeMap<_, _> = response
            .into_iter()
            .map(|request| (request.id.clone(), request))
            .collect();
        // The owner-scoped directory is the authorization source after native consent.
        let revoked: Vec<_> = state
            .approved
            .iter()
            .filter(|(id, approved)| {
                requests.get(*id).is_none_or(|request| {
                    request.revoked || request.public_key != approved.public_key
                })
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in revoked {
            close_device(&mut state, &id).await?;
            state.approved.remove(&id);
            save_state(&state).await?;
        }
        // A device that has not connected for 90 days loses trust: its room closes and its
        // directory row is deleted, as when it is removed in Settings. It can ask again.
        let now = chrono::Utc::now().timestamp();
        for id in state.idle_devices(now) {
            requests.remove(&id);
            let connected = match state.rooms.get(&id) {
                Some(room) => room.status().await.paired,
                None => false,
            };
            if connected {
                if let Some(request) = state.approved.get_mut(&id) {
                    request.last_connected_at = Some(now);
                }
                save_state(&state).await?;
                continue;
            }
            close_device(&mut state, &id).await?;
            let deleted = client
                .delete(format!(
                    "{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{desktop}&id=eq.{id}",
                    auth.base_url, auth.user_id
                ))
                .header("apikey", &auth.public_key)
                .bearer_auth(&auth.access_token)
                .send()
                .await
                .and_then(reqwest::Response::error_for_status);
            // On failure the idle record stays, so the next poll retries the delete instead
            // of admitting the device again with a fresh connection time.
            if deleted.is_ok() {
                state.approved.remove(&id);
                save_state(&state).await?;
            }
        }
        if !crate::remote_scope::effective_enabled(&*db.lock().await) {
            for room in state.rooms.values() {
                room.suspend().await;
            }
            state.rooms.clear();
            state.waiting.clear();
            state.directory_error = false;
            return Ok(());
        }
        let mut connections_changed = false;
        let keys = lost::keys_for(&state).await;
        state.waiting.clear();
        for request in requests.values() {
            if request.revoked {
                continue;
            }
            let vouched = match state.yes(request, keys.as_ref()) {
                lost::Yes::Here => None,
                lost::Yes::Vouched(generation) => Some(generation),
                lost::Yes::NotYet => {
                    // One whose yes ended is closed at once, and asks again from the start.
                    if state.approved.remove(&request.id).is_some()
                        || state.rooms.contains_key(&request.id)
                    {
                        close_device(&mut state, &request.id).await?;
                        save_state(&state).await?;
                    }
                    if request.state == "approved" {
                        client.patch(format!("{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{desktop}&id=eq.{}",auth.base_url,auth.user_id,request.id))
                            .header("apikey",&auth.public_key).bearer_auth(&auth.access_token)
                            .json(&json!({"offer":null,"state":"pending","vouch":null}))
                            .send().await.and_then(reqwest::Response::error_for_status).map_err(|_|RemoteError::Relay)?;
                    }
                    state.waiting.insert(request.id.clone(), request.clone());
                    continue;
                }
            };
            let request = &Request {
                vouched,
                ..request.clone()
            };
            connections_changed |= state
                .approved
                .get(&request.id)
                .is_none_or(|known| known.vouched != vouched);
            if !state.admit(request) {
                continue;
            }
            let manager = state
                .rooms
                .entry(request.id.clone())
                .or_insert_with(|| {
                    Arc::new(RemoteManager::for_device(
                        root(&auth.user_id).join(format!("{}.json", request.id)),
                        request.public_key.clone(),
                        Arc::downgrade(self),
                    ))
                })
                .clone();
            if !manager.status().await.enabled {
                let _ = manager.start_device(db.clone(), request.id.clone()).await;
            }
            let status = manager.status().await;
            if let (Some(key), Some(relay)) = (status.public_key, status.relay_url) {
                let offer = json!({"room":request.id,"key":key,"relay":relay,"protocol_version":3});
                if request.offer.as_ref() == Some(&offer) && request.state == "approved" {
                    continue;
                }
                let response=client.patch(format!("{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{desktop}&id=eq.{}&public_key=eq.{}",auth.base_url,auth.user_id,request.id,request.public_key))
                    .header("apikey",&auth.public_key).bearer_auth(&auth.access_token)
                    .json(&json!({"offer":{"room":request.id,"key":key,"relay":relay,"protocol_version":3},"state":"approved"}))
                    .send().await.map_err(|_|RemoteError::Relay)?;
                response
                    .error_for_status()
                    .map_err(|_| RemoteError::Relay)?;
            }
        }
        if connections_changed {
            save_state(&state).await?;
        }
        state.directory_error = false;
        Ok(())
    }
}

fn uuid_owner(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| {
            if [8, 13, 18, 23].contains(&index) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        })
}

/// The name phones list this computer by: its host name, as its own Remote card shows it, or
/// "Desktop" and the end of its ID when it has none.
/// Phones list this computer by the name it shows everywhere else while it has phone access; with
/// access off the account directory gets the generic name back, so the host name does not stay.
fn heartbeat_name(account_access: bool, desktop: &str) -> String {
    if account_access {
        desktop_name(desktop)
    } else {
        format!("Desktop {}", desktop.get(28..).unwrap_or(desktop))
    }
}

fn desktop_name(desktop: &str) -> String {
    let host: String = noyce_platform::hostname()
        .chars()
        .filter(|c| !c.is_control())
        .take(80)
        .collect();
    match host.trim() {
        "" | "local" => format!("Desktop {}", desktop.get(28..).unwrap_or(desktop)),
        name => name.to_owned(),
    }
}

/// Says that this computer is on, and answers whether Remote is on for it in the account: one
/// request, because it is made every few seconds. `None` when the account does not list this
/// computer yet, or does not answer this way.
async fn beat(
    client: &reqwest::Client,
    auth: &CloudAuth,
    desktop: &str,
    heartbeat: &Value,
) -> Option<bool> {
    let rows = client
        .patch(format!(
            "{}/rest/v1/spawnt_desktops?user_id=eq.{}&id=eq.{desktop}&select=remote_enabled",
            auth.base_url, auth.user_id
        ))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .header("Prefer", "return=representation")
        .json(heartbeat)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let rows = rows.json::<Vec<Value>>().await.ok()?;
    rows.first()?["remote_enabled"].as_bool()
}

/// The same step by step, for a computer that may not be in the account's list yet.
async fn register(
    client: &reqwest::Client,
    auth: &CloudAuth,
    desktop: &str,
    mut heartbeat: Value,
) -> Result<bool, RemoteError> {
    // Register only once: heartbeat writes must never undo account-side revocation.
    client.post(format!("{}/rest/v1/spawnt_desktops?on_conflict=user_id,id",auth.base_url))
        .header("apikey",&auth.public_key).bearer_auth(&auth.access_token)
        .header("Prefer","resolution=ignore-duplicates,return=minimal")
        .json(&json!({"user_id":auth.user_id,"id":desktop,"name":format!("Desktop {}",&desktop[28..]),"remote_enabled":false}))
        .send().await.map_err(|_|RemoteError::Relay)?.error_for_status().map_err(|_|RemoteError::Relay)?;
    let patch = |body: &Value| {
        client
            .patch(format!(
                "{}/rest/v1/spawnt_desktops?user_id=eq.{}&id=eq.{desktop}",
                auth.base_url, auth.user_id
            ))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .json(body)
            .send()
    };
    let sent = patch(&heartbeat).await.map_err(|_| RemoteError::Relay)?;
    if sent.status() == reqwest::StatusCode::BAD_REQUEST {
        // An account directory without the `accepting` column refuses the field: keep the
        // heartbeat itself working there.
        if let Some(fields) = heartbeat.as_object_mut() {
            fields.remove("accepting");
        }
        patch(&heartbeat)
            .await
            .map_err(|_| RemoteError::Relay)?
            .error_for_status()
            .map_err(|_| RemoteError::Relay)?;
    } else {
        sent.error_for_status().map_err(|_| RemoteError::Relay)?;
    }
    let hosts = client
        .get(format!(
            "{}/rest/v1/spawnt_desktops?user_id=eq.{}&id=eq.{desktop}&select=remote_enabled",
            auth.base_url, auth.user_id
        ))
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .send()
        .await
        .map_err(|_| RemoteError::Relay)?
        .error_for_status()
        .map_err(|_| RemoteError::Relay)?
        .json::<Vec<Value>>()
        .await
        .map_err(|_| RemoteError::Relay)?;
    Ok(hosts.len() == 1 && hosts[0]["remote_enabled"] == true)
}

/// The directory heartbeat: when this computer was last seen, and whether its own Remote switch
/// accepts phones right now. Without account access the account-wide switch is also turned off.
fn heartbeat_body(account_access: bool, accepting: bool) -> Value {
    let mut heartbeat = json!({
        "last_seen_at": chrono::Utc::now().to_rfc3339(),
        "accepting": accepting,
    });
    if !account_access {
        heartbeat["remote_enabled"] = json!(false);
    }
    heartbeat
}

#[cfg(test)]
#[path = "account_devices_tests.rs"]
mod tests;
