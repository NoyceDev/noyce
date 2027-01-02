//! Opt-in outbound encrypted Remote pairing and bounded chat commands.

use crate::remote_trust::DeviceTrust;
use futures_util::{SinkExt, StreamExt};
use noyce_core::remote_crypto::{PeerRole, RemoteChannel, RemoteKeyPair};
use noyce_core::{EncryptedRemoteFrame, Project, Session};
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError};
use std::time::Instant;
use thiserror::Error;
use tokio::sync::{Mutex, mpsc, watch};
use tokio_tungstenite::tungstenite::Message;

/// Failure to establish or use an encrypted Remote pairing.
#[derive(Debug, Error)]
pub enum RemoteError {
    /// The relay has not been configured.
    #[error("configure NOYCE_REMOTE_RELAY_URL before pairing")]
    NotConfigured,
    /// The relay could not be reached.
    #[error("remote relay connection failed")]
    Relay,
    /// No active pairing exists.
    #[error("no active remote pairing")]
    NotPaired,
    /// Local device trust could not be saved securely.
    #[error("could not save device trust securely")]
    Persistence,
}

/// Relay URL most recently published in a verified update manifest, overriding the
/// bundled branding default without requiring a new build (see [`set_manifest_relay_url`]).
/// `RwLock::new` is a `const fn`, so this needs no lazy initialization.
static MANIFEST_RELAY_URL: std::sync::RwLock<Option<String>> = std::sync::RwLock::new(None);

/// Records the Remote relay URL seen in the latest verified update manifest, if any.
/// Called by the update checker on every successful fetch, regardless of whether the
/// manifest's version is newer, so an already up-to-date desktop still picks up a relay
/// change. Only ever narrows to a value [`noyce_core::update::is_valid_wss_relay_url`]
/// accepts; the connection attempt itself is re-validated again before use.
pub(crate) fn set_manifest_relay_url(url: Option<String>) {
    let url = url.filter(|candidate| noyce_core::update::is_valid_wss_relay_url(candidate));
    if let Ok(mut guard) = MANIFEST_RELAY_URL.write() {
        *guard = url;
    }
}

/// Resolves the Remote relay URL: `NOYCE_REMOTE_RELAY_URL` override, else the most
/// recent value from a verified update manifest, else the bundled branding default.
pub(crate) fn default_relay_url() -> String {
    if let Ok(value) = noyce_core::env::var("REMOTE_RELAY_URL") {
        return value;
    }
    if let Some(url) = MANIFEST_RELAY_URL
        .read()
        .ok()
        .and_then(|guard| guard.clone())
    {
        return url;
    }
    noyce_core::branding::branding()
        .map(|b| b.remote_relay_url.clone())
        .unwrap_or_default()
}

/// Current pairing state returned only by the authenticated loopback API.
#[derive(Clone, Serialize)]
pub struct PairingStatus {
    /// Whether an unexpired device credential is retained locally.
    pub remembered: bool,
    /// Unix timestamp when saved device trust expires without further activity.
    pub trust_expires_at: Option<i64>,
    /// Whether a pairing room exists.
    pub enabled: bool,
    /// Whether both devices have confirmed the same code.
    pub paired: bool,
    /// Random room identifier.
    pub room_id: Option<String>,
    /// Desktop ephemeral X25519 public key.
    pub public_key: Option<String>,
    /// Relay endpoint used by both devices.
    pub relay_url: Option<String>,
    /// Pairing expiration before confirmation.
    pub expires_at: Option<String>,
}

/// One room at a time; replacing or revoking a room closes its connection.
#[derive(Default)]
pub struct RemoteManager {
    current: Mutex<Option<Arc<Room>>>,
    discovery_changed: Arc<tokio::sync::Notify>,
    generation: Arc<AtomicU64>,
    persistence: Arc<Mutex<()>>,
    pub(crate) devices: Arc<crate::account_devices::AccountDevices>,
    trust_path: Option<std::path::PathBuf>,
    enrollment_key: Option<String>,
    controller: std::sync::Weak<crate::account_devices::AccountDevices>,
}

struct Room {
    id: String,
    public_key: String,
    relay_url: String,
    expires_at: chrono::DateTime<chrono::Utc>,
    keys: RemoteKeyPair,
    channel: Mutex<Option<RemoteChannel>>,
    local_confirmed: AtomicBool,
    phone_confirmed: AtomicBool,
    connected: AtomicBool,
    outgoing: mpsc::Sender<Value>,
    bulk: mpsc::Sender<Value>,
    cancel: watch::Sender<bool>,
    discovery_changed: Arc<tokio::sync::Notify>,
    identity: DeviceTrust,
    trusted: Mutex<Option<DeviceTrust>>,
    generation: Arc<AtomicU64>,
    expected_generation: u64,
    persistence: Arc<Mutex<()>>,
    trust_path: std::path::PathBuf,
    enrollment_key: Option<String>,
    controller: std::sync::Weak<crate::account_devices::AccountDevices>,
}

impl RemoteManager {
    pub(crate) fn for_device(
        path: std::path::PathBuf,
        public_key: String,
        controller: std::sync::Weak<crate::account_devices::AccountDevices>,
    ) -> Self {
        Self {
            trust_path: Some(path),
            enrollment_key: Some(public_key),
            controller,
            ..Self::default()
        }
    }

    fn trust_path(&self) -> std::path::PathBuf {
        self.trust_path
            .clone()
            .unwrap_or_else(crate::remote_trust::path)
    }

    pub(crate) async fn start_device(
        &self,
        db: Arc<Mutex<Database>>,
        room: String,
    ) -> Result<PairingStatus, RemoteError> {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        let path = self.trust_path();
        let saved = tokio::task::spawn_blocking(move || match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<DeviceTrust>(&bytes)
                .map(|record| drop_retired_relay(&path, record))
                .map_err(|_| RemoteError::Persistence),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(RemoteError::Persistence),
        })
        .await
        .map_err(|_| RemoteError::Persistence)??;
        // Trust idle past the window is not reused: the device has to be approved again.
        let saved = saved.filter(|record| record.valid(chrono::Utc::now().timestamp()));
        let trusted = saved.is_some();
        let identity = if let Some(saved) = saved {
            saved
        } else {
            let mut private = [0; 32];
            let mut secret = [0; 32];
            getrandom::fill(&mut private).map_err(|_| RemoteError::Relay)?;
            getrandom::fill(&mut secret).map_err(|_| RemoteError::Relay)?;
            DeviceTrust {
                room,
                relay: default_relay_url(),
                private,
                secret,
                last_activity: chrono::Utc::now().timestamp(),
            }
        };
        self.start_record(db, identity, trusted, generation).await
    }

    /// Creates an empty Remote manager.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[cfg(test)]
    async fn start_with_url(
        &self,
        db: Arc<Mutex<Database>>,
        relay_url: String,
    ) -> Result<PairingStatus, RemoteError> {
        let generation = self.generation.fetch_add(1, Ordering::AcqRel) + 1;
        if !relay_url.starts_with("wss://")
            && !relay_url.starts_with("ws://127.0.0.1:")
            && !relay_url.starts_with("ws://localhost:")
        {
            return Err(RemoteError::NotConfigured);
        }
        if relay_url.contains(['?', '#', '&']) || !relay_url.ends_with("/relay") {
            return Err(RemoteError::NotConfigured);
        }
        let mut room_bytes = [0; 16];
        let mut private = [0; 32];
        getrandom::fill(&mut room_bytes).map_err(|_| RemoteError::Relay)?;
        getrandom::fill(&mut private).map_err(|_| RemoteError::Relay)?;
        let id = room_bytes
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let mut secret = [0; 32];
        getrandom::fill(&mut secret).map_err(|_| RemoteError::Relay)?;
        {
            let _gate = self.persistence.lock().await;
            clear_trust_at(self.trust_path()).await?;
        }
        self.start_record(
            db,
            DeviceTrust {
                room: id,
                relay: relay_url,
                private,
                secret,
                last_activity: chrono::Utc::now().timestamp(),
            },
            false,
            generation,
        )
        .await
    }

    /// Restores unexpired locally protected device trust after a daemon restart.
    pub async fn restore(&self, db: Arc<Mutex<Database>>) -> Result<(), RemoteError> {
        let generation = self.generation.load(Ordering::Acquire);
        let path = self.trust_path();
        let record = tokio::task::spawn_blocking(move || {
            std::fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<DeviceTrust>(&bytes).ok())
                .and_then(|record| drop_retired_relay(&path, record))
        })
        .await
        .map_err(|_| RemoteError::Persistence)?;
        if record
            .as_ref()
            .is_some_and(|record| !record.valid(chrono::Utc::now().timestamp()))
        {
            // A pairing that has not connected within the trust window is forgotten.
            let _gate = self.persistence.lock().await;
            clear_trust_at(self.trust_path()).await?;
            return Ok(());
        }
        if let Some(record) = record {
            if !valid_relay(&record.relay) || record.room.len() != 32 {
                return Err(RemoteError::NotConfigured);
            }
            loop {
                if generation != self.generation.load(Ordering::Acquire)
                    || self.current.lock().await.is_some()
                    || !record.valid(chrono::Utc::now().timestamp())
                {
                    break;
                }
                if self
                    .start_record(db.clone(), record.clone(), true, generation)
                    .await
                    .is_ok()
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
            }
        }
        Ok(())
    }

    async fn start_record(
        &self,
        db: Arc<Mutex<Database>>,
        identity: DeviceTrust,
        trusted: bool,
        generation: u64,
    ) -> Result<PairingStatus, RemoteError> {
        let id = identity.room.clone();
        let relay_url = identity.relay.clone();
        let private = identity.private;
        if !valid_relay(&relay_url) || id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(RemoteError::NotConfigured);
        }
        let url = desktop_url(&relay_url, &id);
        let (socket, _) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            tokio_tungstenite::connect_async(&url),
        )
        .await
        .map_err(|_| RemoteError::Relay)?
        .map_err(|_| RemoteError::Relay)?;
        let (outgoing, receiver) = mpsc::channel(64);
        let (bulk, bulk_receiver) = mpsc::channel(32);
        let (cancel, canceled) = watch::channel(false);
        let keys = RemoteKeyPair::from_private(private);
        let room = Arc::new(Room {
            id,
            public_key: keys.public_key_hex(),
            relay_url,
            expires_at: chrono::Utc::now() + chrono::Duration::minutes(5),
            keys,
            discovery_changed: self.discovery_changed.clone(),
            channel: Mutex::new(None),
            local_confirmed: AtomicBool::new(false),
            phone_confirmed: AtomicBool::new(false),
            connected: AtomicBool::new(true),
            outgoing,
            bulk,
            cancel,
            trusted: Mutex::new(trusted.then(|| identity.clone())),
            identity,
            generation: self.generation.clone(),
            expected_generation: generation,
            persistence: self.persistence.clone(),
            trust_path: self.trust_path(),
            enrollment_key: self.enrollment_key.clone(),
            controller: self.controller.clone(),
        });
        let mut current = self.current.lock().await;
        if generation != self.generation.load(Ordering::Acquire) {
            return Err(RemoteError::NotPaired);
        }
        let previous = current.replace(room.clone());
        drop(current);
        if let Some(previous) = previous {
            let _ = previous.cancel.send(true);
        }
        self.discovery_changed.notify_one();
        let status = room.status().await;
        tokio::spawn(run_room(
            room,
            db,
            socket,
            receiver,
            bulk_receiver,
            canceled,
        ));
        Ok(status)
    }

    /// Returns the current room and verification code without exposing private key material.
    pub async fn status(&self) -> PairingStatus {
        match self.current.lock().await.clone() {
            Some(room) => room.status().await,
            None => PairingStatus {
                remembered: false,
                trust_expires_at: None,
                enabled: false,
                paired: false,
                room_id: None,
                public_key: None,
                relay_url: None,
                expires_at: None,
            },
        }
    }

    /// Whether a remembered phone could answer right now: some room is trusted and the
    /// desktop is connected to the relay (the phone itself may not have opened the page).
    pub(crate) async fn reachable(&self) -> bool {
        self.reachable_room_only().await || self.devices.any_reachable().await
    }

    pub(crate) async fn reachable_room_only(&self) -> bool {
        let room = self.current.lock().await.clone();
        match room {
            Some(room) => room.is_reachable().await,
            None => false,
        }
    }

    /// Wakes metadata publication when the public pairing offer changes.
    pub(crate) async fn discovery_changed(&self) {
        self.discovery_changed.notified().await;
    }

    /// Closes the room and destroys its ephemeral key material.
    pub async fn revoke(&self) -> Result<bool, RemoteError> {
        self.generation.fetch_add(1, Ordering::AcqRel);
        let previous = self.current.lock().await.take();
        self.discovery_changed.notify_one();
        if let Some(room) = previous.as_ref() {
            let _ = room.cancel.send(true);
        }
        let _gate = self.persistence.lock().await;
        clear_trust_at(self.trust_path()).await?;
        Ok(previous.is_some())
    }

    pub(crate) async fn suspend(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        if let Some(room) = self.current.lock().await.take() {
            let _ = room.cancel.send(true);
        }
        // Wait for any earlier write before a replacement manager reads this credential.
        let _gate = self.persistence.lock().await;
    }
}

impl Room {
    async fn is_reachable(&self) -> bool {
        self.connected.load(Ordering::Acquire)
            && self
                .trusted
                .lock()
                .await
                .as_ref()
                .is_some_and(|trust| trust.valid(chrono::Utc::now().timestamp()))
    }

    async fn establish_trust(&self) -> Result<(), RemoteError> {
        let mut trusted = self.trusted.lock().await;
        let _gate = self.persistence.lock().await;
        if self.generation.load(Ordering::Acquire) != self.expected_generation {
            return Err(RemoteError::NotPaired);
        }
        if self.local_confirmed.load(Ordering::Acquire)
            && self.phone_confirmed.load(Ordering::Acquire)
            && trusted.is_none()
        {
            let mut trust = self.identity.clone();
            trust.last_activity = chrono::Utc::now().timestamp();
            let saved = trust.clone();
            let path = self.trust_path.clone();
            tokio::task::spawn_blocking(move || saved.save_at(&path))
                .await
                .map_err(|_| RemoteError::Persistence)??;
            *trusted = Some(trust.clone());
            self.outgoing.send(json!({"type":"trusted","secret":crate::remote_trust::hex(&trust.secret),"expires_at":null})).await.map_err(|_|RemoteError::Relay)?;
        }
        Ok(())
    }

    async fn activity(&self) {
        let mut trusted = self.trusted.lock().await;
        let _gate = self.persistence.lock().await;
        if self.generation.load(Ordering::Acquire) != self.expected_generation {
            return;
        }
        if let Some(trust) = trusted.as_mut() {
            let now = chrono::Utc::now().timestamp();
            if trust.valid(now) && now - trust.last_activity >= 60 {
                trust.last_activity = now;
                let saved = trust.clone();
                let path = self.trust_path.clone();
                let _ = tokio::task::spawn_blocking(move || saved.save_at(&path)).await;
            }
        }
    }
    /// Notes that the paired device connected, so its trust does not lapse while it is in use.
    async fn device_connected(&self) {
        self.activity().await;
        if let Some(controller) = self.controller.upgrade() {
            controller.device_connected(&self.id).await;
        }
        // Device lists show it as connected at once.
        crate::changes::notify(crate::changes::DEVICES, Vec::new());
    }

    async fn status(&self) -> PairingStatus {
        let trusted = self.trusted.lock().await;
        let trusted = trusted
            .as_ref()
            .filter(|trust| trust.valid(chrono::Utc::now().timestamp()));
        let remembered = trusted.is_some();
        let connected = self.connected.load(Ordering::Acquire);
        PairingStatus {
            remembered,
            trust_expires_at: None,
            enabled: connected || remembered,
            paired: connected
                && remembered
                && self.local_confirmed.load(Ordering::Acquire)
                && self.phone_confirmed.load(Ordering::Acquire),
            room_id: Some(self.id.clone()),
            public_key: Some(self.public_key.clone()),
            relay_url: Some(self.relay_url.clone()),
            expires_at: Some(self.expires_at.to_rfc3339()),
        }
    }
}

struct ConnectionGuard(Arc<Room>);

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.connected.store(false, Ordering::Release);
        self.0.discovery_changed.notify_one();
    }
}

async fn run_room(
    room: Arc<Room>,
    db: Arc<Mutex<Database>>,
    mut socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    mut outgoing: mpsc::Receiver<Value>,
    mut bulk: mpsc::Receiver<Value>,
    mut canceled: watch::Receiver<bool>,
) {
    let _connection = ConnectionGuard(room.clone());
    let mut backoff_secs = 1u64;
    loop {
        let connected_at = tokio::time::Instant::now();
        let mut open = Some(socket);
        while let Some(socket) = open {
            while outgoing.try_recv().is_ok() {}
            while bulk.try_recv().is_ok() {}
            *room.channel.lock().await = None;
            room.local_confirmed.store(false, Ordering::Release);
            room.phone_confirmed.store(false, Ordering::Release);
            room.connected.store(true, Ordering::Release);
            room.discovery_changed.notify_one();
            open =
                run_connection(&room, &db, socket, &mut outgoing, &mut bulk, &mut canceled).await;
        }
        // A phone that came back may be waiting for this computer already.
        if connected_at.elapsed() >= std::time::Duration::from_secs(10) {
            backoff_secs = 0;
        }
        room.connected.store(false, Ordering::Release);
        room.discovery_changed.notify_one();
        if *canceled.borrow()
            || !room
                .trusted
                .lock()
                .await
                .as_ref()
                .is_some_and(|trust| trust.valid(chrono::Utc::now().timestamp()))
        {
            break;
        }
        loop {
            tokio::select! {
                _=canceled.changed()=>return,
                _=tokio::time::sleep(std::time::Duration::from_secs(backoff_secs))=>{}
            }
            backoff_secs = backoff_secs.max(1);
            let url = desktop_url(&room.relay_url, &room.id);
            if let Ok(Ok((next, _))) = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                tokio_tungstenite::connect_async(&url),
            )
            .await
            {
                socket = next;
                break;
            }
            backoff_secs = (backoff_secs * 2).min(30);
            if !room
                .trusted
                .lock()
                .await
                .as_ref()
                .is_some_and(|trust| trust.valid(chrono::Utc::now().timestamp()))
            {
                return;
            }
        }
    }
}

/// Relay that Gnomcode 1.x paired through. Noyce 2.0 moved to `relay.noyce.dev` and the web app no
/// longer allows the old host, so a pairing saved against it can never reconnect.
const RETIRED_RELAY: &str = "wss://gnomcode-remote-relay.fly.dev/";

/// Forgets a saved pairing made through the retired relay, so the next pairing starts fresh on the
/// current one. Phones pair again once; the web app explains why.
fn drop_retired_relay(path: &std::path::Path, record: DeviceTrust) -> Option<DeviceTrust> {
    if !record.relay.starts_with(RETIRED_RELAY) {
        return Some(record);
    }
    let _ = std::fs::remove_file(path);
    None
}

/// What a relay tells the desktop when its phone is gone, and what the desktop answers once it has
/// let go of it. Until then the relay passes nothing of the desktop's on to the next phone.
pub(crate) const PHONE_LEFT: &str = "left";

/// `stays` says this desktop understands [`PHONE_LEFT`], so the relay need not disconnect it.
pub(crate) fn desktop_url(relay: &str, room: &str) -> String {
    format!(
        "{}/{room}?role=desktop&stays=1",
        relay.trim_end_matches('/')
    )
}

fn valid_relay(value: &str) -> bool {
    (value.starts_with("wss://")
        || value.starts_with("ws://127.0.0.1:")
        || value.starts_with("ws://localhost:"))
        && value.ends_with("/relay")
        && !value.contains(['?', '#', '&'])
}

pub(crate) async fn clear_trust_at(path: std::path::PathBuf) -> Result<(), RemoteError> {
    tokio::task::spawn_blocking(move || match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(RemoteError::Persistence),
    })
    .await
    .map_err(|_| RemoteError::Persistence)?
}

/// Keeps the key a paired phone made for its notifications.
pub(crate) async fn save_push_key(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    device: String,
) -> Value {
    let word = |key: &str| request[key].as_str().unwrap_or_default().to_owned();
    let (kid, key) = (word("kid"), word("key"));
    let is_hex = crate::account_devices::is_hex;
    if !is_hex(&kid, 32) || !is_hex(&key, 64) {
        return json!({"type":"error","request_type":"push_key","message":"That is no notification key."});
    }
    let key = noyce_store::PushKey { device, kid, key };
    match crate::automation::store(db, move |db| db.save_push_key(key)).await {
        Ok(()) => json!({"type":"push_key"}),
        Err(message) => json!({"type":"error","request_type":"push_key","message":message}),
    }
}

/// Serves one phone. Gives the connection back when the relay kept it and only the phone is gone.
async fn run_connection(
    room: &Arc<Room>,
    db: &Arc<Mutex<Database>>,
    socket: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
    outgoing: &mut mpsc::Receiver<Value>,
    bulk: &mut mpsc::Receiver<Value>,
    canceled: &mut watch::Receiver<bool>,
) -> Option<
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>,
> {
    let (mut writer, mut reader) = socket.split();
    let terminal_input = Arc::new(Mutex::new(
        crate::remote_terminal::TerminalInputRouter::new(),
    ));
    let controller = room.controller.clone();
    let handler_db = Arc::clone(db);
    let own_key = Arc::new(room.keys.public_key_hex());
    let device: Arc<str> = room.id.as_str().into();
    let handler: crate::remote_lane::Handler = Arc::new(move |value: Value| {
        let db = Arc::clone(&handler_db);
        let router = Arc::clone(&terminal_input);
        let controller = controller.clone();
        let own_key = Arc::clone(&own_key);
        let device = Arc::clone(&device);
        Box::pin(async move {
            let kind = value
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            #[cfg(test)]
            if kind == "test_slow" {
                tokio::time::sleep(std::time::Duration::from_secs(5)).await;
                return json!({"type":"test_slow_done"});
            }
            if kind == "terminal_input"
                && let Some(refusal) = remote_scope_refusal(&db, &value).await
            {
                return refusal;
            }
            if kind == "terminal_input" {
                let queued = crate::remote_terminal::enqueue_input(&router, &db, &value).await;
                return match queued {
                    Ok((id, req_id, rx)) => match rx.await {
                        Ok(Ok(())) => {
                            json!({"type":"terminal_input_ack","session_id":id,"request_id":req_id})
                        }
                        _ => {
                            json!({"type":"error","request_type":"terminal_input","message":"Terminal input was not accepted. Reconnect and check the agent."})
                        }
                    },
                    Err(err) => err,
                };
            }
            if kind == "devices" {
                return match controller.upgrade() {
                    Some(controller) => controller.command(value).await,
                    None => {
                        json!({"type":"error","message":"Update your desktop to manage devices."})
                    }
                };
            }
            if kind == "push_key" {
                return save_push_key(&db, &value, device.to_string()).await;
            }
            if kind == "jake_peer" {
                return crate::jake::answer(&db, &value, &own_key).await;
            }
            if kind == "jake_devices" {
                // Remote let this device in: that says it is signed in, nothing about Jake's key.
                let far = crate::jake::devices::Asked::Far;
                return crate::jake::devices::command(&db, &value, far).await;
            }
            if kind == "jake" {
                // Once he is in the account, only what is sealed with his key is answered.
                return crate::jake::sealed::command(&db, value, &device).await;
            }
            if let Some(refusal) = remote_device_refusal(&value) {
                return refusal;
            }
            dispatch_with_origin(&db, value, CommandOrigin::Remote).await
        })
    });
    let mut lane = crate::remote_lane::Lane::new(
        handler,
        crate::remote_lane::Replies {
            priority: room.outgoing.clone(),
            bulk: room.bulk.clone(),
        },
    );
    let mut resume_context = String::new();
    let mut upload_buffer = String::new();
    let mut upload_started: Option<std::time::Instant> = None;
    let mut timer = tokio::time::interval(std::time::Duration::from_secs(10));
    // Change notices for this device: lists on the phone update the moment the desktop changes.
    let mut changes = crate::changes::subscribe();
    let mut notices = crate::changes::NoticeBatcher::default();
    let mut terminal_subs = crate::remote_terminal::TerminalSubscriptions::new();
    let (prepared_tx, mut prepared_rx) = mpsc::unbounded_channel();
    let mut streak = 0u32;
    let mut heartbeat_ticks = 0u8;
    loop {
        tokio::select! {
            _ = canceled.changed() => break,
            _ = lane.settle() => {}
            Some((prepared, token, request_type, request_id)) = prepared_rx.recv() => {
                let mut response = crate::remote_terminal::install_subscription(&mut terminal_subs, prepared, token, room.outgoing.clone());
                if response.get("type").and_then(Value::as_str) == Some("error") { response["request_type"] = request_type; }
                if let Some(id) = request_id { response["request_id"] = id; }
                crate::remote_lane::send_detached(&room.outgoing, response);
            }
            changed = changes.recv() => {
                // Only a trusted, confirmed link hears about changes; it never carries the data itself.
                if !(room.local_confirmed.load(Ordering::Acquire) && room.phone_confirmed.load(Ordering::Acquire)) { continue; }
                let now = tokio::time::Instant::now();
                match changed {
                    Ok(change) => notices.push(change, now),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => notices.lagged(now),
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => continue,
                }
            }
            _ = async { match notices.due() { Some(due) => tokio::time::sleep_until(due).await, None => std::future::pending().await } } => {
                let Some(notice) = notices.take() else { continue; };
                let Ok(parts) = chunk_response(&notice) else { continue; };
                for part in parts {
                    let Ok(data) = serde_json::to_vec(&part) else { break; };
                    let frame = {
                        let mut guard = room.channel.lock().await;
                        guard.as_mut().and_then(|channel| channel.seal(&data).ok())
                    };
                    let Some(frame) = frame else { break; };
                    let Ok(bytes) = serde_json::to_vec(&frame) else { break; };
                    if writer.send(Message::Binary(bytes.into())).await.is_err() { return None; }
                }
            }
            _ = timer.tick() => {
                if upload_started.is_some_and(|start| start.elapsed().as_secs() > 90) { break; }
                heartbeat_ticks = heartbeat_ticks.wrapping_add(1);
                if heartbeat_ticks.is_multiple_of(3)
                    && writer.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    return None;
                }
                let trusted=room.trusted.lock().await;
                if trusted.as_ref().is_some_and(|trust|!trust.valid(chrono::Utc::now().timestamp())) {break;}
                if trusted.is_none() && chrono::Utc::now() > room.expires_at
                    && !(room.local_confirmed.load(Ordering::Acquire)
                        && room.phone_confirmed.load(Ordering::Acquire)) { break; }
            }
            outbound = crate::remote_lane::next_outbound(outgoing, bulk, &mut streak) => {
                let Some(outbound) = outbound else { break; };
                // Only a phone that proved who it is gets answers: one of these may have been asked
                // for by the phone before it.
                let proven = room.local_confirmed.load(Ordering::Acquire) && room.phone_confirmed.load(Ordering::Acquire);
                if !proven && outbound["type"] != "resume_rejected" { continue; }
                let Ok(parts) = chunk_response(&outbound) else { break; };
                for part in parts {
                    let Ok(data) = serde_json::to_vec(&part) else { return None; };
                    let frame = {
                        let mut guard = room.channel.lock().await;
                        match guard.as_mut().and_then(|channel| channel.seal(&data).ok()) {
                            Some(frame) => frame,
                            None => return None,
                        }
                    };
                    let Ok(bytes) = serde_json::to_vec(&frame) else { return None; };
                    if writer.send(Message::Binary(bytes.into())).await.is_err() { return None; }
                }
            }
            inbound = reader.next() => {
                // Control frames (a relay's keep-alive ping, a pong) are not part of the protocol and must
                // never end the link; the websocket layer answers pings by itself.
                let bytes = match inbound {
                    Some(Ok(Message::Binary(bytes))) => bytes,
                    Some(Ok(Message::Text(text))) if text.as_str() == PHONE_LEFT => {
                        if writer.send(Message::Text(PHONE_LEFT.into())).await.is_err() { break; }
                        return reader.reunite(writer).ok();
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_))) => continue,
                    _ => break,
                };
                if bytes.len() > 65536 { break; }
                if room.channel.lock().await.is_some()
                    && let Some(hello) = serde_json::from_slice::<Value>(&bytes)
                        .ok()
                        .filter(|v| v.get("type").and_then(Value::as_str) == Some("hello"))
                {
                    let key = hello.get("public_key").and_then(Value::as_str).unwrap_or("");
                    // The same phone repeating its hello was already answered.
                    if key.is_empty() || resume_context.ends_with(&format!(":{key}")) { continue; }
                    // A phone that came back (after a lock, with a new session key) starts over. The old
                    // session is dropped and the new one must prove trust again before any command.
                    *room.channel.lock().await = None;
                    room.local_confirmed.store(false, Ordering::Release);
                    room.phone_confirmed.store(false, Ordering::Release);
                }
                if room.channel.lock().await.is_none() {
                    let Ok(value) = serde_json::from_slice::<Value>(&bytes) else { break; };
                    if value.get("type").and_then(Value::as_str) != Some("hello") { break; }
                    let Some(public) = value.get("public_key").and_then(Value::as_str) else { break; };
                    let public_hex=public.to_owned();
                    if room.trusted.lock().await.is_none() && room.enrollment_key.as_ref().is_some_and(|key|key!=&public_hex) {break;}
                    let Ok(public) = RemoteKeyPair::parse_public_hex(public) else { break; };
                    let mut nonce=[0;16];if getrandom::fill(&mut nonce).is_err(){break;}
                    let nonce=crate::remote_trust::hex(&nonce);
                    let context=format!("{}:{nonce}",room.id);
                    resume_context=format!("{context}:{public_hex}");
                    let Ok(channel) = RemoteChannel::new(&room.keys, public, &context, PeerRole::Desktop) else { break; };
                    *room.channel.lock().await = Some(channel);
                    let challenge=json!({"type":"challenge","nonce":nonce});
                    let Ok(bytes)=serde_json::to_vec(&challenge) else {break;};
                    if writer.send(Message::Binary(bytes.into())).await.is_err(){break;}
                    continue;
                }
                let Ok(frame) = serde_json::from_slice::<EncryptedRemoteFrame>(&bytes) else { break; };
                let plaintext = {
                    let mut guard = room.channel.lock().await;
                    match guard.as_mut().and_then(|channel| channel.open(&frame).ok()) {
                        Some(data) => data,
                        None => break,
                    }
                };
                let Ok(value) = serde_json::from_slice::<Value>(&plaintext) else { break; };
                if room.generation.load(Ordering::Acquire)!=room.expected_generation {break;}
                if value.get("type").and_then(Value::as_str)==Some("enroll") {
                    if room.enrollment_key.is_none() || room.trusted.lock().await.is_some() {break;}
                    room.local_confirmed.store(true,Ordering::Release);
                    room.phone_confirmed.store(true,Ordering::Release);
                    if room.establish_trust().await.is_err(){break;}
                    room.device_connected().await;
                    continue;
                }
                if value.get("type").and_then(Value::as_str)==Some("resume") {
                    let trusted=room.trusted.lock().await;
                    if !trusted.as_ref().is_some_and(|trust|trust.valid(chrono::Utc::now().timestamp()) && trust.verify(&resume_context,value.get("proof").and_then(Value::as_str).unwrap_or(""))) {drop(trusted);crate::remote_lane::send_detached(&room.outgoing,json!({"type":"resume_rejected"}));continue;}
                    drop(trusted);
                    room.local_confirmed.store(true,Ordering::Release);room.phone_confirmed.store(true,Ordering::Release);room.discovery_changed.notify_one();
                    room.device_connected().await;
                    crate::remote_lane::send_detached(&room.outgoing,json!({"type":"resumed"}));continue;
                }
                if !(room.local_confirmed.load(Ordering::Acquire)
                    && room.phone_confirmed.load(Ordering::Acquire)) { break; }
                if !room.trusted.lock().await.as_ref().is_some_and(|trust|trust.valid(chrono::Utc::now().timestamp())) {break;}
                let value = if value.get("type").and_then(Value::as_str) == Some("upload_chunk") {
                    upload_started.get_or_insert_with(std::time::Instant::now);
                    room.activity().await;
                    match assemble_upload_chunk(&mut upload_buffer, &value) {
                        Ok(Some(request)) => { upload_started = None; request }
                        Ok(None) => continue,
                        Err(()) => break,
                    }
                } else {
                    if !upload_buffer.is_empty() { break; }
                    value
                };
                let request_type = value.get("type").cloned().unwrap_or(Value::Null);
                // Echoed back on the reply so the client can match it to this exact request. Two
                // requests of one type about one chat (two files open in the editor) are otherwise
                // told apart only by arrival order, which the concurrent reads below do not keep.
                let request_id = value.get("request_id").filter(|id| id.is_string()).cloned();
                if request_type.as_str()==Some("interrupt") {room.activity().await;}
                if matches!(request_type.as_str(),Some("terminal_screen"|"terminal_input"|"terminal_subscribe"|"terminal_unsubscribe"|"activity"|"prompt"|"go_back"|"go_back_undo"|"launch"|"switch"|"workspaces"|"schedule"|"cancel_schedule"|"requeue_message"|"dismiss_message"|"send_now" | "send_all"|"resume_on_reset"|"approval"|"repo_files"|"repo_file"|"read_document"|"read_media"|"save_repo_file"|"workspace_terminal"|"close_workspace_terminal"|"changes"|"artifacts"|"upload_attachment"|"quick_actions"|"continue_here"|"worktree_status"|"worktree_merge"|"worktree_discard"|"worktree_open_pr"|"worktree_archive"|"worktree_recover"|"git_pr_status"|"git_stage"|"git_unstage"|"git_commit"|"git_push"|"git_sync"|"git_branches" | "git_switch_branch"|"git_open_pr"|"git_stashes"|"git_stash_apply"|"git_stash_pop"|"git_stash_drop"|"git_log"|"git_commit_diff"|"git_file_diff"|"git_apply_selection"|"git_discard_file"|"git_pull"|"git_amend"|"git_force_push_preview"|"git_force_push"|"git_repo_state"|"git_conflict_details"|"git_continue"|"git_abort"|"git_write_commit_message"|"git_merge_pr"|"git_approve_pr"|"git_ready_pr"|"git_unapprove_pr"|"worktree_ports"|"worktree_move"|"approvals"|"trust_folder"|"profiles"|"save_profile"|"delete_profile"|"unified_profiles"|"unified_profile_save"|"unified_profile_delete"|"unified_profile_activate"|"unified_profile_resolve"|"unified_profile_agent_enabled"|"unified_profile_agent_unlink"|"tasks"|"task_preview"|"task_start_worktree"|"orchestration_list"|"orchestration_add"|"orchestration_create"|"orchestration_run"|"orchestration_cancel"|"orchestration_cleanup"|"orchestration_worker_update"|"remote_design_start"|"remote_design_status"|"remote_design_frame"|"remote_design_input"|"remote_design_revoke"|"playwright_status"|"playwright_configure"|"playwright_run"|"playwright_cancel"|"android_devices"|"android_action"|"ios_simulators"|"ios_action"|"desktop_stop"|"host_capabilities"|"host_readiness"|"set_profile_secret"|"host_repo_map_get"|"host_repo_map_set"|"host_affinity_get"|"host_affinity_set"|"byovm_auto_clone_set"|"preflight_agent"|"resolve_or_clone_repo"|"ssh_targets"|"ssh_target_save"|"ssh_target_delete"|"ssh_tunnel_open"|"ssh_tunnel_close"|"ssh_probe"|"ssh_clone"|"ssh_always_on_plan"|"ssh_always_on_setup"|"ssh_always_on_finish_signin"|"ssh_always_on_status"|"ssh_always_on_teardown"|"cloud_env_list"|"cloud_env_preview"|"cloud_env_provision"|"cloud_env_reconcile"|"cloud_env_teardown"|"plugin_list"|"plugin_preview"|"plugin_install"|"plugin_toggle"|"plugin_remove"|"plugin_rollback"|"automation_jobs_list"|"automation_job_create"|"automation_job_update"|"automation_job_pause"|"automation_job_cancel"|"automation_job_trigger"|"spending_limit_resume"|"chat_queue_list"|"chat_queue_add"|"chat_queue_update"|"chat_queue_delete"|"bot_connectors_list"|"bot_connector_save"|"bot_connector_delete"|"bot_defaults_save"|"bot_ingest_event"|"bot_task_action"|"bot_lease_status"|"bot_take_over"|"bot_memory_get"|"bot_memory_save"|"bot_memory_clear"|"bot_memory_export"|"bot_memory_delete"|"dictation_status"|"dictation_configure"|"dictation_transcribe")) {room.activity().await;}
                if request_type.as_str()==Some("activity") {continue;}
                // The subscribe and unsubscribe handlers below own connection state and answer at once.
                // Every other request goes to the lane: it runs on its own task, so nothing here
                // ever waits on a slow request (see `remote_lane`).
                if request_type.as_str() == Some("terminal_subscribe") {
                    let wanted = value.get("session_id").and_then(Value::as_str).map(str::trim).unwrap_or_default();
                    if terminal_subs.at_capacity(wanted) {
                        let mut response = json!({"type":"error","request_type":request_type,"message":"Too many terminals are open on this phone. Close one and try again."});
                        if let Some(id) = request_id { response["request_id"] = id; }
                        crate::remote_lane::send_detached(&room.outgoing, response);
                        continue;
                    }
                    // Host lookup and connecting run off the loop; the result comes back through
                    // `prepared_rx` and is installed there.
                    let database = Arc::clone(db);
                    let token = value
                        .get("session_id")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|id| !id.is_empty())
                        .map_or(0, |id| terminal_subs.begin(id));
                    let ready = prepared_tx.clone();
                    tokio::spawn(async move {
                        let prepared = match remote_scope_refusal(&database, &value).await {
                            Some(reply) => crate::remote_terminal::PreparedSubscribe {
                                reply,
                                stream: None,
                                session: value.get("session_id").and_then(Value::as_str).map(|id| id.trim().to_owned()),
                            },
                            None => crate::remote_terminal::prepare_subscribe(&database, &value).await,
                        };
                        let _ = ready.send((prepared, token, request_type, request_id));
                    });
                    continue;
                }
                if request_type.as_str() == Some("terminal_unsubscribe") {
                    let mut response =
                        crate::remote_terminal::unsubscribe(&mut terminal_subs, &value);
                    if response.get("type").and_then(Value::as_str) == Some("error") {
                        response["request_type"] = request_type;
                    }
                    if let Some(id) = request_id {
                        response["request_id"] = id;
                    }
                    crate::remote_lane::send_detached(&room.outgoing, response);
                    continue;
                }
                lane.submit(value);
            }
        }
    }
    let _ = writer.send(Message::Close(None)).await;
    None
}

// Only authenticated attachment requests may use the bounded, connection-local accumulator.
fn assemble_upload_chunk(buffer: &mut String, part: &Value) -> Result<Option<Value>, ()> {
    let data = part.get("data").and_then(Value::as_str).ok_or(())?;
    let last = part.get("final").and_then(Value::as_bool).ok_or(())?;
    if data.is_empty() || buffer.len().saturating_add(data.len()) > 22 * 1024 * 1024 {
        return Err(());
    }
    buffer.push_str(data);
    if !last {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(&std::mem::take(buffer)).map_err(|_| ())?;
    let kind = value.get("type").and_then(Value::as_str);
    // A file for Jake comes sealed with his key, inside a request to him.
    let to_jake = kind == Some("jake") && value["op"] == "sealed";
    if !to_jake && !matches!(kind, Some("upload_attachment" | "jake_peer")) {
        return Err(());
    }
    Ok(Some(value))
}

pub(crate) fn chunk_response(value: &Value) -> Result<Vec<Value>, serde_json::Error> {
    let encoded = serde_json::to_string(value)?;
    let mut parts = Vec::new();
    let mut start = 0;
    while start < encoded.len() {
        let mut end = (start + 12_000).min(encoded.len());
        while !encoded.is_char_boundary(end) {
            end -= 1;
        }
        parts
            .push(json!({"type":"chunk","data":&encoded[start..end],"final":end == encoded.len()}));
        start = end;
    }
    Ok(parts)
}

/// Why the chat's hosted agent last ended, and whether Noyce restarted it; `exit` is null
/// when none was recorded, or while a host Noyce did not restart runs the chat.
async fn agent_exit(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let id = request["session_id"].as_str().unwrap_or("").to_owned();
    // Listing hosts, the host lookup (which runs Git) and reading the exit file all block, so
    // they run on the blocking pool instead of stalling the async runtime.
    let database = Arc::clone(db);
    let lookup = id.clone();
    let exit = tokio::task::spawn_blocking(move || {
        let hosted = noyce_pty::list_active_sessions();
        let guard = database.blocking_lock();
        agent_exit_info(&guard, &lookup, &hosted, noyce_pty::read_exit_info)
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "reading the agent exit reason failed");
        None
    });
    json!({"type": "agent_exit", "session_id": id, "exit": exit})
}

/// The recorded end of the chat's latest host, hidden while a host Noyce did not restart
/// runs the chat. After an automatic restart the new host runs and the chat still says why.
fn agent_exit_info(
    db: &Database,
    id: &str,
    hosted: &[noyce_pty::SessionRecord],
    read_exit: impl FnOnce(&str) -> Option<noyce_pty::ExitInfo>,
) -> Option<noyce_pty::ExitInfo> {
    let sessions = binding_sessions(db, &[id], hosted).unwrap_or_default();
    let running = conversation_host(db, id, &sessions, hosted)
        .ok()
        .flatten()
        .is_some();
    let host = db
        .conversation_target(id)
        .ok()
        .flatten()
        .map_or_else(|| id.to_owned(), |(host, _, _)| host);
    read_exit(&host).filter(|exit| !running || exit.resumed)
}

/// The newest step shown in a hosted agent's terminal, in plain words, for the working line.
async fn agent_activity(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let id = request["session_id"].as_str().unwrap_or("");
    let hosted = noyce_pty::list_active_sessions();
    let (host, replies) = {
        let guard = db.lock().await;
        let sessions = binding_sessions(&guard, &[id], &hosted).unwrap_or_default();
        let host = conversation_host(&guard, id, &sessions, &hosted)
            .ok()
            .flatten()
            .cloned();
        (host, newest_replies(&guard, id))
    };
    let replies: Vec<&str> = replies.iter().map(String::as_str).collect();
    let text = match host {
        Some(host) => noyce_pty::terminal_output(&host, Some(u64::MAX), None, None)
            .await
            .ok()
            .and_then(|out| {
                out["screen"].as_str().and_then(|screen| {
                    noyce_core::chat_meta::activity_from_screen(screen, &replies)
                })
            }),
        None => None,
    };
    json!({"type": "agent_activity", "session_id": id, "text": text})
}

/// The agent's messages since the person last wrote: its reply to the latest turn.
fn newest_replies(db: &Database, id: &str) -> Vec<String> {
    conversation_chat_readonly(db, id, id, Some(20), None)
        .unwrap_or_default()
        .into_iter()
        .rev()
        .take_while(|event| event.role != noyce_core::ChatRole::User)
        .filter(|event| event.role == noyce_core::ChatRole::Assistant)
        .map(|event| event.content)
        .collect()
}

/// Workspace shells of a chat: open one (`fresh` for another tab), list them, or close one.
async fn workspace_terminal_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 256)
    else {
        return json!({"type": "error", "message": "Choose a chat."});
    };
    // A chat on an SSH target: its shells run in its folder on that host.
    if let Some(reply) = crate::ssh_host::terminal_command(db, id, request).await {
        return reply;
    }
    let shells = |list: Vec<noyce_pty::SessionRecord>| {
        list.into_iter().map(|r| r.session_id).collect::<Vec<_>>()
    };
    match request["type"].as_str() {
        Some("workspace_terminal") => {
            let fresh = request["fresh"].as_bool().unwrap_or(false);
            let shell = request["shell"]
                .as_str()
                .filter(|shell| !shell.is_empty() && shell.len() <= 128);
            match crate::api::ensure_workspace_terminal(db, id, fresh, shell).await {
                Ok(record) => {
                    json!({"type": "workspace_terminal", "session_id": id, "terminal_id": record.session_id})
                }
                Err((_, message)) => json!({"type": "error", "message": message}),
            }
        }
        Some("terminal_shells") => match crate::api::terminal_shell_choices(db, id).await {
            Ok(mut choices) => {
                choices["type"] = json!("terminal_shells");
                choices["session_id"] = json!(id);
                choices
            }
            Err((_, message)) => json!({"type": "error", "message": message}),
        },
        Some("terminal_shell_default") => {
            let shell = request["shell"].as_str().unwrap_or("");
            match crate::api::set_terminal_shell_default(db, id, shell).await {
                Ok(()) => {
                    json!({"type": "terminal_shell_default", "session_id": id, "shell": shell})
                }
                Err((_, message)) => json!({"type": "error", "message": message}),
            }
        }
        Some("workspace_terminals") => match crate::api::list_workspace_terminals(db, id).await {
            Ok(list) => {
                json!({"type": "workspace_terminals", "session_id": id, "terminals": shells(list)})
            }
            Err((_, message)) => json!({"type": "error", "message": message}),
        },
        _ => {
            let terminal = request["terminal_id"].as_str().unwrap_or("");
            let owned = crate::api::list_workspace_terminals(db, id)
                .await
                .map(|list| list.iter().any(|r| r.session_id == terminal))
                .unwrap_or(false);
            if !owned {
                return json!({"type": "error", "message": "That terminal is not open in this chat."});
            }
            match noyce_pty::stop_session(terminal).await {
                Ok(()) => {
                    json!({"type": "close_workspace_terminal_ack", "session_id": id, "terminal_id": terminal})
                }
                Err(_) => json!({"type": "error", "message": "The terminal could not be closed."}),
            }
        }
    }
}

async fn remote_terminal(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(id) = request
        .get("session_id")
        .and_then(Value::as_str)
        .filter(|id| !id.is_empty() && id.len() <= 128)
    else {
        return json!({"type":"error","message":"Choose a hosted agent terminal."});
    };
    let hosted = noyce_pty::list_active_sessions();
    let host = {
        let guard = db.lock().await;
        let sessions = binding_sessions(&guard, &[id], &hosted).unwrap_or_default();
        conversation_host(&guard, id, &sessions, &hosted)
            .ok()
            .flatten()
            .cloned()
    };
    // A chat's workspace shell is addressed by its own id; agent terminals by the chat.
    let host = host.or_else(|| {
        hosted
            .iter()
            .find(|h| {
                h.session_id == id
                    && (h.agent == "generic-cli"
                        || (h.agent == "terminal" && id.starts_with("workspace-terminal-")))
            })
            .cloned()
    });
    let Some(host) = host.filter(|host| {
        matches!(
            host.agent.as_str(),
            "claude-code"
                | "claude"
                | "codex"
                | "antigravity"
                | "agy"
                | "acp"
                | "terminal"
                | "generic-cli"
        )
    }) else {
        return json!({"type":"error","message":crate::remote_terminal::no_terminal_message(id)});
    };
    if request["type"] == "terminal_input" {
        let Some(input) = request
            .get("text")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty() && text.len() <= 4096)
        else {
            return json!({"type":"error","message":"Terminal input must be 1-4096 bytes."});
        };
        let request_id = request.get("request_id").and_then(Value::as_str);
        return match noyce_pty::send_input_with_id(&host, input.as_bytes(), request_id).await {
            Ok(()) => {
                json!({"type":"terminal_input_ack","session_id":id,"request_id":request["request_id"]})
            }
            Err(_) => {
                json!({"type":"error","message":"Terminal input was not accepted. Reconnect and check the agent."})
            }
        };
    }
    match noyce_pty::terminal_output(
        &host,
        request["after"].as_u64(),
        request["cols"].as_u64().and_then(|n| u16::try_from(n).ok()),
        request["rows"].as_u64().and_then(|n| u16::try_from(n).ok()),
    )
    .await
    {
        Ok(output) => {
            json!({"type":"terminal_screen","session_id":id,"terminal_data":output["data"],"cursor":output["cursor"],"reset":output["reset"],"cols":output["cols"],"rows":output["rows"]})
        }
        Err(_) => {
            json!({"type":"error","message":"Native terminal unavailable. Protocol-mode agents use conversation controls; open a native CLI session for an interactive terminal."})
        }
    }
}

/// One saved diff review comment: its anchor, its text, and optional review state.
fn valid_review_comment(item: &Value) -> bool {
    let text_list = |key: &str| {
        item.get(key).is_none_or(|lines| {
            lines
                .as_array()
                .is_some_and(|lines| lines.len() <= 5 && lines.iter().all(Value::is_string))
        })
    };
    [
        "id",
        "file",
        "side",
        "hunkFingerprint",
        "baseRevision",
        "body",
        "createdAt",
    ]
    .iter()
    .all(|key| item[*key].as_str().is_some_and(|value| !value.is_empty()))
        && matches!(item["side"].as_str(), Some("old" | "new"))
        && item["line"].as_u64().is_some_and(|line| {
            line > 0
                && item
                    .get("endLine")
                    .is_none_or(|end| end.as_u64().is_some_and(|end| end >= line))
        })
        && item.get("quote").is_none_or(Value::is_string)
        && item.get("resolved").is_none_or(Value::is_boolean)
        && item
            .get("sentAt")
            .is_none_or(|at| at.as_str().is_some_and(|at| !at.is_empty()))
        && text_list("before")
        && text_list("after")
        && item.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                matches!(
                    key.as_str(),
                    "id" | "file"
                        | "side"
                        | "hunkFingerprint"
                        | "baseRevision"
                        | "body"
                        | "createdAt"
                        | "line"
                        | "endLine"
                        | "quote"
                        | "resolved"
                        | "sentAt"
                        | "before"
                        | "after"
                )
            })
        })
}

async fn review_drafts(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let failure = |message: &str| json!({"type": "error", "message": message});
    let Some(session) = request["session_id"]
        .as_str()
        .filter(|id| !id.is_empty() && id.len() <= 256)
    else {
        return failure("Review comments need a session ID. Reopen the session to try again.");
    };
    let db = db.lock().await;
    if let Some(comments) = request.get("comments") {
        let expected = &request["expected"];
        let valid = comments
            .as_array()
            .is_some_and(|items| items.len() <= 100 && items.iter().all(valid_review_comment));
        if !valid || !expected.is_array() || comments.to_string().len() > 256 * 1024 {
            return failure(
                "The review could not be saved because it exceeds the comment limits or has an invalid line. Delete resolved comments, use fewer or shorter comments, or select the line again.",
            );
        }
        match db.replace_review_drafts(session, expected, comments) {
            Ok(true) => {}
            Ok(false) => {
                return failure(
                    "Review drafts changed in another view. Reopen the diff to load the latest drafts.",
                );
            }
            Err(_) => {
                return failure(
                    "The local store could not save review comments. Check available disk space and retry.",
                );
            }
        }
    }
    match db.review_drafts(session) {
        Ok(comments) => {
            json!({"type": "review_drafts", "session_id": session, "comments": comments})
        }
        Err(_) => {
            failure("The local store could not read review comments. Reopen the session and retry.")
        }
    }
}

#[cfg(test)]
#[tokio::test]
async fn review_drafts_command_rejects_invalid_drafts() {
    let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
    let result = dispatch(
        &db,
        json!({"type":"review_drafts","session_id":"one","comments":[{"line":0}],"expected":[]}),
    )
    .await;
    assert_eq!(result["type"], "error");
    let result = dispatch(&db, json!({"type":"review_drafts","session_id":"one"})).await;
    assert_eq!(result["comments"], json!([]));

    // Resolve state, send time and anchor context round-trip; unknown or malformed fields do not.
    let comment = json!({
        "id": "c1", "file": "src/a.ts", "side": "new", "line": 4, "endLine": 5,
        "hunkFingerprint": "abcd1234", "baseRevision": "rev", "body": "Rename this",
        "createdAt": "2026-12-04T00:00:00Z", "quote": "let a = 1;\nlet b = 2;",
        "before": ["fn main() {"], "after": ["}"], "resolved": true, "sentAt": "2026-12-04T01:00:00Z",
    });
    let saved = dispatch(
        &db,
        json!({"type":"review_drafts","session_id":"one","comments":[comment.clone()],"expected":[]}),
    )
    .await;
    assert_eq!(saved["comments"], json!([comment.clone()]), "{saved}");
    let reloaded = dispatch(&db, json!({"type":"review_drafts","session_id":"one"})).await;
    assert_eq!(reloaded["comments"][0]["resolved"], true);
    assert_eq!(reloaded["comments"][0]["before"], json!(["fn main() {"]));
    for bad in [
        json!({"resolved": "yes"}),
        json!({"sentAt": ""}),
        json!({"before": "not a list"}),
        json!({"after": [1]}),
        json!({"after": ["1", "2", "3", "4", "5", "6"]}),
        json!({"extra": true}),
    ] {
        let mut item = comment.clone();
        for (key, value) in bad.as_object().expect("object") {
            item[key] = value.clone();
        }
        let result = dispatch(
            &db,
            json!({"type":"review_drafts","session_id":"one","comments":[item],"expected":[comment.clone()]}),
        )
        .await;
        assert_eq!(result["type"], "error", "{bad} should be rejected");
    }
}

/// D5: paired phones may see devices and take screenshots, never change device state.
/// Returns an error reply when a remote client sends a state-changing device command.
fn remote_device_refusal(request: &Value) -> Option<Value> {
    let kind = request.get("type").and_then(Value::as_str)?;
    let action = request.get("action").and_then(Value::as_str).unwrap_or("");
    let allowed = match kind {
        "android_devices" | "ios_simulators" | "device_binding" | "device_readiness" => true,
        "android_action" | "ios_action" | "device_agent" => {
            matches!(action, "screenshot")
                || (kind == "device_agent" && matches!(action, "list" | "status"))
        }
        "device_bind" | "device_stop_agent" => false,
        _ => return None,
    };
    if allowed {
        None
    } else {
        Some(json!({
            "type": "error",
            "message": "Remote devices can view the device screen only. Use Noyce on the computer to control it.",
        }))
    }
}

/// Distinguishes commands sent by the local console from commands sent by paired Remote clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommandOrigin {
    Local,
    Remote,
}

/// One command as a task of its own.
pub(crate) fn boxed_request(
    db: Arc<Mutex<Database>>,
    request: Value,
    origin: CommandOrigin,
) -> futures_util::future::BoxFuture<'static, Value> {
    Box::pin(async move { dispatch_request(&db, request, origin).await })
}

/// [`dispatch_request`] through [`on_heap`], with its type named: a command can run another one.
fn request_on_heap(
    db: &Arc<Mutex<Database>>,
    request: Value,
    origin: CommandOrigin,
) -> futures_util::future::BoxFuture<'_, Value> {
    on_heap(move || dispatch_request(db, request, origin))
}

/// A future made here and not in the caller: until it is moved to the heap it takes its full size
/// on the stack, and [`dispatch_request`] would keep that room for each command it knows.
#[inline(never)]
fn on_heap<'a, F: Future + Send + 'a>(
    make: impl FnOnce() -> F,
) -> futures_util::future::BoxFuture<'a, F::Output> {
    Box::pin(make())
}

/// Answers one command and, when it changed something, announces that to every open view
/// (desktop windows and paired devices) so their lists update at once.
pub(crate) async fn dispatch(db: &Arc<Mutex<Database>>, request: Value) -> Value {
    dispatch_with_origin(db, request, CommandOrigin::Local).await
}

/// Answers one command with explicit origin (`Local` vs `Remote`) and emits change notices.
pub(crate) async fn dispatch_with_origin(
    db: &Arc<Mutex<Database>>,
    request: Value,
    origin: CommandOrigin,
) -> Value {
    let kind = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if origin == CommandOrigin::Remote
        && let Some(refusal) = remote_scope_refusal(db, &request).await
    {
        return refusal;
    }
    let deleted = crate::changes::command_deleted(&request);
    let topics = crate::changes::request_topics(&kind, &request);
    let opens_terminal = matches!(
        kind.as_str(),
        "workspace_terminal" | "ssh_machine_terminal" | "agent_terminal"
    );
    let asked = opens_terminal.then(|| request.clone());
    let id = crate::receipts::id_of(&kind, &request).map(str::to_owned);
    let mut response = match id {
        Some(id) => crate::receipts::command(db, &kind, &id, request, origin).await,
        None => request_on_heap(db, request, origin).await,
    };
    if response.get("type").and_then(Value::as_str) != Some("error") {
        crate::changes::notify(topics, deleted);
    }
    if let Some(asked) = asked {
        crate::remote_scope::remember_terminal(&asked, &response);
    }
    if origin == CommandOrigin::Remote && crate::remote_scope::needs_remote_filter(&kind) {
        let his = crate::jake::sealed::came_sealed();
        response = crate::reads::read(db, move |guard| {
            crate::remote_scope::filter_remote_reply_for(guard, &mut response, his);
            response
        })
        .await
        .unwrap_or_else(|| json!({"type":"error","request_type":kind,"message":"Could not check which chats your phone may show. Try again."}));
    }
    response
}

/// Refuses a Remote request about a chat that is not shared, or that names a folder outside the
/// known projects (see `remote_scope::remote_refusal`). A folder on an SSH machine or in WSL is
/// then also checked by its real path there (`remote_scope::machine_link_refusal`).
async fn remote_scope_refusal(db: &Arc<Mutex<Database>>, request: &Value) -> Option<Value> {
    let asked = request.clone();
    // Read here: the check runs on another thread, which does not know who asked.
    let his = crate::jake::sealed::came_sealed();
    let checked = crate::reads::read(db, move |guard| {
        crate::remote_scope::remote_refusal_for(guard, &asked, his)
            .ok_or_else(|| crate::remote_scope::machine_folders(guard, &asked))
    })
    .await;
    match checked {
        None => Some(
            json!({"type":"error","message":"Could not check which chats your phone may show. Try again."}),
        ),
        Some(Ok(refusal)) => Some(refusal),
        Some(Err(folders)) if folders.is_empty() => None,
        Some(Err(folders)) => {
            let kind = request
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default();
            crate::remote_scope::machine_link_refusal(kind, folders).await
        }
    }
}

async fn dispatch_request(
    db: &Arc<Mutex<Database>>,
    request: Value,
    origin: CommandOrigin,
) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("terminal_screen" | "terminal_input") => remote_terminal(db, &request).await,
        Some("generic_clis") => {
            // `origin: "wsl:<distro>"` lists the ones installed in that running distro.
            let distro = request
                .get("origin")
                .and_then(Value::as_str)
                .and_then(|origin| origin.strip_prefix("wsl:"))
                .map(str::to_owned);
            let clis = tokio::task::spawn_blocking(move || match distro {
                Some(distro) => noyce_pty::discover_generic_clis_in(
                    &noyce_platform::wsl::agent_clis(&distro, false).unwrap_or_default(),
                ),
                None => noyce_pty::discover_generic_clis(),
            })
            .await
            .unwrap_or_default();
            let profiles: Vec<Value> = db
                .lock()
                .await
                .generic_cli_profiles()
                .unwrap_or_default()
                .into_iter()
                .filter_map(|row| {
                    let id = row["id"].as_str()?;
                    let name = row["name"].as_str().unwrap_or(id);
                    Some(json!({ "id": id, "name": name }))
                })
                .collect();
            json!({ "type": "generic_clis", "clis": clis, "profiles": profiles })
        }
        Some("chat_image") => crate::chat_images::remote_command(db, &request).await,
        Some("chat_controls" | "chat_compact") => crate::chat_controls::command(db, &request).await,
        Some("export_chat") => crate::chat_export::remote_command(db, &request).await,
        Some("chat_find") => crate::chat_find::find(db, &request).await,
        Some("chat_copies") => crate::api::chat_copies(db, &request).await,
        Some("chat") if request.get("from").is_some_and(Value::is_string) => {
            crate::chat_find::page(db, &request).await
        }
        Some("side_chat_plan" | "side_chat_link" | "side_chat_info") => {
            crate::side_chat::remote_command(db, &request).await
        }
        Some("agent_graph" | "agent_graph_session") => {
            crate::agent_graph::remote_command(db, &request).await
        }
        Some("chat_state" | "chat_handoff" | "chat_state_mark") => {
            crate::chat_state::command(db, &request).await
        }
        Some(
            "chat_turns" | "turn_diff" | "chat_version" | "go_back_look" | "go_back"
            | "go_back_undo",
        ) => on_heap(|| crate::go_back::command(db, &request)).await,
        Some("agent_activity") => agent_activity(db, &request).await,
        Some("message_being_written") => crate::writing::command(db, &request).await,
        Some("agent_exit") => agent_exit(db, &request).await,
        Some(kind) if crate::agent_terminal::handles(kind) => {
            crate::agent_terminal::command(&request).await
        }
        Some("switch_target") => {
            let current = request["current"].as_str().unwrap_or("").to_owned();
            let db = db.lock().await;
            let (agent, model) = crate::api::switch_target(&db, &current);
            let picks = db.get_fallback_models().unwrap_or_default();
            json!({"type": "switch_target", "agent": agent, "model": model, "models": picks})
        }
        Some(
            "workspace_terminal"
            | "workspace_terminals"
            | "close_workspace_terminal"
            | "terminal_shells"
            | "terminal_shell_default",
        ) => workspace_terminal_command(db, &request).await,
        Some("notification_settings") => {
            crate::automation::notification_preferences(db, &request).await
        }
        Some("chat_effort") => {
            let _control = crate::CONVERSATION_CONTROL.lock().await;
            let (Some(id), Some(agent), Some(model)) = (
                request["session_id"].as_str(),
                request["agent"].as_str(),
                request["model"].as_str(),
            ) else {
                return json!({"type":"error","message":"Choose a conversation and model."});
            };
            let effort = request.get("effort");
            if let Some(value) = effort.filter(|value| !value.is_null()) {
                let Some(value) = value.as_str() else {
                    return json!({"type":"error","message":"Choose a supported thinking effort."});
                };
                // Checked against the catalog where the chat runs (a WSL distro has its own).
                let repo = db
                    .lock()
                    .await
                    .conversation_launch(id)
                    .ok()
                    .flatten()
                    .map(|launch| launch.repo);
                if !crate::api::allows_effort(agent, Some(model), repo.as_deref(), value).await {
                    return json!({"type":"error","message":noyce_core::effort::unsupported_message(agent, value, noyce_core::effort::EffortPlace::Chat)});
                }
            }
            let db = db.lock().await;
            let Some(launch) = db.conversation_launch(id).ok().flatten() else {
                return json!({"type":"error","message":"Continue this chat in Noyce first."});
            };
            let shown = db.shown_model(id, None).ok().flatten();
            if launch.agent != agent
                || shown.as_deref() != Some(model)
                || db
                    .hidden_conversations()
                    .map_or(true, |hidden| hidden.contains(id))
            {
                return json!({"type":"error","message":"This chat or model changed. Reload and try again."});
            }
            let result = match effort {
                Some(value) => db.change_chat_effort(id, agent, model, value.as_str()),
                None => Ok(()),
            }
            .and_then(|()| db.chat_effort(id, agent, model));
            match result {
                Ok(value) => json!({"type":"chat_effort_ack","session_id":id,"effort":value}),
                Err(_) => {
                    json!({"type":"error","message":"Could not save thinking effort. Try again."})
                }
            }
        }
        Some("chat_presentation") => {
            let _control = crate::CONVERSATION_CONTROL.lock().await;
            let Some(id) = request["session_id"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 128)
            else {
                return json!({"type":"error","message":"Invalid conversation."});
            };
            // Delete works the same from every device: a running agent is stopped first, and
            // a chat already deleted (a second press, another device) is simply done.
            if request["action"].as_str() == Some("delete") {
                let delete_everywhere = request["delete_everywhere"].as_bool().unwrap_or(false);
                return match crate::api::delete_conversation_with_options(db, id, delete_everywhere)
                    .await
                {
                    Ok(()) => json!({"type":"chat_presentation_ack","session_id":id}),
                    Err(_) => json!({"type":"error","message":crate::api::DELETE_FAILED}),
                };
            }
            let db = db.lock().await;
            let known = db.session_exists(id).unwrap_or(false)
                || db.conversation_launch(id).ok().flatten().is_some();
            if !known
                || db
                    .hidden_conversations()
                    .map_or(true, |hidden| hidden.contains(id))
            {
                return json!({"type":"error","message":"Conversation was not found."});
            }
            if let Some(done) = crate::tidy::act(&db, id, &request) {
                return match done {
                    Ok(()) => json!({"type":"chat_presentation_ack","session_id":id}),
                    Err(message) => json!({"type":"error","message":message}),
                };
            }
            let result = match request["action"].as_str() {
                Some("rename") => {
                    let title = request["title"].as_str().unwrap_or_default().trim();
                    if title.is_empty()
                        || title.chars().count() > 120
                        || title.chars().any(char::is_control)
                    {
                        return json!({"type":"error","message":"Enter a chat title of 1 to 120 characters on one line."});
                    }
                    db.rename_chat(id, &noyce_core::redact::redact_chat_content(title))
                }
                Some("archive") => db.archive_chat(id, true),
                Some("restore") => db.archive_chat(id, false),
                _ => return json!({"type":"error","message":"Unsupported chat action."}),
            };
            match result {
                Ok(()) => json!({"type":"chat_presentation_ack","session_id":id}),
                Err(_) => {
                    json!({"type":"error","message":"Could not update this chat. Try again."})
                }
            }
        }
        Some("remote_toggle_get") => {
            let db = db.lock().await;
            crate::remote_scope::status_json(&db)
        }
        Some("remote_toggle_set") => {
            let db = db.lock().await;
            match crate::remote_scope::apply_update(&db, &request) {
                Ok(status) => status,
                Err(message) => json!({"type": "error", "message": message}),
            }
        }
        Some("set_chat_remote") => {
            let Some(id) = request
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 128 && !s.chars().any(char::is_control))
            else {
                return json!({"type":"error","message":"Invalid conversation."});
            };
            let Some(exposed) = request
                .get("remote_exposed")
                .or_else(|| request.get("exposed"))
                .and_then(Value::as_bool)
            else {
                return json!({"type":"error","message":"Provide boolean remote_exposed."});
            };
            let db = db.lock().await;
            let root = db.conversation_id(id).unwrap_or_else(|_| id.to_owned());
            if exposed && db.jake_chats().is_ok_and(|his| his.contains(&root)) {
                return json!({"type":"error","message":"The conversation with Jake is yours alone and cannot be shared."});
            }
            let known = db.session_exists(id).unwrap_or(false)
                || db.session_exists(&root).unwrap_or(false)
                || db.conversation_launch(&root).ok().flatten().is_some();
            if !known
                || db
                    .hidden_conversations()
                    .is_ok_and(|hidden| hidden.contains(id) || hidden.contains(&root))
            {
                return json!({"type":"error","message":"Conversation was not found."});
            }
            match db.set_conversation_remote_exposed(&root, exposed) {
                Ok(()) => {
                    json!({"type":"chat_remote_ack","session_id":root,"remote_exposed":exposed})
                }
                Err(_) => {
                    json!({"type":"error","message":"Could not update this chat. Try again."})
                }
            }
        }
        Some("models") => {
            if request.get("refresh").and_then(Value::as_bool) == Some(true) {
                crate::model_catalog::forget(request.get("origin").and_then(Value::as_str));
            }
            let origin = request.get("origin").and_then(Value::as_str);
            let mut providers = crate::model_catalog::discover_for(origin).await;
            // Asked before a profile filters the list, as the local catalog does.
            let agent_found = crate::model_catalog::agent_found(origin, &providers).await;
            let profile_id = request
                .get("profile_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let include_disabled = request
                .get("include_disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(pid) = profile_id {
                let profile = db.lock().await.get_profile(pid).ok().flatten();
                if let Some(profile) = profile
                    && !include_disabled
                {
                    providers.retain(|provider| {
                        let canonical = noyce_core::canonical_profile_agent(&provider.agent)
                            .unwrap_or(provider.agent.as_str());
                        profile.agent_config(canonical).enabled
                    });
                }
                json!({"type":"models","profile_id":pid,"providers":providers,"agent_found":agent_found})
            } else {
                json!({"type":"models","providers":providers,"agent_found":agent_found})
            }
        }
        // Limits for every provider, not just the open conversation's: the console reads these
        // from the local API, which a Remote client cannot reach.
        Some("provider_usage") => {
            let now = chrono::Utc::now();
            let profile_id = request
                .get("profile_id")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let include_disabled = request
                .get("include_disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let overviews = crate::reads::read(db, move |guard| {
                crate::api::providers::provider_usage_overviews_for_profile(
                    guard,
                    now,
                    profile_id.as_deref(),
                    include_disabled,
                )
            })
            .await
            .unwrap_or_else(|| Err("Usage task failed.".to_owned()));
            match overviews {
                Ok(providers) => json!({"type":"provider_usage","providers":providers}),
                Err(message) => json!({
                    "type":"provider_usage",
                    "providers":[],
                    "message": message
                }),
            }
        }
        // OS media controls (footer player) are desktop only: a phone or browser must not play,
        // skip or read what the desktop is playing.
        // Jake looks around on a machine from the person's own computer; a phone asks him.
        Some("ssh_folders") if origin == CommandOrigin::Remote => {
            json!({"type":"error","message":crate::remote_scope::UNKNOWN_FOLDER})
        }
        Some("media") if origin == CommandOrigin::Remote => json!({
            "type": "error",
            "message": "Media controls work only in Noyce on your desktop."
        }),
        Some("insights") => {
            let range = request
                .get("range")
                .and_then(Value::as_str)
                .unwrap_or("30d");
            if !["today", "7d", "30d", "month", "all"].contains(&range) {
                return json!({"type":"error","message":"Choose today, 7d, 30d, month or all."});
            }
            let (asked, days) = (range.to_owned(), request["days"] == true);
            let from = request["from"].as_str().map(str::to_owned);
            if from
                .as_ref()
                .is_some_and(|at| chrono::DateTime::parse_from_rfc3339(at).is_err())
            {
                return json!({"type":"error","message":"`from` is not a time."});
            }
            let read = crate::reads::read(db, move |guard| {
                let mut reply = crate::sync::remote_insights(guard, &asked, from.as_deref())?;
                if days {
                    reply["days"] = json!(guard.usage_days()?);
                }
                Ok::<_, noyce_store::Error>(reply)
            });
            match read.await {
                // Only a person asks for all computers; they ask each other for their own.
                Some(Ok(reply)) if request["everywhere"] == true => {
                    let only = request["computer"].as_str();
                    crate::insights::everywhere(db, reply, range, only).await
                }
                Some(Ok(reply)) => reply,
                _ => {
                    json!({"type":"error","message":"Could not read usage on this computer. Try again."})
                }
            }
        }
        // OS media controls (footer player). Track names go to the console only, never to logs.
        Some("media") => {
            let player = request["player"]
                .as_str()
                .filter(|p| !p.is_empty())
                .map(str::to_owned);
            let action = match request["action"].as_str() {
                None | Some("status") => None,
                Some("play_pause") => Some(noyce_platform::media::Action::PlayPause),
                Some("next") => Some(noyce_platform::media::Action::Next),
                Some("previous") => Some(noyce_platform::media::Action::Previous),
                Some("seek") => match request["position"].as_f64() {
                    Some(at) => Some(noyce_platform::media::Action::Seek(at)),
                    None => return json!({"type":"error","message":"Choose a point in the track."}),
                },
                Some("shuffle") => Some(noyce_platform::media::Action::Shuffle(
                    request["on"].as_bool().unwrap_or(false),
                )),
                Some("repeat") => match request["mode"]
                    .as_str()
                    .and_then(noyce_platform::media::Repeat::parse)
                {
                    Some(mode) => Some(noyce_platform::media::Action::Repeat(mode)),
                    None => return json!({"type":"error","message":"Unknown repeat setting."}),
                },
                Some(_) => return json!({"type":"error","message":"Unsupported media action."}),
            };
            let outcome = tokio::task::spawn_blocking(move || match action {
                Some(action) => {
                    noyce_platform::media::control(player.as_deref(), action).map(|()| None)
                }
                None => Ok(Some(noyce_platform::media::status(player.as_deref()))),
            })
            .await;
            match outcome {
                Ok(Err(noyce_platform::media::MediaError::Unsupported)) => {
                    json!({"type":"error","message":"Media controls are not available on this computer."})
                }
                Ok(Err(_)) => {
                    json!({"type":"error","message":"The player did not respond. Open it and try again."})
                }
                Ok(Ok(Some(status))) => json!({"type":"media","status":status.to_json()}),
                Ok(Ok(None)) => json!({"type":"media"}),
                Err(_) => json!({"type":"error","message":"Could not read the media controls."}),
            }
        }
        // "Run in" picker on the phone (ADR 0060): registry plus running list, never boots.
        Some("wsl_distros") => {
            let distros = tokio::task::spawn_blocking(|| {
                let running = noyce_platform::wsl::running_distros();
                noyce_platform::wsl::registered_distros()
                    .into_iter()
                    .map(|name| {
                        let up = running.iter().any(|r| r.eq_ignore_ascii_case(&name));
                        json!({"name": name, "label": noyce_core::wsl::distro_label(&name), "running": up})
                    })
                    .collect::<Vec<Value>>()
            })
            .await
            .unwrap_or_default();
            json!({"type":"wsl_distros","distros":distros})
        }
        // Where a folder picked by browsing, typed, or named by an old link lives, so the new
        // chat's place follows it. Reads only the text, never the disk.
        Some("folder_create") => crate::folders::create(db, &request).await,
        Some("folder_place") => {
            let folder = request
                .get("folder")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if folder.trim().is_empty()
                || folder.len() > 4096
                || folder.chars().any(char::is_control)
            {
                return json!({"type":"error","message":"Choose a folder, or type its full path."});
            }
            let distro = request.get("distro").and_then(Value::as_str);
            let (folder, place) = noyce_core::place::Place::of_picked(folder, distro);
            json!({"type":"folder_place","folder":folder,"place":place})
        }
        // The new-chat folder list, each folder with the place it runs in (this computer, a WSL
        // distro or a saved SSH machine), the same list the desktop reads.
        Some("projects") => {
            match crate::reads::read(db, |guard| {
                crate::ssh_remote::projects_with_machines(guard, "all", None, None)
            })
            .await
            {
                Some(Ok(projects)) => json!({"type":"projects","projects":projects}),
                _ => json!({"type":"error","message":"Could not load projects."}),
            }
        }
        Some("workspaces") => {
            let path = request
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if path
                .as_ref()
                .is_some_and(|path| path.len() > 4096 || path.chars().any(char::is_control))
            {
                return json!({"type":"error","message":"Invalid workspace path"});
            }
            // A phone browses only inside known projects (the path was checked before this):
            // its starting list is the projects themselves, and it is never offered a way up
            // or a drive outside them.
            let known = if origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode() {
                let Some(known) = crate::reads::read(db, |guard| {
                    let projects = guard.list_projects().unwrap_or_default();
                    (crate::remote_scope::known_folders(guard), projects)
                })
                .await
                else {
                    return json!({"type":"error","message":"Could not read your projects. Try again."});
                };
                Some(known)
            } else {
                None
            };
            if path.is_none()
                && let Some((_, projects)) = &known
            {
                let mut folders: Vec<Value> = projects
                    .iter()
                    .filter(|p| !p.repo_root.trim().is_empty())
                    .map(|p| json!({"path": p.repo_root, "name": p.name}))
                    .collect();
                folders.sort_by_key(|f| f["name"].as_str().unwrap_or("").to_lowercase());
                folders.dedup_by(|a, b| a["path"] == b["path"]);
                return json!({"type":"workspaces","path":"","parent":null,"roots":[],"folders":folders,"truncated":false});
            }
            let known = known.map(|(known, _)| known);
            match tokio::task::spawn_blocking(move || {
                noyce_platform::workspaces::browse(path.as_deref()).map(|listing| {
                    let display = noyce_platform::workspaces::display_path;
                    let (parent, roots) =
                        match &known {
                            Some(known) => (
                                listing.parent.as_deref().map(display).filter(|parent| {
                                    crate::remote_scope::folder_known(known, parent)
                                }),
                                Vec::new(),
                            ),
                            None => (
                                listing.parent.as_deref().map(display),
                                listing.roots.iter().map(|path| display(path)).collect(),
                            ),
                        };
                    (listing, parent, roots)
                })
            })
            .await
            {
                Ok(Ok((listing, parent, roots))) => {
                    let display = noyce_platform::workspaces::display_path;
                    json!({"type":"workspaces","path":display(&listing.path),"parent":parent,"roots":roots,"folders":listing.folders.iter().map(|path| json!({"path":display(path),"name":path.file_name().unwrap_or_default().to_string_lossy()})).collect::<Vec<_>>(),"truncated":listing.truncated})
                }
                _ => {
                    json!({"type":"error","message":"Cannot open that desktop folder. Choose another folder or enter its path."})
                }
            }
        }
        Some("sessions") => {
            let since = request.get("since").and_then(Value::as_str);
            let cursor = crate::changes::current_cursor();
            let delta = since.and_then(crate::changes::sessions_delta_since);
            if let Some((changed_ids, deleted_ids)) = &delta
                && changed_ids.is_empty()
            {
                return json!({"type":"sessions","sessions":[],"deleted":deleted_ids,"cursor":cursor,"delta":true});
            }
            let read_page = |after_sync: bool| {
                let delta = delta.clone();
                let cursor = cursor.clone();
                let request = request.clone();
                crate::reads::read(db, move |guard| {
                    let sessions = guard.list_active_sessions(usize::MAX)?;
                    let hosted = noyce_pty::list_active_sessions();
                    if !after_sync && needs_conversation_binding_sync(guard, &sessions, &hosted) {
                        return Ok::<_, noyce_store::Error>(None);
                    }
                    build_sessions_page(
                        guard,
                        &sessions,
                        &hosted,
                        &request,
                        delta.as_ref(),
                        &cursor,
                        origin,
                    )
                    .map(Some)
                })
            };
            let key = format!(
                "{:p}|{origin:?}|{}",
                Arc::as_ptr(db),
                json!(
                    [
                        "since",
                        "page",
                        "limit",
                        "search",
                        "agent",
                        "project",
                        "status",
                        "source",
                        "include_subagents",
                        "own"
                    ]
                    .map(|field| &request[field])
                )
            );
            coalesced(key, async {
                let mut result = read_page(false).await;
                if matches!(result, Some(Ok(None))) && sync_bindings(db).await {
                    result = read_page(true).await;
                }
                match result {
                    Some(Ok(Some(page))) => page,
                    _ => json!({"type":"error","message":"Could not load conversations."}),
                }
            })
            .await
        }
        Some("launch") => {
            let Some(agent) = request.get("agent").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing agent"});
            };
            let is_profile = agent == "generic-cli"
                || agent.starts_with("cli:")
                || agent
                    .strip_prefix("generic-cli:")
                    .is_some_and(crate::api::generic_cli::is_preset);
            if !is_profile
                && !matches!(
                    agent,
                    "claude" | "claude-code" | "codex" | "antigravity" | "agy" | "opencode"
                )
                && !agent.starts_with("generic-cli:")
            {
                return json!({"type":"error","message":"Remote launch supports agent CLIs only"});
            }
            let Some(repo_path) = request.get("repo_path").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing repo_path"});
            };
            let model = request.get("model").and_then(Value::as_str);
            let repo = Path::new(repo_path);
            let worktree = request.get("worktree").and_then(Value::as_bool) == Some(true);
            if is_profile {
                let profile_id = agent
                    .strip_prefix("cli:")
                    .or_else(|| agent.strip_prefix("generic-cli:"))
                    .or_else(|| request.get("profile_id").and_then(Value::as_str))
                    .map(str::to_owned);
                let launch_req = crate::api::LaunchSessionRequest {
                    agent: "generic-cli".to_owned(),
                    repo_path: repo_path.to_owned(),
                    model: None,
                    effort: None,
                    worktree,
                    worktree_branch: request
                        .get("worktree_branch")
                        .and_then(Value::as_str)
                        .map(str::to_owned),
                    profile_id,
                    prepared: None,
                    keep_tree: false,
                };
                return match on_heap(|| {
                    crate::api::generic_cli::launch_with_db(db.clone(), launch_req)
                })
                .await
                {
                    Ok(response) => {
                        let ok = response.status().is_success();
                        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
                            .await
                            .unwrap_or_default();
                        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
                        if !ok {
                            let message = body["message"]
                                .as_str()
                                .unwrap_or("The CLI profile could not be started.");
                            return json!({"type":"error","message":message});
                        }
                        let mut ack = json!({
                            "type": "launch_ack",
                            "session_id": body["session_id"],
                        });
                        if let (Value::Object(dst), Value::Object(src)) = (&mut ack, &body) {
                            for key in ["worktree_branch", "worktree_path"] {
                                if let Some(value) = src.get(key) {
                                    dst.insert(key.to_owned(), value.clone());
                                }
                            }
                        }
                        ack
                    }
                    Err(_) => {
                        json!({"type":"error","message":"The CLI profile could not be started."})
                    }
                };
            }
            let model = match crate::model_catalog::launch_model(agent, model, repo_path).await {
                Ok(model) => model,
                Err(message) => return json!({"type":"error","message":message}),
            };
            let model = model.as_deref();
            let starting = match crate::wsl_launch::preflight(agent, repo, worktree).await {
                Ok(starting) => starting,
                Err(crate::wsl_launch::Refusal::BadFolder) => {
                    return json!({"type":"error","message":"Invalid workspace directory"});
                }
                Err(
                    crate::wsl_launch::Refusal::Missing(message)
                    | crate::wsl_launch::Refusal::Worktree(message),
                ) => {
                    return json!({"type":"error","message":message});
                }
            };
            let effort = request.get("effort").and_then(Value::as_str);
            if let Some(effort) = effort
                && !crate::api::allows_effort(agent, model, Some(repo_path), effort).await
            {
                return json!({"type":"error","message":noyce_core::effort::unsupported_message(agent, effort, noyce_core::effort::EffortPlace::Chat)});
            }
            let profile_id = request.get("profile_id").and_then(Value::as_str);
            let (bound_profile_id, env_overrides) = {
                let guard = db.lock().await;
                match crate::profiles::resolve_profile_env(&guard, agent, repo, profile_id) {
                    Ok(resolved) => resolved,
                    Err(message) => return json!({"type":"error","message":message}),
                }
            };
            let mut env_overrides = env_overrides;
            let session_id = format!("{}-{}", agent, crate::unique_id::unique_nanos());
            let isolated = match crate::worktree_api::prepare_launch(
                repo,
                &session_id,
                worktree,
                request.get("worktree_branch").and_then(Value::as_str),
            )
            .await
            {
                Ok(record) => record,
                Err(error) => return json!({"type":"error","message":error.to_string()}),
            };
            let cwd = isolated
                .as_ref()
                .map_or_else(|| repo.to_path_buf(), |record| record.cwd.clone().into());
            env_overrides.extend(crate::project_trust::unwatched_env(
                &session_id,
                agent,
                repo,
            ));
            match noyce_pty::launch_session_with_env(
                &session_id,
                agent,
                &cwd,
                model,
                effort,
                &env_overrides,
            )
            .await
            {
                Ok(record) => {
                    let db = db.lock().await;
                    let saved = db
                        .save_conversation_launch(
                            &record.session_id,
                            &record.agent,
                            &record.repo_path,
                            record.model.as_deref(),
                        )
                        .and_then(|()| {
                            if let (Some(model), Some(effort)) = (model, effort) {
                                db.save_chat_effort(
                                    &record.session_id,
                                    &record.agent,
                                    model,
                                    effort,
                                )?;
                            }
                            if let Some(pid) = bound_profile_id.as_deref() {
                                db.save_conversation_profile(&record.session_id, pid)?;
                            }
                            if origin == CommandOrigin::Remote || request["remote_exposed"] == true
                            {
                                db.set_conversation_remote_exposed(&record.session_id, true)?;
                            }
                            Ok(())
                        });
                    if saved.is_err() {
                        return json!({"type":"error","message":"Agent started but its conversation could not be saved. Check your laptop before retrying."});
                    }
                    let mut ack = json!({"type":"launch_ack","session_id":record.session_id,"agent":record.agent});
                    if let Some(pid) = bound_profile_id {
                        ack["profile_id"] = json!(pid);
                    }
                    crate::wsl_launch::annotate(&mut ack, repo, starting);
                    if let (Some(isolated), Some(fields)) = (&isolated, ack.as_object_mut())
                        && let Value::Object(extra) = crate::worktree_api::fields(isolated)
                    {
                        fields.extend(extra);
                    }
                    ack
                }
                Err(err) => {
                    if let Some(isolated) = &isolated {
                        crate::worktree_api::abort_launch(isolated).await;
                    }
                    json!({"type":"error","message":format!("Launch failed: {err}")})
                }
            }
        }
        Some("search") => {
            let raw_query = request.get("query").and_then(Value::as_str);
            let project = request.get("project").and_then(Value::as_str);
            let agent = request.get("agent").and_then(Value::as_str);
            let from = request.get("from").and_then(Value::as_str);
            let to = request.get("to").and_then(Value::as_str);
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let offset = request
                .get("offset")
                .and_then(Value::as_u64)
                .map(|v| v as usize);
            let (needle, mut filters) = match crate::api::validate_search_params(
                raw_query, project, agent, from, to, limit, offset,
            ) {
                Ok(valid) => valid,
                Err(message) => return json!({"type":"error","message":message}),
            };
            // A paired phone finds only what it may open: chats shared with Remote.
            filters.remote_exposed_only =
                origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode();
            let outcome = crate::reads::read(db, move |guard| {
                guard
                    .search_chat_messages(&needle, &filters)
                    .map(|page| (needle, page))
            })
            .await;
            match outcome {
                Some(Ok((needle, page))) => {
                    json!({
                        "type": "search",
                        "query": needle,
                        "hits": page.hits,
                        "total": page.total,
                        "has_more": page.has_more,
                        "indexing": page.indexing,
                    })
                }
                _ => json!({
                    "type": "error",
                    "message": "Could not search local chat history right now. Wait a moment and try again."
                }),
            }
        }
        Some("chat") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing session"});
            };
            if session_id.len() > 128 {
                return json!({"type":"error","message":"Invalid session"});
            }
            let before = request.get("before").and_then(Value::as_str);
            if before.is_some_and(|value| value.len() > 256) {
                return json!({"type":"error","message":"Invalid cursor"});
            }
            let since = request.get("since").and_then(Value::as_str);
            let after_turn = request.get("after_turn").and_then(Value::as_u64);
            let after_seq = request
                .get("after_seq")
                .and_then(Value::as_i64)
                .filter(|seq| *seq >= 0);
            // Who went back in the chat since has messages to forget: all of it, not what is new.
            let after_seq = match after_seq {
                Some(seq) if crate::go_back::since(db, session_id, seq).await => None,
                same => same,
            };
            let cursor = crate::changes::current_cursor();
            if before.is_none()
                && after_seq.is_none()
                && let Some(since_rev) = since.and_then(crate::changes::parse_cursor)
                && since_rev >= crate::changes::current_revision()
            {
                return json!({"type":"chat","session_id":session_id,"before":before,"events":[],"deleted":[],"cursor":cursor,"delta":true});
            }
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(200)
                .min(1500);
            let session_owned = session_id.to_owned();
            let before_owned = before.map(str::to_owned);
            let since_owned = since.map(str::to_owned);
            let cursor_owned = cursor.clone();
            let result = crate::reads::read(db, move |db| {
                let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
                let hosted = noyce_pty::list_active_sessions();
                let native_id = conversation_session_id(&session_owned, &sessions, &hosted);
                if conversation_chat_needs_sync(db, &session_owned, &native_id, &sessions, &hosted)
                {
                    return Ok::<_, noyce_store::Error>(None);
                }
                if before_owned.is_none()
                    && let Some(seq) = after_seq
                {
                    let rows = conversation_chat_after_seq_readonly(
                        db,
                        &session_owned,
                        &native_id,
                        seq,
                        (limit as usize).saturating_add(1),
                    )?;
                    // Only serve an incremental delta when every event since `after_seq` fits in
                    // `limit`; otherwise fall through to the newest `limit` page so stale clients
                    // jump straight to the latest messages instead of crawling forward chunk by chunk.
                    if rows.len() <= limit as usize {
                        let (events, last_seq) = clean_and_serialize_chat_events(rows, Some(seq));
                        return Ok(Some(json!({
                            "type": "chat",
                            "session_id": session_owned,
                            "before": Value::Null,
                            "events": events,
                            "deleted": [],
                            "cursor": cursor_owned,
                            "delta": true,
                            "after_seq": seq,
                            "last_seq": last_seq,
                        })));
                    }
                }
                let rows = conversation_chat_with_seq_readonly(
                    db,
                    &session_owned,
                    &native_id,
                    Some(limit as usize),
                    before_owned.as_deref(),
                )?;
                let raw_len = rows.len();
                let last_seq = rows.iter().map(|(seq, _)| *seq).max();
                let mut seq_by_id = std::collections::HashMap::with_capacity(rows.len());
                let mut raw_events = Vec::with_capacity(rows.len());
                for (seq, ev) in rows {
                    seq_by_id.insert((ev.session_id.clone(), ev.event_id.clone()), seq);
                    raw_events.push(ev);
                }
                let mut events = noyce_adapters::codex::clean_stored_conversation(
                    noyce_adapters::antigravity::clean_stored_conversation(raw_events),
                );
                if before_owned.is_none()
                    && let Some(since_rev) = since_owned
                        .as_deref()
                        .and_then(crate::changes::parse_cursor)
                    && let Some(turn) = after_turn
                    && crate::changes::chat_allows_delta(&session_owned, since_rev, turn)
                {
                    let delta_count = events
                        .iter()
                        .filter(|e| u64::try_from(e.turn_index).unwrap_or(0) >= turn)
                        .count();
                    let truncated_by_limit = raw_len >= limit as usize
                        && (delta_count >= limit as usize
                            || events
                                .first()
                                .is_some_and(|e| u64::try_from(e.turn_index).unwrap_or(0) > turn));
                    if !truncated_by_limit {
                        events.retain(|e| u64::try_from(e.turn_index).unwrap_or(0) >= turn);
                        let serialized = serialize_events_with_seq(&events, &seq_by_id);
                        return Ok(Some(json!({
                            "type": "chat",
                            "session_id": session_owned,
                            "before": before_owned,
                            "events": serialized,
                            "deleted": [],
                            "cursor": cursor_owned,
                            "delta": true,
                            "last_seq": last_seq,
                        })));
                    }
                }
                let serialized = serialize_events_with_seq(&events, &seq_by_id);
                Ok(Some(json!({
                    "type": "chat",
                    "session_id": session_owned,
                    "before": before_owned,
                    "events": serialized,
                    "cursor": cursor_owned,
                    "delta": false,
                    "last_seq": last_seq,
                })))
            })
            .await;
            match result {
                Some(Ok(Some(reply))) => reply,
                Some(Ok(None)) => {
                    let db = db.lock().await;
                    let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
                    let native_id = conversation_session_id(
                        session_id,
                        &sessions,
                        &noyce_pty::list_active_sessions(),
                    );
                    let delta_reply = if before.is_none()
                        && let Some(seq) = after_seq
                    {
                        match conversation_chat_after_seq(
                            &db,
                            session_id,
                            &native_id,
                            &sessions,
                            seq,
                            (limit as usize).saturating_add(1),
                        ) {
                            Ok(rows) if rows.len() <= limit as usize => {
                                let (events, last_seq) =
                                    clean_and_serialize_chat_events(rows, Some(seq));
                                Some(json!({
                                    "type": "chat",
                                    "session_id": session_id,
                                    "before": Value::Null,
                                    "events": events,
                                    "deleted": [],
                                    "cursor": cursor,
                                    "delta": true,
                                    "after_seq": seq,
                                    "last_seq": last_seq,
                                }))
                            }
                            Ok(_) => None,
                            Err(_) => Some(json!({"type":"error","message":"Could not load chat"})),
                        }
                    } else {
                        None
                    };
                    if let Some(reply) = delta_reply {
                        reply
                    } else {
                        match conversation_chat_with_seq(
                            &db,
                            session_id,
                            &native_id,
                            &sessions,
                            Some(limit as usize),
                            before,
                        ) {
                            Ok(rows) => {
                                let (events, last_seq) =
                                    clean_and_serialize_chat_events(rows, None);
                                json!({
                                    "type": "chat",
                                    "session_id": session_id,
                                    "before": before,
                                    "events": events,
                                    "cursor": cursor,
                                    "delta": false,
                                    "last_seq": last_seq,
                                })
                            }
                            Err(_) => json!({"type":"error","message":"Could not load chat"}),
                        }
                    }
                }
                _ => json!({"type":"error","message":"Could not load chat"}),
            }
        }
        Some(
            "schedule" | "schedules" | "cancel_schedule" | "update_schedule" | "send_now"
            | "send_all" | "notices" | "routing" | "resume_on_reset" | "requeue_message"
            | "dismiss_message",
        ) => on_heap(|| crate::automation::command(db, request.clone())).await,
        Some("end_approval_session") => {
            let _control = crate::CONVERSATION_CONTROL.lock().await;
            let Some(id) = request["session_id"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 128)
            else {
                return json!({"type":"error","message":"Choose a managed chat."});
            };
            let Ok(hosted) = noyce_pty::try_list_active_sessions() else {
                return json!({"type":"error","message":"Could not verify the agent session. Try again."});
            };
            let record = {
                let db = db.lock().await;
                let Ok(sessions) = db.list_active_sessions(usize::MAX) else {
                    return json!({"type":"error","message":"Could not verify the agent session. Try again."});
                };
                match conversation_host(&db, id, &sessions, &hosted) {
                    Ok(Some(record)) => record,
                    _ => {
                        return json!({"type":"error","message":"No running agent session was found."});
                    }
                }
            };
            if noyce_pty::stop_session(&record.session_id).await.is_err()
                || noyce_pty::is_pid_alive(record.child_pid)
            {
                return json!({"type":"error","message":"Agent exit could not be confirmed. Check the native terminal."});
            }
            crate::approvals::global().revoke(&record.session_id);
            json!({"type":"end_approval_session_ack","session_id":id})
        }
        Some("approvals" | "approval") => crate::approvals::remote_command(&request),
        Some("activity_feed" | "activity_dismiss" | "activity_undo") => {
            crate::api::activity_remote_command(db, &request).await
        }
        Some(
            "repo_files" | "repo_file" | "read_document" | "read_media" | "save_repo_file"
            | "open_in_editor" | "open_file" | "reveal_file" | "lsp_diagnostics" | "lsp_cancel",
        ) => {
            crate::workspace_files::remote_command(db, &request, origin == CommandOrigin::Remote)
                .await
        }
        Some("changes") => crate::session_changes::remote_command(db, &request).await,
        Some("artifacts") => crate::session_artifacts::remote_command(db, &request).await,
        Some("chat_sources") => crate::session_artifacts::sources_command(db, &request).await,
        Some("upload_attachment") => {
            match crate::ssh_host::attachment_command(db, &request).await {
                Some(reply) => reply,
                None => crate::attachments::remote_command(db, &request).await,
            }
        }
        Some("quick_actions") => crate::quick_actions::remote_command(&request).await,
        Some("agent_commands") => crate::agent_commands::remote_command(db, &request).await,
        Some("reopen_in_terminal") => {
            let id = request
                .get("session_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let text = request
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if id.is_empty() || noyce_core::slash_commands::parse(text).is_none() {
                return json!({"type":"error","message":"Pick the command again, then press Reopen in terminal."});
            }
            match on_heap(|| crate::reopen_in_terminal(db, id, text)).await {
                Ok(()) => json!({"type":"reopen_ack","session_id":id}),
                Err(crate::HandoffError::Busy) => {
                    json!({"type":"error","message":"Wait for the current reply to finish, then press Reopen in terminal again."})
                }
                Err(
                    error
                    @ (crate::HandoffError::ImportedSession | crate::HandoffError::Command(_)),
                ) => json!({"type":"error","message":error.to_string()}),
                Err(_) => {
                    json!({"type":"error","message":"The chat could not reopen in the agent's terminal. Open the agent terminal to check it, then retry."})
                }
            }
        }
        Some("features.get" | "features.set") => {
            crate::features::handle_remote(db, &request, origin == CommandOrigin::Remote).await
        }
        Some("prompt") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing session"});
            };
            let Some(text) = request.get("text").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing prompt"});
            };
            let Ok(text) = crate::api::validate_prompt_text(text) else {
                return json!({"type":"error","message":"Invalid prompt"});
            };
            let queue_if_busy = request
                .get("queue_if_busy")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let prompt_id = request
                .get("id")
                .and_then(Value::as_str)
                .and_then(crate::api::valid_message_id)
                .map(ToOwned::to_owned);
            // A retry of a message that was queued (and maybe sent since) answers with what
            // happened to it, like the desktop's own send, instead of delivering it again.
            if let Some(id) = prompt_id.as_deref()
                && let Ok(Some(item)) = db.lock().await.get_scheduled_message(session_id, id)
            {
                let status = crate::receipts::message_status(&item.status);
                return json!({"type": "prompt_ack", "session_id": session_id, "status": status, "id": item.id, "deduplicated": true});
            }
            let woke = match on_heap(|| crate::hibernation::wake_for_prompt(db, session_id)).await {
                Ok(woke) => woke,
                Err((_, message)) => return json!({"type":"error","message":message}),
            };
            let shell = request.get("shell").and_then(Value::as_bool) == Some(true);
            // Queued or retried, a shell request is held as the rewritten prompt, never as raw text.
            let rewritten = match crate::shell_aware_text(text, shell) {
                Ok(rewritten) => rewritten,
                Err(error) => return json!({"type":"error","message":error.to_string()}),
            };
            let text = rewritten.as_str();
            let queued_first =
                queue_if_busy && crate::automation::others_go_first(db, session_id).await;
            let mut delivered = if queued_first {
                Err(crate::HandoffError::Busy)
            } else {
                on_heap(|| crate::deliver_conversation_prompt(db, session_id, text)).await
            };
            if woke.is_some() {
                for _ in 0..20 {
                    if !matches!(delivered, Err(crate::HandoffError::NotReady)) {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                    delivered =
                        on_heap(|| crate::deliver_conversation_prompt(db, session_id, text)).await;
                }
            }
            // The person wrote again after a Stop: the messages they had queued may follow.
            if delivered.is_ok() {
                crate::automation::release_hold_for(db, session_id).await;
            }
            match delivered {
                Ok(()) => json!({
                    "type": "prompt_ack",
                    "ok": true,
                    "session_id": session_id,
                    "status": "sent",
                    "id": prompt_id,
                    "notice": woke.flatten()
                }),
                Err(error @ (crate::HandoffError::Busy | crate::HandoffError::NotReady)) => {
                    queue_or_reject_prompt(db, session_id, text, prompt_id, queue_if_busy, error)
                        .await
                }
                Err(
                    error @ (crate::HandoffError::ImportedSession
                    | crate::HandoffError::Command(_)
                    | crate::HandoffError::OrphanBusy),
                ) => {
                    json!({"type":"error","message":error.to_string()})
                }
                Err(error @ crate::HandoffError::Unconfirmed) => {
                    json!({"type":"error","code":crate::receipts::UNCERTAIN,"message":error.to_string()})
                }
                Err(_) => {
                    json!({"type":"error","message":"Delivery could not be confirmed. Check the conversation before retrying; your draft is saved."})
                }
            }
        }
        Some("continue_here") => {
            on_heap(|| crate::continue_here::remote_command(db, &request)).await
        }
        Some(
            "worktree_status"
            | "worktree_merge"
            | "worktree_discard"
            | "worktree_open_pr"
            | "worktree_archive"
            | "worktree_recover"
            | "git_pr_status"
            | "git_stage"
            | "git_unstage"
            | "git_stashes"
            | "git_stash_apply"
            | "git_stash_pop"
            | "git_stash_drop"
            | "git_log"
            | "git_commit_diff"
            | "git_file_diff"
            | "git_apply_selection"
            | "git_discard_file"
            | "git_pull"
            | "git_amend"
            | "git_force_push_preview"
            | "git_force_push"
            | "git_repo_state"
            | "git_conflict_details"
            | "git_continue"
            | "git_abort"
            | "git_write_commit_message"
            | "git_commit"
            | "git_push"
            | "git_sync"
            | "git_branches"
            | "git_switch_branch"
            | "git_open_pr"
            | "git_merge_pr"
            | "git_approve_pr"
            | "git_ready_pr"
            | "git_unapprove_pr"
            | "worktree_move"
            | "session_changes"
            | "worktree_ports"
            | "worktree_setup_status"
            | "worktree_setup_consent"
            | "worktree_setup_retry",
        ) => on_heap(|| crate::worktree_api::remote_command(db, &request)).await,
        Some("running") => crate::running::command(db, &request).await,
        Some("task_output") => crate::task_output::command(db, &request).await,
        Some("pull_requests" | "pull_request_chat") => {
            crate::pull_requests::command(db, &request).await
        }
        Some("jake") => on_heap(|| crate::jake::command(db, &request, origin)).await,
        Some("jake_devices") => {
            let asked = match origin {
                CommandOrigin::Local => crate::jake::devices::Asked::Here,
                CommandOrigin::Remote => crate::jake::devices::Asked::Far,
            };
            crate::jake::devices::command(db, &request, asked).await
        }
        // Agents run on this computer.
        Some("jake_agent") if origin == CommandOrigin::Local => {
            on_heap(|| crate::jake::call(db, &request)).await
        }
        Some("running_container_stop") => crate::running::stop_container(db, &request).await,
        Some("conflicts" | "conflict_notify") => {
            crate::conflicts::remote_command(db, &request).await
        }
        Some(
            "profiles"
            | "save_profile"
            | "delete_profile"
            | "unified_profiles"
            | "unified_profile_save"
            | "unified_profile_delete"
            | "unified_profile_activate"
            | "unified_profile_resolve"
            | "unified_profile_agent_enabled"
            | "unified_profile_agent_unlink",
        ) => crate::profiles::remote_command(db, &request).await,
        Some("tasks" | "task_preview" | "task_start_worktree") => {
            crate::tasks::remote_command(db, &request).await
        }
        Some("jira_issues" | "jira_link") => crate::jira::command(db, &request).await,
        Some(
            "orchestration_list"
            | "orchestration_add"
            | "orchestration_budget"
            | "orchestration_create"
            | "orchestration_run"
            | "orchestration_cancel"
            | "orchestration_cleanup"
            | "orchestration_worker_update",
        ) => on_heap(|| crate::orchestration::remote_command(db, &request)).await,
        Some(
            "pr_loop_status"
            | "pr_loop_check_log"
            | "pr_loop_draft"
            | "pr_loop_create_stacked"
            | "pr_loop_watch_config"
            | "pr_loop_build_fix_prompt",
        ) => match crate::ssh_host::pr_command(db, &request).await {
            Some(reply) => reply,
            None => on_heap(|| crate::pr_loop::remote_command(db, &request)).await,
        },
        Some(
            "pr_review_view"
            | "pr_review_diff"
            | "pr_review_reply"
            | "pr_review_resolve"
            | "pr_review_action"
            | "pr_review_check_log",
        ) => match crate::ssh_host::pr_command(db, &request).await {
            Some(reply) => reply,
            None => on_heap(|| crate::pr_review::remote_command(db, &request)).await,
        },
        Some("reopen_list" | "reopen_chats" | "reopen_dismiss") => {
            crate::reopen::command(db, &request).await
        }
        Some("turn_take" | "turn_free" | "turns_list") => {
            crate::turns::remote_command(db, &request).await
        }
        Some(
            "workers_list"
            | "workers_message"
            | "workers_read"
            | "workers_pause"
            | "workers_resume"
            | "workers_start"
            | "workers_retry"
            | "workers_stop"
            | "workers_discard"
            | "workers_step"
            | "workers_auto_merge"
            | "workers_settings"
            | "workers_settings_save"
            | "workers_of",
        ) => on_heap(|| crate::workers::remote_command(db, &request)).await,
        Some(
            "remote_design_start"
            | "remote_design_status"
            | "remote_design_frame"
            | "remote_design_input"
            | "remote_design_revoke",
        ) => crate::remote_design::remote_command(&request).await,
        Some(
            "playwright_status" | "playwright_configure" | "playwright_run" | "playwright_cancel",
        ) => crate::playwright_preset::remote_command(db, &request).await,
        Some("device_agent") => crate::device::handle_agent_command(db, &request).await,
        Some(
            "android_devices" | "android_action" | "ios_simulators" | "ios_action" | "device_bind"
            | "device_binding" | "device_readiness" | "device_stop_agent",
        ) => crate::device::remote_command_for_conversation(db, request.clone()).await,
        // Only an agent on this computer uses the screen; a phone never sends steps.
        Some("desktop_agent") if origin == CommandOrigin::Remote => {
            json!({"type":"error","message":"Computer use runs from a chat on the computer."})
        }
        Some("desktop_agent") => crate::desktop::handle_agent_command(db, &request).await,
        Some(
            "desktop_status"
            | "desktop_stop"
            | "desktop_overlay"
            | "desktop_bench_stats"
            | "desktop_access"
            | "desktop_grant_remove"
            | "desktop_sensitive_set"
            | "desktop_pointer_set"
            | "desktop_allow_all_set"
            | "desktop_step_questions_set"
            | "desktop_routine_delete",
        ) => crate::desktop::remote_command(db, &request, origin == CommandOrigin::Remote).await,
        Some(
            "repo_sources" | "repo_list" | "repo_branches" | "repo_prepare" | "repo_prep_status"
            | "repo_prep_cancel" | "repo_prep_retry" | "repo_prep_continue",
        ) => crate::repo_prep::command(db, &request, origin == CommandOrigin::Remote).await,
        Some("host_capabilities") => crate::byovm::host_capabilities(),
        Some("credential_sync") => {
            let read_only = origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode();
            crate::credential_sync::command(db, &request, read_only).await
        }
        Some(
            "host_readiness"
            | "set_profile_secret"
            | "host_repo_map_get"
            | "host_repo_map_set"
            | "host_affinity_get"
            | "host_affinity_set"
            | "byovm_auto_clone_set"
            | "preflight_agent"
            | "resolve_or_clone_repo",
        ) => crate::byovm::remote_command(db, &request).await,
        Some(kind) if crate::ssh_always_on::handles(kind) => {
            let read_only = origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode();
            crate::ssh_always_on::remote_command(db, &request, read_only).await
        }
        Some(
            "ssh_targets"
            | "ssh_target_save"
            | "ssh_target_delete"
            | "ssh_tunnel_open"
            | "ssh_tunnel_close"
            | "ssh_probe"
            | "ssh_check"
            | "ssh_launch"
            | "ssh_session"
            | "ssh_sessions"
            | "ssh_reattach"
            | "ssh_resume"
            | "ssh_detach"
            | "ssh_end"
            | "ssh_folders"
            | "ssh_worktrees"
            | "ssh_worktree_remove"
            | "ssh_machine_terminal"
            | "ssh_machine_terminal_close"
            | "ssh_clone",
        ) => {
            let reply = on_heap(|| crate::ssh::remote_command(db, &request)).await;
            if origin == CommandOrigin::Remote {
                share_ssh_launch(&*db.lock().await, &reply);
            }
            reply
        }
        Some(
            "cloud_env_list"
            | "cloud_env_preview"
            | "cloud_env_provision"
            | "cloud_env_reconcile"
            | "cloud_env_teardown",
        ) => crate::cloud_worktree::remote_command(db, &request).await,
        Some("chat_mcp_servers") => crate::mcp_servers::chat_command(db, &request).await,
        Some(kind) if kind.starts_with("plugin_") => crate::plugins::remote_command(&request).await,
        Some("automation_runs_list" | "automation_run_action") => {
            on_heap(|| crate::automation_runs::command(db, &request)).await
        }
        Some("spending_limit_hits" | "spending_limit_resume") => {
            crate::spend_watch::remote_command(db, &request).await
        }
        Some("habit_notices" | "habit_notice_dismiss") => {
            crate::agent_habits::remote_command(db, &request).await
        }
        Some(
            "automation_jobs_list"
            | "automation_job_create"
            | "automation_job_pause"
            | "automation_job_cancel"
            | "automation_job_update"
            | "automation_job_trigger"
            | "automation_job_run",
        ) => crate::repo_triggers::remote_command(db, &request).await,
        Some("review_drafts") => review_drafts(db, &request).await,
        Some("chat_queue_list") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({ "type": "error", "message": "Missing session_id." });
            };
            let id = session_id.to_owned();
            match crate::reads::read(db, move |db| db.list_queued_messages(&id)).await {
                Some(Ok(items)) => json!({ "type": "chat_queue", "items": items }),
                Some(Err(e)) => json!({ "type": "error", "message": e.to_string() }),
                None => json!({ "type": "error", "message": "Could not load queued messages." }),
            }
        }
        Some("chat_queue_add") => {
            let (Some(id), Some(session_id), Some(text)) = (
                request.get("id").and_then(Value::as_str),
                request.get("session_id").and_then(Value::as_str),
                request.get("text").and_then(Value::as_str),
            ) else {
                return json!({ "type": "error", "message": "Missing id, session_id, or text." });
            };
            let msg = noyce_store::QueuedMessage {
                id: id.to_string(),
                session_id: session_id.to_string(),
                text: text.to_string(),
                created_at: chrono::Utc::now().to_rfc3339(),
            };
            match db.lock().await.enqueue_message(&msg) {
                Ok(()) => json!({ "type": "chat_queue_updated", "item": msg }),
                Err(e) => json!({ "type": "error", "message": e.to_string() }),
            }
        }
        Some("chat_queue_update") => {
            let (Some(id), Some(text)) = (
                request.get("id").and_then(Value::as_str),
                request.get("text").and_then(Value::as_str),
            ) else {
                return json!({ "type": "error", "message": "Missing id or text." });
            };
            match db.lock().await.update_queued_message(id, text) {
                Ok(updated) => json!({ "type": "chat_queue_updated", "updated": updated }),
                Err(e) => json!({ "type": "error", "message": e.to_string() }),
            }
        }
        Some("chat_queue_delete") => {
            let Some(id) = request.get("id").and_then(Value::as_str) else {
                return json!({ "type": "error", "message": "Missing id." });
            };
            match db.lock().await.delete_queued_message(id) {
                Ok(deleted) => json!({ "type": "chat_queue_updated", "deleted": deleted }),
                Err(e) => json!({ "type": "error", "message": e.to_string() }),
            }
        }
        Some(
            "bot_connectors_list"
            | "bot_connector_save"
            | "bot_connector_delete"
            | "bot_ingest_event"
            | "bot_task_create"
            | "bot_task_action"
            | "bot_defaults_get"
            | "bot_defaults_save"
            | "bot_lease_status"
            | "bot_take_over",
        ) => on_heap(|| crate::bots::remote_command(db, &request)).await,
        Some(
            "bot_memory_get" | "bot_memory_save" | "bot_memory_clear" | "bot_memory_export"
            | "bot_memory_delete",
        ) => crate::bot_memory::remote_command(db, &request).await,
        Some(
            "discord_settings"
            | "discord_token_save"
            | "discord_token_remove"
            | "discord_app_id_save"
            | "discord_test"
            | "discord_take_over"
            | "discord_notifications_save"
            | "discord_notify_test",
        ) => crate::discord_settings::remote_command(db, &request).await,
        Some("agent_tool_policy" | "agent_tool_policy_set") => {
            on_heap(|| crate::integration_tools::remote_command(db, &request)).await
        }
        Some("integrations") => crate::integration_tools::connected_command(db, &request).await,
        Some("dictation_status" | "dictation_configure" | "dictation_transcribe") => {
            crate::dictation::remote_command(db, &request).await
        }
        Some("resume_session") => {
            let Some(id) = request
                .get("session_id")
                .and_then(Value::as_str)
                .filter(|id| id.len() <= 128)
            else {
                return json!({"type":"error","message":"Choose a conversation to resume."});
            };
            match on_heap(|| crate::resume_conversation(db, id)).await {
                Ok(_) => json!({"type":"resume_session_ack","session_id":id}),
                Err(
                    error @ (crate::HandoffError::UnsupportedTarget
                    | crate::HandoffError::ImportedSession
                    | crate::HandoffError::Launch(_)),
                ) => json!({"type":"error","message":error.to_string()}),
                Err(_) => {
                    json!({"type":"error","message":"Could not resume this conversation. Check the agent on your laptop and try again."})
                }
            }
        }
        Some("switch") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing session"});
            };
            let Some(model) = request.get("model").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing model"});
            };
            if session_id.len() > 128 || model.len() > 128 {
                return json!({"type":"error","message":"Invalid switch request"});
            }
            let _control = crate::CONVERSATION_CONTROL
                .for_conversation(db, session_id)
                .await;
            let agent = request.get("agent").and_then(Value::as_str);
            let pending: noyce_store::PendingHandoff =
                serde_json::from_value(request.clone()).unwrap_or_default();
            let prepared =
                on_heap(|| crate::prepare_model_change(db, session_id, model, agent)).await;
            let prepared = match prepared {
                Ok(prepared) => prepared,
                Err(error) => {
                    let code = matches!(error, crate::HandoffError::Busy).then_some("busy");
                    let message = match &error {
                        crate::HandoffError::Busy => {
                            "Wait for the current response or approval to finish before changing models."
                        }
                        crate::HandoffError::NotReady => {
                            "The agent is starting or needs native approval. Finish setup on your laptop, then retry."
                        }
                        crate::HandoffError::ImportedSession => {
                            "This imported session is view-only. Start a Noyce conversation to change models."
                        }
                        crate::HandoffError::Command(message) => message,
                        _ => {
                            "Could not prepare model switch. Check the selected agent and workspace on your desktop."
                        }
                    };
                    return json!({"type":"error","code":code,"message":message});
                }
            };
            let after_turn = prepared.after_turn;
            let needs_handoff = prepared.needs_handoff();
            match on_heap(|| crate::execute_switch(prepared)).await {
                Ok(record) => {
                    if persist_model_change(db, session_id, &record).await.is_err() {
                        return json!({"type":"error","message":"Could not save the model change. Reload and try again."});
                    }
                    if needs_handoff
                        && !pending.is_empty()
                        && db
                            .lock()
                            .await
                            .save_pending_handoff(session_id, &pending)
                            .is_err()
                    {
                        return json!({"type":"error","message":"Could not save the handoff summary. Reload and try again."});
                    }
                    json!({"type":"switch_ack","session_id":session_id,"new_session_id":session_id,"after_turn":after_turn})
                }
                Err(_) => json!({"type":"error","message":"Model switch failed"}),
            }
        }
        Some("handoff_prepare") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing session"});
            };
            let Some(model) = request.get("model").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing model"});
            };
            let agent = request.get("agent").and_then(Value::as_str);
            match on_heap(|| crate::api::prepare_handoff_summary(db, session_id, model, agent))
                .await
            {
                Ok(mut value) => {
                    value["type"] = json!("handoff_prepare");
                    value
                }
                Err(_) => json!({"type":"error","message":"Could not prepare handoff summary"}),
            }
        }
        Some("handoff_summarize") => {
            let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
                return json!({"type":"error","message":"Missing session"});
            };
            let in_chat = request["in_chat"] == true;
            match on_heap(|| crate::api::summarize_handoff(db, session_id, in_chat)).await {
                Ok(mut value) => {
                    value["type"] = json!("handoff_summarize");
                    value
                }
                Err(_) => json!({"type":"error","message":"Could not summarize handoff"}),
            }
        }
        Some("interrupt") => crate::interrupt::command(db, request.clone()).await,
        Some("setup" | "trust_folder" | "plan_mode" | "background") => {
            crate::session_setup::remote_command(db, &request).await
        }
        Some("project_trust" | "project_trust_get" | "set_project_trust" | "restart_agent") => {
            crate::project_trust::remote_command(db, &request).await
        }
        _ => json!({"type":"error","message":"Unsupported remote command"}),
    }
}

async fn queue_or_reject_prompt(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
    text: &str,
    prompt_id: Option<String>,
    queue_if_busy: bool,
    error: crate::HandoffError,
) -> Value {
    if !queue_if_busy {
        let code = matches!(error, crate::HandoffError::Busy).then_some("busy");
        return json!({"type":"error","code":code,"message":error.to_string()});
    }
    let msg_id = prompt_id.unwrap_or_else(|| {
        let nanos = crate::unique_id::unique_nanos();
        format!("rq-{nanos}")
    });
    let guard = db.lock().await;
    match guard.schedule_message(&msg_id, session_id, text, 0) {
        Ok(_) => json!({
            "type": "prompt_ack",
            "ok": true,
            "session_id": session_id,
            "status": "queued",
            "id": msg_id,
            "reason": match error {
                crate::HandoffError::Busy => "Agent is busy; queued for next safe turn boundary.",
                _ => "Agent is not at prompt yet; queued for next safe turn boundary.",
            }
        }),
        Err(_) => json!({"type":"error","message":error.to_string()}),
    }
}

pub(crate) async fn persist_model_change(
    db: &tokio::sync::Mutex<Database>,
    source: &str,
    target: &noyce_pty::SessionRecord,
) -> Result<(), noyce_store::Error> {
    let (previous_host, result) = {
        let guard = db.lock().await;
        let previous_host = guard
            .conversation_target(source)
            .ok()
            .flatten()
            .map(|(host, _, _)| host);
        let result = record_model_change(&guard, source, target);
        (previous_host, result)
    };
    if result.is_err() && target.session_id != source {
        // Never leave a newly launched target host orphaned if persistence fails.
        let _ = noyce_pty::stop_session(&target.session_id).await;
    } else if result.is_ok()
        && let Some(old_host) = previous_host.filter(|host| host != &target.session_id)
    {
        // Stop the superseded PTY host after cross-provider handoff so only the target stays live.
        let _ = noyce_pty::stop_session(&old_host).await;
    }
    result
}

pub(crate) fn record_model_change(
    db: &Database,
    source: &str,
    target: &noyce_pty::SessionRecord,
) -> Result<(), noyce_store::Error> {
    let sessions = db.list_active_sessions(usize::MAX)?;
    let hosted: Vec<_> = noyce_pty::list_active_sessions()
        .into_iter()
        .filter(|record| record.session_id != target.session_id)
        .collect();
    sync_conversation_bindings(db, &sessions, &hosted)?;
    let previous_native = db
        .conversation_target(source)?
        .and_then(|(_, native, _)| native);
    let matches_target_native = |candidate: &str| {
        target.native_id.as_deref().is_some_and(|native| {
            candidate == native
                || (target.agent == "antigravity"
                    && candidate
                        .strip_prefix("agy:")
                        .is_some_and(|id| native.strip_prefix("antigravity:") == Some(id)))
        })
    };
    let source_native = previous_native.clone().or_else(|| {
        let candidate = db.conversation_source(source).ok()?;
        matches_target_native(&candidate).then_some(candidate)
    });
    let previous_profile = db.conversation_profile(source).ok().flatten();
    db.disarm_resume_queue(source)?;
    // The switch starts the chat in a new host, so a hibernated mark from before is stale.
    crate::hibernation::forget_hibernated(db, &[db.conversation_id(source)?.as_str()]);
    let same_host = db
        .conversation_target(source)?
        .is_some_and(|(host, _, _)| host == target.session_id);
    let same_native_resume =
        !same_host && source_native.as_deref().is_some_and(matches_target_native);
    if same_native_resume {
        if previous_native.is_none()
            && let Some(native) = source_native.as_deref()
        {
            let _ = db.bind_conversation_host(source, native);
        }
        db.reattach_conversation(source, &target.session_id, source_native.as_deref())?;
        if let Some(native) = target
            .native_id
            .as_deref()
            .filter(|id| Some(*id) != source_native.as_deref())
        {
            db.bind_conversation_host(&target.session_id, native)?;
        }
        if let Some(pid) = previous_profile {
            let _ = db.save_conversation_profile(&target.session_id, &pid);
        }
    } else if !same_host {
        db.continue_conversation(source, &target.session_id)?;
    }
    let before = db.conversation_launch(source)?.map(|launch| launch.agent);
    if before.is_some_and(|agent| agent != target.agent) {
        // What the person prepared was for the agent this chat no longer goes to.
        db.clear_pending_handoff(source)?;
    }
    db.save_conversation_launch(
        &target.session_id,
        &target.agent,
        &target.repo_path,
        target.model.as_deref(),
    )?;
    // Every switch (desktop, phone, handoff, routing rule) is a pick; a plain launch is not.
    db.record_model_pick(&target.session_id)?;
    let source = source_native.unwrap_or(db.conversation_source(source)?);
    let last = db.get_session_chat(&source, Some(1))?;
    let event = noyce_core::ChatEvent {
        event_id: format!(
            "handoff:{}:{}",
            target.session_id,
            crate::unique_id::unique_nanos()
        ),
        session_id: source,
        turn_index: last
            .last()
            .map_or(0, |event| event.turn_index.saturating_add(1)),
        role: noyce_core::ChatRole::System,
        content: format!(
            "Switching to {} ({})...",
            target.agent,
            target.model.as_deref().unwrap_or("agent default")
        ),
        created_at: chrono::Utc::now(),
        tool_name: None,
        status: Some("model_changed".into()),
    };
    if db.get_session_focus_target(&event.session_id)?.is_some() {
        db.insert_chat_event(&event)?;
    }
    db.automation_notice(
        &event.event_id,
        &event.session_id,
        "Model switch requested. Activation is pending agent confirmation.",
    )?;
    Ok(())
}

/// A chat started from a paired phone on an SSH machine is shared with Remote, as one it starts
/// on this computer is, so the phone can open it.
pub(crate) fn share_ssh_launch(db: &Database, reply: &Value) {
    if let Some(id) = reply["session_id"]
        .as_str()
        .filter(|_| reply["type"] == "ssh_launched")
        && let Err(error) = db.set_conversation_remote_exposed(id, true)
    {
        tracing::warn!(%error, "could not share a remote chat with Remote");
    }
}

pub(crate) fn needs_conversation_binding_sync(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> bool {
    let missing_launch = hosted
        .iter()
        .filter(|record| crate::chat_agent(&record.agent))
        .any(|record| {
            db.conversation_launch(&record.session_id)
                .ok()
                .flatten()
                .is_none()
        });
    if missing_launch {
        return true;
    }
    let bindings = session_bindings(sessions, hosted);
    bindings
        .iter()
        .any(|(session, record)| saved_native(db, record).as_deref() != Some(session.id.as_str()))
        || !folder_bindings(db, sessions, hosted, &bindings).is_empty()
}

/// The native session a host is already tied to.
fn saved_native(db: &Database, record: &noyce_pty::SessionRecord) -> Option<String> {
    let target = db.conversation_target(&record.session_id).ok().flatten();
    target.and_then(|(_, native, _)| native)
}

/// Pairs for the hosts that project and time leave open, by the folder each transcript names.
/// Agents that start together in worktrees of one repository look the same to
/// [`session_bindings`]; the folder each runs in tells them apart.
fn folder_bindings<'s, 'h>(
    db: &Database,
    sessions: &'s [Session],
    hosted: &'h [noyce_pty::SessionRecord],
    bound: &[(&Session, &noyce_pty::SessionRecord)],
) -> Vec<(&'s Session, &'h noyce_pty::SessionRecord)> {
    let folder = |record: &noyce_pty::SessionRecord| {
        let path = record.repo_path.replace('\\', "/");
        path.trim_end_matches('/').to_lowercase()
    };
    let open = hosted.iter().filter(|record| {
        record.native_id.is_none()
            && !bound.iter().any(|(_, it)| it.session_id == record.session_id)
            // Two of one agent in one folder cannot be told apart by it.
            && !hosted.iter().any(|other| {
                other.session_id != record.session_id
                    && noyce_core::canonical_agent(&other.agent)
                        == noyce_core::canonical_agent(&record.agent)
                    && folder(other) == folder(record)
            })
            && saved_native(db, record).is_none()
    });
    let pair = |record: &'h noyce_pty::SessionRecord| {
        let started = chrono::DateTime::parse_from_rfc3339(&record.started_at).ok()?;
        let fits = |it: &&'s Session| {
            it.agent.as_str() == noyce_core::canonical_agent(&record.agent)
                && it.parent_session_id.is_none()
                && !matches!(
                    it.surface,
                    noyce_core::Surface::DesktopApp | noyce_core::Surface::Ide
                )
                && started_with(record, it.started_at)
                && !bound.iter().any(|(session, _)| session.id == it.id)
                // Not one of another conversation.
                && db.conversation_id(&it.id).is_ok_and(|root| root == it.id)
        };
        let near: Vec<&Session> = sessions.iter().filter(fits).collect();
        if near.is_empty() {
            return None;
        }
        let since = started.to_utc() - chrono::Duration::seconds(5);
        let since = since.format("%Y-%m-%dT%H:%M:%S").to_string();
        let there = db.sessions_started_in_folder(&record.repo_path, &since);
        let there = there.ok()?;
        let mut found = near.into_iter().filter(|it| there.contains(&it.id));
        let only = found.next()?;
        found.next().is_none().then_some((only, record))
    };
    open.filter_map(pair).collect()
}

/// Whether a transcript that begins `at` can be the one of this launch.
fn started_with(record: &noyce_pty::SessionRecord, at: chrono::DateTime<chrono::Utc>) -> bool {
    // Agents start their transcript at the first message, which can come long after the
    // launch (a trust prompt, a person who waits): measure from that too.
    let anchors = [Some(&record.started_at), record.first_input_at.as_ref()];
    anchors.into_iter().flatten().any(|anchor| {
        chrono::DateTime::parse_from_rfc3339(anchor).is_ok_and(|anchor| {
            let delta = at.signed_duration_since(anchor);
            delta >= chrono::Duration::seconds(-5) && delta <= chrono::Duration::minutes(5)
        })
    })
}

type SharedBuild = Arc<tokio::sync::OnceCell<Value>>;

static BUILDS: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::HashMap<String, std::sync::Weak<tokio::sync::OnceCell<Value>>>,
    >,
> = std::sync::LazyLock::new(Default::default);

/// Runs `build` once for every request with the same `key` that arrives while it runs: a phone
/// that asks again after a timeout joins the build under way instead of stacking another.
async fn coalesced(key: String, build: impl std::future::Future<Output = Value>) -> Value {
    let cell: SharedBuild = {
        let mut builds = BUILDS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        builds.retain(|_, build| build.strong_count() > 0);
        if let Some(cell) = builds.get(&key).and_then(std::sync::Weak::upgrade) {
            cell
        } else {
            let cell = SharedBuild::default();
            builds.insert(key, Arc::downgrade(&cell));
            cell
        }
    };
    cell.get_or_init(|| build).await.clone()
}

/// Saves new host bindings in one short write on a worker thread, so a list is then built on a
/// read connection and never while holding the shared lock that every writer waits for.
pub(crate) async fn sync_bindings(db: &Arc<Mutex<Database>>) -> bool {
    let db = Arc::clone(db);
    tokio::task::spawn_blocking(move || {
        let sessions =
            crate::reads::read_blocking(&db, |read| read.list_active_sessions(usize::MAX))?;
        let hosted = noyce_pty::list_active_sessions();
        // Looks at the hosts' folders now, so the write below finds the answers ready.
        let _ = session_bindings(&sessions, &hosted);
        sync_conversation_bindings(&db.blocking_lock(), &sessions, &hosted)
    })
    .await
    .is_ok_and(|synced| synced.is_ok())
}

pub(crate) fn sync_conversation_bindings(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<(), noyce_store::Error> {
    for record in hosted
        .iter()
        .filter(|record| crate::chat_agent(&record.agent))
    {
        if db.conversation_launch(&record.session_id)?.is_none() {
            db.save_conversation_launch(
                &record.session_id,
                &record.agent,
                &record.repo_path,
                record.model.as_deref(),
            )?;
        }
    }
    let bindings = session_bindings(sessions, hosted);
    let by_folder = folder_bindings(db, sessions, hosted, &bindings);
    for (session, record) in bindings.into_iter().chain(by_folder) {
        db.bind_conversation_host(&record.session_id, &session.id)?;
    }
    Ok(())
}

/// The sessions a send needs to resolve `ids` and bind the live hosts: what
/// [`session_bindings`] can match (named, child process or active since a host started) plus
/// the conversations' recorded targets. Everything else stays in the database.
pub(crate) fn binding_sessions(
    db: &Database,
    ids: &[&str],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<Vec<Session>, noyce_store::Error> {
    let mut wanted: Vec<String> = ids.iter().map(|id| (*id).to_owned()).collect();
    for id in ids {
        if let Some((host, native, _)) = db.conversation_target(id)? {
            wanted.push(host);
            wanted.extend(native);
        }
    }
    for record in hosted {
        wanted.push(record.session_id.clone());
        wanted.extend(record.native_id.clone());
    }
    wanted.sort();
    wanted.dedup();
    let pids: Vec<u32> = hosted.iter().map(|record| record.child_pid).collect();
    let since = hosted
        .iter()
        .filter_map(|record| chrono::DateTime::parse_from_rfc3339(&record.started_at).ok())
        .map(|at| at.with_timezone(&chrono::Utc))
        .min();
    db.list_binding_candidates(&wanted, &pids, since)
}

pub(crate) fn active_conversation_id(
    db: &Database,
    id: &str,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<String, noyce_store::Error> {
    sync_conversation_bindings(db, sessions, hosted)?;
    Ok(db.conversation_target(id)?.map_or_else(
        || conversation_session_id(id, sessions, hosted),
        |(host, native, _)| native.unwrap_or(host),
    ))
}

pub(crate) fn conversation_host<'a>(
    db: &Database,
    id: &str,
    sessions: &[Session],
    hosted: &'a [noyce_pty::SessionRecord],
) -> Result<Option<&'a noyce_pty::SessionRecord>, noyce_store::Error> {
    conversation_host_in(db, id, hosted, || session_bindings(sessions, hosted))
}

/// [`conversation_host`] with the native-to-host bindings supplied by the caller. Working
/// them out runs Git for each host, so a list asks once rather than once per row.
fn conversation_host_in<'s, 'a>(
    db: &Database,
    id: &str,
    hosted: &'a [noyce_pty::SessionRecord],
    bindings: impl FnOnce() -> Vec<(&'s Session, &'a noyce_pty::SessionRecord)>,
) -> Result<Option<&'a noyce_pty::SessionRecord>, noyce_store::Error> {
    let record = if let Some((host, _, _)) = db.conversation_target(id)? {
        hosted.iter().find(|record| record.session_id == host)
    } else {
        hosted
            .iter()
            .find(|record| record.session_id == id)
            .or_else(|| {
                bindings()
                    .into_iter()
                    .find(|(session, _)| session.id == id)
                    .map(|(_, record)| record)
            })
    };
    Ok(record.filter(|record| crate::chat_agent(&record.agent)))
}

pub(crate) fn conversation_chat_needs_sync(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> bool {
    let matching: Vec<&noyce_pty::SessionRecord> = hosted
        .iter()
        .filter(|record| {
            crate::chat_agent(&record.agent)
                && (record.session_id == requested
                    || session_bindings(sessions, std::slice::from_ref(*record))
                        .into_iter()
                        .any(|(session, _)| session.id == requested || session.id == native))
        })
        .collect();
    let needs_binding = matching.iter().any(|record| {
        db.conversation_launch(&record.session_id)
            .ok()
            .flatten()
            .is_none()
            || session_bindings(sessions, std::slice::from_ref(*record))
                .into_iter()
                .any(|(session, rec)| {
                    db.conversation_target(&rec.session_id)
                        .ok()
                        .flatten()
                        .and_then(|(_, bound, _)| bound)
                        .as_deref()
                        != Some(session.id.as_str())
                })
    });
    if needs_binding {
        return true;
    }
    // Its transcript can only be told by its folder: tie it now, or the chat opens empty.
    if matching.iter().any(|record| record.session_id == requested) {
        let bindings = session_bindings(sessions, hosted);
        let by_folder = folder_bindings(db, sessions, hosted, &bindings);
        if by_folder.iter().any(|(_, it)| it.session_id == requested) {
            return true;
        }
    }
    requested != native
        && matches!(
            db.conversation_target(requested),
            Ok(Some((ref host, None, _))) if host == requested
        )
}

pub(crate) fn conversation_chat_readonly(
    db: &Database,
    requested: &str,
    native: &str,
    limit: Option<usize>,
    before: Option<&str>,
) -> Result<Vec<noyce_core::ChatEvent>, noyce_store::Error> {
    Ok(
        conversation_chat_with_seq_readonly(db, requested, native, limit, before)?
            .into_iter()
            .map(|(_, event)| event)
            .collect(),
    )
}

pub(crate) fn conversation_chat(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    limit: Option<usize>,
    before: Option<&str>,
) -> Result<Vec<noyce_core::ChatEvent>, noyce_store::Error> {
    Ok(
        conversation_chat_with_seq(db, requested, native, sessions, limit, before)?
            .into_iter()
            .map(|(_, event)| event)
            .collect(),
    )
}

fn conversation_chat_with_seq_readonly(
    db: &Database,
    requested: &str,
    native: &str,
    limit: Option<usize>,
    before: Option<&str>,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    conversation_chat_with_seq_inner(db, requested, native, &[], limit, before, false)
}

fn conversation_chat_with_seq(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    limit: Option<usize>,
    before: Option<&str>,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    conversation_chat_with_seq_inner(db, requested, native, sessions, limit, before, true)
}

fn conversation_chat_after_seq_readonly(
    db: &Database,
    requested: &str,
    native: &str,
    after_seq: i64,
    limit: usize,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    conversation_chat_after_seq_inner(db, requested, native, &[], after_seq, limit, false)
}

fn conversation_chat_after_seq(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    after_seq: i64,
    limit: usize,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    conversation_chat_after_seq_inner(db, requested, native, sessions, after_seq, limit, true)
}

fn resolve_chat_query_id<'a>(
    db: &Database,
    requested: &'a str,
    native: &'a str,
    sessions: &[Session],
    sync: bool,
) -> Result<&'a str, noyce_store::Error> {
    if sync {
        sync_conversation_bindings(db, sessions, &noyce_pty::list_active_sessions())?;
        if requested != native && db.conversation_target(requested)?.is_some() {
            // History can arrive after the new host was linked, including after restart.
            let target = db.conversation_target(requested)?;
            if let Some((host, None, _)) = target
                && host == requested
            {
                db.bind_conversation_host(&host, native)?;
            }
        }
    }
    Ok(if db.conversation_target(requested)?.is_some() {
        requested
    } else {
        native
    })
}

fn redact_chat_events_with_seq(rows: &mut [(i64, noyce_core::ChatEvent)]) {
    for (_, event) in rows {
        if event.role == noyce_core::ChatRole::User {
            let shown = noyce_core::redact::display_user_text(&event.content);
            if shown.len() != event.content.len() {
                event.content = shown.to_owned();
            }
        }
    }
}

fn conversation_chat_with_seq_inner(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    limit: Option<usize>,
    before: Option<&str>,
    sync: bool,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    let id = resolve_chat_query_id(db, requested, native, sessions, sync)?;
    let mut rows = db.conversation_chat_with_seq(id, limit, before)?;
    redact_chat_events_with_seq(&mut rows);
    crate::lead::mark(db, id, &mut rows);
    crate::jake::mark(db, id, &mut rows);
    Ok(rows)
}

/// Every event of a conversation as the chat shows it, from its first message to its last.
pub(crate) fn whole_conversation(
    db: &Database,
    requested: &str,
) -> Result<Vec<noyce_core::ChatEvent>, noyce_store::Error> {
    let hosted = noyce_pty::list_active_sessions();
    let sessions = binding_sessions(db, &[requested], &hosted).unwrap_or_default();
    let native = conversation_session_id(requested, &sessions, &hosted);
    let id = resolve_chat_query_id(db, requested, &native, &[], false)?;
    let mut rows = db.conversation_chat_forward(id, None, None)?;
    redact_chat_events_with_seq(&mut rows);
    Ok(noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(
            rows.into_iter().map(|(_, event)| event).collect(),
        ),
    ))
}

/// The `limit` events from the event `from` on, that one included, after up to `lead` earlier ones.
pub(crate) fn conversation_chat_around(
    db: &Database,
    requested: &str,
    from: &str,
    lead: usize,
    limit: usize,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    let hosted = noyce_pty::list_active_sessions();
    let sessions = binding_sessions(db, &[requested], &hosted).unwrap_or_default();
    let native = conversation_session_id(requested, &sessions, &hosted);
    let id = resolve_chat_query_id(db, requested, &native, &[], false)?;
    let after = db.conversation_chat_forward(id, Some(from), Some(limit))?;
    let mut rows = if lead == 0 || after.is_empty() {
        Vec::new()
    } else {
        db.conversation_chat_with_seq(id, Some(lead), Some(from))?
    };
    rows.extend(after);
    redact_chat_events_with_seq(&mut rows);
    Ok(rows)
}

fn conversation_chat_after_seq_inner(
    db: &Database,
    requested: &str,
    native: &str,
    sessions: &[Session],
    after_seq: i64,
    limit: usize,
    sync: bool,
) -> Result<Vec<(i64, noyce_core::ChatEvent)>, noyce_store::Error> {
    let id = resolve_chat_query_id(db, requested, native, sessions, sync)?;
    let mut rows = db.conversation_chat_after_seq(id, after_seq, limit)?;
    redact_chat_events_with_seq(&mut rows);
    crate::lead::mark(db, id, &mut rows);
    crate::jake::mark(db, id, &mut rows);
    Ok(rows)
}

fn serialize_events_with_seq(
    events: &[noyce_core::ChatEvent],
    seq_by_id: &std::collections::HashMap<(String, String), i64>,
) -> Vec<Value> {
    events
        .iter()
        .filter_map(|event| {
            let mut val = serde_json::to_value(event).ok()?;
            if let (Some(obj), Some(seq)) = (
                val.as_object_mut(),
                seq_by_id.get(&(event.session_id.clone(), event.event_id.clone())),
            ) {
                obj.insert("seq".to_owned(), json!(seq));
            }
            Some(val)
        })
        .collect()
}

pub(crate) fn clean_and_serialize_chat_events(
    rows: Vec<(i64, noyce_core::ChatEvent)>,
    floor_seq: Option<i64>,
) -> (Vec<Value>, Option<i64>) {
    let last_seq = rows.iter().map(|(seq, _)| *seq).max().or(floor_seq);
    let mut seq_by_id = std::collections::HashMap::with_capacity(rows.len());
    let mut raw_events = Vec::with_capacity(rows.len());
    for (seq, event) in rows {
        seq_by_id.insert((event.session_id.clone(), event.event_id.clone()), seq);
        raw_events.push(event);
    }
    let cleaned = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(raw_events),
    );
    (serialize_events_with_seq(&cleaned, &seq_by_id), last_seq)
}

fn legacy_tool_session(id: &str) -> bool {
    id.strip_prefix("codex:").is_some_and(|id| {
        ["ctc_", "ctco_", "fc_", "call_"]
            .iter()
            .any(|prefix| id.starts_with(prefix))
    })
}

/// Nests each subagent row under its parent as `subagents`, `subagent_count` and
/// `subagents_ongoing`. A subagent is ongoing while its displayed state is a running one.
/// Each child gets a Rust-derived `name`, and a parent that is not itself busy reports
/// `state: "thinking"` with a `state_label` such as `Working · 5 subagents running`, unless
/// its own turn ended (`turn_ended`): then it stays idle, labelled `Idle · 5 subagents running`.
pub(crate) fn nest_subagents(rows: &mut [Value]) {
    let ended_parents: std::collections::HashSet<String> = rows
        .iter()
        .filter(|row| {
            row["state"].as_str() == Some("ended")
                || row["live"]["state"].as_str() == Some("stopped")
        })
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    let mut children: std::collections::HashMap<String, Vec<Value>> =
        std::collections::HashMap::new();
    for row in rows.iter() {
        let Some(parent) = row["parent_session_id"].as_str() else {
            continue;
        };
        let state_running = matches!(
            row["state"].as_str(),
            Some("thinking" | "tool" | "awaiting_approval")
        );
        // A child whose live status explicitly reports idle or stopped (for example after a
        // kill or host exit) is not ongoing even if its raw state still reflects the last step.
        let live_not_running = matches!(row["live"]["state"].as_str(), Some("idle" | "stopped"));
        // An unhosted child under an ended or stopped parent cannot still be executing.
        // Neither can one of an agent the chat went on from.
        let parent_ended =
            (ended_parents.contains(parent) || row["parent_left"] == true) && row["hosted"] != true;
        let ongoing = state_running && !live_not_running && !parent_ended;
        let child_state = if (parent_ended || live_not_running) && state_running {
            json!("idle")
        } else {
            row["state"].clone()
        };
        let child_live = if parent_ended && state_running {
            json!(noyce_core::presence::LiveStatus {
                state: noyce_core::presence::LiveState::Stopped,
                basis: noyce_core::TrustLevel::Estimated,
                step: String::new(),
            })
        } else {
            row["live"].clone()
        };
        children.entry(parent.to_owned()).or_default().push(json!({
            "id": row["id"], "title": row["title"], "model": row["model"], "state": child_state,
            "ongoing": ongoing, "started_at": row["started_at"], "last_event_at": row["last_event_at"],
            "parent_session_id": parent, "agent": row["agent"], "live": child_live,
        }));
    }
    for row in rows.iter_mut() {
        // The chat went on with another agent or session: those of the ones before are still its own.
        let before = row["alias_ids"].as_array().into_iter().flatten();
        let mut nested: Vec<Value> = std::iter::once(&row["id"])
            .chain(before)
            .filter_map(|id| children.remove(id.as_str()?))
            .flatten()
            .collect();
        if nested.is_empty() {
            continue;
        }
        // Ordinals follow start order so `Subagent N` stays stable as new children appear.
        nested.sort_by(|a, b| {
            a["started_at"]
                .as_str()
                .cmp(&b["started_at"].as_str())
                .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
        });
        for (index, child) in nested.iter_mut().enumerate() {
            child["project_name"] = row["project_name"].clone();
            child["repo_path"] = row["repo_path"].clone();
            child["name"] = json!(noyce_core::subagent::subagent_name(
                child["title"].as_str(),
                index + 1
            ));
        }
        nested.sort_by(|a, b| {
            b["last_event_at"]
                .as_str()
                .cmp(&a["last_event_at"].as_str())
        });
        let running = nested
            .iter()
            .filter(|child| child["ongoing"] == true)
            .count();
        row["subagent_count"] = json!(nested.len());
        row["subagents_ongoing"] = json!(running);
        let parent_stopped = row["state"].as_str() == Some("ended")
            || row["live"]["state"].as_str() == Some("stopped");
        if running > 0
            && !parent_stopped
            && row["turn_ended"] == true
            && row["state"] != "awaiting_approval"
        {
            // The agent ended its turn and waits at its prompt while background subagents run.
            row["state_label"] = json!(noyce_core::subagent::idle_label(running));
        } else if running > 0 && !parent_stopped && row["state"] != "awaiting_approval" {
            row["state"] = json!("thinking");
            row["state_label"] = json!(noyce_core::subagent::working_label(running));
            // Inferred from subagent activity: the parent's own log is quiet.
            row["live"] = json!(noyce_core::presence::LiveStatus {
                state: noyce_core::presence::LiveState::Working,
                basis: noyce_core::TrustLevel::Estimated,
                step: "Running a subagent".to_owned(),
            });
        }
        row["subagents"] = json!(nested);
    }
}

/// Most chats started in Noyce that a list adds after its first page when asked for `own`.
pub(crate) const OWN_CHATS: usize = 100;

pub(crate) fn conversation_page(mut rows: Vec<Value>, query: &Value) -> Value {
    let search = query["search"].as_str().unwrap_or("").trim().to_lowercase();
    let include_subagents = query["include_subagents"].as_bool().unwrap_or(false);
    // A subagent is listed under its chat (`subagents`), never as a chat of its own, as in the
    // desktop's list (`list_sessions_and_own`). Matching its parent against the listed ids is
    // not enough: a chat started in Noyce is listed under Noyce's id for it, and its subagents
    // name the agent's own session.
    rows.retain(|row| {
        row["parent_session_id"].is_null()
            && query["source"]
                .as_str()
                .filter(|value| !value.is_empty() && *value != "all")
                .is_none_or(|source| row["source"] == source)
            && query["agent"]
                .as_str()
                .filter(|value| !value.is_empty() && *value != "all")
                .is_none_or(|agent| row["agent"] == agent)
            && query["project"]
                .as_str()
                .filter(|value| !value.is_empty() && *value != "all")
                .is_none_or(|project| row["project_id"] == project)
            && query["status"]
                .as_str()
                .filter(|value| !value.is_empty() && *value != "all")
                .is_none_or(|status| match status {
                    "active" => {
                        row["subagents_ongoing"].as_u64().unwrap_or(0) > 0
                            || matches!(
                                row["state"].as_str(),
                                Some("thinking" | "tool" | "awaiting_approval")
                            )
                    }
                    "ongoing" => {
                        row["hosted"] == true
                            || row["subagents_ongoing"].as_u64().unwrap_or(0) > 0
                            || matches!(
                                row["state"].as_str(),
                                Some("thinking" | "tool" | "awaiting_approval")
                            )
                    }
                    _ => row["state"] == status,
                })
            && (search.is_empty()
                || format!(
                    "{} {} {}",
                    row["title"].as_str().unwrap_or(""),
                    row["agent"].as_str().unwrap_or(""),
                    row["project_name"].as_str().unwrap_or("")
                )
                .to_lowercase()
                .contains(&search))
    });
    if !include_subagents {
        // Unchecked hides subagent rows everywhere; a parent keeps only its count.
        for row in &mut rows {
            if let Some(fields) = row.as_object_mut() {
                fields.remove("subagents");
            }
        }
    }
    rows.sort_by(|a, b| {
        b["last_event_at"]
            .as_str()
            .cmp(&a["last_event_at"].as_str())
            .then_with(|| a["id"].as_str().cmp(&b["id"].as_str()))
    });
    let total = rows.len();
    let limit = query["limit"].as_u64().unwrap_or(50).clamp(1, 100) as usize;
    let pages = total.div_ceil(limit).max(1);
    let page = (query["page"].as_u64().unwrap_or(1) as usize).clamp(1, pages);
    let mut rows = rows.into_iter().skip((page - 1) * limit);
    let mut listed: Vec<_> = rows.by_ref().take(limit).collect();
    // As the desktop list does: sessions run elsewhere never push the person's own chats out,
    // and a pinned chat is always there.
    if page == 1 && query["own"] == true {
        let mut own = 0;
        listed.extend(rows.filter(|row| {
            row["pinned"] == true
                || row["source"] == "managed" && {
                    own += 1;
                    own <= OWN_CHATS
                }
        }));
    }
    let rows = listed;
    json!({"sessions":rows,"page":page,"total_pages":pages,"total_count":total})
}

fn remote_sessions(sessions: &[Session], hosted: &[noyce_pty::SessionRecord]) -> Vec<Value> {
    let mut visible = sessions.iter().filter(|session| !legacy_tool_session(&session.id)).map(|session| {
        json!({"id":session.id,"title":noyce_core::chat_title::clean_title(session.title.as_deref()),"agent":session.agent,"model":session.model,"state":session.state,"started_at":session.started_at,"last_event_at":session.last_event_at,"parent_session_id":session.parent_session_id,"project_id":session.project_id})
    }).collect::<Vec<_>>();
    for record in hosted {
        if !crate::chat_agent(&record.agent) {
            continue;
        }
        if !visible
            .iter()
            .any(|row| row["id"].as_str() == Some(&record.session_id))
        {
            let title = Path::new(&record.repo_path).file_name().map_or_else(
                || "New conversation".to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
            visible.push(json!({"id":record.session_id,"title":title,"agent":noyce_core::canonical_agent(&record.agent),"requested_model":record.model,"state":"waiting_for_history","hosted":true,"can_prompt":true,"last_event_at":record.started_at}));
        }
    }
    visible.sort_by(|a, b| {
        b["last_event_at"]
            .as_str()
            .cmp(&a["last_event_at"].as_str())
    });
    visible
}

/// Live hosts report their own state; observed logs go through the shared presence rules.
fn displayed_state(session: &Session, hosted: bool) -> &'static str {
    let age = (chrono::Utc::now() - session.last_event_at).num_milliseconds();
    noyce_core::presence::settled_state(session.state, age, hosted).as_str()
}

/// The last part of a folder path, Windows, UNC or POSIX spelling. None for a bare root.
fn folder_label(path: &str) -> Option<String> {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|name| !name.is_empty() && !name.ends_with(':'))
        .map(str::to_owned)
}

/// True for host surfaces that run outside Noyce (desktop apps, IDEs), whose sessions are
/// observed read-only unless a live Noyce host owns them.
fn external_surface(surface: &str) -> bool {
    matches!(surface, "desktop_app" | "ide")
}

/// A live owned host is authoritative; launch history alone cannot claim an external session.
/// The phone rows and the desktop list share this rule.
pub(crate) fn chat_is_managed(hosted: bool, launched: bool, surface: &str) -> bool {
    hosted || (launched && !external_surface(surface))
}

/// Gives subagents with no recorded name the first line of the task their parent gave them,
/// so lists show "Check the redirect URLs" instead of "Subagent 3".
fn name_subagents_by_task(db: &Database, rows: &mut [Value]) {
    let unnamed: Vec<String> = rows
        .iter()
        .filter(|row| row["parent_session_id"].is_string())
        .filter(|row| noyce_core::subagent::subagent_name(row["title"].as_str(), 0) == "Subagent 0")
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    if unnamed.is_empty() {
        return;
    }
    let Ok(prompts) = db.first_user_prompts(&unnamed) else {
        return;
    };
    for row in rows.iter_mut() {
        if let Some(prompt) = row["id"].as_str().and_then(|id| prompts.get(id)) {
            let line = prompt
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("");
            let mut name: String = line.chars().take(80).collect();
            if line.chars().count() > 80 {
                name.push_str("...");
            }
            if !name.is_empty() {
                row["title"] = json!(name);
            }
        }
    }
}

/// The list after saving new host bindings. The daemon saves them with [`sync_bindings`] and
/// builds the list on a read connection; tests use this in one step.
#[cfg(test)]
pub(crate) fn conversation_sessions(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<Vec<Value>, noyce_store::Error> {
    conversation_sessions_inner(db, sessions, hosted, true, &RowScope::default())
        .map(|(rows, _)| rows)
}

pub(crate) fn conversation_sessions_readonly(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> Result<Vec<Value>, noyce_store::Error> {
    conversation_sessions_inner(db, sessions, hosted, false, &RowScope::default())
        .map(|(rows, _)| rows)
}

fn build_sessions_page(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
    request: &Value,
    delta: Option<&(Vec<String>, Vec<String>)>,
    cursor: &str,
    origin: CommandOrigin,
) -> Result<Value, noyce_store::Error> {
    let scope = RowScope {
        // How many chats exist but are not shared, so a phone can say why its list is short.
        remote_only: origin == CommandOrigin::Remote && !crate::byovm::is_headless_mode(),
        changed: delta.map(|(changed, _)| changed.as_slice()),
    };
    let (mut visible, unshared) = conversation_sessions_inner(db, sessions, hosted, false, &scope)?;
    for row in &mut visible {
        if row["title"].as_str().is_none_or(str::is_empty) {
            let id = row["id"].as_str().unwrap_or_default();
            let source = db.conversation_source(id).unwrap_or_else(|_| id.to_owned());
            let native = source.as_str();
            let title = crate::conversation_title(db, native)
                .or_else(|| {
                    db.get_session_focus_target(native)
                        .ok()
                        .flatten()
                        .and_then(|target| target.repo_root)
                        .and_then(|root| {
                            Path::new(&root)
                                .file_name()
                                .map(|name| name.to_string_lossy().into_owned())
                        })
                })
                .unwrap_or_else(|| "New conversation".to_owned());
            row["title"] = json!(title);
        }
    }
    nest_subagents(&mut visible);
    if let Some((changed_ids, _)) = delta {
        // The build kept the parents' subagents for nesting; the delta lists only the changed
        // chats and the chats a changed subagent is listed under.
        let changed = |id: &Value| {
            id.as_str()
                .is_some_and(|id| changed_ids.iter().any(|c| c == id))
        };
        visible.retain(|row| {
            changed(&row["id"])
                || row["subagents"]
                    .as_array()
                    .is_some_and(|nested| nested.iter().any(|child| changed(&child["id"])))
        });
    }
    let mut page = conversation_page(visible, request);
    page["type"] = json!("sessions");
    page["cursor"] = json!(cursor);
    page["delta"] = json!(delta.is_some());
    if let Some((_, deleted_ids)) = delta {
        page["deleted"] = json!(deleted_ids);
    }
    if let Some(count) = unshared {
        page["unshared_count"] = json!(count);
    }
    Ok(page)
}

/// Narrows a list build before the per-row work, so a phone asking for its few shared chats
/// does not pay for every chat on the computer.
#[derive(Default)]
struct RowScope<'a> {
    /// Only chats shared with Remote and their subagents; counts the unshared top-level chats.
    remote_only: bool,
    /// Only these chats, their parents and the parents' subagents (a `since` delta).
    changed: Option<&'a [String]>,
}

fn conversation_sessions_inner(
    db: &Database,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
    sync: bool,
    scope: &RowScope<'_>,
) -> Result<(Vec<Value>, Option<usize>), noyce_store::Error> {
    if sync {
        sync_conversation_bindings(db, sessions, hosted)?;
    }
    // Bindings run Git for each host; work them out once for the whole list.
    let bindings = session_bindings(sessions, hosted);
    let quota = db.get_quota_snapshots_everywhere()?;
    let mut local_quota = quota.clone();
    local_quota.retain(|q| !q.origin.starts_with("ssh:"));
    let project_names: std::collections::HashMap<String, String> = db
        .list_projects()?
        .into_iter()
        .map(|project| (project.id, project.name))
        .collect();
    let worktrees = crate::worktree_api::index();
    let profiles = db.list_profiles().unwrap_or_default();
    let has_repo_rules = profiles.iter().any(|p| !p.repo_rules.is_empty());
    let home_dir = noyce_platform::user_home_dir()
        .to_string_lossy()
        .into_owned();
    let mut remote_urls: std::collections::HashMap<String, Option<String>> =
        std::collections::HashMap::new();
    let mut visible = Vec::new();
    let mut hidden = db.hidden_conversations()?;
    hidden.extend(db.private_chat_ids()?);
    let remote_exposed = db.remote_exposed_conversations()?;
    let worker_labels = crate::workers::chat_labels(db);
    let by_jake = db.jake_runs()?;
    let left = db.left_members()?;
    // Every lookup by id goes through a map: a scan per row made 1,440 chats take 40 s.
    let by_id: std::collections::HashMap<&str, &Session> = sessions
        .iter()
        .map(|session| (session.id.as_str(), session))
        .collect();
    let mut candidates = remote_sessions(sessions, hosted);
    let mut candidate_ids: std::collections::HashSet<String> = candidates
        .iter()
        .filter_map(|row| row["id"].as_str().map(str::to_owned))
        .collect();
    for root in db.conversation_ids()? {
        let target = db.conversation_target(&root)?;
        if let Some((host, None, _)) = target {
            if candidate_ids.contains(&host) {
                continue;
            }
            if let Some(launch) = db.conversation_launch(&root)? {
                candidates.push(json!({"id":host,"agent":launch.agent,"title":crate::conversation_title(db,&root),"state":"ended","can_prompt":false,"hosted":false}));
                candidate_ids.insert(host);
            }
        }
    }
    // First the few lookups that decide whether a row is listed at all, so the scope can drop
    // rows before the costly part below.
    let mut listed = std::collections::HashSet::new();
    let mut rows = Vec::new();
    for mut row in candidates {
        let row_id = row["id"].as_str().unwrap_or_default().to_owned();
        let id = row_id.as_str();
        let mapping = db.conversation_target(id)?;
        if mapping
            .as_ref()
            .is_some_and(|(host, native, _)| host != id && native.as_deref() != Some(id))
        {
            continue;
        }
        let root = db.conversation_id(id)?;
        // Deleted from Noyce by the person; a deleted parent takes its subagents with it.
        if hidden.contains(id)
            || hidden.contains(&root)
            || row["parent_session_id"]
                .as_str()
                .is_some_and(|parent| hidden.contains(parent))
        {
            continue;
        }
        // One row per conversation: the first candidate for it wins.
        if !listed.insert(root.clone()) {
            continue;
        }
        let source = db.conversation_source(id).unwrap_or_else(|_| id.to_owned());
        if let Some(source) = by_id.get(source.as_str()) {
            row["parent_session_id"] = json!(source.parent_session_id);
            row["project_id"] = json!(source.project_id);
        }
        rows.push((row, row_id, mapping, root));
    }
    // The chat each subagent belongs to, by the id that chat is listed under: a chat started in
    // Noyce is listed under Noyce's id for it, and its subagents name the agent's own session.
    // Only a narrowed build asks.
    let mut parents: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if scope.remote_only || scope.changed.is_some() {
        for (row, _, _, _) in &rows {
            if let Some(parent) = row["parent_session_id"]
                .as_str()
                .filter(|parent| !parent.is_empty() && !parents.contains_key(*parent))
            {
                parents.insert(parent.to_owned(), db.conversation_id(parent)?);
            }
        }
    }
    let parent_of = |row: &Value| {
        row["parent_session_id"]
            .as_str()
            .and_then(|parent| parents.get(parent))
            .cloned()
    };
    let mut unshared = None;
    if scope.remote_only {
        unshared = Some(
            rows.iter()
                .filter(|(row, _, _, root)| {
                    parent_of(row).is_none() && !remote_exposed.contains(root)
                })
                .count(),
        );
        let shared: std::collections::HashSet<String> = rows
            .iter()
            .filter(|(_, _, _, root)| remote_exposed.contains(root))
            .map(|(_, _, _, root)| root.clone())
            .collect();
        rows.retain(|(row, _, _, root)| {
            shared.contains(root) || parent_of(row).is_some_and(|parent| shared.contains(&parent))
        });
    }
    if let Some(changed) = scope.changed {
        // A changed chat comes with its parent, and a listed parent with its subagents, so the
        // phone's row keeps its nested list; the page then keeps only the changed and parents.
        let mut keep: std::collections::HashSet<String> = changed.iter().cloned().collect();
        keep.extend(
            rows.iter()
                .filter(|(_, _, _, root)| changed.contains(root))
                .filter_map(|(row, _, _, _)| parent_of(row)),
        );
        rows.retain(|(row, _, _, root)| {
            keep.contains(root) || parent_of(row).is_some_and(|parent| keep.contains(&parent))
        });
    }
    for (mut row, row_id, mapping, root) in rows {
        let id = row_id.as_str();
        let host = conversation_host_in(db, id, hosted, || bindings.clone())?;
        // The session the host is on now (a later turn may have started a new one), else the
        // first one recorded for the conversation.
        let native = host
            .and_then(|record| record.native_id.as_deref())
            .filter(|current| by_id.contains_key(current))
            .or_else(|| {
                mapping
                    .as_ref()
                    .and_then(|(_, native, _)| native.as_deref())
            })
            .unwrap_or(id);
        let observed = by_id.get(native).copied();
        let launch = db.conversation_launch(id)?;
        // Always the stored id: a host records the launch slug (`claude`, `agy`), and a row
        // carrying that would be filtered out and shown as an unsupported agent.
        let agent = noyce_core::canonical_agent(
            host.map(|record| record.agent.as_str())
                .or_else(|| observed.map(|session| session.agent.as_str()))
                .or_else(|| launch.as_ref().map(|launch| launch.agent.as_str()))
                .unwrap_or_default(),
        );
        // A desktop-app or IDE session runs outside Noyce: a stale launch row must not make
        // it resumable or promptable unless a Noyce host owns it right now.
        let external_surface = host.is_none()
            && observed.is_some_and(|session| external_surface(session.surface.as_str()));
        let managed = (host.is_some() || launch.is_some()) && !external_surface;
        row["source"] = json!(if managed { "managed" } else { "imported" });
        row["host_id"] = json!(host.map(|record| record.session_id.as_str()));
        let can_resume = managed
            && host.is_none()
            && (matches!(agent, "codex" | "claude-code" | "claude" | "antigravity")
                || observed.is_none()
                    && launch.as_ref().is_some_and(|launch| {
                        matches!(
                            launch.agent.as_str(),
                            "codex" | "claude-code" | "antigravity"
                        )
                    }));
        let can_prompt = host.is_some_and(|record| {
            observed.is_none_or(|session| {
                session.state == noyce_core::SessionState::Idle
                    || (session.state == noyce_core::SessionState::Error
                        && !db.held_by_limit(session).unwrap_or(true))
                    || chrono::DateTime::parse_from_rfc3339(&record.started_at)
                        .is_ok_and(|started| session.last_event_at < started)
            })
        });
        let now = chrono::Utc::now();
        // Limits follow the account this conversation runs under (host, WSL distro or machine).
        let scoped_quota = launch.as_ref().map_or_else(
            || local_quota.clone(),
            |launch| {
                noyce_core::quota::prefer_origin(
                    &quota,
                    &noyce_core::quota::workspace_origin(&launch.repo),
                )
            },
        );
        let limits = crate::api::conversation_quota(&scoped_quota, agent, now);
        let shown_model = db.shown_model(id, Some(native))?;
        let active_model = shown_model
            .as_deref()
            .or_else(|| host.and_then(|h| h.model.as_deref()));
        let provider_slug = crate::agent_for_model("@default", Some(agent)).unwrap_or(agent);
        let model_pool =
            active_model.and_then(|m| db.quota_pool_for_model(provider_slug, m).ok().flatten());
        let header_limit = crate::api::conversation_headline_quota(
            &scoped_quota,
            model_pool.as_deref(),
            agent,
            now,
        );
        row["agent"] = json!(agent);
        if let Some(label) =
            observed.and_then(|session| noyce_core::surface_label(agent, session.surface.as_str()))
        {
            row["surface_label"] = json!(label);
        }
        row["model"] = json!(shown_model);
        row["can_switch_model"] = json!(crate::agent_for_model("@default", Some(agent)).is_some());
        if let Some(session) = observed {
            row["state"] = json!(displayed_state(session, host.is_some()));
            // The agent's own end-of-turn signal, which a settled stale turn does not give.
            row["turn_ended"] = json!(session.state == noyce_core::SessionState::Idle);
        }
        row["id"] = json!(root);
        row["conversation_id"] = json!(root);
        // Other names this conversation answers to (hosts and native sessions), so a phone
        // holding an older id can still find it.
        let member_ids = db.conversation_member_ids(&root)?;
        row["alias_ids"] = json!(
            member_ids
                .iter()
                .filter(|alias| **alias != root)
                .collect::<Vec<_>>()
        );
        if row["parent_session_id"]
            .as_str()
            .is_some_and(|parent| left.contains(parent))
        {
            row["parent_left"] = json!(true);
        }
        if let Some(record) = worktrees.get(&root).or_else(|| worktrees.get(id))
            && let (Value::Object(fields), Value::Object(extra)) =
                (&mut row, crate::worktree_api::fields(record))
        {
            fields.extend(extra);
        }
        row["hosted"] = json!(host.is_some());
        row["hosted_id"] = json!(host.map(|record| record.session_id.as_str()));
        // Started or continued in Noyce, so it can take messages; others are watched only.
        row["managed"] = json!(managed);
        if let Some(session) = observed {
            let (kind, tool, turn) = db.live_inputs(&session.id)?;
            let state = session.state.as_str();
            let open_execution = matches!(
                (state, kind.as_deref()),
                ("thinking", Some("prompt")) | ("tool", Some("tool_start"))
            );
            let age = (chrono::Utc::now() - session.last_event_at).num_milliseconds();
            let presence = noyce_core::presence::classify_presence_with_host(
                state,
                Some(age),
                open_execution,
                host.is_some(),
            );
            let live = noyce_core::presence::live_status(
                presence,
                state,
                host.is_some(),
                host.is_some(),
                tool.as_deref(),
            );
            if live.state == noyce_core::presence::LiveState::Working {
                row["turn_started_at"] = json!(turn);
            }
            row["live"] = json!(live);
        }
        // A question in the agent's terminal (a permission, update or trust screen) needs the
        // person even when the transcript still says working, or has no session yet.
        if host.is_some_and(|record| crate::host_watch::waiting(&record.session_id).is_some()) {
            row["live"] = json!(noyce_core::presence::LiveStatus {
                state: noyce_core::presence::LiveState::WaitingForYou,
                basis: noyce_core::TrustLevel::Exact,
                step: String::new(),
            });
        }
        let can_continue_here =
            !managed && observed.is_some_and(|s| crate::continue_here::possible(db, &s.id));
        row["can_prompt"] = json!(can_prompt);
        row["can_resume"] = json!(can_resume);
        row["can_continue_here"] = json!(can_continue_here);
        row["can_reset"] = json!(managed && matches!(agent, "codex" | "claude-code"));
        row["limits"] = json!(limits);
        row["header_limit"] = json!(header_limit);
        let queued_count = db
            .scheduled_messages(&root)
            .map(|items| items.iter().filter(|m| m.status == "pending").count())
            .unwrap_or(0);
        let (delivery_mode, delivery_reason, can_queue) = if !managed {
            (
                "observed_read_only",
                if can_continue_here {
                    "Observed external session. Use Continue here in Actions to start a managed session."
                } else {
                    "Observed external session. Start a new conversation in Noyce to send messages."
                },
                false,
            )
        } else if can_prompt {
            ("immediate", "Ready for immediate delivery.", true)
        } else {
            (
                "queue_until_ready",
                "Session is busy or awaiting input; prompts will queue until the next safe turn boundary.",
                true,
            )
        };
        row["delivery_capability"] = json!({
            "mode": delivery_mode,
            "reason": delivery_reason,
            "can_queue": can_queue,
            "queued_count": queued_count,
        });
        if host.is_some_and(|record| {
            observed.is_none_or(|session| {
                chrono::DateTime::parse_from_rfc3339(&record.started_at)
                    .is_ok_and(|started| session.last_event_at < started)
            })
        }) {
            row["state"] = json!("waiting_for_history");
        }
        // Some agents (Antigravity) report the chat's attachment folder, which Noyce names after
        // the host and passes with `--add-dir`, as their working folder. The chat still belongs
        // to the project it runs in, so group and name it by that, never by the attachment folder.
        let host_id = mapping
            .as_ref()
            .map(|(host, _, _)| host.as_str())
            .or(host.map(|record| record.session_id.as_str()))
            .unwrap_or(id);
        let chat_repo = host
            .map(|record| record.repo_path.clone())
            .or_else(|| launch.as_ref().map(|launch| launch.repo.clone()))
            .filter(|path| !path.trim().is_empty());
        let unassigned_project = row["project_id"]
            .as_str()
            .and_then(|project| project_names.get(project))
            .is_some_and(|name| name == noyce_core::UNASSIGNED_NAME)
            || row["project_name"].as_str() == Some(noyce_core::UNASSIGNED_NAME);
        if (row["project_id"].as_str() == Some(attachment_folder_project_id(host_id).as_str())
            || unassigned_project)
            && let Some(repo) = chat_repo
        {
            row["project_id"] = json!(folder_project(&repo).id);
            row["project_name"] = Value::Null;
            row["repo_path"] = json!(repo);
        }
        let observed_repo = db
            .get_session_focus_target(native)?
            .and_then(|target| target.repo_root)
            .or_else(|| launch.as_ref().map(|launch| launch.repo.clone()));
        if row.get("repo_path").and_then(Value::as_str).is_none()
            && let Some(repo) = host
                .map(|record| record.repo_path.as_str())
                .or(observed_repo.as_deref())
                .filter(|path| !path.trim().is_empty())
        {
            row["repo_path"] = json!(repo);
        }
        // The project name for the phone's list: the project's own, else the folder's name.
        if row["project_name"].as_str().is_none_or(str::is_empty) {
            let from_project = row["project_id"]
                .as_str()
                .and_then(|project| project_names.get(project).cloned());
            let from_path = row["repo_path"]
                .as_str()
                .and_then(|path| Path::new(path).file_name())
                .map(|name| name.to_string_lossy().into_owned());
            if let Some(name) = from_project.or(from_path).filter(|name| !name.is_empty()) {
                row["project_name"] = json!(name);
            }
        }
        // Loose chats (home folder, a drive root, Desktop...) share the "no project" entry, named
        // "unknown". Show the chat's own folder instead; it still is not adopted as a project.
        if row["project_name"].as_str() == Some(noyce_core::UNASSIGNED_NAME)
            && let Some(name) = row["repo_path"].as_str().and_then(folder_label)
        {
            row["project_name"] = json!(name);
        }
        crate::tidy::describe(db, &root, &mut row);
        row["remote_exposed"] = json!(remote_exposed.contains(&root));
        if let Some(title) = crate::conversation_title(db, &root) {
            row["title"] = json!(title);
        }
        if !worker_labels.is_empty() || !by_jake.is_empty() {
            if by_jake.contains(&root) || member_ids.iter().any(|id| by_jake.contains(id)) {
                row["by_jake"] = json!(true);
            }
            if let Some(label) =
                crate::workers::label_for_conversation(&worker_labels, &root, native, &member_ids)
            {
                row["is_worker"] = json!(true);
                row["worker_label"] = json!(label);
                row["title"] = json!(label);
            }
        }
        if row["title"]
            .as_str()
            .is_none_or(|title| title.trim().is_empty() || title.eq_ignore_ascii_case("unknown"))
        {
            let folder_name = |path: String| {
                Path::new(&path)
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .filter(|name| name != "unknown" && !name.is_empty())
            };
            let label = db
                .get_session_focus_target(native)?
                .and_then(|target| target.repo_root)
                .and_then(folder_name)
                // A conversation Noyce launched always knows its folder, even with no
                // transcript yet, so name it after that instead of "Saved conversation".
                .or_else(|| {
                    db.conversation_launch(&root)
                        .ok()
                        .flatten()
                        .and_then(|launch| folder_name(launch.repo))
                })
                .unwrap_or_else(|| "Saved conversation".into());
            row["title"] = json!(format!(
                "{label} · {}",
                row["last_event_at"]
                    .as_str()
                    .unwrap_or("")
                    .get(..10)
                    .unwrap_or("")
            ));
        }
        // Older phones read a pick the transcript does not report yet from here.
        if let Some(model) = shown_model
            && observed.and_then(|session| session.model.as_deref()) != Some(model.as_str())
        {
            row["requested_model"] = json!(model);
        }
        let explicit_or_member_pid = db.conversation_profile(&root).ok().flatten().or_else(|| {
            db.resolved_conversation_profile_id(&root)
                .ok()
                .filter(|pid| pid != noyce_core::profiles::DEFAULT_PROFILE_ID)
        });
        let resolved_pid = explicit_or_member_pid.or_else(|| {
            let repo = row["repo_path"].as_str().filter(|s| !s.trim().is_empty())?;
            let remote_url = if has_repo_rules {
                remote_urls
                    .entry(repo.to_owned())
                    .or_insert_with(|| {
                        noyce_platform::resolve_git_repo_and_remote(Path::new(repo)).1
                    })
                    .as_deref()
            } else {
                None
            };
            let res = noyce_core::profiles::resolve_profile(
                &profiles,
                &noyce_core::profiles::ProfileResolutionInput {
                    explicit_profile_id: None,
                    repo_remote_url: remote_url,
                    folder_path: Some(repo),
                    active_profile_id: None,
                    home_dir: Some(&home_dir),
                },
            )
            .ok()?;
            if matches!(
                res.source,
                noyce_core::profiles::ProfileMatchSource::RepoRule
                    | noyce_core::profiles::ProfileMatchSource::FolderRule
            ) || res.profile_id != noyce_core::profiles::DEFAULT_PROFILE_ID
            {
                Some(res.profile_id)
            } else {
                None
            }
        });
        if let Some(pid) = resolved_pid {
            row["profile_id"] = json!(pid);
            if let Some(profile) = profiles
                .iter()
                .find(|p| p.id == pid)
                .cloned()
                .or_else(|| db.get_profile(&pid).ok().flatten())
            {
                row["profile_label"] = json!(profile.name);
                row["profile_color"] = json!(profile.color);
            } else if let Ok(Some(profile)) = db.get_provider_profile(&pid) {
                row["profile_label"] = json!(profile.label);
            }
        }
        visible.push(row);
    }
    name_subagents_by_task(db, &mut visible);
    Ok((visible, unshared))
}

pub(crate) fn conversation_session_id(
    id: &str,
    sessions: &[Session],
    hosted: &[noyce_pty::SessionRecord],
) -> String {
    session_bindings(sessions, hosted)
        .into_iter()
        .find(|(_, record)| record.session_id == id)
        .map_or_else(|| id.to_owned(), |(session, _)| session.id.clone())
}

pub(crate) fn session_host<'a>(
    session: &Session,
    sessions: &[Session],
    hosted: &'a [noyce_pty::SessionRecord],
) -> Option<&'a noyce_pty::SessionRecord> {
    session_bindings(sessions, hosted)
        .into_iter()
        .find(|(candidate, _)| candidate.id == session.id)
        .map(|(_, record)| record)
}

/// Returns native session IDs whose Noyce PTY host process is currently alive.
pub(crate) fn live_hosted_native_ids(db: &Database) -> Vec<String> {
    let hosted = noyce_pty::try_list_active_sessions().unwrap_or_default();
    if hosted.is_empty() {
        return Vec::new();
    }
    let host_ids: Vec<String> = hosted
        .iter()
        .map(|record| record.session_id.clone())
        .collect();
    let mut native_ids = db.native_ids_for_hosts(&host_ids).unwrap_or_default();
    for id in host_ids
        .iter()
        .chain(hosted.iter().filter_map(|host| host.native_id.as_ref()))
    {
        if !native_ids.contains(id) {
            native_ids.push(id.clone());
        }
    }
    let sessions = binding_sessions(db, &[], &hosted).unwrap_or_default();
    for (session, _) in session_bindings(&sessions, &hosted) {
        if !native_ids.contains(&session.id) {
            native_ids.push(session.id.clone());
        }
    }
    native_ids
}

type Repository = (Option<PathBuf>, Option<String>);

/// The repository and remote of a host's folder. Most callers hold the shared database lock and
/// ask again and again, and the folder's disk can take seconds to answer: an answer is kept for
/// half a minute, and [`sync_bindings`] asks before it takes the lock.
fn repository_of(folder: &Path) -> Repository {
    const KEPT: std::time::Duration = std::time::Duration::from_secs(30);
    static ANSWERS: LazyLock<StdMutex<HashMap<PathBuf, (Instant, Repository)>>> =
        LazyLock::new(StdMutex::default);
    let answers = || ANSWERS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, known)) = answers().get(folder).filter(|(at, _)| at.elapsed() < KEPT) {
        return known.clone();
    }
    let found = noyce_platform::resolve_git_repo_and_remote(folder);
    let mut answers = answers();
    answers.retain(|_, (at, _)| at.elapsed() < KEPT);
    answers.insert(folder.to_owned(), (Instant::now(), found.clone()));
    found
}

/// Resolves unique native/hosted pairs with repository discovery once per host.
pub(crate) fn session_bindings<'s, 'h>(
    sessions: &'s [Session],
    hosted: &'h [noyce_pty::SessionRecord],
) -> Vec<(&'s Session, &'h noyce_pty::SessionRecord)> {
    let bindings = hosted
        .iter()
        .filter_map(|record| {
            // A host that knows its native conversation binds to exactly that one.
            if let Some(known) = record
                .native_id
                .as_deref()
                .and_then(|native| sessions.iter().find(|candidate| candidate.id == native))
            {
                return Some((known, record));
            }
            let mut exact = sessions.iter().filter(|candidate| {
                Some(record.child_pid) == candidate.pid || record.session_id == candidate.id
            });
            if let Some(candidate) = exact.next() {
                return exact.next().is_none().then_some((candidate, record));
            }
            // Its transcript is not ingested yet: guessing now would claim a neighbour's.
            if record.native_id.is_some() {
                return None;
            }
            let agent = match record.agent.as_str() {
                "claude" => "claude-code",
                "agy" => "antigravity",
                other => other,
            };
            let path = Path::new(&record.repo_path);
            let (root, remote) = repository_of(path);
            let root = root.as_deref().unwrap_or(path);
            let project = Project::from_origin(remote.as_deref(), &root.to_string_lossy(), None);
            let workspace_project = Project::from_origin(None, &record.repo_path, None);
            // Some agents (Antigravity) report the chat's attachment folder, which Noyce passes
            // with `--add-dir` and names after the host, as their working folder. That names this
            // launch exactly, so it binds whenever it starts.
            let attachments_project = Project::from_origin(
                None,
                &noyce_platform::attachments_root()
                    .join(&record.session_id)
                    .to_string_lossy(),
                None,
            );
            let started = chrono::DateTime::parse_from_rfc3339(&record.started_at).ok()?;
            let matching: Vec<&'s Session> = sessions
                .iter()
                .filter(|candidate| {
                    !hosted.iter().any(|other| {
                        other.session_id != record.session_id
                            && (Some(other.child_pid) == candidate.pid
                                || other.session_id == candidate.id
                                || other.native_id.as_deref() == Some(candidate.id.as_str()))
                    }) && agent == candidate.agent.as_str()
                        // A desktop application or IDE conversation is never a CLI we launched.
                        && !matches!(
                            candidate.surface,
                            noyce_core::Surface::DesktopApp | noyce_core::Surface::Ide
                        )
                        && candidate.last_event_at >= started - chrono::Duration::seconds(1)
                        && (attachments_project.id == candidate.project_id
                            || ((project.id == candidate.project_id
                                || workspace_project.id == candidate.project_id)
                                && started_with(record, candidate.started_at)))
                })
                .collect();
            pick_unique_binding_candidate(&matching, &started).map(|candidate| (candidate, record))
        })
        .collect::<Vec<_>>();
    bindings
        .iter()
        .filter(|(session, _)| {
            bindings
                .iter()
                .filter(|(candidate, _)| candidate.id == session.id)
                .count()
                == 1
        })
        .copied()
        .collect()
}

/// Puts the cloud snapshot's chat rows under the same ids the live list uses. The snapshot reads
/// native sessions, whose ids change when an agent starts a new log file for a later turn; the live
/// list and the phone's saved copy key chats by the durable conversation id. Without this the
/// phone shows one chat twice and loses the open one. Several native sessions of one conversation
/// collapse into the newest, a deleted conversation is left out, and each row says whether Noyce
/// owns the chat (`managed`) so the phone does not label it an external session.
pub(crate) fn snapshot_conversation_rows(
    db: &Database,
    rows: Vec<Value>,
    live_hosted: &[String],
) -> Vec<Value> {
    let mut hidden = db.hidden_conversations().unwrap_or_default();
    hidden.extend(db.private_chat_ids().unwrap_or_default());
    let mut out: Vec<Value> = Vec::new();
    for mut row in rows {
        let native = row["id"].as_str().unwrap_or_default().to_owned();
        let root = db
            .conversation_id(&native)
            .unwrap_or_else(|_| native.clone());
        if hidden.contains(&native) || hidden.contains(&root) {
            continue;
        }
        let managed = live_hosted.contains(&native)
            || (db.conversation_launch(&root).ok().flatten().is_some()
                && !external_surface(row["surface"].as_str().unwrap_or_default()));
        row["id"] = json!(root);
        row["managed"] = json!(managed);
        match out.iter_mut().find(|seen| seen["id"] == row["id"]) {
            Some(seen) if row["last_event_at"].as_str() > seen["last_event_at"].as_str() => {
                *seen = row;
            }
            Some(_) => {}
            None => out.push(row),
        }
    }
    out
}

/// The project id of the attachment folder Noyce gives the chat hosted as `host_id`.
fn attachment_folder_project_id(host_id: &str) -> String {
    Project::from_origin(
        None,
        &noyce_platform::attachments_root()
            .join(host_id)
            .to_string_lossy(),
        None,
    )
    .id
}

/// For a chat listed under the folder `project_name`: when that folder is the chat's own
/// attachment folder (named after its host) or unassigned (`unknown`), the project and folder
/// the chat runs in.
pub(crate) fn attachment_folder_chat_project(
    db: &Database,
    id: &str,
    project_name: &str,
) -> Option<(Project, String)> {
    let host_id = db
        .conversation_target(id)
        .ok()
        .flatten()
        .map_or_else(|| id.to_owned(), |(host, _, _)| host);
    if project_name != host_id && project_name != noyce_core::UNASSIGNED_NAME {
        return None;
    }
    let repo = db
        .conversation_launch(&host_id)
        .ok()
        .flatten()
        .map(|launch| launch.repo)
        .or_else(|| {
            noyce_pty::list_active_sessions()
                .into_iter()
                .find(|record| record.session_id == host_id)
                .map(|record| record.repo_path)
        })
        .filter(|path| !path.trim().is_empty())?;
    Some((folder_project(&repo), repo))
}

/// The project a folder belongs to, keyed like ingestion keys it (by its Git remote if any).
fn folder_project(folder: &str) -> Project {
    let path = Path::new(folder);
    let (root, remote) = noyce_platform::resolve_git_repo_and_remote(path);
    let root = root.as_deref().unwrap_or(path);
    Project::from_origin(remote.as_deref(), &root.to_string_lossy(), None)
}

fn pick_unique_binding_candidate<'s>(
    matching: &[&'s Session],
    started: &chrono::DateTime<chrono::FixedOffset>,
) -> Option<&'s Session> {
    if let [only] = matching {
        return Some(*only);
    }
    let after_start: Vec<&'s Session> = matching
        .iter()
        .copied()
        .filter(|candidate| candidate.started_at >= *started)
        .collect();
    if let [only] = after_start.as_slice() {
        return Some(*only);
    }
    let pool = if after_start.is_empty() {
        matching
    } else {
        after_start.as_slice()
    };
    let active: Vec<&'s Session> = pool
        .iter()
        .copied()
        .filter(|candidate| !matches!(candidate.state, noyce_core::SessionState::Ended))
        .collect();
    if let [only] = active.as_slice() {
        Some(*only)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_loose_chat_is_named_after_its_own_folder() {
        assert_eq!(super::folder_label("/home/wahaj").as_deref(), Some("wahaj"));
        assert_eq!(
            super::folder_label(r"C:\Users\Wahaj\Desktop\").as_deref(),
            Some("Desktop")
        );
        assert_eq!(
            super::folder_label(r"\\wsl.localhost\Ubuntu\home\a").as_deref(),
            Some("a")
        );
        assert_eq!(super::folder_label("C:/"), None);
        assert_eq!(super::folder_label("/"), None);
    }

    use super::*;

    #[tokio::test]
    async fn identical_builds_in_flight_share_one_result() {
        let builds = Arc::new(AtomicU64::new(0));
        let build = |builds: Arc<AtomicU64>| async move {
            builds.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            json!({"type":"sessions"})
        };
        let key = "coalesce-test".to_owned();
        let (first, second) = tokio::join!(
            coalesced(key.clone(), build(Arc::clone(&builds))),
            coalesced(key.clone(), build(Arc::clone(&builds))),
        );
        assert_eq!(first, second);
        assert_eq!(builds.load(Ordering::SeqCst), 1, "the second request joins");
        coalesced(key, build(Arc::clone(&builds))).await;
        assert_eq!(
            builds.load(Ordering::SeqCst),
            2,
            "a finished build is not reused"
        );
    }

    /// The fastest of `runs` builds of the chat list over `count` sessions.
    fn sessions_page_time(count: usize, runs: usize) -> std::time::Duration {
        let mut db = Database::open_in_memory().expect("db");
        let project = Project::from_origin(None, "/repo/many", None);
        let now = chrono::Utc::now();
        let sessions: Vec<Session> = (0..count)
            .map(|index| Session {
                id: format!("codex:many-{index}"),
                agent: noyce_core::AgentId::Codex,
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some(format!("Chat {index}")),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now - chrono::Duration::seconds(index as i64),
            })
            .collect();
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture-many".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp-many".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
            .expect("commit");
        let sessions = db.list_active_sessions(usize::MAX).expect("sessions");
        assert_eq!(sessions.len(), count);
        (0..runs)
            .map(|_| {
                let started = std::time::Instant::now();
                let page = build_sessions_page(
                    &db,
                    &sessions,
                    &[],
                    &json!({"limit":200,"include_subagents":true}),
                    None,
                    "0:0",
                    CommandOrigin::Local,
                )
                .expect("page");
                assert_eq!(page["total_count"], count, "every chat is listed");
                started.elapsed()
            })
            .min()
            .expect("at least one run")
    }

    /// 1,440 chats once took 40 s because every row ran a query per session. The build must grow
    /// with the number of chats, not with its square: eight times the chats, far less than
    /// sixty-four times the time.
    #[test]
    fn sessions_page_build_grows_linearly_with_the_chat_count() {
        let small = sessions_page_time(200, 3);
        let large = sessions_page_time(1_600, 2);
        assert!(
            large < small * 30,
            "200 chats took {small:?}, 1,600 took {large:?}"
        );
    }

    #[test]
    fn agent_exit_reports_the_latest_host_and_hides_it_while_a_host_runs() {
        let db = Database::open_in_memory().expect("db");
        let stopped = noyce_pty::ExitInfo {
            exit_code: None,
            reason: noyce_pty::ExitReason::Stopped,
            at: "2026-12-02T10:00:00Z".into(),
            resumed: false,
            resume_error: None,
            at_start: false,
        };
        let mut asked = None;
        let exit = agent_exit_info(&db, "exit-chat", &[], |host| {
            asked = Some(host.to_owned());
            Some(stopped.clone())
        });
        assert_eq!(asked.as_deref(), Some("exit-chat"));
        assert_eq!(exit, Some(stopped.clone()));
        let running = noyce_pty::SessionRecord {
            session_id: "exit-chat".into(),
            agent: "codex".into(),
            repo_path: String::new(),
            model: None,
            host_pid: std::process::id(),
            child_pid: std::process::id(),
            port: 1,
            token: "t".into(),
            started_at: String::new(),
            native_id: None,
            first_input_at: None,
        };
        let hosted = std::slice::from_ref(&running);
        assert_eq!(
            agent_exit_info(&db, "exit-chat", hosted, |_| Some(stopped.clone())),
            None,
            "a host Noyce did not restart runs the chat"
        );
        let resumed = noyce_pty::ExitInfo {
            exit_code: None,
            resumed: true,
            ..stopped
        };
        assert_eq!(
            agent_exit_info(&db, "exit-chat", hosted, |_| Some(resumed.clone())),
            Some(resumed)
        );
    }

    #[tokio::test]
    async fn insights_answers_over_remote_without_the_published_snapshot() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let reply = dispatch(&db, json!({"type": "insights", "range": "30d"})).await;
        assert_eq!(reply["type"], "insights", "{reply}");
        assert!(reply["timeline"]["total_tokens"].is_number(), "{reply}");
        assert!(reply["activity_heatmap"]["days"].is_array(), "{reply}");
        assert!(reply["projects"].is_array(), "{reply}");
        let bad = dispatch(&db, json!({"type": "insights", "range": "1y"})).await;
        assert_eq!(bad["type"], "error", "{bad}");
    }

    #[tokio::test]
    async fn provider_usage_reports_every_provider_not_just_the_open_conversation() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let reply = dispatch(&db, json!({"type": "provider_usage"})).await;
        assert_eq!(reply["type"], "provider_usage");
        let providers = reply["providers"].as_array().expect("providers array");
        let names: Vec<&str> = providers
            .iter()
            .filter_map(|p| p["provider"].as_str())
            .collect();
        for expected in ["claude-code", "codex", "antigravity"] {
            assert!(names.contains(&expected), "missing {expected} in {names:?}");
        }
    }

    #[tokio::test]
    async fn host_capabilities_reports_platform_and_feature_flags() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let reply = dispatch(&db, json!({"type": "host_capabilities"})).await;
        assert_eq!(reply["type"], "host_capabilities");
        assert_eq!(reply["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(reply["loopback_only"], true);
        assert_eq!(reply["headless_ready"], true);
        assert_eq!(reply["platform"], std::env::consts::OS);
        assert_eq!(reply["features"]["files"], true);
        assert_eq!(reply["features"]["approvals"], true);
        assert_eq!(reply["features"]["terminal_push"], true);
        assert_eq!(reply["features"]["shell_mode"], true);
    }

    #[test]
    fn a_live_owned_host_wins_over_a_transcript_desktop_or_ide_label() {
        for surface in ["desktop_app", "ide"] {
            assert!(
                chat_is_managed(true, true, surface),
                "live host owns {surface}"
            );
            assert!(
                !chat_is_managed(false, true, surface),
                "launch history alone never owns {surface}"
            );
        }
    }

    #[test]
    fn managed_chats_are_owned_by_noyce_and_not_running_in_another_app() {
        assert!(!chat_is_managed(false, false, "cli"));
        assert!(chat_is_managed(true, false, "cli"));
        assert!(chat_is_managed(false, true, "cli"));
        assert!(!chat_is_managed(false, true, "desktop_app"));
        assert!(!chat_is_managed(false, true, "ide"));
    }

    #[test]
    fn external_surfaces_are_read_only() {
        assert!(external_surface("desktop_app"));
        assert!(external_surface("ide"));
        assert!(!external_surface("cli"));
    }

    #[test]
    fn desktop_app_session_with_stale_launch_is_observed_read_only() {
        let mut db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "fixture", None);
        let session = Session {
            id: "agy-desktop".into(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::DesktopApp,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Ended,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            &[project],
            std::slice::from_ref(&session),
            &[],
            &[],
            &[],
            &cp,
        )
        .expect("session");
        db.save_conversation_launch("agy-desktop", "antigravity", "fixture", None)
            .expect("stale launch");
        db.insert_chat_event(&noyce_core::ChatEvent {
            event_id: "m1".into(),
            session_id: "agy-desktop".into(),
            turn_index: 0,
            role: noyce_core::ChatRole::User,
            content: "hello".into(),
            created_at: now,
            tool_name: None,
            status: None,
        })
        .expect("chat");
        let rows = conversation_sessions(&db, std::slice::from_ref(&session), &[]).expect("rows");
        let row = rows
            .iter()
            .find(|row| row["id"] == "agy-desktop")
            .expect("desktop app row");
        assert_eq!(row["surface_label"], "Antigravity 2.0");
        assert_eq!(row["source"], "imported");
        assert_eq!(row["can_resume"], false);
        assert_eq!(row["can_prompt"], false);
        assert_eq!(row["delivery_capability"]["mode"], "observed_read_only");
        assert_eq!(row["delivery_capability"]["can_queue"], false);
    }

    #[test]
    fn stale_observed_execution_is_not_shown_as_running() {
        let mut session = Session {
            id: "antigravity:old".into(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::Ide,
            project_id: "p".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Tool,
            pid: None,
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now() - chrono::Duration::hours(13),
        };
        assert_eq!(displayed_state(&session, false), "idle");
        assert_eq!(displayed_state(&session, true), "tool");
        session.last_event_at = chrono::Utc::now();
        assert_eq!(displayed_state(&session, false), "tool");
    }

    #[test]
    fn every_provider_separates_owned_imported_and_subagent_history() {
        let agents = ["claude-code", "codex", "antigravity"];
        let mut rows = Vec::new();
        for agent in agents {
            for source in ["managed", "imported"] {
                rows.push(json!({"id":format!("{agent}-{source}"),"agent":agent,"source":source,"title":agent,"parent_session_id":null,"state":"idle"}));
            }
            rows.push(json!({"id":format!("{agent}-child"),"agent":agent,"source":"imported","title":"Child","parent_session_id":"parent","state":"idle"}));
        }
        for agent in agents {
            let owned = conversation_page(rows.clone(), &json!({"agent":agent,"source":"managed"}));
            assert_eq!(owned["total_count"], 1, "{agent}");
            let imported =
                conversation_page(rows.clone(), &json!({"agent":agent,"source":"imported"}));
            assert_eq!(imported["total_count"], 1, "{agent}");
            // A subagent is never a chat of its own, also when its chat is not listed.
            let children = conversation_page(
                rows.clone(),
                &json!({"agent":agent,"source":"imported","include_subagents":true}),
            );
            assert_eq!(children["total_count"], 1, "{agent}");
        }
    }

    #[test]
    fn conversation_history_does_not_truncate_at_one_hundred() {
        let now = chrono::Utc::now();
        let sessions: Vec<_> = (0..205)
            .map(|i| Session {
                id: format!("codex:saved-{i}"),
                agent: noyce_core::AgentId::Codex,
                surface: noyce_core::Surface::Cli,
                project_id: "test".into(),
                parent_session_id: None,
                model: None,
                title: None,
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            })
            .collect();
        assert_eq!(remote_sessions(&sessions, &[]).len(), 205);
    }

    #[test]
    fn hosted_session_binds_to_exact_subdirectory_without_git_origin_in_log() {
        let repo = tempfile::tempdir().expect("repo");
        for args in [
            vec!["init", "--quiet"],
            vec![
                "remote",
                "add",
                "origin",
                "https://github.com/example/fixture.git",
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        }
        let workspace = repo.path().join("nested");
        std::fs::create_dir(&workspace).expect("workspace");
        let project = Project::from_origin(None, &workspace.to_string_lossy(), None);
        let now = chrono::Utc::now();
        let session = Session {
            id: "codex:native".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id,
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let record = noyce_pty::SessionRecord {
            session_id: "host".into(),
            agent: "codex".into(),
            repo_path: workspace.to_string_lossy().into_owned(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        assert_eq!(
            conversation_session_id(
                "host",
                std::slice::from_ref(&session),
                std::slice::from_ref(&record)
            ),
            "codex:native"
        );
        let duplicate = Session {
            id: "codex:ambiguous".into(),
            ..session.clone()
        };
        assert_eq!(
            conversation_session_id("host", &[session, duplicate], &[record]),
            "host",
            "ambiguous native sessions must remain unbound"
        );
    }

    #[tokio::test]
    async fn remote_launch_refuses_shells_before_workspace_access() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        for agent in ["terminal", "shell", "powershell", "unknown"] {
            let reply = dispatch(
                &db,
                json!({"type":"launch", "agent":agent, "repo_path":"missing-workspace"}),
            )
            .await;
            assert_eq!(reply["message"], "Remote launch supports agent CLIs only");
        }
    }

    #[test]
    fn conversation_binding_keeps_native_id_while_agent_is_thinking() {
        let now = chrono::Utc::now();
        let session = Session {
            id: "codex:native".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: "test".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: Some(12),
            started_at: now,
            last_event_at: now,
        };
        let record = noyce_pty::SessionRecord {
            session_id: "codex-host".into(),
            agent: "codex".into(),
            repo_path: "unused".into(),
            model: None,
            host_pid: 11,
            child_pid: 12,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        assert_eq!(
            conversation_session_id(
                "codex-host",
                std::slice::from_ref(&session),
                std::slice::from_ref(&record)
            ),
            "codex:native"
        );
        let db = Database::open_in_memory().expect("db");
        assert_eq!(
            conversation_sessions(&db, std::slice::from_ref(&session), &[record])
                .expect("busy conversation")[0]["can_prompt"],
            false
        );
        let record = noyce_pty::SessionRecord {
            session_id: "first-turn".into(),
            agent: "codex".into(),
            repo_path: std::env::temp_dir().to_string_lossy().into_owned(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        assert_eq!(
            conversation_sessions(&db, &[], std::slice::from_ref(&record))
                .expect("new conversation")[0]["can_prompt"],
            true
        );
        assert_eq!(
            conversation_sessions(&db, &[], std::slice::from_ref(&record)).expect("hosted")[0]["can_prompt"],
            true
        );
        let shell = noyce_pty::SessionRecord {
            agent: "terminal".into(),
            ..record.clone()
        };
        assert!(
            conversation_sessions(&db, &[], &[shell])
                .expect("no shells")
                .iter()
                .all(|row| row["agent"] != "terminal")
        );
    }

    #[test]
    fn hosted_prompt_binding_requires_unique_recent_session() {
        let repo = tempfile::tempdir().expect("repo");
        let path = repo.path().to_string_lossy().into_owned();
        let now = chrono::Utc::now();
        let session = Session {
            id: "codex:native".to_owned(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: Project::from_origin(None, &path, None).id,
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let record = noyce_pty::SessionRecord {
            session_id: "codex-hosted".to_owned(),
            agent: "codex".to_owned(),
            repo_path: path,
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".to_owned(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        assert!(
            session_host(
                &session,
                std::slice::from_ref(&session),
                std::slice::from_ref(&record)
            )
            .is_some()
        );
        let mut other = session.clone();
        other.id = "codex:other".to_owned();
        let db = Database::open_in_memory().expect("db");
        let visible = conversation_sessions(
            &db,
            std::slice::from_ref(&session),
            std::slice::from_ref(&record),
        )
        .expect("one conversation");
        assert_eq!(visible.len(), 1, "a hosted session must not appear twice");
        assert_eq!(visible[0]["id"], record.session_id);
        assert_eq!(visible[0]["can_prompt"], true);
        let mut exact = session.clone();
        exact.pid = Some(record.child_pid);
        let mut unbound = record.clone();
        unbound.session_id = "new-unbound-host".into();
        unbound.child_pid += 1;
        assert_eq!(
            session_host(
                &exact,
                std::slice::from_ref(&exact),
                &[record.clone(), unbound]
            )
            .map(|record| record.session_id.as_str()),
            Some(record.session_id.as_str()),
            "an exact process binding wins over another terminal waiting for history"
        );
        assert!(session_host(&session, &[session.clone(), other], &[record]).is_none());
    }

    #[tokio::test]
    async fn an_unapproved_key_cannot_receive_an_enrollment_credential() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let address = listener.local_addr().expect("address");
        let relay = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.expect("desktop");
            let desktop = tokio_tungstenite::accept_async(tcp)
                .await
                .expect("desktop socket");
            let (tcp, _) = listener.accept().await.expect("phone");
            let phone = tokio_tungstenite::accept_async(tcp)
                .await
                .expect("phone socket");
            let (mut desktop_out, mut desktop_in) = desktop.split();
            let (mut phone_out, mut phone_in) = phone.split();
            loop {
                tokio::select! {
                    message=desktop_in.next()=>{let Some(Ok(message))=message else{break;};if phone_out.send(message).await.is_err(){break;}}
                    message=phone_in.next()=>{let Some(Ok(message))=message else{break;};if desktop_out.send(message).await.is_err(){break;}}
                }
            }
        });
        let home = tempfile::tempdir().expect("home");
        let path = home.path().join("trust.json");
        let approved = RemoteKeyPair::from_private([5; 32]);
        let attacker = RemoteKeyPair::from_private([6; 32]);
        let manager = RemoteManager::for_device(
            path.clone(),
            approved.public_key_hex(),
            std::sync::Weak::new(),
        );
        let base = format!("ws://{address}/relay");
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let status = manager
            .start_with_url(db, base.clone())
            .await
            .expect("approved room");
        let (mut phone, _) = tokio_tungstenite::connect_async(format!(
            "{base}/{}?role=phone",
            status.room_id.expect("room")
        ))
        .await
        .expect("phone");
        phone
            .send(Message::Binary(
                serde_json::to_vec(&json!({"type":"hello","public_key":attacker.public_key_hex()}))
                    .expect("hello")
                    .into(),
            ))
            .await
            .expect("hello");
        let response = tokio::time::timeout(std::time::Duration::from_secs(2), phone.next())
            .await
            .expect("rejected promptly");
        assert!(
            !matches!(response, Some(Ok(Message::Binary(_)))),
            "an unapproved key must receive no handshake or credential"
        );
        assert!(!path.exists(), "unapproved peers must not create trust");
        assert!(!manager.status().await.paired);
        relay.abort();
    }

    /// A relay that keeps the desktop connected tells it when the phone left. The desktop starts
    /// over on the connection it has: nothing meant for the phone that left reaches the next one,
    /// which gets no answer before it proves it is the paired phone.
    #[tokio::test]
    async fn a_phone_that_comes_back_starts_over_on_the_same_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let base = format!("ws://{}/relay", listener.local_addr().expect("address"));
        let home = tempfile::tempdir().expect("home");
        let first = RemoteKeyPair::from_private([5; 32]);
        let manager = RemoteManager::for_device(
            home.path().join("trust.json"),
            first.public_key_hex(),
            std::sync::Weak::new(),
        );
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        let accept = tokio::spawn(async move {
            let (tcp, _) = listener.accept().await.expect("desktop");
            let mut asked = String::new();
            #[expect(clippy::result_large_err, reason = "the library's own callback type")]
            let see = |request: &tokio_tungstenite::tungstenite::handshake::server::Request,
                       response| {
                asked = request.uri().to_string();
                Ok(response)
            };
            let socket = tokio_tungstenite::accept_hdr_async(tcp, see)
                .await
                .expect("desktop socket");
            (socket, asked, listener)
        });
        let status = manager.start_with_url(db, base).await.expect("room");
        let (mut relay, asked, _listener) = accept.await.expect("relay");
        assert!(asked.ends_with("?role=desktop&stays=1"), "{asked}");
        let room = status.room_id.expect("room");
        let desktop =
            RemoteKeyPair::parse_public_hex(&status.public_key.expect("key")).expect("key");
        let say = |value: &Value| Message::Binary(value.to_string().into());

        // The phone pairs.
        relay
            .send(say(
                &json!({"type":"hello","public_key":first.public_key_hex()}),
            ))
            .await
            .expect("hello");
        let challenge = next_plain(&mut relay).await;
        let context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
        let mut channel =
            RemoteChannel::new(&first, desktop, &context, PeerRole::Phone).expect("channel");
        let seal = |channel: &mut RemoteChannel, value: &Value| {
            let frame = channel.seal(value.to_string().as_bytes()).expect("seal");
            Message::Binary(serde_json::to_vec(&frame).expect("frame").into())
        };
        let enroll = seal(&mut channel, &json!({"type":"enroll"}));
        relay.send(enroll).await.expect("enroll");
        let trusted = next_packet(&mut relay, &mut channel).await;
        let secret = trusted["secret"].as_str().expect("secret").to_owned();
        // It asks something and is gone before the answer.
        let ask = seal(
            &mut channel,
            &json!({"type":"sessions","page":1,"limit":5,"request_id":"old"}),
        );
        relay.send(ask).await.expect("ask");
        relay
            .send(Message::Text("left".into()))
            .await
            .expect("left");
        loop {
            let it = relay.next().await.expect("open").expect("frame");
            if matches!(&it, Message::Text(text) if text.as_str() == "left") {
                break;
            }
        }
        assert!(!manager.status().await.paired, "no phone is here now");

        // It comes back with a key of its own for this session.
        let second = RemoteKeyPair::from_private([7; 32]);
        relay
            .send(say(
                &json!({"type":"hello","public_key":second.public_key_hex()}),
            ))
            .await
            .expect("hello again");
        let challenge = next_plain(&mut relay).await;
        assert_eq!(challenge["type"], "challenge");
        let silent =
            tokio::time::timeout(std::time::Duration::from_millis(400), relay.next()).await;
        assert!(
            silent.is_err(),
            "nothing before it proved who it is: {silent:?}"
        );
        let context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
        let mut channel =
            RemoteChannel::new(&second, desktop, &context, PeerRole::Phone).expect("channel");
        let what = format!("{context}:{}", second.public_key_hex());
        let proof = crate::jake::link::device_proof(&secret, &what).expect("proof");
        let resume = seal(&mut channel, &json!({"type":"resume","proof":proof}));
        relay.send(resume).await.expect("resume");
        assert_eq!(
            next_packet(&mut relay, &mut channel).await["type"],
            "resumed"
        );
        assert!(manager.status().await.paired);
    }

    /// The next frame of a relay that is not sealed.
    async fn next_plain<S>(socket: &mut S) -> Value
    where
        S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
            + Unpin,
    {
        let wait = std::time::Duration::from_secs(2);
        loop {
            let next = tokio::time::timeout(wait, socket.next()).await;
            if let Message::Binary(bytes) = next.expect("in time").expect("open").expect("frame") {
                return serde_json::from_slice(&bytes).expect("a plain frame");
            }
        }
    }

    /// Reads the next reply on a phone link, skipping change notices: the desktop announces changes
    /// (a newly paired device among them) whenever they happen, so they can arrive between replies.
    async fn next_packet<S>(socket: &mut S, channel: &mut RemoteChannel) -> Value
    where
        S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
            + Unpin,
    {
        loop {
            let bytes = socket
                .next()
                .await
                .expect("reply frame")
                .expect("websocket frame")
                .into_data();
            let frame: EncryptedRemoteFrame =
                serde_json::from_slice(&bytes).expect("encrypted reply");
            let chunk: Value =
                serde_json::from_slice(&channel.open(&frame).expect("decrypt reply"))
                    .expect("reply chunk");
            let packet: Value =
                serde_json::from_str(chunk["data"].as_str().expect("data")).expect("packet");
            if packet["type"] != "changed" {
                return packet;
            }
        }
    }

    /// Drives the real room loop over a loopback relay: a slow request and a slow terminal
    /// subscribe must not delay terminal replies, and frames keep being read meanwhile.
    #[tokio::test]
    async fn slow_requests_never_block_the_live_frame_loop() {
        if std::env::var_os("NOYCE_TEST_ISOLATED_LOOP").is_none() {
            let home = tempfile::tempdir().expect("isolated home");
            let output =
                std::process::Command::new(std::env::current_exe().expect("test executable"))
                    .args([
                        "--exact",
                        "remote::tests::slow_requests_never_block_the_live_frame_loop",
                    ])
                    .env("NOYCE_HOME", home.path())
                    .env("NOYCE_TEST_ISOLATED_LOOP", "1")
                    .output()
                    .expect("isolated loop test");
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let relay_task = tokio::spawn(async move {
            let (desktop_tcp, _) = listener.accept().await.expect("desktop");
            let desktop = tokio_tungstenite::accept_async(desktop_tcp)
                .await
                .expect("desktop websocket");
            let (phone_tcp, _) = listener.accept().await.expect("phone");
            let phone = tokio_tungstenite::accept_async(phone_tcp)
                .await
                .expect("phone websocket");
            let (mut desktop_out, mut desktop_in) = desktop.split();
            let (mut phone_out, mut phone_in) = phone.split();
            loop {
                tokio::select! {
                    message = desktop_in.next() => { let Some(Ok(message)) = message else { break; }; if phone_out.send(message).await.is_err() { break; } }
                    message = phone_in.next() => { let Some(Ok(message)) = message else { break; }; if desktop_out.send(message).await.is_err() { break; } }
                }
            }
        });
        let phone_keys = RemoteKeyPair::from_private([29; 32]);
        let manager = Arc::new(RemoteManager::for_device(
            crate::remote_trust::path(),
            phone_keys.public_key_hex(),
            std::sync::Weak::new(),
        ));
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        // Remote reaches only shared chats; the slow subscribe below must get past that check.
        db.lock()
            .await
            .set_conversation_remote_exposed("slow-resolve", true)
            .expect("share");
        let base = format!("ws://127.0.0.1:{port}/relay");
        let status = manager
            .start_with_url(db, base.clone())
            .await
            .expect("pairing");
        let room = status.room_id.expect("room");
        let desktop_public = RemoteKeyPair::parse_public_hex(&status.public_key.expect("public"))
            .expect("desktop key");
        let (mut phone, _) = tokio_tungstenite::connect_async(format!("{base}/{room}?role=phone"))
            .await
            .expect("phone connect");
        phone
            .send(Message::Binary(
                serde_json::to_vec(
                    &json!({"type":"hello","public_key":phone_keys.public_key_hex()}),
                )
                .expect("hello")
                .into(),
            ))
            .await
            .expect("hello");
        let challenge: Value = serde_json::from_slice(
            &phone
                .next()
                .await
                .expect("challenge")
                .expect("frame")
                .into_data(),
        )
        .expect("challenge json");
        let context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
        let mut channel =
            RemoteChannel::new(&phone_keys, desktop_public, &context, PeerRole::Phone)
                .expect("channel");
        let confirm = channel.seal(br#"{"type":"enroll"}"#).expect("seal");
        phone
            .send(Message::Binary(
                serde_json::to_vec(&confirm).expect("frame").into(),
            ))
            .await
            .expect("enroll");
        let trusted = tokio::time::timeout(
            std::time::Duration::from_secs(20),
            next_packet(&mut phone, &mut channel),
        )
        .await
        .expect("trusted");
        assert_eq!(trusted["type"], "trusted");

        async fn send(
            phone: &mut (impl futures_util::Sink<Message> + Unpin),
            channel: &mut RemoteChannel,
            request: Value,
        ) {
            let frame = channel
                .seal(&serde_json::to_vec(&request).expect("request"))
                .expect("seal");
            assert!(
                phone
                    .send(Message::Binary(
                        serde_json::to_vec(&frame).expect("frame").into()
                    ))
                    .await
                    .is_ok()
            );
        }
        for slow in [
            json!({"type":"test_slow","request_id":"slow"}),
            json!({"type":"terminal_subscribe","session_id":"slow-resolve","request_id":"slow"}),
        ] {
            send(&mut phone, &mut channel, slow).await;
            let began = std::time::Instant::now();
            send(
                &mut phone,
                &mut channel,
                json!({"type":"terminal_input","session_id":"nobody","text":"x","request_id":"i"}),
            )
            .await;
            send(
                &mut phone,
                &mut channel,
                json!({"type":"terminal_screen","session_id":"nobody","request_id":"s"}),
            )
            .await;
            send(
                &mut phone,
                &mut channel,
                json!({"type":"sessions","request_id":"l"}),
            )
            .await;
            let mut seen = std::collections::HashSet::new();
            while seen.len() < 3 {
                let reply = tokio::time::timeout(
                    std::time::Duration::from_secs(2),
                    next_packet(&mut phone, &mut channel),
                )
                .await
                .expect("reply while a slow request runs");
                assert_ne!(
                    reply["request_id"], "slow",
                    "the slow request must still be running: {reply}"
                );
                seen.insert(reply["request_id"].as_str().unwrap_or_default().to_owned());
            }
            assert!(
                began.elapsed() < std::time::Duration::from_millis(200),
                "took {:?}",
                began.elapsed()
            );
        }
        relay_task.abort();
    }

    #[tokio::test]
    async fn approved_device_enrolls_without_codes_and_resumes_after_restart() {
        if std::env::var_os("NOYCE_TEST_ISOLATED_PAIRING").is_none() {
            let home = tempfile::tempdir().expect("isolated pairing home");
            let output = std::process::Command::new(
                std::env::current_exe().expect("test executable"),
            )
            .args([
                "--exact",
                "remote::tests::approved_device_enrolls_without_codes_and_resumes_after_restart",
            ])
            .env("NOYCE_HOME", home.path())
            .env("NOYCE_TEST_ISOLATED_PAIRING", "1")
            .output()
            .expect("isolated pairing test");
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("listener");
        let port = listener.local_addr().expect("address").port();
        let relay_task = tokio::spawn(async move {
            loop {
                let (desktop_tcp, _) = listener.accept().await.expect("desktop");
                let desktop = tokio_tungstenite::accept_async(desktop_tcp)
                    .await
                    .expect("desktop websocket");
                let (phone_tcp, _) = listener.accept().await.expect("phone");
                let phone = tokio_tungstenite::accept_async(phone_tcp)
                    .await
                    .expect("phone websocket");
                let (mut desktop_out, mut desktop_in) = desktop.split();
                let (mut phone_out, mut phone_in) = phone.split();
                loop {
                    tokio::select! {
                        message = desktop_in.next() => {
                            let Some(Ok(message)) = message else { break; };
                            if phone_out.send(message).await.is_err() { break; }
                        }
                        message = phone_in.next() => {
                            let Some(Ok(message)) = message else { break; };
                            if desktop_out.send(message).await.is_err() { break; }
                        }
                    }
                }
            }
        });
        let phone_keys = RemoteKeyPair::from_private([23; 32]);
        let mut manager = Arc::new(RemoteManager::for_device(
            crate::remote_trust::path(),
            phone_keys.public_key_hex(),
            std::sync::Weak::new(),
        ));
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        // Network verification is explicit; normal test runs stay on loopback.
        let base = std::env::var("NOYCE_TEST_REMOTE_RELAY_URL")
            .unwrap_or_else(|_| format!("ws://127.0.0.1:{port}/relay"));
        let status = manager
            .start_with_url(db.clone(), base.clone())
            .await
            .expect("pairing");
        let room = status.room_id.expect("room");
        let desktop_public = RemoteKeyPair::parse_public_hex(&status.public_key.expect("public"))
            .expect("desktop key");
        let (mut phone_socket, _) =
            tokio_tungstenite::connect_async(format!("{base}/{room}?role=phone"))
                .await
                .expect("phone connect");
        phone_socket
            .send(Message::Binary(
                serde_json::to_vec(
                    &json!({"type":"hello","public_key":phone_keys.public_key_hex()}),
                )
                .expect("hello")
                .into(),
            ))
            .await
            .expect("send hello");
        let challenge = phone_socket
            .next()
            .await
            .expect("challenge")
            .expect("frame")
            .into_data();
        let challenge: Value = serde_json::from_slice(&challenge).expect("challenge json");
        let context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
        let mut phone_channel =
            RemoteChannel::new(&phone_keys, desktop_public, &context, PeerRole::Phone)
                .expect("channel");
        assert!(!manager.status().await.paired);
        let phone_confirm = phone_channel
            .seal(br#"{"type":"enroll"}"#)
            .expect("seal confirm");
        phone_socket
            .send(Message::Binary(
                serde_json::to_vec(&phone_confirm).expect("frame").into(),
            ))
            .await
            .expect("send confirm");
        // Pairing takes several seconds on a loaded machine; the deadline only guards against hangs.
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if manager.status().await.paired {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("paired");
        let trusted = next_packet(&mut phone_socket, &mut phone_channel).await;
        assert_eq!(trusted["type"], "trusted");
        let saved: DeviceTrust = serde_json::from_slice(
            &std::fs::read(crate::remote_trust::path()).expect("private trust file"),
        )
        .expect("trust");
        assert!(saved.valid(chrono::Utc::now().timestamp()));
        let request = phone_channel
            .seal(br#"{"type":"sessions"}"#)
            .expect("seal request");
        phone_socket
            .send(Message::Binary(
                serde_json::to_vec(&request).expect("frame").into(),
            ))
            .await
            .expect("request sessions");
        let sessions = next_packet(&mut phone_socket, &mut phone_channel).await;
        assert_eq!(sessions["type"], "sessions");
        assert_eq!(sessions["sessions"], json!([]));
        db.lock()
            .await
            .set_conversation_remote_exposed("fixture-host", true)
            .expect("share");
        let registry = crate::approvals::global();
        let scoped = registry
            .create_scoped(
                "codex",
                "fixture-host",
                "Bash",
                "git status",
                90,
                Some("git status in C:/fixture"),
            )
            .expect("scope fixture");
        let unrelated = registry
            .create("codex", "fixture-host", "Bash", "git diff", 90)
            .expect("unrelated fixture");
        for (request, expected_type) in [
            (json!({"type":"approvals"}), "approvals"),
            (
                json!({"type":"approval","id":scoped.id,"decision":"approve","scope":"provider_session"}),
                "approval_ack",
            ),
            (
                json!({"type":"approval","id":unrelated.id,"decision":"approve","scope":"provider_session"}),
                "error",
            ),
        ] {
            let frame = phone_channel
                .seal(&serde_json::to_vec(&request).expect("approval request"))
                .expect("seal");
            phone_socket
                .send(Message::Binary(
                    serde_json::to_vec(&frame).expect("frame").into(),
                ))
                .await
                .expect("send");
            let reply = next_packet(&mut phone_socket, &mut phone_channel).await;
            assert_eq!(reply["type"], expected_type);
            if expected_type == "approvals" {
                assert!(
                    reply["items"]
                        .as_array()
                        .expect("items")
                        .iter()
                        .any(|item| item["id"] == scoped.id
                            && item["native_session_scope"] == "git status in C:/fixture")
                );
            }
        }
        assert_eq!(
            registry.wait(&scoped.id).await,
            crate::approvals::Outcome::AllowForProviderSession
        );
        assert!(
            registry
                .pending()
                .iter()
                .any(|item| item.id == unrelated.id)
        );
        registry.cancel(&unrelated.id);

        let folder = tempfile::tempdir().expect("workspace browser root");
        std::fs::create_dir(folder.path().join("sample-workspace")).expect("workspace");
        std::fs::write(folder.path().join("private.txt"), "must not be returned").expect("file");
        // A phone browses only inside a project Noyce knows.
        db.lock()
            .await
            .save_conversation_launch(
                "browse-chat",
                "codex",
                &folder.path().to_string_lossy(),
                None,
            )
            .expect("project");
        let request = phone_channel
            .seal(
                &serde_json::to_vec(&json!({"type":"workspaces","path":folder.path()}))
                    .expect("request"),
            )
            .expect("seal");
        phone_socket
            .send(Message::Binary(
                serde_json::to_vec(&request).expect("frame").into(),
            ))
            .await
            .expect("send folders");
        let listing = next_packet(&mut phone_socket, &mut phone_channel).await;
        assert_eq!(listing["type"], "workspaces");
        assert_eq!(listing["folders"].as_array().expect("folders").len(), 1);
        assert_eq!(listing["folders"][0]["name"], "sample-workspace");
        assert!(!listing.to_string().contains("private.txt"));
        // A phone that comes back after a lock may reach the desktop over a link the relay swapped in,
        // without the desktop's own link dropping. Its hello carries a new session key: the desktop
        // must answer with a fresh challenge (not ignore it) and accept a valid resume proof.
        {
            let returning = RemoteKeyPair::from_private([26; 32]);
            phone_socket
                .send(Message::Binary(
                    serde_json::to_vec(
                        &json!({"type":"hello","public_key":returning.public_key_hex()}),
                    )
                    .expect("hello")
                    .into(),
                ))
                .await
                .expect("returning hello");
            let challenge =
                tokio::time::timeout(std::time::Duration::from_secs(5), phone_socket.next())
                    .await
                    .expect("a returning phone gets a challenge")
                    .expect("challenge")
                    .expect("frame")
                    .into_data();
            let challenge: Value = serde_json::from_slice(&challenge).expect("challenge json");
            assert_eq!(challenge["type"], "challenge");
            let swapped_context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
            use hmac::{KeyInit as _, Mac as _};
            let mut proof =
                hmac::Hmac::<sha2::Sha256>::new_from_slice(&saved.secret).expect("proof key");
            proof.update(format!("{swapped_context}:{}", returning.public_key_hex()).as_bytes());
            let proof = crate::remote_trust::hex(&proof.finalize().into_bytes());
            let mut swapped = RemoteChannel::new(
                &returning,
                desktop_public,
                &swapped_context,
                PeerRole::Phone,
            )
            .expect("swapped channel");
            let frame = swapped
                .seal(&serde_json::to_vec(&json!({"type":"resume","proof":proof})).expect("proof"))
                .expect("sealed proof");
            phone_socket
                .send(Message::Binary(
                    serde_json::to_vec(&frame).expect("frame").into(),
                ))
                .await
                .expect("resume");
            let packet = next_packet(&mut phone_socket, &mut swapped).await;
            assert_eq!(packet["type"], "resumed");
        }
        for restart in [false, true] {
            phone_socket
                .close(None)
                .await
                .expect("phone background close");
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            if restart {
                let old = manager.current.lock().await.take().expect("old room");
                let _ = old.cancel.send(true);
                manager = Arc::new(RemoteManager::new());
                manager
                    .restore(db.clone())
                    .await
                    .expect("restore protected trust");
            }
            tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
            let (mut next, _) =
                tokio_tungstenite::connect_async(format!("{base}/{room}?role=phone"))
                    .await
                    .expect("reconnect phone");
            let keys = RemoteKeyPair::from_private([if restart { 25 } else { 24 }; 32]);
            next.send(Message::Binary(
                serde_json::to_vec(&json!({"type":"hello","public_key":keys.public_key_hex()}))
                    .expect("hello")
                    .into(),
            ))
            .await
            .expect("hello");
            let challenge = next
                .next()
                .await
                .expect("challenge")
                .expect("frame")
                .into_data();
            let challenge: Value = serde_json::from_slice(&challenge).expect("challenge json");
            let fresh_context = format!("{room}:{}", challenge["nonce"].as_str().expect("nonce"));
            assert_ne!(
                fresh_context, context,
                "reconnect must use fresh directional keys"
            );
            let proof_context = format!("{fresh_context}:{}", keys.public_key_hex());
            use hmac::{KeyInit as _, Mac as _};
            let mut proof =
                hmac::Hmac::<sha2::Sha256>::new_from_slice(&saved.secret).expect("proof key");
            proof.update(proof_context.as_bytes());
            let proof = crate::remote_trust::hex(&proof.finalize().into_bytes());
            let mut fresh =
                RemoteChannel::new(&keys, desktop_public, &fresh_context, PeerRole::Phone)
                    .expect("fresh channel");
            let frame = fresh
                .seal(&serde_json::to_vec(&json!({"type":"resume","proof":proof})).expect("proof"))
                .expect("sealed proof");
            next.send(Message::Binary(
                serde_json::to_vec(&frame).expect("frame").into(),
            ))
            .await
            .expect("resume");
            let packet = next_packet(&mut next, &mut fresh).await;
            assert_eq!(packet["type"], "resumed");
            assert!(manager.status().await.paired);
            for kind in [
                "continue_here",
                "worktree_merge",
                "worktree_discard",
                "worktree_open_pr",
                "interrupt",
                "approvals",
                "approval",
            ] {
                let active_room = manager.current.lock().await.clone().expect("room");
                let old = chrono::Utc::now().timestamp() - 61;
                active_room
                    .trusted
                    .lock()
                    .await
                    .as_mut()
                    .expect("trust")
                    .last_activity = old;
                let request = json!({"type":kind,"session_id":"missing-activity-session","id":"missing-request","decision":"deny","request_id":"activity-check-request"});
                let frame = fresh
                    .seal(&serde_json::to_vec(&request).expect("request"))
                    .expect("encrypted request");
                next.send(Message::Binary(
                    serde_json::to_vec(&frame).expect("frame").into(),
                ))
                .await
                .expect("send activity request");
                let refreshed = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                    loop {
                        if active_room
                            .trusted
                            .lock()
                            .await
                            .as_ref()
                            .expect("trust")
                            .last_activity
                            > old
                        {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                })
                .await;
                assert!(
                    refreshed.is_ok(),
                    "{kind} did not refresh authenticated room activity"
                );
            }
            phone_socket = next;
        }
        let old_room = manager.current.lock().await.clone().expect("room");
        old_room
            .trusted
            .lock()
            .await
            .as_mut()
            .expect("trust")
            .last_activity -= 61;
        let gate = manager.persistence.lock().await;
        let old = old_room.clone();
        let activity = tokio::spawn(async move {
            old.activity().await;
        });
        tokio::task::yield_now().await;
        let revoke_manager = manager.clone();
        let revoke = tokio::spawn(async move { revoke_manager.revoke().await });
        while manager.generation.load(Ordering::Acquire) == old_room.expected_generation {
            tokio::task::yield_now().await;
        }
        drop(gate);
        activity.await.expect("old activity");
        assert!(revoke.await.expect("revoke task").expect("revoke"));
        assert!(
            !crate::remote_trust::path().exists(),
            "a delayed save must not resurrect revoked trust"
        );
        assert!(
            old_room.establish_trust().await.is_err(),
            "a delayed confirmation must not resurrect revoked trust"
        );

        assert!(!manager.status().await.enabled);
        relay_task.abort();
    }

    #[test]
    fn handoff_notice_persists_in_new_conversation_and_deletes_without_resurrection() {
        if std::env::var_os("NOYCE_TEST_ISOLATED_HANDOFF").is_none() {
            let home = tempfile::tempdir().expect("isolated handoff home");
            let output = std::process::Command::new(std::env::current_exe().expect("test executable"))
                .args([
                    "--exact",
                    "remote::tests::handoff_notice_persists_in_new_conversation_and_deletes_without_resurrection",
                ])
                .env("NOYCE_HOME", home.path())
                .env("NOYCE_TEST_ISOLATED_HANDOFF", "1")
                .output()
                .expect("isolated handoff test");
            assert!(
                output.status.success(),
                "{} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        }
        let db = Database::open_in_memory().expect("db");
        let mut db = db;
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "fixture", None);
        let sessions = ["source", "new-native"].map(|id| Session {
            id: id.into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        });
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &cp)
            .expect("source metadata");
        let target = noyce_pty::SessionRecord {
            session_id: "new-host".into(),
            agent: "codex".into(),
            repo_path: "fixture".into(),
            model: Some("gpt-5.6-luna".into()),
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        record_model_change(&db, "source", &target).expect("persist request notice");
        db.insert_chat_event(&noyce_core::ChatEvent {
            event_id: "original-message".into(),
            session_id: "source".into(),
            turn_index: 0,
            role: noyce_core::ChatRole::User,
            content: "Keep our conversation".into(),
            created_at: now,
            tool_name: None,
            status: None,
        })
        .expect("original chat");
        let rows = conversation_chat(&db, "new-host", "new-native", &[], Some(500), None)
            .expect("bind notice");
        assert!(
            rows.iter()
                .any(|row| row.content == "Keep our conversation")
        );
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().any(|row| row.content.contains("gpt-5.6-luna")));
        assert_eq!(
            conversation_chat(&db, "new-host", "new-native", &[], Some(500), None)
                .expect("reload")
                .len(),
            2
        );
        let visible = conversation_sessions(&db, &sessions, &[]).expect("disconnected history");
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0]["id"], "source");
        assert_eq!(visible[0]["can_resume"], true);
        assert_eq!(visible[0]["title"], "Keep our conversation");
        db.insert_chat_event(&noyce_core::ChatEvent {
            event_id: "continued-prompt".into(),
            session_id: "new-native".into(),
            turn_index: 1,
            role: noyce_core::ChatRole::User,
            content:
                "<spawnt_context>\nInternal continuation data\n</spawnt_context>\n\nHello again"
                    .into(),
            created_at: now,
            tool_name: None,
            status: None,
        })
        .expect("continued prompt");
        let continued = conversation_chat(&db, "source", "source", &sessions, Some(500), None)
            .expect("same chat");
        assert_eq!(continued.len(), 3);
        assert_eq!(continued.last().expect("last").content, "Hello again");
        assert!(
            continued
                .iter()
                .all(|event| !event.content.contains("Internal continuation data"))
        );
        db.delete_session_chat_with_host("new-native", "new-host")
            .expect("delete both identities");
        assert!(
            conversation_chat(&db, "new-host", "new-native", &[], Some(500), None)
                .expect("reload after deletion")
                .is_empty()
        );
    }

    #[test]
    fn a_brief_prepared_for_one_agent_does_not_go_to_another() {
        let db = Database::open_in_memory().expect("db");
        db.save_conversation_launch("chat", "claude-code", "fixture", None)
            .expect("launch");
        let to = |agent: &str, model: &str| noyce_pty::SessionRecord {
            session_id: "chat".into(),
            agent: agent.into(),
            repo_path: "fixture".into(),
            model: Some(model.into()),
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        record_model_change(&db, "chat", &to("codex", "gpt-5.4")).expect("switch");
        let prepared = noyce_store::PendingHandoff {
            handoff_brief: Some("For Codex only".into()),
            ..Default::default()
        };
        db.save_pending_handoff("chat", &prepared).expect("prepare");
        record_model_change(&db, "chat", &to("codex", "gpt-5.5")).expect("other model");
        assert!(!db.pending_handoff("chat").expect("read").is_empty());
        record_model_change(&db, "chat", &to("antigravity", "pro")).expect("other agent");
        assert!(db.pending_handoff("chat").expect("read").is_empty());
    }

    #[test]
    fn record_model_change_attaches_preregistered_cross_provider_target() {
        let mut db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project {
            id: "proj-1".into(),
            canonical_key: "fixture".into(),
            repo_root: "fixture".into(),
            name: "fixture".into(),
            git_branch: None,
        };
        let source_session = Session {
            id: "codex:source".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gpt-6.1-sol".into()),
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(
            &[project],
            std::slice::from_ref(&source_session),
            &[],
            &[],
            &[],
            &cp,
        )
        .expect("source metadata");
        db.bind_conversation_host("source-host", "codex:source")
            .expect("bind source");
        let target = noyce_pty::SessionRecord {
            session_id: "switch-123".into(),
            agent: "antigravity".into(),
            repo_path: "fixture".into(),
            model: Some("gemini-4-hydrogen-medium".into()),
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        // Simulate a concurrent sync_conversation_bindings seeing the newly launched target host.
        sync_conversation_bindings(&db, &[source_session], std::slice::from_ref(&target))
            .expect("concurrent sync");
        record_model_change(&db, "source-host", &target)
            .expect("record cross-provider handoff despite pre-registered target");
        assert_eq!(
            db.conversation_id("switch-123").expect("shared root"),
            "source-host"
        );
        assert_eq!(
            db.conversation_target("source-host").expect("target"),
            Some(("switch-123".into(), None, true))
        );
    }

    #[test]
    fn record_model_change_reattaches_same_native_antigravity_resume_without_context_handoff() {
        for native in ["antigravity:conv-1", "agy:conv-1"] {
            assert_antigravity_resume_without_context(native);
        }
    }

    fn assert_antigravity_resume_without_context(native: &str) {
        let mut db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = noyce_core::Project {
            id: "proj-agy".into(),
            canonical_key: "fixture".into(),
            repo_root: "fixture".into(),
            name: "fixture".into(),
            git_branch: None,
        };
        let source_session = Session {
            id: native.into(),
            agent: noyce_core::AgentId::Antigravity,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("gemini-4-hydrogen-medium".into()),
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[source_session], &[], &[], &[], &cp)
            .expect("seed");
        db.save_conversation_launch("old-host", "antigravity", "fixture", None)
            .expect("launch");
        db.bind_conversation_host("old-host", native).expect("bind");

        let resumed = noyce_pty::SessionRecord {
            session_id: "resume-456".into(),
            agent: "antigravity".into(),
            repo_path: "fixture".into(),
            model: Some("gemini-4-neon-high".into()),
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: Some("antigravity:conv-1".into()),
            first_input_at: None,
        };
        // Apart from the transcript's ingest time on a coarse clock.
        std::thread::sleep(std::time::Duration::from_millis(5));
        record_model_change(&db, "old-host", &resumed).expect("reattach same native resume");
        assert_eq!(
            db.conversation_id("resume-456").expect("shared root"),
            "old-host"
        );
        assert_eq!(
            db.conversation_target("old-host").expect("target"),
            Some(("resume-456".into(), Some(native.into()), false))
        );
        assert_eq!(
            db.conversation_target("resume-456")
                .expect("target by new host"),
            Some(("resume-456".into(), Some(native.into()), false))
        );
        let launch = db
            .conversation_launch("resume-456")
            .expect("launch lookup")
            .expect("launch present");
        assert_eq!(launch.model.as_deref(), Some("gemini-4-neon-high"));
        // The switch is a pick: it shows before the agent's next turn reports it.
        for id in ["old-host", "resume-456", native, "antigravity:conv-1"] {
            assert_eq!(
                db.shown_model(id, None).expect("shown").as_deref(),
                Some("gemini-4-neon-high"),
                "{id}"
            );
        }
    }

    #[test]
    fn a_hosts_repository_is_not_looked_up_on_the_disk_every_time() {
        let repo = tempfile::tempdir().expect("repo");
        std::fs::create_dir(repo.path().join(".git")).expect("git folder");
        std::fs::write(
            repo.path().join(".git").join("config"),
            "[remote \"origin\"]\n\turl = https://example.com/shop.git\n",
        )
        .expect("config");
        let first = super::repository_of(repo.path());
        assert!(first.1.as_deref().is_some_and(|url| url.contains("shop")));
        std::fs::remove_dir_all(repo.path().join(".git")).expect("removed");
        assert_eq!(super::repository_of(repo.path()), first);
    }

    #[test]
    fn session_bindings_ignores_prior_session_in_same_repo() {
        let now = chrono::Utc::now();
        let repo = std::env::temp_dir().join("noyce-session-binding-test");
        let repo_str = repo.to_string_lossy().into_owned();
        let project = noyce_core::Project::from_origin(None, &repo_str, None);
        let prior_ended = noyce_core::Session {
            id: "claude-code:prior-old".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now - chrono::Duration::seconds(4),
            last_event_at: now - chrono::Duration::seconds(3),
        };
        let prior_boundary = noyce_core::Session {
            id: "claude-code:prior-boundary".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now - chrono::Duration::milliseconds(800),
            last_event_at: now - chrono::Duration::milliseconds(500),
        };
        let current = noyce_core::Session {
            id: "claude-code:current".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id,
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: now + chrono::Duration::seconds(2),
            last_event_at: now + chrono::Duration::seconds(3),
        };
        let hosted = noyce_pty::SessionRecord {
            session_id: "claude-current-host".into(),
            agent: "claude".into(),
            repo_path: repo_str,
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: now.to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        let sessions = [prior_ended, prior_boundary, current];
        let matched = session_bindings(&sessions, std::slice::from_ref(&hosted));
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].0.id, "claude-code:current");
        assert_eq!(matched[0].1.session_id, "claude-current-host");
    }

    fn late_session(
        agent: noyce_core::AgentId,
        id: &str,
        folder: &str,
        at: chrono::DateTime<chrono::Utc>,
    ) -> noyce_core::Session {
        noyce_core::Session {
            id: id.into(),
            agent,
            surface: noyce_core::Surface::Cli,
            project_id: noyce_core::Project::from_origin(None, folder, None).id,
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: at,
            last_event_at: at + chrono::Duration::seconds(5),
        }
    }

    fn late_host(
        agent: &str,
        id: &str,
        folder: &str,
        started: chrono::DateTime<chrono::Utc>,
        first_input: Option<chrono::DateTime<chrono::Utc>>,
    ) -> noyce_pty::SessionRecord {
        noyce_pty::SessionRecord {
            session_id: id.into(),
            agent: agent.into(),
            repo_path: folder.into(),
            model: None,
            host_pid: 1,
            child_pid: 2,
            port: 1,
            token: "test".into(),
            started_at: started.to_rfc3339(),
            native_id: None,
            first_input_at: first_input.map(|at| at.to_rfc3339()),
        }
    }

    /// Every agent starts its transcript at the first message, which may come long after the
    /// launch; the host's first input then anchors the match.
    #[test]
    fn a_transcript_started_long_after_launch_binds_from_the_first_input() {
        let folder = std::env::temp_dir()
            .join("noyce-late-binding")
            .to_string_lossy()
            .into_owned();
        let launched = chrono::Utc::now() - chrono::Duration::minutes(20);
        let typed = launched + chrono::Duration::minutes(12);
        for (host_agent, agent) in [
            ("codex", noyce_core::AgentId::Codex),
            ("claude", noyce_core::AgentId::ClaudeCode),
            ("antigravity", noyce_core::AgentId::Antigravity),
        ] {
            let session = late_session(
                agent,
                "native",
                &folder,
                typed + chrono::Duration::seconds(2),
            );
            let sessions = [session];
            let waiting = late_host(host_agent, "host", &folder, launched, None);
            assert!(
                session_bindings(&sessions, std::slice::from_ref(&waiting)).is_empty(),
                "{host_agent}: no input yet, so a later conversation in the folder is not claimed"
            );
            let typed_into = late_host(host_agent, "host", &folder, launched, Some(typed));
            let matched = session_bindings(&sessions, std::slice::from_ref(&typed_into));
            assert_eq!(matched.len(), 1, "{host_agent}");
        }
    }

    /// Two workers that start together, each in its own worktree of one repository, are the same
    /// project at the same time. Each chat stays one row, and hidden like its worker.
    #[test]
    fn workers_started_together_in_worktrees_of_one_repository_are_tied_by_folder() {
        for (host_agent, agent) in [
            ("claude-code", noyce_core::AgentId::ClaudeCode),
            ("codex", noyce_core::AgentId::Codex),
            ("agy", noyce_core::AgentId::Antigravity),
        ] {
            let home = tempfile::tempdir().expect("home");
            let mut db = Database::open_in_memory().expect("database");
            let origin = "https://github.com/acme/shop.git";
            let now = chrono::Utc::now();
            let (mut hosted, mut sessions, mut folders) = (Vec::new(), Vec::new(), Vec::new());
            for at in 0..2 {
                let folder = home.path().join(format!("host-{at}")).join("shop");
                std::fs::create_dir_all(folder.join(".git")).expect("git");
                let config = format!("[remote \"origin\"]\n\turl = {origin}\n");
                std::fs::write(folder.join(".git/config"), config).expect("config");
                let folder = folder.to_string_lossy().into_owned();
                let started = now + chrono::Duration::seconds(4 * at);
                // As a launch on Windows into WSL writes it, with a separator at the end.
                let launched = format!("{folder}{}", std::path::MAIN_SEPARATOR);
                hosted.push(late_host(
                    host_agent,
                    &format!("host-{at}"),
                    &launched,
                    started,
                    Some(started + chrono::Duration::seconds(2)),
                ));
                let mut session = late_session(
                    agent,
                    &format!("{}:native-{at}", agent.as_str()),
                    &folder,
                    started + chrono::Duration::seconds(4),
                );
                session.project_id = Project::from_origin(Some(origin), &folder, None).id;
                sessions.push(session);
                folders.push(folder);
            }
            let project = Project::from_origin(Some(origin), &folders[0], None);
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: "test".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: String::new(),
                last_ingested_at: now,
            };
            db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
                .expect("commit");
            assert!(session_bindings(&sessions, &hosted).is_empty(), "alike");
            // Until a transcript names its folder nothing is guessed.
            sync_conversation_bindings(&db, &sessions, &hosted).expect("sync");
            assert!(!needs_conversation_binding_sync(&db, &sessions, &hosted));
            for (session, folder) in sessions.iter().zip(&folders) {
                db.record_session_cwd(&session.id, folder).expect("folder");
            }
            assert!(needs_conversation_binding_sync(&db, &sessions, &hosted));
            let worker = |at: usize| {
                json!({ "id": format!("w{at}"), "label": format!("Part {at}"), "agent": host_agent,
                    "prompt": "Work", "session_id": format!("host-{at}"), "status": "running" })
            };
            let plan = json!([{ "id": "p", "title": "Fixes", "state": "running",
                "repo_path": folders[0], "max_concurrency": 2,
                "workers": [worker(0), worker(1)] }]);
            db.conn_execute_pref(crate::orchestration::PLANS_KEY, &plan.to_string())
                .expect("plan");
            sync_conversation_bindings(&db, &sessions, &hosted).expect("sync");
            assert!(!needs_conversation_binding_sync(&db, &sessions, &hosted));
            for (at, session) in sessions.iter().enumerate() {
                let native = &session.id;
                assert_eq!(db.conversation_id(native).unwrap(), format!("host-{at}"));
                assert!(crate::workers::lookup_session_state(&db, &format!("host-{at}")).is_some());
            }
            let rows = conversation_sessions(&db, &sessions, &hosted).expect("rows");
            assert_eq!(rows.len(), 2, "{host_agent}: {rows:?}");
            assert!(rows.iter().all(|row| row["is_worker"] == true), "{rows:?}");
            let live: Vec<String> = sessions.iter().map(|it| it.id.clone()).collect();
            let tray = crate::workers::tray_session_counts_with_hosts(&db, &live, &hosted);
            assert_eq!(tray.expect("tray").ongoing_count, 0, "{host_agent}");
        }
    }

    /// Two workers an older version left untied hours ago, their agents still running: opening a
    /// worker's own chat ties it, and it shows the messages of its transcript.
    #[test]
    fn a_pair_left_untied_for_hours_is_tied_when_a_chat_is_opened() {
        for (host_agent, agent) in [
            ("claude-code", noyce_core::AgentId::ClaudeCode),
            ("codex", noyce_core::AgentId::Codex),
            ("agy", noyce_core::AgentId::Antigravity),
        ] {
            let mut db = Database::open_in_memory().expect("database");
            let long_ago = chrono::Utc::now() - chrono::Duration::hours(9);
            let project =
                Project::from_origin(Some("https://github.com/acme/shop.git"), "/x", None);
            let (mut hosted, mut sessions) = (Vec::new(), Vec::new());
            for at in 0..2 {
                let started = long_ago + chrono::Duration::seconds(4 * at);
                let folder = format!("/worktrees/host-{at}/shop");
                hosted.push(late_host(
                    host_agent,
                    &format!("host-{at}"),
                    &folder,
                    started,
                    None,
                ));
                let id = format!("{}:native-{at}", agent.as_str());
                let mut session = late_session(agent, &id, &folder, started);
                session.project_id.clone_from(&project.id);
                session.last_event_at = chrono::Utc::now();
                sessions.push(session);
            }
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: "test".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: String::new(),
                last_ingested_at: long_ago,
            };
            db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
                .expect("commit");
            for (at, session) in sessions.iter().enumerate() {
                db.record_session_cwd(&session.id, &hosted[at].repo_path)
                    .expect("folder");
                // What the older version stored: the host alone.
                let host = &hosted[at];
                db.save_conversation_launch(&host.session_id, &host.agent, &host.repo_path, None)
                    .expect("launch");
                db.insert_chat_event(&noyce_core::ChatEvent {
                    event_id: format!("event-{at}"),
                    session_id: session.id.clone(),
                    turn_index: 1,
                    role: noyce_core::ChatRole::User,
                    content: format!("Task {at}"),
                    tool_name: None,
                    status: None,
                    created_at: session.started_at,
                })
                .expect("event");
            }
            for (at, session) in sessions.iter().enumerate() {
                let host = format!("host-{at}");
                let known = binding_sessions(&db, &[&host], &hosted).expect("sessions");
                let native = conversation_session_id(&host, &known, &hosted);
                // Opening the first ties both.
                let ties = conversation_chat_needs_sync(&db, &host, &native, &known, &hosted);
                assert_eq!(ties, at == 0, "{host_agent}");
                let bound = active_conversation_id(&db, &host, &known, &hosted).expect("bound");
                assert_eq!(bound, session.id);
                let shown = conversation_chat_readonly(&db, &host, &bound, None, None);
                let shown: Vec<_> = shown
                    .expect("chat")
                    .into_iter()
                    .map(|it| it.content)
                    .collect();
                assert_eq!(shown, [format!("Task {at}")], "{host_agent}");
            }
        }
    }

    /// A daemon on Windows writes a WSL folder as a share path, for the host and the transcript
    /// alike; only the separators and the end differ.
    #[test]
    fn a_folder_is_the_same_however_it_is_written() {
        for (launched, told) in [
            (
                "\\\\wsl.localhost\\Ubuntu\\home\\me\\shop\\",
                "\\\\wsl.localhost\\Ubuntu\\home\\me\\shop",
            ),
            ("C:\\Users\\me\\shop", "c:/Users/me/shop"),
            ("/home/me/shop/", "/home/me/shop"),
        ] {
            let mut db = Database::open_in_memory().expect("database");
            let now = chrono::Utc::now();
            let hosted = [late_host("claude-code", "host", launched, now, None)];
            // Another project by its id, so that only the folder can say it.
            let mut session =
                late_session(noyce_core::AgentId::ClaudeCode, "claude-code:n", "/x", now);
            let project = Project::from_origin(None, "/x", None);
            session.project_id.clone_from(&project.id);
            let checkpoint = noyce_store::SourceCheckpoint {
                file_path: "test".into(),
                last_read_offset: 0,
                file_size: 0,
                fingerprint: String::new(),
                last_ingested_at: now,
            };
            let sessions = [session];
            db.commit_batch(&[project], &sessions, &[], &[], &[], &checkpoint)
                .expect("commit");
            db.record_session_cwd("claude-code:n", told).expect("cwd");
            // Two hosts in the folder would be a guess.
            let twins = [
                hosted[0].clone(),
                late_host("claude-code", "twin", told, now, None),
            ];
            sync_conversation_bindings(&db, &sessions, &twins).expect("sync");
            let bound = |db: &Database| db.conversation_id("claude-code:n").expect("id");
            assert_eq!(bound(&db), "claude-code:n", "{told}");
            sync_conversation_bindings(&db, &sessions, &hosted).expect("sync");
            assert_eq!(bound(&db), "host", "{told}");
        }
    }

    /// Antigravity reports the chat's attachment folder (named after the host) as its folder.
    #[test]
    fn a_transcript_in_the_hosts_attachment_folder_binds_to_that_host() {
        let folder = std::env::temp_dir()
            .join("noyce-agy-binding")
            .to_string_lossy()
            .into_owned();
        let launched = chrono::Utc::now() - chrono::Duration::minutes(30);
        let attachments = noyce_platform::attachments_root()
            .join("antigravity-host")
            .to_string_lossy()
            .replace('\\', "/");
        let session = late_session(
            noyce_core::AgentId::Antigravity,
            "antigravity:native",
            &attachments,
            launched + chrono::Duration::minutes(20),
        );
        let sessions = [session];
        let host = late_host("antigravity", "antigravity-host", &folder, launched, None);
        let other = late_host("antigravity", "antigravity-other", &folder, launched, None);
        let hosted = [other, host];
        let matched = session_bindings(&sessions, &hosted);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].1.session_id, "antigravity-host");
    }

    /// A launched Claude row once carried the launch slug `claude`, which the console
    /// renders as "Unsupported agent" and the Claude Code filter skips.
    #[test]
    fn a_launched_row_carries_the_stored_agent_id() {
        let db = Database::open_in_memory().expect("database");
        let repo = tempfile::tempdir().expect("repo");
        let record = |agent: &str, id: &str| noyce_pty::SessionRecord {
            session_id: id.into(),
            agent: agent.into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: std::process::id(),
            child_pid: 0,
            port: 1,
            token: "test".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: None,
            first_input_at: None,
        };
        let hosted = [record("claude", "claude-1"), record("agy", "agy-1")];
        let rows = conversation_sessions(&db, &[], &hosted).expect("rows");
        let mut agents: Vec<&str> = rows
            .iter()
            .filter_map(|row| row["agent"].as_str())
            .collect();
        agents.sort_unstable();
        assert_eq!(agents, ["antigravity", "claude-code"]);
    }

    /// A transcript whose folder is the chat's attachment folder (Antigravity reports it) is
    /// grouped under the project the chat runs in, for every agent.
    #[test]
    fn a_chat_whose_transcript_sits_in_its_attachment_folder_keeps_its_project() {
        let repo = tempfile::tempdir().expect("repo");
        let repo_str = repo.path().to_string_lossy().into_owned();
        let folder = repo
            .path()
            .file_name()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        for (host_agent, agent) in [
            ("agy", noyce_core::AgentId::Antigravity),
            ("codex", noyce_core::AgentId::Codex),
            ("claude", noyce_core::AgentId::ClaudeCode),
        ] {
            let db = Database::open_in_memory().expect("database");
            let host_id = format!("{host_agent}-host");
            let native = format!("{}:native", agent.as_str());
            let attachments = noyce_platform::attachments_root()
                .join(&host_id)
                .to_string_lossy()
                .into_owned();
            let now = chrono::Utc::now();
            let session = Session {
                id: native.clone(),
                agent,
                surface: noyce_core::Surface::Cli,
                project_id: Project::from_origin(None, &attachments, None).id,
                parent_session_id: None,
                model: None,
                title: Some("Hello".into()),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now + chrono::Duration::seconds(5),
            };
            let record = noyce_pty::SessionRecord {
                session_id: host_id.clone(),
                agent: host_agent.into(),
                repo_path: repo_str.clone(),
                model: None,
                host_pid: std::process::id(),
                child_pid: 0,
                port: 1,
                token: "test".into(),
                started_at: (now - chrono::Duration::seconds(2)).to_rfc3339(),
                native_id: Some(native.clone()),
                first_input_at: None,
            };
            let sessions = [session];
            let rows =
                conversation_sessions(&db, &sessions, std::slice::from_ref(&record)).expect("rows");
            let row = rows
                .iter()
                .find(|row| row["host_id"] == host_id.as_str())
                .expect("hosted row");
            assert_eq!(
                row["project_id"],
                folder_project(&repo_str).id.as_str(),
                "{host_agent}"
            );
            assert_eq!(row["repo_path"], repo_str.as_str(), "{host_agent}");
            assert_eq!(row["project_name"], folder.as_str(), "{host_agent}");
        }
    }

    /// The desktop list names a chat by its folder; the attachment folder is named after the
    /// host, so such a row takes the folder the chat was launched in, for every agent.
    #[test]
    fn a_list_row_named_after_its_host_takes_the_launch_folder() {
        let repo = tempfile::tempdir().expect("repo");
        let repo_str = repo.path().to_string_lossy().into_owned();
        let db = Database::open_in_memory().expect("database");
        for agent in ["antigravity", "codex", "claude"] {
            let host = format!("{agent}-1796570160971628900");
            db.save_conversation_launch(&host, agent, &repo_str, None)
                .expect("launch");
            let (project, path) =
                attachment_folder_chat_project(&db, &host, &host).expect("override");
            assert_eq!(project.id, folder_project(&repo_str).id, "{agent}");
            assert_ne!(project.name, host, "{agent}");
            assert_eq!(path, repo_str, "{agent}");
            assert!(
                attachment_folder_chat_project(&db, &host, "my-project").is_none(),
                "{agent}: a real project name is kept"
            );
        }
    }

    /// Issue 351: a resumed host and a freshly launched protocol host in one repository both
    /// matched the new transcript by time, so neither bound and the launch split in two rows.
    #[test]
    fn hosts_that_know_their_native_session_bind_exactly_in_a_shared_repository() {
        let repo = tempfile::tempdir().expect("repo");
        let repo_str = repo.path().to_string_lossy().into_owned();
        let project = Project::from_origin(None, &repo_str, None);
        let now = chrono::Utc::now();
        let session = |id: &str, surface, started: chrono::DateTime<chrono::Utc>| Session {
            id: id.into(),
            agent: noyce_core::AgentId::Antigravity,
            surface,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: started,
            last_event_at: now + chrono::Duration::seconds(90),
        };
        let host = |id: &str, native: Option<&str>, started: chrono::DateTime<chrono::Utc>| {
            noyce_pty::SessionRecord {
                session_id: id.into(),
                agent: "antigravity".into(),
                repo_path: repo_str.clone(),
                model: None,
                host_pid: 1,
                child_pid: 0,
                port: 1,
                token: "test".into(),
                started_at: started.to_rfc3339(),
                native_id: native.map(str::to_owned),
                first_input_at: None,
            }
        };
        let sessions = [
            session(
                "antigravity:ide",
                noyce_core::Surface::DesktopApp,
                now - chrono::Duration::hours(4),
            ),
            session(
                "antigravity:new",
                noyce_core::Surface::Cli,
                now + chrono::Duration::seconds(80),
            ),
        ];
        let hosted = [
            host("resume-ide", Some("antigravity:ide"), now),
            host(
                "antigravity-launch",
                Some("antigravity:new"),
                now + chrono::Duration::seconds(50),
            ),
        ];
        let mut bound: Vec<_> = session_bindings(&sessions, &hosted)
            .into_iter()
            .map(|(session, record)| (session.id.clone(), record.session_id.clone()))
            .collect();
        bound.sort();
        assert_eq!(
            bound,
            [
                ("antigravity:ide".to_owned(), "resume-ide".to_owned()),
                (
                    "antigravity:new".to_owned(),
                    "antigravity-launch".to_owned()
                ),
            ]
        );

        // A host from an older build has no recorded native session; it must not steal the
        // transcript another host owns, nor a desktop application's conversation.
        let legacy = [
            host("legacy", None, now),
            host(
                "antigravity-launch",
                Some("antigravity:new"),
                now + chrono::Duration::seconds(50),
            ),
        ];
        let bound = session_bindings(&sessions, &legacy);
        assert_eq!(bound.len(), 1);
        assert_eq!(bound[0].1.session_id, "antigravity-launch");
    }

    #[test]
    fn large_remote_response_is_split_into_bounded_reassemblable_chunks() {
        let value = json!({"type":"chat","content":"long reply ".repeat(10000)});
        let parts = chunk_response(&value).expect("chunks");
        assert!(parts.len() > 1);
        assert!(
            parts
                .iter()
                .all(|part| serde_json::to_vec(part).expect("json").len() < 30000)
        );
        let joined = parts
            .iter()
            .map(|part| part["data"].as_str().expect("part"))
            .collect::<String>();
        assert_eq!(
            serde_json::from_str::<Value>(&joined).expect("response"),
            value
        );
        assert_eq!(parts.last().expect("last")["final"], true);
    }

    #[tokio::test]
    async fn remote_prompt_rejects_terminal_controls_and_commands() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        for text in ["", "hello\r/exit", "/exit", "hello\u{1b}[2J"] {
            let response = dispatch(
                &db,
                json!({"type":"prompt","session_id":"missing","text":text}),
            )
            .await;
            assert_eq!(response["message"], "Invalid prompt");
        }
    }

    #[tokio::test]
    async fn remote_prompt_uses_the_desktop_length_and_windows_line_endings() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        for text in ["a".repeat(5_000), "first\r\nsecond".to_owned()] {
            let response = dispatch(
                &db,
                json!({"type":"prompt","session_id":"missing","text":text}),
            )
            .await;
            assert_ne!(
                response["message"], "Invalid prompt",
                "valid text must reach session resolution"
            );
        }
        let response = dispatch(
            &db,
            json!({"type":"prompt","session_id":"missing","text":"a".repeat(100_001)}),
        )
        .await;
        assert_eq!(response["message"], "Invalid prompt");
    }

    #[tokio::test]
    async fn remote_switch_rejects_unknown_model_before_launch() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let response = dispatch(
            &db,
            json!({"type":"switch","session_id":"missing","model":"--yolo"}),
        )
        .await;
        assert_eq!(
            response["message"],
            "Could not prepare model switch. Check the selected agent and workspace on your desktop."
        );
    }

    #[test]
    fn subagents_stay_when_the_chat_goes_on_with_another_agent() {
        let mut rows = vec![
            json!({"id":"new","agent":"antigravity","state":"idle","alias_ids":["old","host"],"parent_session_id":null}),
            json!({"id":"a","agent":"codex","state":"idle","title":"Look at tests","parent_left":true,"parent_session_id":"old","started_at":"1","last_event_at":"1"}),
            json!({"id":"b","agent":"antigravity","state":"tool","live":{"state":"working"},"title":"Cut off","parent_left":true,"parent_session_id":"old","started_at":"2","last_event_at":"2"}),
            json!({"id":"c","agent":"antigravity","state":"idle","title":"New one","parent_session_id":"new","started_at":"3","last_event_at":"3"}),
        ];
        nest_subagents(&mut rows);
        assert_eq!(rows[0]["subagent_count"], 3);
        assert_eq!(rows[0]["subagents_ongoing"], 0);
        assert_eq!(rows[0]["state"], "idle");
        // Also when the chat came back to the same agent since.
        let cut_off = &rows[0]["subagents"][1];
        assert_eq!(cut_off["id"], "b");
        assert_eq!(cut_off["live"]["state"], "stopped");
    }

    #[test]
    fn subagents_get_real_names_and_a_working_parent_and_hide_when_unchecked() {
        let mut rows = vec![
            json!({"id":"p","state":"idle","title":"Parent","project_name":"Workspace","parent_session_id":null,"started_at":"2026-11-13T04:00:00Z","last_event_at":"2026-11-13T05:00:00Z"}),
            json!({"id":"a","state":"tool","title":"Wire watcher into daemon","parent_session_id":"p","started_at":"2026-11-13T04:10:00Z","last_event_at":"2026-11-13T05:10:00Z"}),
            json!({"id":"b","state":"thinking","title":"Subagent","parent_session_id":"p","started_at":"2026-11-13T04:05:00Z","last_event_at":"2026-11-13T05:05:00Z"}),
            json!({"id":"c","state":"idle","title":null,"parent_session_id":"p","started_at":"2026-11-13T04:20:00Z","last_event_at":"2026-11-13T05:01:00Z"}),
            json!({"id":"q","state":"idle","title":"Quiet","parent_session_id":null,"started_at":"2026-11-13T03:00:00Z","last_event_at":"2026-11-13T04:00:00Z"}),
            json!({"id":"o","state":"idle","title":"Orphan","parent_session_id":"gone","started_at":"2026-11-13T02:00:00Z","last_event_at":"2026-11-13T03:00:00Z"}),
        ];
        nest_subagents(&mut rows);
        assert_eq!(rows[0]["state"], "thinking");
        assert_eq!(rows[0]["state_label"], "Working · 2 subagents running");
        assert_eq!(rows[0]["subagents"][0]["parent_session_id"], "p");
        assert_eq!(rows[0]["subagents"][0]["project_name"], "Workspace");
        let names: Vec<_> = rows[0]["subagents"]
            .as_array()
            .expect("nested")
            .iter()
            .map(|child| {
                (
                    child["id"].as_str().expect("id"),
                    child["name"].as_str().expect("name"),
                )
            })
            .collect();
        assert_eq!(
            names,
            [
                ("a", "Wire watcher into daemon"),
                ("b", "Subagent 1"),
                ("c", "Subagent 3")
            ],
            "newest first, ordinals follow start order"
        );
        assert!(rows[4]["state_label"].is_null(), "no children, no rollup");
        let hidden = conversation_page(rows.clone(), &json!({}));
        let sessions = hidden["sessions"].as_array().expect("sessions");
        assert_eq!(sessions.len(), 2, "child rows leave the top level");
        assert!(sessions[0]["subagents"].is_null());
        assert_eq!(sessions[0]["subagent_count"], 3);
        let shown = conversation_page(rows, &json!({"include_subagents":true}));
        assert_eq!(
            shown["sessions"].as_array().expect("sessions").len(),
            2,
            "children stay nested under their chat; one whose chat is not listed is no chat either"
        );
        let parent = shown["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .find(|row| row["id"] == "p")
            .expect("parent");
        assert!(parent["subagents"].is_array());
    }

    /// Claude Code, Codex and Antigravity can end a turn while background subagents keep
    /// running. The parent's own turn end wins over the rollup: idle, ready for messages.
    #[test]
    fn a_parent_whose_turn_ended_is_not_working_for_its_background_subagents() {
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            let mut rows = vec![
                json!({"id":"p","agent":agent,"state":"idle","turn_ended":true,"live":{"state":"idle","basis":"exact","step":""},"parent_session_id":null,"last_event_at":"2026-11-13T05:00:00Z"}),
                json!({"id":"a","agent":agent,"state":"tool","parent_session_id":"p","last_event_at":"2026-11-13T05:10:00Z"}),
                json!({"id":"b","agent":agent,"state":"thinking","parent_session_id":"p","last_event_at":"2026-11-13T05:05:00Z"}),
            ];
            nest_subagents(&mut rows);
            assert_eq!(rows[0]["state"], "idle", "{agent}");
            assert_eq!(rows[0]["live"]["state"], "idle", "{agent}");
            assert_eq!(
                rows[0]["state_label"], "Idle · 2 subagents running",
                "{agent}"
            );
            assert_eq!(rows[0]["subagents_ongoing"], 2, "{agent}");
        }
    }

    #[test]
    fn subagents_nest_under_their_parent_and_keep_it_in_the_ongoing_filter() {
        let mut rows = vec![
            json!({"id":"p","state":"idle","parent_session_id":null,"last_event_at":"2026-11-13T05:00:00Z"}),
            json!({"id":"a","state":"tool","parent_session_id":"p","last_event_at":"2026-11-13T05:10:00Z"}),
            json!({"id":"b","state":"idle","parent_session_id":"p","last_event_at":"2026-11-13T05:05:00Z"}),
            json!({"id":"q","state":"idle","parent_session_id":null,"last_event_at":"2026-11-13T04:00:00Z"}),
        ];
        nest_subagents(&mut rows);
        assert_eq!(rows[0]["subagent_count"], 2);
        assert_eq!(rows[0]["subagents_ongoing"], 1);
        assert_eq!(rows[0]["subagents"][0]["id"], "a", "newest first");
        assert!(rows[3]["subagents"].is_null());
        let page = conversation_page(rows, &json!({"status":"ongoing"}));
        let ids: Vec<_> = page["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .map(|row| row["id"].as_str().expect("id"))
            .collect();
        assert_eq!(ids, ["p"]);
    }

    #[test]
    fn stopped_or_idle_live_subagents_and_ended_parents_do_not_count_as_ongoing() {
        for agent in ["claude-code", "codex", "antigravity", "opencode"] {
            // 1. Parent with ended turn and only dead/stopped subagents shows 0 ongoing.
            let mut rows = vec![
                json!({"id":"p","agent":agent,"state":"idle","turn_ended":true,"live":{"state":"idle","basis":"exact","step":""},"parent_session_id":null,"last_event_at":"2026-11-13T05:00:00Z"}),
                json!({"id":"k1","agent":agent,"state":"tool","live":{"state":"stopped","basis":"exact","step":""},"parent_session_id":"p","last_event_at":"2026-11-13T05:05:00Z"}),
                json!({"id":"k2","agent":agent,"state":"thinking","live":{"state":"idle","basis":"estimated","step":""},"parent_session_id":"p","last_event_at":"2026-11-13T05:04:00Z"}),
                json!({"id":"k3","agent":agent,"state":"awaiting_approval","live":{"state":"stopped","basis":"exact","step":""},"parent_session_id":"p","last_event_at":"2026-11-13T05:03:00Z"}),
            ];
            nest_subagents(&mut rows);
            assert_eq!(rows[0]["subagent_count"], 3, "{agent}");
            assert_eq!(rows[0]["subagents_ongoing"], 0, "{agent}");
            assert_eq!(rows[0]["state"], "idle", "{agent}");
            assert!(rows[0]["state_label"].is_null(), "{agent}");
            let page = conversation_page(rows, &json!({"status":"ongoing"}));
            assert_eq!(
                page["sessions"].as_array().expect("sessions").len(),
                0,
                "{agent}: ended parent with dead subagents leaves ongoing filter"
            );

            // 2. Explicitly ended parent stops dangling unhosted children, keeps hosted ones.
            let mut ended = vec![
                json!({"id":"ep","agent":agent,"state":"ended","live":{"state":"stopped","basis":"exact","step":""},"parent_session_id":null,"last_event_at":"2026-11-13T05:00:00Z"}),
                json!({"id":"d1","agent":agent,"state":"tool","live":{"state":"working","basis":"estimated","step":"Running Bash"},"hosted":false,"parent_session_id":"ep","last_event_at":"2026-11-13T05:05:00Z"}),
                json!({"id":"h1","agent":agent,"state":"tool","live":{"state":"working","basis":"exact","step":"Running Bash"},"hosted":true,"parent_session_id":"ep","last_event_at":"2026-11-13T05:06:00Z"}),
            ];
            nest_subagents(&mut ended);
            assert_eq!(ended[0]["subagent_count"], 2, "{agent}");
            assert_eq!(ended[0]["subagents_ongoing"], 1, "{agent}");
            assert_eq!(ended[0]["state"], "ended", "{agent}");
            assert!(ended[0]["state_label"].is_null(), "{agent}");
            let children = ended[0]["subagents"].as_array().expect("nested");
            let dead = children.iter().find(|c| c["id"] == "d1").expect("d1");
            assert_eq!(dead["ongoing"], false, "{agent}");
            assert_eq!(dead["state"], "idle", "{agent}");
            assert_eq!(dead["live"]["state"], "stopped", "{agent}");
            let live = children.iter().find(|c| c["id"] == "h1").expect("h1");
            assert_eq!(live["ongoing"], true, "{agent}");
        }
    }

    #[test]
    fn actively_running_subagent_remains_ongoing_alongside_killed_sibling() {
        let mut rows = vec![
            json!({"id":"p","agent":"claude-code","state":"idle","parent_session_id":null,"last_event_at":"2026-11-13T05:00:00Z"}),
            json!({"id":"alive","agent":"claude-code","state":"tool","live":{"state":"working","basis":"estimated","step":"Running a command"},"parent_session_id":"p","last_event_at":"2026-11-13T05:10:00Z"}),
            json!({"id":"killed","agent":"claude-code","state":"tool","live":{"state":"stopped","basis":"exact","step":""},"parent_session_id":"p","last_event_at":"2026-11-13T05:08:00Z"}),
        ];
        nest_subagents(&mut rows);
        assert_eq!(rows[0]["subagent_count"], 2);
        assert_eq!(rows[0]["subagents_ongoing"], 1);
        assert_eq!(rows[0]["state"], "thinking");
        assert_eq!(rows[0]["state_label"], "Working · 1 subagent running");
    }

    #[tokio::test]
    async fn remote_prompt_queues_when_busy_and_queue_if_busy_enabled() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let rejected = queue_or_reject_prompt(
            &db,
            "s-busy",
            "follow up",
            Some("req-1".to_owned()),
            false,
            crate::HandoffError::Busy,
        )
        .await;
        assert_eq!(rejected["type"], "error");

        let queued = queue_or_reject_prompt(
            &db,
            "s-busy",
            "follow up",
            Some("req-2".to_owned()),
            true,
            crate::HandoffError::Busy,
        )
        .await;
        assert_eq!(queued["type"], "prompt_ack");
        assert_eq!(queued["status"], "queued");
        assert_eq!(queued["id"], "req-2");
        let pending = db
            .lock()
            .await
            .scheduled_messages("s-busy")
            .expect("scheduled");
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, "req-2");
        assert_eq!(pending[0].text, "follow up");
        // The agent is free for a moment between two turns: what waits goes before a new message.
        assert!(crate::automation::others_go_first(&db, "s-busy").await);
        assert!(!crate::automation::others_go_first(&db, "another").await);
        let later = chrono::Utc::now().timestamp() + 600;
        let scheduled = db.lock().await.schedule_message("t", "timed", "x", later);
        assert!(scheduled.expect("timed"));
        assert!(!crate::automation::others_go_first(&db, "timed").await);
    }

    #[tokio::test]
    async fn delta_sync_sessions_and_chat_accept_since_cursor_and_return_deletions() {
        let _changes = crate::changes::tests::alone().await;
        let mut db_raw = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/tmp/proj", None);
        let s1 = Session {
            id: "s-delta-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("First".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let s2 = Session {
            id: "s-delta-2".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Second".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now + chrono::Duration::seconds(1),
        };
        let events = vec![
            noyce_core::ChatEvent {
                event_id: "e1".into(),
                session_id: "s-delta-1".into(),
                turn_index: 1,
                role: noyce_core::ChatRole::User,
                content: "hello".into(),
                tool_name: None,
                created_at: now,
                status: None,
            },
            noyce_core::ChatEvent {
                event_id: "e2".into(),
                session_id: "s-delta-1".into(),
                turn_index: 2,
                role: noyce_core::ChatRole::Assistant,
                content: "world".into(),
                tool_name: None,
                created_at: now + chrono::Duration::seconds(1),
                status: None,
            },
        ];
        let cp = noyce_store::SourceCheckpoint {
            file_path: "/tmp/proj/s1.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db_raw
            .commit_batch_with_chat(&[project], &[s1, s2], &[], &[], &[], &cp, &events)
            .expect("seed");
        let db = Arc::new(Mutex::new(db_raw));

        let full = dispatch(&db, json!({"type":"sessions","page":1,"limit":50})).await;
        assert_eq!(full["delta"], false);
        let cursor1 = full["cursor"].as_str().expect("cursor").to_owned();
        // Other tests of this process save hosted chats and announce changes of their own: only
        // this test's chats are looked at.
        let own = |reply: &Value, list: &str| -> Vec<String> {
            let rows = reply[list].as_array().expect("list").iter();
            let ids = rows.filter_map(|row| row["id"].as_str().or(row.as_str()));
            let mut ids: Vec<String> = ids
                .filter(|id| id.starts_with("s-delta-"))
                .map(str::to_owned)
                .collect();
            ids.sort();
            ids
        };
        assert_eq!(own(&full, "sessions"), ["s-delta-1", "s-delta-2"]);

        // No changes since cursor1 -> empty delta
        let empty = dispatch(&db, json!({"type":"sessions","since":cursor1})).await;
        assert_eq!(empty["delta"], true);
        assert_eq!(own(&empty, "sessions"), [""; 0]);
        assert_eq!(own(&empty, "deleted"), [""; 0]);

        // Stale/other-boot cursor -> full list fallback
        let stale = dispatch(&db, json!({"type":"sessions","since":"9999999999999:1"})).await;
        assert_eq!(stale["delta"], false);
        assert_eq!(own(&stale, "sessions"), ["s-delta-1", "s-delta-2"]);

        // Announce a message update on s-delta-1 and deletion of s-delta-2 (non-list topic)
        crate::changes::notify_messages(vec!["s-delta-1".into()]);
        crate::changes::notify(&["graph"], vec!["s-delta-2".into()]);
        let delta = dispatch(&db, json!({"type":"sessions","since":cursor1})).await;
        assert_eq!(delta["delta"], true);
        assert_eq!(own(&delta, "deleted"), ["s-delta-2"]);
        assert_eq!(own(&delta, "sessions"), ["s-delta-1"]);

        // Chat delta: unchanged cursor returns empty, older cursor with after_turn filters
        // Tests beside this one move the cursor too, and then the last turn is sent again: ask until
        // nothing came between the two questions.
        let mut quiet = None;
        for _ in 0..200 {
            let chat_full = dispatch(
                &db,
                json!({"type":"chat","session_id":"s-delta-1","limit":50}),
            )
            .await;
            assert_eq!(chat_full["events"].as_array().unwrap().len(), 2);
            let cursor = chat_full["cursor"]
                .as_str()
                .expect("chat cursor")
                .to_owned();
            let again = dispatch(
                &db,
                json!({"type":"chat","session_id":"s-delta-1","since":cursor,"after_turn":2}),
            )
            .await;
            assert_eq!(again["delta"], true);
            if again["events"] == json!([]) {
                quiet = Some(cursor);
                break;
            }
        }
        let chat_cursor = quiet.expect("an unchanged cursor brings no events");

        crate::changes::notify_messages(vec!["s-delta-1".into()]);
        let chat_delta = dispatch(
            &db,
            json!({"type":"chat","session_id":"s-delta-1","since":chat_cursor,"after_turn":2}),
        )
        .await;
        assert_eq!(chat_delta["delta"], true);
        let event_ids: Vec<_> = chat_delta["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["event_id"].as_str())
            .collect();
        assert_eq!(event_ids, vec!["e2"]);
    }

    #[tokio::test]
    async fn sessions_delta_includes_parent_when_subagent_changes() {
        let _changes = crate::changes::tests::alone().await;
        let mut db_raw = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/tmp/proj-sub", None);
        let parent = Session {
            id: "p-sub-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Parent".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let child = Session {
            id: "c-sub-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: Some("p-sub-1".into()),
            model: None,
            title: Some("Child".into()),
            state: noyce_core::SessionState::Thinking,
            pid: None,
            started_at: now,
            last_event_at: now + chrono::Duration::seconds(1),
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "/tmp/proj-sub/p.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db_raw
            .commit_batch_with_chat(&[project], &[parent, child], &[], &[], &[], &cp, &[])
            .expect("seed");
        let db = Arc::new(Mutex::new(db_raw));

        let full = dispatch(&db, json!({"type":"sessions","page":1,"limit":50})).await;
        let cursor = full["cursor"].as_str().expect("cursor").to_owned();

        crate::changes::notify_messages(vec!["c-sub-1".into()]);
        let delta = dispatch(&db, json!({"type":"sessions","since":cursor})).await;
        assert_eq!(delta["delta"], true);
        let ids: Vec<_> = delta["sessions"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect();
        assert!(ids.contains(&"p-sub-1"), "parent row missing from {ids:?}");
    }

    #[tokio::test]
    async fn chat_delta_exceeding_limit_returns_full_read_signal() {
        let _changes = crate::changes::tests::alone().await;
        let mut db_raw = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/tmp/proj-cap", None);
        let s1 = Session {
            id: "s-cap-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Cap".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let events: Vec<_> = (1..=5)
            .map(|i| noyce_core::ChatEvent {
                event_id: format!("ec-{i}"),
                session_id: "s-cap-1".into(),
                turn_index: i,
                role: noyce_core::ChatRole::User,
                content: format!("msg {i}"),
                tool_name: None,
                created_at: now + chrono::Duration::seconds(i),
                status: None,
            })
            .collect();
        let cp = noyce_store::SourceCheckpoint {
            file_path: "/tmp/proj-cap/s.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db_raw
            .commit_batch_with_chat(&[project], &[s1], &[], &[], &[], &cp, &events)
            .expect("seed");
        let db = Arc::new(Mutex::new(db_raw));

        let full = dispatch(&db, json!({"type":"chat","session_id":"s-cap-1","limit":3})).await;
        let cursor = full["cursor"].as_str().expect("cursor").to_owned();
        crate::changes::notify_messages(vec!["s-cap-1".into()]);

        let delta = dispatch(
            &db,
            json!({"type":"chat","session_id":"s-cap-1","since":cursor,"after_turn":1,"limit":3}),
        )
        .await;
        assert_eq!(delta["delta"], false);
    }

    #[tokio::test]
    async fn chat_delta_forces_full_read_when_older_turn_edited() {
        let _changes = crate::changes::tests::alone().await;
        let mut db_raw = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        let project = Project::from_origin(None, "/tmp/proj-edit", None);
        let s1 = Session {
            id: "s-edit-1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: None,
            title: Some("Edit".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let events = vec![
            noyce_core::ChatEvent {
                event_id: "ee-1".into(),
                session_id: "s-edit-1".into(),
                turn_index: 1,
                role: noyce_core::ChatRole::User,
                content: "edited".into(),
                tool_name: None,
                created_at: now,
                status: None,
            },
            noyce_core::ChatEvent {
                event_id: "ee-2".into(),
                session_id: "s-edit-1".into(),
                turn_index: 2,
                role: noyce_core::ChatRole::Assistant,
                content: "reply".into(),
                tool_name: None,
                created_at: now + chrono::Duration::seconds(1),
                status: None,
            },
        ];
        let cp = noyce_store::SourceCheckpoint {
            file_path: "/tmp/proj-edit/s.jsonl".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db_raw
            .commit_batch_with_chat(&[project], &[s1], &[], &[], &[], &cp, &events)
            .expect("seed");
        let db = Arc::new(Mutex::new(db_raw));

        let full = dispatch(
            &db,
            json!({"type":"chat","session_id":"s-edit-1","limit":50}),
        )
        .await;
        let cursor = full["cursor"].as_str().expect("cursor").to_owned();
        crate::changes::notify_messages_turns(vec![("s-edit-1".into(), Some(1))]);

        let delta = dispatch(
            &db,
            json!({"type":"chat","session_id":"s-edit-1","since":cursor,"after_turn":2,"limit":50}),
        )
        .await;
        assert_eq!(delta["delta"], false);
        assert_eq!(delta["events"].as_array().unwrap().len(), 2);
    }
}

#[cfg(test)]
mod launched_row_tests {
    use super::*;

    /// A session the person just launched must be listed at once, before the agent has
    /// written any transcript Noyce could ingest.
    #[test]
    fn a_launched_host_is_listed_before_its_transcript_exists() {
        let db = Database::open_in_memory().expect("database");
        let repo = tempfile::tempdir().expect("repo");
        let record = noyce_pty::SessionRecord {
            session_id: "antigravity-1794729572462198900".into(),
            agent: "antigravity".into(),
            repo_path: repo.path().to_string_lossy().into_owned(),
            model: None,
            host_pid: std::process::id(),
            child_pid: 0,
            port: 1,
            token: "test".into(),
            started_at: chrono::Utc::now().to_rfc3339(),
            native_id: Some("antigravity:d8216974-1c88-4fab-a4d5-24e637a59236".into()),
            first_input_at: None,
        };
        let rows = conversation_sessions(&db, &[], std::slice::from_ref(&record)).expect("rows");
        let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();
        assert!(ids.contains(&record.session_id.as_str()), "listed: {ids:?}");
        let page = conversation_page(rows, &json!({}));
        let listed: Vec<&str> = page["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert!(
            listed.contains(&record.session_id.as_str()),
            "page: {listed:?}"
        );
    }
}

#[cfg(test)]
mod upload_chunk_tests {
    use super::*;

    #[test]
    fn reassembles_large_upload_and_rejects_other_commands_or_oversize() {
        let mut buffer = String::new();
        let request = json!({"type":"upload_attachment","data_base64":"a".repeat(100_000)});
        let text = request.to_string();
        assert!(
            assemble_upload_chunk(&mut buffer, &json!({"data":&text[..50_000],"final":false}))
                .expect("part")
                .is_none()
        );
        assert_eq!(
            assemble_upload_chunk(&mut buffer, &json!({"data":&text[50_000..],"final":true}))
                .expect("last"),
            Some(request)
        );
        assert!(buffer.is_empty());
        assert!(
            assemble_upload_chunk(
                &mut buffer,
                &json!({"data":"{\"type\":\"prompt\"}","final":true})
            )
            .is_err()
        );
        buffer = "a".repeat(22 * 1024 * 1024);
        assert!(assemble_upload_chunk(&mut buffer, &json!({"data":"a","final":false})).is_err());
    }
}

#[cfg(test)]
mod retired_relay_tests {
    use super::{DeviceTrust, drop_retired_relay};

    fn record(relay: &str) -> DeviceTrust {
        DeviceTrust {
            room: "a".repeat(32),
            relay: relay.into(),
            private: [1; 32],
            secret: [2; 32],
            last_activity: 0,
        }
    }

    #[test]
    fn pairing_on_old_relay_is_forgotten_and_file_removed() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-device.json");
        let old = record("wss://gnomcode-remote-relay.fly.dev/relay");
        old.save_at(&path).unwrap();
        assert!(drop_retired_relay(&path, old).is_none());
        assert!(!path.exists());
    }

    #[test]
    fn pairing_on_current_relay_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("remote-device.json");
        let current = record("wss://relay.noyce.dev/relay");
        current.save_at(&path).unwrap();
        assert!(drop_retired_relay(&path, current).is_some());
        assert!(path.exists());
    }
}

#[cfg(test)]
mod idle_trust_tests {
    use super::*;

    #[tokio::test]
    async fn restore_forgets_a_pairing_idle_for_ninety_days() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join("remote-device.json");
        DeviceTrust {
            room: "a".repeat(32),
            relay: "wss://relay.noyce.dev/relay".into(),
            private: [1; 32],
            secret: [2; 32],
            last_activity: chrono::Utc::now().timestamp()
                - crate::remote_trust::TRUST_IDLE_SECONDS
                - 60,
        }
        .save_at(&path)
        .expect("save");
        let manager =
            RemoteManager::for_device(path.clone(), String::new(), std::sync::Weak::new());
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("database")));
        manager.restore(db).await.expect("restore");
        assert!(!path.exists(), "idle trust is deleted, not restored");
        assert!(!manager.status().await.enabled);
    }
}

#[cfg(test)]
mod stable_identity_tests {
    use super::*;

    fn native(id: &str, surface: &str, at: &str) -> Value {
        json!({"id": id, "surface": surface, "last_event_at": at})
    }

    fn two_natives_one_chat(db: &Database) {
        db.save_conversation_launch("host-1", "codex", "repo", None)
            .expect("launch");
        db.bind_conversation_host("host-1", "codex:first")
            .expect("bind");
        // The agent starts a new log file for a later turn: a second native session joins.
        db.continue_conversation("host-1", "host-2")
            .expect("continue");
        db.bind_conversation_host("host-2", "codex:second")
            .expect("bind second");
    }

    #[test]
    fn snapshot_keys_both_native_sessions_to_one_conversation_id() {
        let db = Database::open_in_memory().expect("db");
        two_natives_one_chat(&db);
        let rows = snapshot_conversation_rows(
            &db,
            vec![
                native("codex:first", "cli", "2026-12-10T10:00:00Z"),
                native("codex:second", "cli", "2026-12-10T10:05:00Z"),
            ],
            &[],
        );
        assert_eq!(rows.len(), 1, "one chat, not two: {rows:?}");
        assert_eq!(
            rows[0]["id"],
            db.conversation_id("codex:first").expect("id")
        );
        assert_eq!(rows[0]["last_event_at"], "2026-12-10T10:05:00Z");
    }

    #[test]
    fn snapshot_marks_noyce_launched_chats_managed_but_not_desktop_app_ones() {
        let db = Database::open_in_memory().expect("db");
        db.save_conversation_launch("host-1", "codex", "repo", None)
            .expect("launch");
        db.bind_conversation_host("host-1", "codex:a")
            .expect("bind");
        db.save_conversation_launch("app-1", "antigravity", "repo", None)
            .expect("stale launch");
        let rows = snapshot_conversation_rows(
            &db,
            vec![
                native("codex:a", "cli", "2026-12-10T10:00:00Z"),
                native("app-1", "desktop_app", "2026-12-10T09:00:00Z"),
                native("loose", "cli", "2026-12-10T08:00:00Z"),
            ],
            &[],
        );
        let managed = |id: &str| {
            rows.iter()
                .find(|r| r["id"] == id)
                .map(|r| r["managed"].clone())
        };
        assert_eq!(managed("host-1"), Some(json!(true)));
        assert_eq!(managed("app-1"), Some(json!(false)));
        assert_eq!(managed("loose"), Some(json!(false)));
    }

    #[test]
    fn snapshot_leaves_out_a_deleted_conversation() {
        let db = Database::open_in_memory().expect("db");
        two_natives_one_chat(&db);
        db.hide_conversation("host-1").expect("hide");
        let rows = snapshot_conversation_rows(
            &db,
            vec![native("codex:first", "cli", "2026-12-10T10:00:00Z")],
            &[],
        );
        assert!(rows.is_empty());
    }

    #[test]
    fn live_list_row_lists_every_other_id_the_chat_answers_to() {
        let db = Database::open_in_memory().expect("db");
        two_natives_one_chat(&db);
        let now = chrono::Utc::now();
        let observed = |id: &str| Session {
            id: id.into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: "p".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        };
        let sessions = [observed("codex:first"), observed("codex:second")];
        let rows = conversation_sessions(&db, &sessions, &[]).expect("rows");
        let row = rows
            .iter()
            .find(|row| row["id"] == db.conversation_id("host-1").expect("root"))
            .expect("chat row");
        let aliases: Vec<&str> = row["alias_ids"]
            .as_array()
            .expect("aliases")
            .iter()
            .filter_map(Value::as_str)
            .collect();
        for expected in ["host-2", "codex:first", "codex:second"] {
            assert!(
                aliases.contains(&expected),
                "{expected} missing in {aliases:?}"
            );
        }
        assert!(!aliases.contains(&row["id"].as_str().unwrap_or_default()));
    }

    #[test]
    fn a_second_native_session_of_one_host_stays_one_row_with_a_stable_id() {
        let db = Database::open_in_memory().expect("db");
        let now = chrono::Utc::now();
        db.save_conversation_launch("host-1", "codex", "repo", None)
            .expect("launch");
        let observed = |id: &str| Session {
            id: id.into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: "p".into(),
            parent_session_id: None,
            model: None,
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: Some(7),
            started_at: now,
            last_event_at: now,
        };
        let record = |native: &str| noyce_pty::SessionRecord {
            session_id: "host-1".into(),
            agent: "codex".into(),
            repo_path: "repo".into(),
            model: None,
            host_pid: 6,
            child_pid: 7,
            port: 1,
            token: "t".into(),
            started_at: now.to_rfc3339(),
            native_id: Some(native.into()),
            first_input_at: None,
        };
        // First turn: the host is bound to the first native session.
        let first = [observed("codex:first")];
        let before = conversation_sessions(&db, &first, &[record("codex:first")]).expect("rows");
        assert_eq!(before.len(), 1);
        let stable = before[0]["id"].clone();
        // Second turn: the agent starts a new session id on the same host.
        let both = [observed("codex:first"), observed("codex:second")];
        let after = conversation_sessions(&db, &both, &[record("codex:second")]).expect("rows");
        assert_eq!(after.len(), 1, "one conversation, one row: {after:?}");
        assert_eq!(after[0]["id"], stable);
        let aliases = after[0]["alias_ids"].to_string();
        assert!(
            aliases.contains("codex:first") && aliases.contains("codex:second"),
            "{aliases}"
        );
        assert_eq!(after[0]["state"], "idle");
        db.hide_conversation("host-1").expect("hide");
        let gone = conversation_sessions(&db, &both, &[record("codex:second")]).expect("rows");
        assert!(gone.is_empty(), "a deleted chat stays deleted: {gone:?}");
    }

    #[tokio::test]
    async fn remote_origin_media_is_refused() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        for action in ["status", "play_pause"] {
            let resp = dispatch_with_origin(
                &db,
                json!({ "type": "media", "action": action }),
                CommandOrigin::Remote,
            )
            .await;
            assert_eq!(resp["type"], "error", "{action}: {resp}");
            assert_eq!(
                resp["message"],
                "Media controls work only in Noyce on your desktop."
            );
        }
    }

    #[tokio::test]
    async fn remote_media_volume_is_unsupported() {
        let db = Arc::new(Mutex::new(Database::open_in_memory().expect("db")));
        let resp = dispatch(
            &db,
            json!({ "type": "media", "action": "volume", "volume": 50 }),
        )
        .await;
        assert_eq!(resp["type"], "error");
        assert_eq!(resp["message"], "Unsupported media action.");
    }

    #[tokio::test]
    async fn remote_sessions_scope_after_seq_and_toggle_commands() {
        let now = chrono::Utc::now();
        let mut raw_db = Database::open_in_memory().expect("db");
        let project = noyce_core::Project::from_origin(None, "/repo/pr4a", None);
        let sessions = vec![
            noyce_core::Session {
                id: "codex:local-only".into(),
                agent: noyce_core::AgentId::Codex,
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some("Local only".into()),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            },
            noyce_core::Session {
                id: "codex:exposed".into(),
                agent: noyce_core::AgentId::Codex,
                surface: noyce_core::Surface::Cli,
                project_id: project.id.clone(),
                parent_session_id: None,
                model: None,
                title: Some("Exposed chat".into()),
                state: noyce_core::SessionState::Idle,
                pid: None,
                started_at: now,
                last_event_at: now,
            },
        ];
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture-pr4a".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp-pr4a".into(),
            last_ingested_at: now,
        };
        raw_db
            .commit_batch(&[project], &sessions, &[], &[], &[], &cp)
            .expect("commit");
        for idx in 1..=3 {
            raw_db
                .insert_chat_event(&noyce_core::ChatEvent {
                    event_id: format!("ev-{idx}"),
                    session_id: "codex:exposed".into(),
                    turn_index: idx,
                    role: noyce_core::ChatRole::Assistant,
                    content: format!("reply {idx}"),
                    tool_name: None,
                    status: None,
                    created_at: now,
                })
                .expect("insert event");
        }
        let db = Arc::new(Mutex::new(raw_db));

        let local_list = dispatch_with_origin(
            &db,
            json!({ "type": "sessions", "limit": 50 }),
            CommandOrigin::Local,
        )
        .await;
        // Other tests of this process save hosted chats of their own, which are listed too.
        let own = |reply: &Value| -> Vec<Value> {
            let rows = reply["sessions"].as_array().expect("sessions").iter();
            rows.filter(|row| row["id"] == "codex:local-only" || row["id"] == "codex:exposed")
                .cloned()
                .collect()
        };
        assert_eq!(own(&local_list).len(), 2, "{local_list}");

        let remote_empty = dispatch_with_origin(
            &db,
            json!({ "type": "sessions", "limit": 50 }),
            CommandOrigin::Remote,
        )
        .await;
        assert_eq!(own(&remote_empty), Vec::<Value>::new());

        let ack = dispatch(
            &db,
            json!({ "type": "set_chat_remote", "session_id": "codex:exposed", "remote_exposed": true }),
        )
        .await;
        assert_eq!(ack["type"], "chat_remote_ack");
        assert_eq!(ack["remote_exposed"], true);

        let remote_scoped = dispatch_with_origin(
            &db,
            json!({ "type": "sessions", "limit": 50 }),
            CommandOrigin::Remote,
        )
        .await;
        let scoped_rows = own(&remote_scoped);
        assert_eq!(scoped_rows.len(), 1, "{remote_scoped}");
        assert_eq!(scoped_rows[0]["id"], "codex:exposed");
        assert_eq!(scoped_rows[0]["remote_exposed"], true);

        let full_chat = dispatch(
            &db,
            json!({ "type": "chat", "session_id": "codex:exposed", "limit": 10 }),
        )
        .await;
        assert_eq!(full_chat["delta"], false);
        let events = full_chat["events"].as_array().unwrap();
        assert_eq!(events.len(), 3);
        let seq1 = events[0]["seq"].as_i64().expect("seq1");
        let seq3 = events[2]["seq"].as_i64().expect("seq3");
        assert_eq!(full_chat["last_seq"], seq3);

        // Simulated restart with stale `since` cursor still fetches only incremental events via `after_seq`.
        let delta_chat = dispatch(
            &db,
            json!({
                "type": "chat",
                "session_id": "codex:exposed",
                "since": "9999999999999:1",
                "after_seq": seq1,
                "limit": 10
            }),
        )
        .await;
        assert_eq!(delta_chat["delta"], true);
        let delta_events = delta_chat["events"].as_array().unwrap();
        assert_eq!(delta_events.len(), 2);
        assert_eq!(delta_events[0]["event_id"], "ev-2");
        assert_eq!(delta_events[1]["event_id"], "ev-3");
        assert_eq!(delta_chat["last_seq"], seq3);

        // When more than `limit` new events arrived after `after_seq`, return the newest `limit` page
        // with `delta: false` instead of truncating at the oldest rows.
        let overflow_chat = dispatch(
            &db,
            json!({
                "type": "chat",
                "session_id": "codex:exposed",
                "after_seq": seq1,
                "limit": 1
            }),
        )
        .await;
        assert_eq!(overflow_chat["delta"], false);
        let overflow_events = overflow_chat["events"].as_array().unwrap();
        assert_eq!(overflow_events.len(), 1);
        assert_eq!(overflow_events[0]["event_id"], "ev-3");
        assert_eq!(overflow_chat["last_seq"], seq3);

        let toggle_set = dispatch(
            &db,
            json!({ "type": "remote_toggle_set", "enabled": true, "auto_on_lock": false }),
        )
        .await;
        assert_eq!(toggle_set["type"], "remote_toggle");
        assert_eq!(toggle_set["enabled"], true);
        let toggle_get = dispatch(&db, json!({ "type": "remote_toggle_get" })).await;
        assert_eq!(toggle_get["enabled"], true);
        assert_eq!(toggle_get["auto_on_lock"], false);
    }
}

#[cfg(test)]
mod remote_sharing_tests {
    use super::{CommandOrigin, dispatch, dispatch_with_origin, share_ssh_launch};
    use crate::remote_scope::{
        NOT_SHARED, SHARE_FROM_REMOTE, SIGN_IN_SYNC_FROM_REMOTE, TOGGLE_FROM_REMOTE,
    };
    use noyce_store::Database;
    use serde_json::{Value, json};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    fn session(id: &str, project: &str, parent: Option<&str>) -> noyce_core::Session {
        let now = chrono::Utc::now();
        noyce_core::Session {
            id: id.into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: project.into(),
            parent_session_id: parent.map(Into::into),
            model: None,
            title: Some(format!("Title {id}")),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: now,
            last_event_at: now,
        }
    }

    /// Two chats, one shared with Remote, each with a searchable message, a queued message and a
    /// notice; the shared one has a subagent.
    fn fixture() -> Arc<Mutex<Database>> {
        let now = chrono::Utc::now();
        let mut db = Database::open_in_memory().expect("db");
        let project = noyce_core::Project::from_origin(None, "/repo/share", None);
        let sessions = vec![
            session("codex:shared", &project.id, None),
            session("codex:private", &project.id, None),
            session("codex:helper", &project.id, Some("codex:shared")),
        ];
        let cp = noyce_store::SourceCheckpoint {
            file_path: "fixture-share".into(),
            last_read_offset: 1,
            file_size: 1,
            fingerprint: "fp-share".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &sessions, &[], &[], &[], &cp)
            .expect("commit");
        for (idx, id) in ["codex:shared", "codex:private", "codex:helper"]
            .iter()
            .enumerate()
        {
            db.insert_chat_event(&noyce_core::ChatEvent {
                event_id: format!("ev-{id}"),
                session_id: (*id).into(),
                turn_index: i64::try_from(idx).unwrap_or(0) + 1,
                role: noyce_core::ChatRole::Assistant,
                content: format!("deploy notes from {id}"),
                tool_name: None,
                status: None,
                created_at: now,
            })
            .expect("event");
            db.enqueue_message(&noyce_store::QueuedMessage {
                id: format!("q-{idx}"),
                session_id: (*id).into(),
                text: "later".into(),
                created_at: now.to_rfc3339(),
            })
            .expect("queue");
            db.automation_notice(&format!("n-{idx}"), id, "Finished.")
                .expect("notice");
        }
        db.set_conversation_remote_exposed("codex:shared", true)
            .expect("share");
        Arc::new(Mutex::new(db))
    }

    async fn remote(db: &Arc<Mutex<Database>>, request: Value) -> Value {
        dispatch_with_origin(db, request, CommandOrigin::Remote).await
    }

    fn refused(reply: &Value, message: &str) -> bool {
        reply["type"] == "error" && reply["message"] == message
    }

    /// One request per command family, naming `id` the way that family names a chat.
    fn families(id: &str) -> Vec<Value> {
        let queued = if id == "codex:private" { "q-1" } else { "q-0" };
        vec![
            json!({"type":"chat","session_id":id,"limit":10}),
            json!({"type":"chat","session_id":id,"from":format!("ev-{id}")}),
            json!({"type":"chat_find","session_id":id,"query":"deploy"}),
            json!({"type":"message_being_written","session_id":id}),
            json!({"type":"task_output","session_id":id,"task_id":"b1"}),
            json!({"type":"prompt","session_id":id,"text":"hello"}),
            json!({"type":"repo_files","session_id":id}),
            json!({"type":"repo_file","session_id":id,"path":"README.md"}),
            json!({"type":"changes","session_id":id}),
            json!({"type":"artifacts","session_id":id}),
            json!({"type":"terminal_screen","session_id":id}),
            json!({"type":"terminal_input","session_id":id,"data":"ls"}),
            json!({"type":"interrupt","session_id":id}),
            json!({"type":"switch","session_id":id,"model":"gpt-5"}),
            json!({"type":"resume_session","session_id":id}),
            json!({"type":"export_chat","session_id":id}),
            json!({"type":"chat_controls","session_id":id}),
            json!({"type":"chat_presentation","session_id":id,"action":"rename","title":"x"}),
            json!({"type":"schedules","session_id":id}),
            json!({"type":"send_now","session_id":id,"id":"m1"}),
            json!({"type":"running","session_id":id}),
            json!({"type":"conflicts","session_id":"codex:shared","with_session_id":id}),
            json!({"type":"side_chat_link","session_id":"codex:shared","main_id":id}),
            json!({"type":"git_log","session_id":id}),
            json!({"type":"chat_queue_list","session_id":id}),
            json!({"type":"chat_queue_update","id":queued,"text":"edited"}),
            json!({"type":"chat_queue_delete","id":queued}),
            json!({"type":"chat_image","event_id":format!("ev-{id}"),"index":0}),
        ]
    }

    #[tokio::test]
    async fn remote_commands_refuse_chats_that_are_not_shared() {
        let db = fixture();
        for request in families("codex:private") {
            let reply = remote(&db, request.clone()).await;
            assert!(refused(&reply, NOT_SHARED), "{request} -> {reply}");
            assert_eq!(reply["code"], "not_shared", "{reply}");
        }
        // The queued message of the private chat is untouched.
        let queue = db
            .lock()
            .await
            .list_queued_messages("codex:private")
            .expect("queue");
        assert_eq!(queue.len(), 1);
        assert_eq!(queue[0].text, "later");
        // The computer itself is never limited by Remote sharing. Reads only: writes here would
        // announce changes that other tests' delta cursors see.
        for request in families("codex:private").into_iter().filter(|request| {
            matches!(
                request["type"].as_str(),
                Some(
                    "chat"
                        | "chat_find"
                        | "repo_files"
                        | "changes"
                        | "schedules"
                        | "chat_queue_list"
                        | "running"
                )
            )
        }) {
            let local = dispatch(&db, request.clone()).await;
            assert!(!refused(&local, NOT_SHARED), "{request} -> {local}");
        }
        for request in families("codex:shared") {
            let reply = remote(&db, request.clone()).await;
            assert!(!refused(&reply, NOT_SHARED), "{request} -> {reply}");
        }
        let found = remote(
            &db,
            json!({"type":"chat_find","session_id":"codex:shared","query":"DEPLOY notes"}),
        )
        .await;
        assert_eq!(found["total"], 1, "{found}");
        // A subagent of a shared chat is shared with it.
        let helper = remote(
            &db,
            json!({"type":"chat","session_id":"codex:helper","limit":10}),
        )
        .await;
        assert!(!refused(&helper, NOT_SHARED), "{helper}");
        let unshare = remote(
            &db,
            json!({"type":"set_chat_remote","session_id":"codex:private","remote_exposed":false}),
        )
        .await;
        assert!(refused(&unshare, NOT_SHARED), "{unshare}");
    }

    /// A chat a phone starts on an SSH machine is shared with Remote; a refused start shares
    /// nothing (finding 21).
    #[tokio::test]
    async fn a_phone_ssh_launch_is_shared_with_remote() {
        let db = fixture();
        let guard = db.lock().await;
        share_ssh_launch(
            &guard,
            &json!({"type":"error","session_id":"ssh-refused","message":"no"}),
        );
        share_ssh_launch(
            &guard,
            &json!({"type":"ssh_launched","session_id":"ssh-1","agent":"codex"}),
        );
        assert!(
            !guard
                .is_conversation_remote_exposed("ssh-refused")
                .expect("read")
        );
        assert!(guard.is_conversation_remote_exposed("ssh-1").expect("read"));
    }

    #[tokio::test]
    async fn jira_reaches_a_phone_for_shared_chats_only() {
        let db = fixture();
        let private = remote(
            &db,
            json!({"type":"jira_link","session_id":"codex:private"}),
        )
        .await;
        assert!(refused(&private, NOT_SHARED), "{private}");
        let read = remote(&db, json!({"type":"jira_link","session_id":"codex:shared"})).await;
        assert_eq!(read, json!({"type":"jira_link","issue":null}));
        // Not signed in to Jira here: the phone hears Jira's own answer, not a refusal.
        let issue = json!({"key":"ENG-1","summary":"Fix","status":"To Do","url":"https://acme.atlassian.net/browse/ENG-1","project_key":"ENG"});
        let link = remote(
            &db,
            json!({"type":"jira_link","session_id":"codex:shared","issue":issue}),
        )
        .await;
        assert_eq!(link["code"], "jira_not_configured", "{link}");
        let search = remote(&db, json!({"type":"jira_issues","q":"login","mine":true})).await;
        assert_eq!(search["code"], "jira_not_configured", "{search}");
        assert_eq!(search["request_type"], "jira_issues");
    }

    #[tokio::test]
    async fn a_phone_browses_only_inside_known_projects() {
        let db = fixture();
        // Nor does it look around on another machine.
        let far = remote(&db, json!({"type":"ssh_folders","target_id":"vm"})).await;
        assert!(refused(&far, crate::remote_scope::UNKNOWN_FOLDER), "{far}");
        let dir = tempfile::tempdir().expect("tempdir");
        let project = dir.path().join("project");
        std::fs::create_dir_all(project.join("src")).expect("project");
        let project_text = project.to_string_lossy().into_owned();
        db.lock()
            .await
            .save_conversation_launch("codex:shared", "codex", &project_text, None)
            .expect("launch");
        // The starting list is the projects themselves, with no drives or way up.
        let start = remote(&db, json!({"type":"workspaces"})).await;
        assert_eq!(start["roots"], json!([]), "{start}");
        assert_eq!(start["parent"], Value::Null);
        assert_eq!(
            start["folders"],
            json!([{"path":"/repo/share","name":"share"}])
        );
        // Inside a project: its folders, and no way up out of it.
        let inside = remote(&db, json!({"type":"workspaces","path":project_text})).await;
        assert_eq!(inside["type"], "workspaces", "{inside}");
        assert_eq!(inside["parent"], Value::Null);
        assert_eq!(inside["folders"][0]["name"], "src");
        let sub = remote(
            &db,
            json!({"type":"workspaces","path":project.join("src").to_string_lossy()}),
        )
        .await;
        // The listing names folders by their real path (a short Windows name or macOS
        // `/var` link resolved), and that spelling is still the known project.
        let real_project =
            noyce_platform::workspaces::display_path(&project.canonicalize().expect("real"));
        assert_eq!(sub["parent"], json!(real_project));
        let up = remote(&db, json!({"type":"workspaces","path":real_project})).await;
        assert_eq!(up["type"], "workspaces", "{up}");
        for outside in [dir.path().to_string_lossy().into_owned(), "/".to_owned()] {
            let reply = remote(&db, json!({"type":"workspaces","path":outside})).await;
            assert!(
                refused(&reply, crate::remote_scope::UNKNOWN_FOLDER),
                "{reply}"
            );
            let started = remote(
                &db,
                json!({"type":"launch","agent":"codex","repo_path":outside}),
            )
            .await;
            assert!(
                refused(&started, crate::remote_scope::UNKNOWN_FOLDER),
                "{started}"
            );
        }
        // The computer itself still browses anywhere.
        let local = dispatch(
            &db,
            json!({"type":"workspaces","path":dir.path().to_string_lossy()}),
        )
        .await;
        assert_eq!(local["folders"][0]["name"], "project", "{local}");
    }

    #[tokio::test]
    async fn remote_prompt_never_shares_a_chat() {
        let db = fixture();
        let _ = remote(
            &db,
            json!({"type":"prompt","session_id":"codex:private","text":"hello"}),
        )
        .await;
        let _ = remote(
            &db,
            json!({"type":"prompt","session_id":"codex:shared","text":"hello"}),
        )
        .await;
        let guard = db.lock().await;
        assert!(
            !guard
                .is_conversation_remote_exposed("codex:private")
                .expect("read")
        );
    }

    #[tokio::test]
    async fn remote_cannot_share_chats_or_switch_remote_access() {
        let db = fixture();
        let share = remote(
            &db,
            json!({"type":"set_chat_remote","session_id":"codex:private","remote_exposed":true}),
        )
        .await;
        assert!(refused(&share, SHARE_FROM_REMOTE), "{share}");
        let share_shared = remote(
            &db,
            json!({"type":"set_chat_remote","session_id":"codex:shared","exposed":true}),
        )
        .await;
        assert!(refused(&share_shared, SHARE_FROM_REMOTE), "{share_shared}");
        assert!(
            !db.lock()
                .await
                .is_conversation_remote_exposed("codex:private")
                .expect("read")
        );
        let before = crate::remote_scope::load_settings(&*db.lock().await);
        let toggle = remote(
            &db,
            json!({"type":"remote_toggle_set","enabled":!before.enabled}),
        )
        .await;
        assert!(refused(&toggle, TOGGLE_FROM_REMOTE), "{toggle}");
        let sync = remote(
            &db,
            json!({"type":"credential_sync","action":"set","enabled":true}),
        )
        .await;
        assert!(refused(&sync, SIGN_IN_SYNC_FROM_REMOTE), "{sync}");
        // Sign-in sync refuses a change from a phone itself too, not only through the check
        // above, and before it reads or writes anything.
        for action in ["set", "approve", "forget", "machine"] {
            let direct = crate::credential_sync::command(
                &db,
                &json!({"type":"credential_sync","action":action,"enabled":true}),
                true,
            )
            .await;
            assert_eq!(direct["type"], "error", "{action}: {direct}");
            assert_eq!(direct["message"], SIGN_IN_SYNC_FROM_REMOTE, "{action}");
        }
        assert_eq!(
            crate::remote_scope::load_settings(&*db.lock().await),
            before
        );
        // Reading the state stays allowed, and a shared chat can still be unshared from the phone.
        let status = remote(&db, json!({"type":"remote_toggle_get"})).await;
        assert_eq!(status["type"], "remote_toggle");
        let unshare = remote(
            &db,
            json!({"type":"set_chat_remote","session_id":"codex:shared","remote_exposed":false}),
        )
        .await;
        assert_eq!(unshare["type"], "chat_remote_ack", "{unshare}");
    }

    #[tokio::test]
    async fn remote_search_lists_and_counts_only_shared_chats() {
        let db = fixture();
        {
            // Exactly the private one. Counted first: every list asked for below also takes in the
            // hosted chats that other tests of this process save.
            let db = db.lock().await;
            let sessions = db.list_active_sessions(usize::MAX).expect("sessions");
            let ask = json!({"limit":50});
            let list = super::build_sessions_page(
                &db,
                &sessions,
                &[],
                &ask,
                None,
                "",
                CommandOrigin::Remote,
            )
            .expect("page");
            assert_eq!(list["unshared_count"], 1, "{list}");
        }
        let local = dispatch(&db, json!({"type":"search","query":"deploy"})).await;
        assert_eq!(local["total"], 3, "{local}");
        let found = remote(&db, json!({"type":"search","query":"deploy"})).await;
        assert_eq!(found["total"], 2, "{found}");
        let chats: Vec<&str> = found["hits"]
            .as_array()
            .expect("hits")
            .iter()
            .filter_map(|hit| hit["chat_id"].as_str())
            .collect();
        assert!(!chats.contains(&"codex:private"), "{found}");

        let notices = remote(&db, json!({"type":"notices"})).await;
        let ids: Vec<&str> = notices["notices"]
            .as_array()
            .expect("notices")
            .iter()
            .filter_map(|notice| notice["conversation_id"].as_str())
            .collect();
        assert!(!ids.is_empty(), "{notices}");
        assert!(!ids.contains(&"codex:private"), "{notices}");

        let registry = crate::approvals::global();
        let private = registry
            .create("codex", "codex:private", "Bash", "ls", 60)
            .expect("approval");
        let shared = registry
            .create("codex", "codex:shared", "Bash", "ls", 60)
            .expect("approval");
        let waiting = remote(&db, json!({"type":"approvals"})).await;
        let ids: Vec<&str> = waiting["items"]
            .as_array()
            .expect("items")
            .iter()
            .filter_map(|item| item["id"].as_str())
            .collect();
        assert!(ids.contains(&shared.id.as_str()), "{waiting}");
        assert!(!ids.contains(&private.id.as_str()), "{waiting}");
        let decide = remote(
            &db,
            json!({"type":"approval","id":private.id,"decision":"approve"}),
        )
        .await;
        assert!(refused(&decide, NOT_SHARED), "{decide}");
        registry.cancel(&private.id);
        registry.cancel(&shared.id);

        let list = remote(&db, json!({"type":"sessions","limit":50})).await;
        assert!(list["unshared_count"].as_u64() >= Some(1), "{list}");
        let local_list = dispatch(&db, json!({"type":"sessions","limit":50})).await;
        assert!(local_list.get("unshared_count").is_none(), "{local_list}");
    }

    /// Live ingest announces a burst over 256 chats as "*" (every chat). A phone asking for the
    /// changes since its cursor must then get the whole list, not an empty delta that keeps its
    /// old rows for good.
    #[tokio::test]
    async fn every_chat_notice_sends_the_whole_list() {
        let _changes = crate::changes::tests::alone().await;
        let db = fixture();
        let req = json!({"type":"sessions","page":1,"limit":200,"include_subagents":true});
        let full = remote(&db, req.clone()).await;
        let mut since = req;
        since["since"] = full["cursor"].clone();
        crate::changes::notify_messages(vec!["*".into()]);
        let after = remote(&db, since).await;
        assert_eq!(after["delta"], false, "{after}");
        assert_eq!(after["sessions"][0]["id"], "codex:shared", "{after}");
    }

    /// What a phone's chat list asks for.
    fn chat_list() -> Value {
        json!({"type":"sessions","page":1,"limit":200,"include_subagents":true,"own":true})
    }

    /// The rows of a list that are subagents listed as chats of their own.
    fn subagents_as_chats(reply: &Value) -> Vec<&str> {
        reply["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .filter(|row| !row["parent_session_id"].is_null())
            .filter_map(|row| row["id"].as_str())
            .collect()
    }

    /// The subagents listed under the chat `id`.
    fn subagents_under<'a>(reply: &'a Value, id: &str) -> Vec<&'a str> {
        reply["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .filter(|row| row["id"] == id)
            .flat_map(|row| row["subagents"].as_array().into_iter().flatten())
            .filter_map(|child| child["id"].as_str())
            .collect()
    }

    /// The fixture's shared chat as one Noyce started: it is listed under the id Noyce gave it,
    /// and its subagent names the agent's own session as its parent.
    fn started_in_noyce(db: &Database) -> String {
        db.save_conversation_launch("host-1", "codex", "/repo/share", None)
            .expect("launch");
        db.bind_conversation_host("host-1", "codex:shared")
            .expect("bind");
        let root = db.conversation_id("host-1").expect("root");
        db.set_conversation_remote_exposed(&root, true)
            .expect("share");
        root
    }

    /// The owner's report: the phone listed subagents as chats, the desktop did not. The phone
    /// asks for what changed since its last read, and a subagent that changed came without the
    /// chat it belongs to when that chat was started in Noyce.
    #[tokio::test]
    async fn a_changed_subagent_comes_under_its_chat_never_as_a_chat() {
        let _changes = crate::changes::tests::alone().await;
        for all in [true, false] {
            let db = fixture();
            let root = {
                let guard = db.lock().await;
                guard.set_remote_shares_all(all).expect("share all");
                started_in_noyce(&guard)
            };
            let full = remote(&db, chat_list()).await;
            assert_eq!(subagents_as_chats(&full), [""; 0], "all {all}: {full}");
            assert_eq!(
                subagents_under(&full, &root),
                ["codex:helper"],
                "all {all}: {full}"
            );
            let mut since = chat_list();
            since["since"] = full["cursor"].clone();
            crate::changes::notify_messages(vec!["codex:helper".into()]);
            let delta = remote(&db, since).await;
            assert_eq!(delta["delta"], true, "all {all}: {delta}");
            assert_eq!(subagents_as_chats(&delta), [""; 0], "all {all}: {delta}");
            assert_eq!(
                subagents_under(&delta, &root),
                ["codex:helper"],
                "all {all}: the chat comes with its subagent: {delta}"
            );
        }
    }

    /// With every chat shared, a chat kept off Remote keeps its subagents off too.
    #[tokio::test]
    async fn a_chat_kept_off_remote_keeps_its_subagents_off() {
        let _changes = crate::changes::tests::alone().await;
        let db = fixture();
        {
            let guard = db.lock().await;
            guard.set_remote_shares_all(true).expect("share all");
            guard
                .set_conversation_remote_exposed("codex:shared", false)
                .expect("keep off");
        }
        let full = remote(&db, chat_list()).await;
        let ids: Vec<&str> = full["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .filter_map(|row| row["id"].as_str())
            .collect();
        assert_eq!(ids, ["codex:private"], "{full}");
        let helper = remote(
            &db,
            json!({"type":"chat","session_id":"codex:helper","limit":10}),
        )
        .await;
        assert!(refused(&helper, NOT_SHARED), "{helper}");
    }
}

#[cfg(test)]
mod device_remote_tests {
    use super::remote_device_refusal;
    use serde_json::json;

    #[test]
    fn remote_phones_get_screenshots_only() {
        for (t, a) in [
            ("android_action", "tap"),
            ("android_action", "text"),
            ("android_action", "pair"),
            ("android_action", "connect"),
            ("android_action", "disconnect"),
            ("android_action", "qr_pair_start"),
            ("android_action", "qr_pair_poll"),
            ("android_action", "qr_pair_cancel"),
            ("android_action", "install"),
            ("android_action", "clear_data"),
            ("ios_action", "tap"),
            ("ios_action", "boot"),
            ("device_agent", "tap"),
            ("device_agent", "install"),
            ("device_agent", "launch"),
            ("device_bind", ""),
            ("device_stop_agent", ""),
        ] {
            let r = remote_device_refusal(&json!({"type": t, "action": a}));
            assert!(
                r.is_some_and(|r| r["type"] == "error"),
                "{t}/{a} must be refused"
            );
        }
        for (t, a) in [
            ("android_action", "screenshot"),
            ("ios_action", "screenshot"),
            ("device_agent", "screenshot"),
            ("device_agent", "list"),
            ("android_devices", ""),
            ("ios_simulators", ""),
            ("device_binding", ""),
        ] {
            assert!(
                remote_device_refusal(&json!({"type": t, "action": a})).is_none(),
                "{t}/{a}"
            );
        }
        assert!(remote_device_refusal(&json!({"type": "other"})).is_none());
    }

    #[test]
    fn unassigned_handoff_chat_uses_launch_project() {
        let db = noyce_store::Database::open_in_memory().expect("db");
        let repo_path = r"\\wsl.localhost\Ubuntu-22.04\home\wahaj\noyce";
        db.save_conversation_launch("switch-1", "antigravity", repo_path, None)
            .expect("launch");

        let (project, repo) = crate::remote::attachment_folder_chat_project(
            &db,
            "switch-1",
            noyce_core::UNASSIGNED_NAME,
        )
        .expect("unassigned handoff chat should resolve to launch project");
        assert_eq!(project.name, "noyce");
        assert_eq!(repo, repo_path);
    }
}
