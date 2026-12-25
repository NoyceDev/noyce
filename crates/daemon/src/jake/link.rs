//! A line to another machine of the person. It uses that machine's Remote as a phone does: the
//! same request in the account's list of devices, the same end-to-end encrypted room.

use crate::remote_trust::hex;
use crate::sync::{CloudAuth, read_cloud_auth};
use futures_util::{SinkExt as _, StreamExt as _};
use hmac::{Hmac, KeyInit as _, Mac as _};
use noyce_core::EncryptedRemoteFrame;
use noyce_core::remote_crypto::{PeerRole, RemoteChannel, RemoteKeyPair};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Sha256;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// How long the other side may take to answer.
const ANSWER: Duration = Duration::from_secs(90);
const HANDSHAKE: Duration = Duration::from_secs(12);
/// How long a machine that is asked for the first time may take to let this one in.
const ADMIT: Duration = Duration::from_secs(20);
/// A line nobody used for this long may be dead without a sign.
const FRESH: Duration = Duration::from_secs(25);
/// What the other side takes as one part.
const PART: usize = 12_000;

/// What the other machine knows this one by.
#[derive(Clone, Serialize, Deserialize)]
struct Pass {
    request: String,
    private: [u8; 32],
    secret: Option<String>,
}

fn random<const N: usize>() -> Result<[u8; N], String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| "Noyce could not make a key.".to_owned())?;
    Ok(bytes)
}

/// A client for the account, which only talks HTTPS outside of tests.
pub(super) fn client() -> Result<reqwest::Client, String> {
    crate::loopback_http::client_builder()
        .build()
        .map_err(|_| "Noyce could not reach your account.".to_owned())
}

/// What the machines of one person share.
pub(super) fn new_secret() -> Result<String, String> {
    Ok(hex(&random::<32>()?))
}

/// A proof of `secret` for `what`.
pub(super) fn proof(secret: &str, what: &str) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(what.as_bytes());
    hex(&mac.finalize().into_bytes())
}

/// The proof a device gives when it comes back.
pub(crate) fn device_proof(secret: &str, what: &str) -> Option<String> {
    let bytes: Option<Vec<u8>> = (0..secret.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(secret.get(at..at + 2)?, 16).ok())
        .collect();
    let mut mac = Hmac::<Sha256>::new_from_slice(&bytes?).ok()?;
    mac.update(what.as_bytes());
    Some(hex(&mac.finalize().into_bytes()))
}

pub(super) async fn auth(client: &reqwest::Client) -> Result<CloudAuth, String> {
    let session = noyce_platform::noyce_home().join("session.json");
    let auth = read_cloud_auth(client, &session).await;
    auth.map_err(|_| "Noyce could not reach your account.".to_owned())?
        .ok_or_else(|| "Sign in to Noyce first, on both computers.".to_owned())
}

/// Rows of the account's own directory.
pub(super) async fn directory(
    client: &reqwest::Client,
    auth: &CloudAuth,
    query: &str,
) -> Result<Vec<Value>, String> {
    let url = format!("{}/rest/v1/{query}", auth.base_url);
    let sent = client
        .get(url)
        .header("apikey", &auth.public_key)
        .bearer_auth(&auth.access_token)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .and_then(reqwest::Response::error_for_status);
    let away = |_| "Noyce could not reach your account.".to_owned();
    sent.map_err(away)?.json().await.map_err(away)
}

/// An open line.
struct Line {
    socket: Socket,
    channel: RemoteChannel,
    /// The other machine's own key, which nobody between can have.
    key: String,
    used: Instant,
    /// Whether it proved to be the machine that was added.
    met: bool,
}

/// Another machine, by its id in the account's list.
pub(super) struct Link {
    desktop: String,
    name: String,
    line: tokio::sync::Mutex<Option<Line>>,
}

impl Link {
    pub(super) fn new(desktop: &str, name: &str) -> Self {
        Self {
            desktop: desktop.to_owned(),
            name: name.to_owned(),
            line: tokio::sync::Mutex::default(),
        }
    }

    fn pass_file(&self) -> PathBuf {
        let folder = noyce_platform::noyce_home().join("jake-links");
        folder.join(format!("{}.json", self.desktop))
    }

    fn away(&self) -> String {
        format!("{} does not answer.", self.name)
    }

    /// Forgets what the other machine knows this one by.
    pub(super) fn forget(&self) {
        let _ = std::fs::remove_file(self.pass_file());
    }

    /// Asks the other machine something, after both proved that they know `secret`.
    pub(super) async fn ask(&self, secret: &str, request: Value) -> Result<Value, String> {
        self.asks(secret, request, true).await
    }

    /// Asks a machine that may not know `secret` yet.
    pub(super) async fn invite(&self, secret: &str, request: Value) -> Result<Value, String> {
        self.asks(secret, request, false).await
    }

    async fn asks(&self, secret: &str, request: Value, member: bool) -> Result<Value, String> {
        let mut line = self.line.lock().await;
        let mut open = match line.take().filter(|it| it.used.elapsed() < FRESH) {
            Some(open) => open,
            None => self.open().await?,
        };
        if member && !open.met {
            self.meet(&mut open, secret).await?;
        }
        let reply = tokio::time::timeout(ANSWER, open.ask(secret, request)).await;
        let reply = reply.ok().flatten().ok_or_else(|| self.away())?;
        open.used = Instant::now();
        *line = Some(open);
        match reply["type"].as_str() {
            Some("error") => Err(reply["message"].as_str().unwrap_or("It failed.").to_owned()),
            _ => Ok(reply),
        }
    }

    /// Makes sure this is the machine that was added, before anything of the person goes there.
    async fn meet(&self, line: &mut Line, secret: &str) -> Result<(), String> {
        let nonce = hex(&random::<16>()?);
        let hello = json!({"type": "jake_peer", "op": "hello", "nonce": nonce});
        let reply = tokio::time::timeout(HANDSHAKE, line.ask(secret, hello)).await;
        let reply = reply.ok().flatten().ok_or_else(|| self.away())?;
        if reply["proof"] == proof(secret, &format!("{nonce}:{}", line.key)) {
            line.met = true;
            return Ok(());
        }
        let why = reply["message"].as_str();
        Err(why.map_or_else(
            || format!("{} is not one of Jake's machines any more.", self.name),
            str::to_owned,
        ))
    }

    async fn open(&self) -> Result<Line, String> {
        let client = client()?;
        let auth = auth(&client).await?;
        for _ in 0..2 {
            let (mut pass, offer) = self.admitted(&client, &auth).await?;
            let opened = tokio::time::timeout(HANDSHAKE, dial(&mut pass, &offer)).await;
            match opened {
                Ok(Ok(line)) => {
                    self.keep(&pass)?;
                    return Ok(line);
                }
                // It does not know this machine any more: ask again as a new one.
                Ok(Err(Dial::Refused)) => self.forget(),
                _ => break,
            }
        }
        Err(self.away())
    }

    fn keep(&self, pass: &Pass) -> Result<(), String> {
        let failed = |_| "Noyce could not save the link to that computer.".to_owned();
        let bytes = serde_json::to_vec(pass).map_err(|it| failed(it.to_string()))?;
        noyce_platform::write_private_file(&self.pass_file(), &bytes)
            .map_err(|it| failed(it.to_string()))
    }

    /// The other machine's offer for this one, after asking to be let in where that is new.
    async fn admitted(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
    ) -> Result<(Pass, Value), String> {
        let until = Instant::now() + ADMIT;
        let kept = std::fs::read(self.pass_file()).ok();
        let mut pass: Option<Pass> = kept.and_then(|it| serde_json::from_slice(&it).ok());
        // What the person has to compare at the other machine, once a device was lost.
        let mut code = None;
        let mut asked = false;
        loop {
            if let Some(known) = &pass {
                let query = format!(
                    "spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{}&id=eq.{}&select=state,revoked,offer",
                    auth.user_id, self.desktop, known.request
                );
                let rows = directory(client, auth, &query).await?;
                match rows.first() {
                    Some(row) if row["revoked"] == true => pass = None,
                    Some(row) if row["state"] == "approved" && row["offer"].is_object() => {
                        return Ok((known.clone(), row["offer"].clone()));
                    }
                    Some(_) if !asked => {
                        asked = true;
                        code = self.vouch(client, auth, known).await;
                    }
                    Some(_) => {}
                    None => pass = None,
                }
            }
            if pass.is_none() {
                let new = Pass {
                    request: hex(&random::<16>()?),
                    private: random()?,
                    secret: None,
                };
                self.request(client, auth, &new).await?;
                self.keep(&new)?;
                pass = Some(new);
                asked = false;
            }
            if Instant::now() > until {
                return Err(code.map_or_else(
                    || self.away(),
                    |code| {
                        format!(
                            "{} has not let this computer in yet. Say yes there, in Settings > Devices. The code to compare is {code}.",
                            self.name
                        )
                    },
                ));
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    /// After a device was lost the other machine waits for a yes. This one says it itself when it
    /// has Jake's key; otherwise the answer is the code the person compares there.
    async fn vouch(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        pass: &Pass,
    ) -> Option<String> {
        use crate::account_devices::lost::{Entry, entry};
        let key = RemoteKeyPair::from_private(pass.private).public_key_hex();
        match entry(client, auth, &self.desktop, &pass.request, &key).await {
            Entry::Open => None,
            Entry::Person(code) => Some(code),
            Entry::Own(vouch) => {
                let sent = client
                    .patch(format!(
                        "{}/rest/v1/spawnt_device_requests?user_id=eq.{}&desktop_id=eq.{}&id=eq.{}",
                        auth.base_url, auth.user_id, self.desktop, pass.request
                    ))
                    .header("apikey", &auth.public_key)
                    .bearer_auth(&auth.access_token)
                    .json(&json!({"vouch": vouch}))
                    .timeout(Duration::from_secs(10))
                    .send()
                    .await;
                drop(sent);
                None
            }
        }
    }

    async fn request(
        &self,
        client: &reqwest::Client,
        auth: &CloudAuth,
        pass: &Pass,
    ) -> Result<(), String> {
        let mut name = format!("Jake on {}", crate::bot_lease::machine_name());
        name.retain(|it| !it.is_control());
        while name.len() > 80 {
            name.pop();
        }
        let row = json!({
            "user_id": auth.user_id,
            "desktop_id": self.desktop,
            "id": pass.request,
            "public_key": RemoteKeyPair::from_private(pass.private).public_key_hex(),
            "name": name,
        });
        let sent = client
            .post(format!("{}/rest/v1/spawnt_device_requests", auth.base_url))
            .header("apikey", &auth.public_key)
            .bearer_auth(&auth.access_token)
            .json(&row)
            .timeout(Duration::from_secs(10))
            .send()
            .await
            .and_then(reqwest::Response::error_for_status);
        sent.map(|_| ()).map_err(|_| self.away())
    }
}

enum Dial {
    Refused,
    Failed,
}

/// Opens the room and proves who this is.
async fn dial(pass: &mut Pass, offer: &Value) -> Result<Line, Dial> {
    let word = |key: &str| offer[key].as_str().ok_or(Dial::Failed);
    let (room, key, relay) = (word("room")?, word("key")?, word("relay")?);
    if !relay.starts_with("wss://") && !relay.starts_with("ws://127.0.0.1:") {
        return Err(Dial::Failed);
    }
    let url = format!("{}/{room}?role=phone", relay.trim_end_matches('/'));
    let connected = tokio_tungstenite::connect_async(url).await;
    let (mut socket, _) = connected.map_err(|_| Dial::Failed)?;
    // Known already, every connection has keys of its own.
    let keys = match pass.secret {
        Some(_) => RemoteKeyPair::from_private(random().map_err(|_| Dial::Failed)?),
        None => RemoteKeyPair::from_private(pass.private),
    };
    let hello = json!({"type": "hello", "public_key": keys.public_key_hex()});
    let nonce = loop {
        // The other side may open the room a moment later, and never saw the first one.
        let sent = socket.send(Message::Binary(hello.to_string().into())).await;
        sent.map_err(|_| Dial::Failed)?;
        let next = tokio::time::timeout(Duration::from_secs(2), socket.next()).await;
        match next {
            Err(_) => {}
            Ok(Some(Ok(Message::Binary(bytes)))) => {
                let it: Value = serde_json::from_slice(&bytes).map_err(|_| Dial::Failed)?;
                if it["type"] == "challenge" {
                    break it["nonce"].as_str().ok_or(Dial::Failed)?.to_owned();
                }
            }
            Ok(Some(Ok(_))) => {}
            Ok(_) => return Err(Dial::Failed),
        }
    };
    let peer = RemoteKeyPair::parse_public_hex(key).map_err(|_| Dial::Failed)?;
    let context = format!("{room}:{nonce}");
    let channel = RemoteChannel::new(&keys, peer, &context, PeerRole::Phone);
    let mut line = Line {
        socket,
        channel: channel.map_err(|_| Dial::Failed)?,
        key: key.to_owned(),
        used: Instant::now(),
        met: false,
    };
    let first = match &pass.secret {
        Some(secret) => {
            let what = format!("{context}:{}", keys.public_key_hex());
            let proof = device_proof(secret, &what).ok_or(Dial::Refused)?;
            json!({"type": "resume", "proof": proof})
        }
        None => json!({"type": "enroll"}),
    };
    line.send(&first).await.ok_or(Dial::Failed)?;
    loop {
        let reply = line.next().await.ok_or(Dial::Failed)?;
        match reply["type"].as_str() {
            Some("trusted") => {
                pass.secret = reply["secret"].as_str().map(str::to_owned);
                return Ok(line);
            }
            Some("resumed") => return Ok(line),
            Some("resume_rejected") => return Err(Dial::Refused),
            _ => {}
        }
    }
}

impl Line {
    async fn ask(&mut self, secret: &str, mut request: Value) -> Option<Value> {
        let id = hex(&random::<8>().ok()?);
        request["request_id"] = json!(id);
        request["member"] = json!(proof(secret, &format!("member:{}", self.key)));
        let text = request.to_string();
        if text.len() <= PART {
            self.send(&request).await?;
        } else {
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let end = (1..=PART.min(rest.len())).rev();
                let end = end.into_iter().find(|it| rest.is_char_boundary(*it))?;
                let (part, left) = rest.split_at(end);
                let part = json!({"type": "upload_chunk", "data": part, "final": left.is_empty()});
                self.send(&part).await?;
                rest = left;
            }
        }
        loop {
            let reply = self.next().await?;
            if reply["request_id"] == id {
                return Some(reply);
            }
        }
    }

    async fn send(&mut self, value: &Value) -> Option<()> {
        let frame = self.channel.seal(value.to_string().as_bytes()).ok()?;
        let bytes = serde_json::to_vec(&frame).ok()?;
        self.socket.send(Message::Binary(bytes.into())).await.ok()
    }

    /// The next whole message.
    async fn next(&mut self) -> Option<Value> {
        let mut text = String::new();
        loop {
            let bytes = match self.socket.next().await? {
                Ok(Message::Binary(bytes)) => bytes,
                Ok(Message::Ping(_) | Message::Pong(_) | Message::Frame(_)) => continue,
                _ => return None,
            };
            let frame: EncryptedRemoteFrame = serde_json::from_slice(&bytes).ok()?;
            let part: Value = serde_json::from_slice(&self.channel.open(&frame).ok()?).ok()?;
            text.push_str(part["data"].as_str()?);
            if part["final"] == true {
                return serde_json::from_str(&text).ok();
            }
        }
    }
}
