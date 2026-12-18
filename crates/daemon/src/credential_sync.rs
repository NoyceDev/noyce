//! Settings > Machines > Sign-in sync: keeps each chosen agent's sign-in the same on your hosts.
//!
//! Hosts signed in to the same account (this computer, VMs and other computers running Noyce)
//! swap sign-ins through the account, end-to-end encrypted (`noyce_core::credential_sync`): the
//! account holds public keys, versions and ciphertext only, and a host accepts a sign-in only from
//! a host the person approved there. SSH machines without Noyce get the sign-in from this
//! computer over SSH. Turning sync on is the person's request for Noyce to write each chosen
//! agent's sign-in file (invariant 2); the file it replaces is kept beside it as
//! `<name>.noyce-backup`. Nothing here logs, stores or returns a sign-in.

use crate::ssh::SshTarget;
use crate::sync::CloudAuth;
use noyce_core::credential_sync::{self as sealing, ITEMS, MAX_PLAINTEXT, Published, Sealed, Step};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

const STATE_FILE: &str = "credential-sync.json";
/// How often hosts compare sign-ins. A renewal elsewhere reaches this host within one round.
const ROUND: Duration = Duration::from_secs(120);
const SSH_TIMEOUT: Duration = Duration::from_secs(30);
const BACKUP_SUFFIX: &str = ".noyce-backup";

/// Saved settings and sync position. Holds this host's private key, never a sign-in.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct State {
    /// Account the rest belongs to; another account starts over.
    owner: String,
    enabled: bool,
    items: BTreeSet<String>,
    /// Static X25519 private key, hex.
    private: String,
    /// This host's id in the account (its desktop id).
    host_id: String,
    /// Approved hosts: id -> [`HostRow::pin`] when approved.
    peers: BTreeMap<String, String>,
    /// Item -> (version, sha256 of the sign-in) last sent or received.
    synced: BTreeMap<String, (i64, String)>,
    /// SSH machine id -> item -> sha256 of the sign-in last written there.
    ssh: BTreeMap<String, BTreeMap<String, String>>,
    /// This host's key is listed in the account.
    published: bool,
}

/// A host listed in the account's sign-in sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostRow {
    pub id: String,
    pub name: String,
    pub public_key: String,
    pub items: Vec<String>,
    /// When the account first listed this key. A host removed and listed again gets a new one.
    pub since: String,
}

impl HostRow {
    /// What an approval pins: the key and its listing, so a re-listed host is approved again.
    fn pin(&self) -> String {
        format!("{}@{}", self.public_key, self.since)
    }
}

/// One sign-in as the account holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ItemRow {
    pub item: String,
    pub version: i64,
    pub source_id: String,
    pub envelopes: BTreeMap<String, Sealed>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CloudError {
    /// The account has no sign-in sync tables yet (the migration is not applied).
    NotSetUp,
    Failed,
}

/// The account's sign-in sync storage.
pub(crate) trait Cloud {
    async fn hosts(&self) -> Result<Vec<HostRow>, CloudError>;
    async fn publish(&self, id: &str, public_key: &str, items: &[String])
    -> Result<(), CloudError>;
    async fn remove(&self, id: &str) -> Result<(), CloudError>;
    async fn items(&self) -> Result<Vec<ItemRow>, CloudError>;
    /// Writes `row` only if the account still holds `expected` (0: none yet). `false`: it did not.
    async fn put(&self, row: &ItemRow, expected: i64) -> Result<bool, CloudError>;
}

/// Where each agent keeps its sign-in on this computer.
pub(crate) struct Files(BTreeMap<&'static str, Option<PathBuf>>);

impl Files {
    fn current() -> Self {
        let home = noyce_platform::user_home_dir();
        let env = |var: &str, fallback: PathBuf| {
            std::env::var_os(var)
                .filter(|v| !v.is_empty())
                .map_or(fallback, PathBuf::from)
        };
        // Claude Code on macOS keeps its sign-in in the Keychain, which Noyce does not read.
        let claude = (!cfg!(target_os = "macos"))
            .then(|| crate::vendor_limits::claude_config_dir().join(".credentials.json"));
        Self(BTreeMap::from([
            ("claude-code", claude),
            (
                "codex",
                Some(env("CODEX_HOME", home.join(".codex")).join("auth.json")),
            ),
            (
                "antigravity",
                Some(env("GEMINI_HOME", home.join(".gemini")).join("oauth_creds.json")),
            ),
            (
                "opencode",
                Some(
                    env("XDG_DATA_HOME", home.join(".local").join("share"))
                        .join("opencode")
                        .join("auth.json"),
                ),
            ),
        ]))
    }

    fn path(&self, item: &str) -> Result<&PathBuf, &'static str> {
        self.0
            .get(item)
            .and_then(Option::as_ref)
            .ok_or("Not available here: this agent keeps its sign-in in the system keychain.")
    }

    /// The sign-in, `None` when signed out here.
    fn read(&self, item: &str) -> Result<Option<Vec<u8>>, &'static str> {
        let path = self.path(item)?;
        match noyce_platform::read_from_offset(path, 0) {
            Ok(chunk) => valid(&chunk.bytes)
                .then_some(Some(chunk.bytes))
                .ok_or("The sign-in file is not complete; trying again next round."),
            Err(_) if !path.exists() => Ok(None),
            Err(_) => Err("Could not read the sign-in file."),
        }
    }

    /// Replaces the sign-in, keeping the file it replaces as `<name>.noyce-backup`.
    fn write(&self, item: &str, bytes: &[u8]) -> Result<(), &'static str> {
        let path = self.path(item)?;
        if !valid(bytes) {
            return Err("The sign-in received is not a sign-in file.");
        }
        // Antigravity uses the system keyring unless it already keeps this file.
        if item == "antigravity" && !path.exists() {
            return Err(KEYRING_NOTE);
        }
        if let Ok(old) = noyce_platform::read_from_offset(path, 0) {
            let mut backup = path.clone().into_os_string();
            backup.push(BACKUP_SUFFIX);
            noyce_platform::write_private_file(&PathBuf::from(backup), &old.bytes)
                .map_err(|_| "Could not back up the sign-in file, so it was left as it was.")?;
        }
        noyce_platform::write_private_file(path, bytes)
            .map_err(|_| "Could not write the sign-in file.")
    }
}

const KEYRING_NOTE: &str = "Antigravity keeps its sign-in in the system keyring on this machine. Sign in there with agy login.";

/// A sign-in file is a JSON object no larger than the sync limit.
fn valid(bytes: &[u8]) -> bool {
    bytes.len() <= MAX_PLAINTEXT
        && serde_json::from_slice::<Value>(bytes).is_ok_and(|value| value.is_object())
}

fn digest(bytes: &[u8]) -> String {
    hex(&sha2::Sha256::digest(bytes))
}

fn hex(bytes: &[u8]) -> String {
    crate::remote_trust::hex(bytes)
}

fn label(item: &str) -> &'static str {
    match item {
        "claude-code" => "Claude Code",
        "codex" => "Codex",
        "antigravity" => "Antigravity",
        _ => "OpenCode",
    }
}

/// What the last round found, for the settings view. Plain words only, never a sign-in.
#[derive(Debug, Default, Clone)]
struct Status {
    account: Option<String>,
    hosts: Vec<HostRow>,
    items: BTreeMap<String, String>,
    machines: BTreeMap<String, String>,
    last_round_at: Option<String>,
}

static STATUS: StdMutex<Option<Status>> = StdMutex::new(None);
/// Serializes every read-modify-write of the state file.
static LOCK: Mutex<()> = Mutex::const_new(());
static WAKE: Notify = Notify::const_new();

fn status() -> Status {
    STATUS
        .lock()
        .ok()
        .and_then(|s| s.clone())
        .unwrap_or_default()
}

fn set_status(update: impl FnOnce(&mut Status)) {
    if let Ok(mut guard) = STATUS.lock() {
        update(guard.get_or_insert_with(Status::default));
    }
}

fn state_path() -> PathBuf {
    noyce_platform::noyce_home().join(STATE_FILE)
}

fn session_owner() -> Option<String> {
    std::fs::read(noyce_platform::noyce_home().join("session.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .and_then(|session| session.pointer("/user/id")?.as_str().map(str::to_owned))
}

fn load(path: &std::path::Path) -> State {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save(path: &std::path::Path, state: &State) -> Result<(), String> {
    let bytes = serde_json::to_vec(state).map_err(|_| "Could not save sign-in sync.".to_owned())?;
    noyce_platform::write_private_file(path, &bytes)
        .map_err(|_| "Could not save sign-in sync.".to_owned())
}

/// Whether sign-in sync is on in `home` (for `noyce doctor --network`).
pub(crate) fn enabled_in(home: &std::path::Path) -> bool {
    load(&home.join(STATE_FILE)).enabled
}

fn private_key(state: &State) -> Option<[u8; 32]> {
    sealing::parse_key(&state.private).ok()
}

/// Turns sync on or off, or changes which sign-ins it covers. A new key is made on first use.
fn apply_settings(
    state: &mut State,
    enabled: Option<bool>,
    items: Option<&[Value]>,
) -> Result<(), String> {
    if let Some(items) = items {
        let mut chosen = BTreeSet::new();
        for item in items {
            let item = item
                .as_str()
                .filter(|i| ITEMS.contains(i))
                .ok_or("Unknown agent.")?;
            chosen.insert(item.to_owned());
        }
        state.items = chosen;
    }
    if let Some(enabled) = enabled {
        state.enabled = enabled;
    }
    if state.enabled && private_key(state).is_none() {
        let mut private = [0u8; 32];
        getrandom::fill(&mut private).map_err(|_| "Could not make a sign-in sync key.")?;
        state.private = hex(&private);
        state.peers.clear();
        state.synced.clear();
        state.published = false;
    }
    Ok(())
}

/// One round with the account: list hosts, drop approvals of hosts that left, then pull or push
/// each chosen sign-in.
pub(crate) async fn account_round<C: Cloud>(
    cloud: &C,
    user_id: &str,
    state: &mut State,
    files: &Files,
) -> Result<(), CloudError> {
    let Some(private) = private_key(state) else {
        return Ok(());
    };
    let public = sealing::public_key_hex(private);
    if !state.enabled {
        if state.published {
            cloud.remove(&state.host_id).await?;
            state.published = false;
        }
        return Ok(());
    }
    let items: Vec<String> = state.items.iter().cloned().collect();
    cloud.publish(&state.host_id, &public, &items).await?;
    state.published = true;
    let hosts = cloud.hosts().await?;
    // Revocation: a host removed from the account, or one with a new key, needs approving again.
    state
        .peers
        .retain(|id, pin| hosts.iter().any(|h| &h.id == id && &h.pin() == pin));
    let rows = cloud.items().await?;
    let mut notes = BTreeMap::new();
    for item in &items {
        let note = item_round(cloud, user_id, state, files, &hosts, &rows, item, private).await?;
        notes.insert(item.clone(), note);
    }
    set_status(|s| {
        s.hosts = hosts
            .into_iter()
            .filter(|h| h.id != state.host_id)
            .collect();
        s.items = notes;
    });
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn item_round<C: Cloud>(
    cloud: &C,
    user_id: &str,
    state: &mut State,
    files: &Files,
    hosts: &[HostRow],
    rows: &[ItemRow],
    item: &str,
    private: [u8; 32],
) -> Result<String, CloudError> {
    let local = match files.read(item) {
        Ok(local) => local,
        Err(note) => return Ok(note.to_owned()),
    };
    let local_hash = local.as_deref().map(digest);
    let row = rows.iter().find(|r| r.item == item);
    let me = state.host_id.clone();
    // Approved hosts that want this sign-in and whose key is still the one approved.
    let recipients: Vec<&HostRow> = hosts
        .iter()
        .filter(|h| {
            h.id != me && state.peers.contains_key(&h.id) && h.items.iter().any(|i| i == item)
        })
        .collect();
    let sender = row.and_then(|r| {
        let host = hosts
            .iter()
            .find(|h| h.id == r.source_id && state.peers.contains_key(&h.id))?;
        Some((r, host.public_key.as_str()))
    });
    let published = row.map(|r| Published {
        version: r.version,
        for_me: sender.is_some() && r.envelopes.contains_key(&me),
        missing_recipient: recipients.iter().any(|h| !r.envelopes.contains_key(&h.id)),
    });
    let synced = state.synced.get(item).map(|(v, h)| (*v, h.as_str()));
    match sealing::plan(local_hash.as_deref(), synced, published) {
        Step::Idle => Ok("In step.".to_owned()),
        Step::SignedOutHere => Ok(
            "Signed out on this machine, so Noyce leaves it signed out. Sign in again to sync it."
                .to_owned(),
        ),
        Step::Wait => Ok(row.map_or_else(String::new, |r| {
            let from = hosts
                .iter()
                .find(|h| h.id == r.source_id)
                .map_or("another host", |h| h.name.as_str());
            format!("Waiting: approve {from} on this machine, and this machine on {from}.")
        })),
        Step::Pull => {
            let opened = sender.and_then(|(r, key)| {
                let ctx = sealing::Context {
                    user_id,
                    item,
                    version: r.version,
                    source_id: &r.source_id,
                    recipient_id: &me,
                };
                let source = sealing::parse_key(key).ok()?;
                Some((
                    r.version,
                    sealing::open(private, source, &ctx, r.envelopes.get(&me)?),
                ))
            });
            let Some((version, Ok(bytes))) = opened else {
                return Ok(
                    "A sign-in sent here could not be opened, so it was not used.".to_owned(),
                );
            };
            if let Err(note) = files.write(item, &bytes) {
                return Ok(note.to_owned());
            }
            state
                .synced
                .insert(item.to_owned(), (version, digest(&bytes)));
            Ok(
                "Updated from another host. Restart running chats of this agent to use it."
                    .to_owned(),
            )
        }
        Step::Push { expected } => {
            let (Some(bytes), Some(hash)) = (local, local_hash) else {
                return Ok("In step.".to_owned());
            };
            if recipients.is_empty() {
                return Ok("No approved host syncs this sign-in yet.".to_owned());
            }
            let version = expected + 1;
            let mut envelopes = BTreeMap::new();
            for host in recipients.iter().take(sealing::MAX_RECIPIENTS) {
                let Ok(key) = sealing::parse_key(&host.public_key) else {
                    continue;
                };
                let mut salt = [0u8; 16];
                if getrandom::fill(&mut salt).is_err() {
                    return Ok("Could not seal the sign-in.".to_owned());
                }
                let ctx = sealing::Context {
                    user_id,
                    item,
                    version,
                    source_id: &me,
                    recipient_id: &host.id,
                };
                match sealing::seal(private, key, &ctx, salt, &bytes) {
                    Ok(sealed) => envelopes.insert(host.id.clone(), sealed),
                    Err(_) => return Ok("Could not seal the sign-in.".to_owned()),
                };
            }
            let row = ItemRow {
                item: item.to_owned(),
                version,
                source_id: me.clone(),
                envelopes,
            };
            if cloud.put(&row, expected).await? {
                state.synced.insert(item.to_owned(), (version, hash));
                Ok("Sent to your approved hosts.".to_owned())
            } else {
                // Compare-and-swap lost: another host renewed first; the next round takes that one.
                WAKE.notify_one();
                Ok("Another host renewed it first; taking that one.".to_owned())
            }
        }
    }
}

/// An SSH machine's copy of each sign-in, read and written over SSH.
pub(crate) trait Machine {
    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, String>;
    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), String>;
}

/// Keeps one SSH machine in step with this computer. A sign-in that machine renewed after Noyce
/// wrote it comes back here (and from here to the other hosts); otherwise this computer's wins.
pub(crate) async fn machine_round<M: Machine>(
    state: &mut State,
    files: &Files,
    target_id: &str,
    machine: &M,
) -> String {
    let items: Vec<String> = state.items.iter().cloned().collect();
    let mut notes = Vec::new();
    for item in items {
        let local = files.read(&item).unwrap_or_default();
        let remote = match machine.read(&item).await {
            Ok(remote) => remote,
            Err(note) => {
                notes.push(format!("{}: {note}", label(&item)));
                continue;
            }
        };
        let written = state.ssh.get(target_id).and_then(|m| m.get(&item)).cloned();
        let local_hash = local.as_deref().map(digest);
        let remote_hash = remote.as_deref().map(digest);
        let mut wrote = None;
        if let (Some(remote), Some(written)) = (&remote, &written)
            && remote_hash.as_ref() != Some(written)
            && remote_hash != local_hash
            && valid(remote)
        {
            match files.write(&item, remote) {
                Ok(()) => wrote = remote_hash.clone(),
                Err(note) => notes.push(format!("{}: {note}", label(&item))),
            }
        } else if let Some(local) = &local
            && local_hash != remote_hash
        {
            match machine.write(&item, local).await {
                Ok(()) => wrote = local_hash.clone(),
                Err(note) => notes.push(format!("{}: {note}", label(&item))),
            }
        } else if local_hash.is_some() {
            wrote = local_hash.clone();
        }
        if let Some(hash) = wrote {
            state
                .ssh
                .entry(target_id.to_owned())
                .or_default()
                .insert(item, hash);
        }
    }
    if notes.is_empty() {
        "In step.".to_owned()
    } else {
        notes.join(" ")
    }
}

/// The sign-in file of `item` on a POSIX machine, as `$f`. Exit 4: not available there.
fn remote_file(item: &str) -> &'static str {
    match item {
        "claude-code" => {
            r#"[ "$(uname -s)" = Darwin ] && exit 4; f=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/.credentials.json"#
        }
        "codex" => r#"f=${CODEX_HOME:-$HOME/.codex}/auth.json"#,
        "antigravity" => r#"f=${GEMINI_HOME:-$HOME/.gemini}/oauth_creds.json"#,
        _ => r#"f=${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json"#,
    }
}

fn read_script(item: &str) -> String {
    format!(
        "{}\n[ -f \"$f\" ] || exit 3\nexec cat \"$f\"",
        remote_file(item)
    )
}

/// Writes stdin to the sign-in file, keeping the old one as `<name>.noyce-backup`. Exit 3: it
/// uses the keyring there (Antigravity without the file); 5: the write failed.
fn write_script(item: &str) -> String {
    let keyring = if item == "antigravity" {
        "[ -f \"$f\" ] || exit 3\n"
    } else {
        ""
    };
    format!(
        "{}\n{keyring}umask 077\nmkdir -p \"${{f%/*}}\" || exit 5\nif [ -f \"$f\" ]; then cp -p \"$f\" \"$f{BACKUP_SUFFIX}\" || exit 5; fi\nt=\"$f.noyce-tmp.$$\"\nif cat > \"$t\" && mv -f \"$t\" \"$f\"; then exit 0; fi\nrm -f \"$t\"; exit 5",
        remote_file(item)
    )
}

struct Ssh(SshTarget);

impl Machine for Ssh {
    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, String> {
        match crate::ssh_remote::run_raw(&self.0, &read_script(item), &[], None, SSH_TIMEOUT).await
        {
            Ok(ran) if ran.code == 0 => Ok(Some(ran.stdout)),
            Ok(ran) if ran.code == 3 => Ok(None),
            Ok(ran) if ran.code == 4 => Err("not available there (macOS Keychain).".to_owned()),
            Ok(_) => Err("could not read the sign-in there.".to_owned()),
            Err(error) => Err(error.reply()["message"]
                .as_str()
                .unwrap_or("not reachable.")
                .to_owned()),
        }
    }

    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), String> {
        match crate::ssh_remote::run_raw(
            &self.0,
            &write_script(item),
            &[],
            Some(bytes.to_vec()),
            SSH_TIMEOUT,
        )
        .await
        {
            Ok(ran) if ran.code == 0 => Ok(()),
            Ok(ran) if ran.code == 3 => Err(KEYRING_NOTE.to_owned()),
            Ok(_) => Err("could not write the sign-in there.".to_owned()),
            Err(error) => Err(error.reply()["message"]
                .as_str()
                .unwrap_or("not reachable.")
                .to_owned()),
        }
    }
}

/// The account's PostgREST tables, with the signed-in user's token (RLS scopes every row).
struct Rest<'a> {
    client: &'a reqwest::Client,
    auth: &'a CloudAuth,
}

impl Rest<'_> {
    fn url(&self, table: &str, query: &str) -> String {
        format!(
            "{}/rest/v1/{table}?user_id=eq.{}{query}",
            self.auth.base_url, self.auth.user_id
        )
    }

    fn call(&self, method: reqwest::Method, url: String) -> reqwest::RequestBuilder {
        self.client
            .request(method, url)
            .header("apikey", &self.auth.public_key)
            .bearer_auth(&self.auth.access_token)
    }

    async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, CloudError> {
        let response = request.send().await.map_err(|_| CloudError::Failed)?;
        // PostgREST answers 404 (PGRST205) for a table the account does not have yet.
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(CloudError::NotSetUp);
        }
        response.error_for_status().map_err(|_| CloudError::Failed)
    }

    async fn rows<T: serde::de::DeserializeOwned>(
        &self,
        url: String,
    ) -> Result<Vec<T>, CloudError> {
        Self::send(self.call(reqwest::Method::GET, url))
            .await?
            .json()
            .await
            .map_err(|_| CloudError::Failed)
    }
}

impl Cloud for Rest<'_> {
    async fn hosts(&self) -> Result<Vec<HostRow>, CloudError> {
        #[derive(Deserialize)]
        struct Key {
            id: String,
            public_key: String,
            items: Vec<String>,
            created_at: String,
        }
        #[derive(Deserialize)]
        struct Desktop {
            id: String,
            name: String,
        }
        let keys: Vec<Key> = self
            .rows(self.url(
                "noyce_credential_hosts",
                "&select=id,public_key,items,created_at&limit=64",
            ))
            .await?;
        let names: Vec<Desktop> = self
            .rows(self.url("spawnt_desktops", "&select=id,name&limit=64"))
            .await?;
        Ok(keys
            .into_iter()
            .filter(|k| sealing::valid_host_id(&k.id) && sealing::parse_key(&k.public_key).is_ok())
            .map(|k| HostRow {
                name: names
                    .iter()
                    .find(|d| d.id == k.id)
                    .map_or_else(|| format!("Desktop {}", &k.id[28..]), |d| d.name.clone()),
                id: k.id,
                public_key: k.public_key,
                items: k.items,
                since: k.created_at,
            })
            .collect())
    }

    async fn publish(
        &self,
        id: &str,
        public_key: &str,
        items: &[String],
    ) -> Result<(), CloudError> {
        let url = format!(
            "{}/rest/v1/noyce_credential_hosts?on_conflict=user_id,id",
            self.auth.base_url
        );
        Self::send(
            self.call(reqwest::Method::POST, url)
                .header("Prefer", "resolution=merge-duplicates,return=minimal")
                .json(&json!({"user_id": self.auth.user_id, "id": id, "public_key": public_key, "items": items, "updated_at": chrono::Utc::now().to_rfc3339()})),
        )
        .await
        .map(drop)
    }

    async fn remove(&self, id: &str) -> Result<(), CloudError> {
        Self::send(self.call(
            reqwest::Method::DELETE,
            self.url("noyce_credential_hosts", &format!("&id=eq.{id}")),
        ))
        .await
        .map(drop)
    }

    async fn items(&self) -> Result<Vec<ItemRow>, CloudError> {
        self.rows(self.url(
            "noyce_credential_items",
            "&select=item,version,source_id,envelopes",
        ))
        .await
    }

    async fn put(&self, row: &ItemRow, expected: i64) -> Result<bool, CloudError> {
        let body = json!({"user_id": self.auth.user_id, "item": row.item, "version": row.version, "source_id": row.source_id, "envelopes": row.envelopes, "updated_at": chrono::Utc::now().to_rfc3339()});
        let request = if expected == 0 {
            let url = format!(
                "{}/rest/v1/noyce_credential_items?on_conflict=user_id,item",
                self.auth.base_url
            );
            self.call(reqwest::Method::POST, url).header(
                "Prefer",
                "resolution=ignore-duplicates,return=representation",
            )
        } else {
            let filter = format!("&item=eq.{}&version=eq.{expected}", row.item);
            self.call(
                reqwest::Method::PATCH,
                self.url("noyce_credential_items", &filter),
            )
            .header("Prefer", "return=representation")
        };
        let landed: Vec<Value> = Self::send(request.json(&body))
            .await?
            .json()
            .await
            .map_err(|_| CloudError::Failed)?;
        Ok(!landed.is_empty())
    }
}

/// Runs sign-in sync every [`ROUND`], and at once when a setting changes.
pub(crate) async fn run(
    client: reqwest::Client,
    db: Arc<Mutex<Database>>,
    remote: Arc<crate::remote::RemoteManager>,
) {
    loop {
        once(&client, &db, &remote).await;
        let _ = tokio::time::timeout(ROUND, WAKE.notified()).await;
    }
}

async fn once(
    client: &reqwest::Client,
    db: &Arc<Mutex<Database>>,
    remote: &crate::remote::RemoteManager,
) {
    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state = load(&path);
    // Off and nothing left to withdraw, or saved for another account: nothing to do.
    if (!state.enabled && !state.published) || session_owner().unwrap_or_default() != state.owner {
        return;
    }
    let before = state.clone();
    let files = Files::current();
    let auth =
        crate::sync::read_cloud_auth(client, &noyce_platform::noyce_home().join("session.json"))
            .await
            .ok()
            .flatten();
    let account = match &auth {
        Some(auth) if auth.user_id == state.owner => {
            match remote.devices.snapshot_desktop_id(&auth.user_id).await {
                Ok(id) if sealing::valid_host_id(&id) => {
                    state.host_id = id;
                    match account_round(&Rest { client, auth }, &auth.user_id, &mut state, &files)
                        .await
                    {
                        Ok(()) => None,
                        Err(CloudError::NotSetUp) => Some(
                            "Your account is not set up for sign-in sync yet. SSH machines still sync from this computer.",
                        ),
                        Err(CloudError::Failed) => {
                            Some("Could not reach your account; trying again in two minutes.")
                        }
                    }
                }
                _ => Some(
                    "This computer is not registered in your account yet; trying again in two minutes.",
                ),
            }
        }
        _ => Some("Sign in to your Noyce account on this machine to sync with your other hosts."),
    };
    let mut machines = BTreeMap::new();
    if state.enabled {
        let targets = crate::ssh::load_targets(&*db.lock().await);
        state
            .ssh
            .retain(|id, _| targets.iter().any(|t| &t.id == id));
        let chosen: Vec<SshTarget> = targets
            .into_iter()
            .filter(|t| state.ssh.contains_key(&t.id))
            .collect();
        for target in chosen {
            let id = target.id.clone();
            let note = machine_round(&mut state, &files, &id, &Ssh(target)).await;
            machines.insert(id, note);
        }
    }
    if state != before && save(&path, &state).is_err() {
        tracing::warn!("could not save sign-in sync state");
    }
    set_status(|s| {
        s.account = account.map(str::to_owned);
        s.machines = machines;
        s.last_round_at = Some(chrono::Utc::now().to_rfc3339());
    });
}

/// `{type:"credential_sync"}`: the view; with `action` `set` (`enabled`, `items`), `approve` or
/// `forget` (`host_id`), or `machine` (`target_id`, `on`), changes it first.
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let error = |message: &str| json!({"type": "error", "message": message});
    // Signed out, SSH machines still sync; the account part waits for a sign-in.
    let owner = session_owner().unwrap_or_default();
    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state = load(&path);
    if state.owner != owner {
        // Another account: nothing from the last one carries over.
        state = State {
            owner,
            ..State::default()
        };
    }
    let before = state.clone();
    let host = request["host_id"].as_str().unwrap_or_default();
    let result = match request["action"].as_str() {
        None => Ok(()),
        Some("set") => apply_settings(
            &mut state,
            request["enabled"].as_bool(),
            request["items"].as_array().map(Vec::as_slice),
        ),
        Some("approve") => match status().hosts.iter().find(|h| h.id == host) {
            Some(h) if host != state.host_id => {
                state.peers.insert(h.id.clone(), h.pin());
                Ok(())
            }
            _ => Err("That host is not in sign-in sync.".to_owned()),
        },
        Some("forget") => {
            state.peers.remove(host);
            Ok(())
        }
        Some("machine") => {
            let id = request["target_id"].as_str().unwrap_or_default();
            if !crate::ssh::load_targets(&*db.lock().await)
                .iter()
                .any(|t| t.id == id)
            {
                Err("That SSH machine is not saved.".to_owned())
            } else if request["on"].as_bool() == Some(true) {
                state.ssh.entry(id.to_owned()).or_default();
                Ok(())
            } else {
                state.ssh.remove(id);
                Ok(())
            }
        }
        Some(_) => Err("Unknown sign-in sync action.".to_owned()),
    };
    if let Err(message) = result {
        return error(&message);
    }
    if state != before {
        if let Err(message) = save(&path, &state) {
            return error(&message);
        }
        WAKE.notify_one();
    }
    view(&state)
}

fn view(state: &State) -> Value {
    let status = status();
    let private = private_key(state);
    let hosts: Vec<Value> = status
        .hosts
        .iter()
        .map(|h| {
            let code = private
                .zip(sealing::parse_key(&h.public_key).ok())
                .and_then(|(private, public)| {
                    sealing::pair_code(&state.owner, private, &state.host_id, public, &h.id).ok()
                });
            json!({
                "id": h.id,
                "name": h.name,
                "items": h.items,
                "approved": state.peers.get(&h.id) == Some(&h.pin()),
                "code": code,
            })
        })
        .collect();
    let agents: Vec<Value> = ITEMS
        .iter()
        .map(|item| {
            json!({
                "id": item,
                "name": label(item),
                "on": state.items.contains(*item),
                "note": status.items.get(*item),
            })
        })
        .collect();
    let machines: Vec<Value> = state
        .ssh
        .keys()
        .map(|id| json!({"target_id": id, "note": status.machines.get(id)}))
        .collect();
    json!({
        "type": "credential_sync",
        "enabled": state.enabled,
        "agents": agents,
        "hosts": hosts,
        "machines": machines,
        "account_note": status.account,
        "last_round_at": status.last_round_at,
    })
}

#[cfg(test)]
#[path = "credential_sync_tests.rs"]
mod tests;
