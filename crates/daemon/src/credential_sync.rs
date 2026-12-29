//! Settings > Machines > Sign-in sync: keeps each chosen agent's sign-in the same on your hosts.
//!
//! Hosts signed in to the same account (this computer, VMs and other computers running Noyce)
//! swap sign-ins through the account, end-to-end encrypted (`noyce_core::credential_sync`): the
//! account holds public keys, versions and ciphertext only, and a host accepts a sign-in only from
//! a host the person approved there. SSH machines without Noyce get the sign-in from this
//! computer over SSH. Turning sync on is the person's request for Noyce to write each chosen
//! agent's sign-in file (invariant 2); the first file it replaces is kept beside it as
//! `<name>.noyce-backup` (later writes never overwrite that copy). Nothing here logs, stores or
//! returns a sign-in.

use crate::ssh::SshTarget;
use crate::sync::CloudAuth;
use noyce_core::credential_sync::{self as sealing, ITEMS, MAX_PLAINTEXT, Published, Sealed, Step};
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest as _;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

const STATE_FILE: &str = "credential-sync.json";
/// How often hosts compare sign-ins. A renewal elsewhere reaches this host within one round.
const ROUND: Duration = Duration::from_secs(120);
const SSH_TIMEOUT: Duration = Duration::from_secs(30);
const BACKUP_SUFFIX: &str = ".noyce-backup";

/// Saved settings and sync position. Holds this host's private key, never a sign-in.
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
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
    /// SSH machine id -> item -> sha256 of the sign-in last written there (and the record
    /// [`machine_round`] keeps beside Claude Code's).
    ssh: BTreeMap<String, BTreeMap<String, String>>,
    /// SSH machine id -> its address when it was turned on ([`destination`]).
    ssh_to: BTreeMap<String, String>,
    /// SSH machines turned off because their address changed after they were turned on.
    repointed: BTreeSet<String>,
    /// WSL distro -> item -> sha256 of the sign-in last written there, as for `ssh`.
    wsl: BTreeMap<String, BTreeMap<String, String>>,
    /// This host's key is listed in the account.
    published: bool,
}

impl std::fmt::Debug for State {
    /// Everything but the private key.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("owner", &self.owner)
            .field("enabled", &self.enabled)
            .field("items", &self.items)
            .field("host_id", &self.host_id)
            .field("peers", &self.peers)
            .field("synced", &self.synced)
            .field("ssh", &self.ssh)
            .field("ssh_to", &self.ssh_to)
            .field("repointed", &self.repointed)
            .field("wsl", &self.wsl)
            .field("published", &self.published)
            .finish_non_exhaustive()
    }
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
    /// This computer is not (or no longer) a desktop of the account.
    NotRegistered,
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

/// Where each agent keeps its sign-in on this computer, or why Noyce cannot sync it here, and
/// Claude Code's `.claude.json` ([`Files::profile`]).
pub(crate) struct Files(
    BTreeMap<&'static str, Result<PathBuf, &'static str>>,
    PathBuf,
);

const CLAUDE_KEYCHAIN: &str = "Not available on a Mac: Claude Code keeps its sign-in in the macOS Keychain, which Noyce does not read.";
const ANTIGRAVITY_KEYRING: &str = "Not available: Antigravity keeps its sign-in in the system keyring, which Noyce does not read. Sign in on each machine with agy login (agy login --no-browser over SSH).";
const CODEX_KEYRING: &str = "Not available here: Codex is set to keep its sign-in in the system keyring (cli_auth_credentials_store in its config.toml), which Noyce does not read.";
const CODEX_CONFIG_UNREAD: &str = "Could not read Codex's config.toml, so Noyce cannot tell where Codex keeps its sign-in; trying again next round.";
/// An SSH machine where the agent keeps its sign-in somewhere Noyce does not read (script exit 4).
const NOT_A_FILE_THERE: &str =
    "not available there: that machine keeps this sign-in in its system keychain.";
const REPOINTED: &str = "Its address changed after you turned it on, so Noyce stopped syncing sign-ins with it. Turn it on again on this computer to sync with the machine it points to now.";
/// Which account Claude Code's `.claude.json` names could not be read there.
const ACCOUNT_UNREAD: &str =
    "could not read which account the sign-in there is for; trying again next round.";
/// The same for this computer's own `.claude.json`.
const ACCOUNT_UNREAD_HERE: &str =
    "could not read which account the sign-in on this computer is for; trying again next round.";
const DISTRO_STOPPED: &str =
    "Not running. Noyce syncs it while it runs and never starts it for this.";

impl Files {
    fn current() -> Self {
        Self::with_home(&noyce_platform::user_home_dir(), noyce_core::env::user_dir)
    }

    /// Each agent's sign-in under `home`, with `folder` reading a folder variable.
    fn with_home(home: &Path, folder: impl Fn(&str) -> Option<PathBuf>) -> Self {
        let env = |name: &str, fallback: PathBuf| folder(name).unwrap_or(fallback);
        let profile = noyce_core::integration::claude_user_config_path(
            folder("CLAUDE_CONFIG_DIR").as_deref(),
            home,
        );
        let claude = if cfg!(target_os = "macos") {
            Err(CLAUDE_KEYCHAIN)
        } else {
            Ok(env("CLAUDE_CONFIG_DIR", home.join(".claude")).join(".credentials.json"))
        };
        let codex_home = env("CODEX_HOME", home.join(".codex"));
        let codex = match codex_uses_file(&codex_home) {
            Some(true) => Ok(codex_home.join("auth.json")),
            Some(false) => Err(CODEX_KEYRING),
            None => Err(CODEX_CONFIG_UNREAD),
        };
        let opencode = env("XDG_DATA_HOME", home.join(".local").join("share"))
            .join("opencode")
            .join("auth.json");
        Self(
            BTreeMap::from([
                ("claude-code", claude),
                ("codex", codex),
                ("antigravity", Err(ANTIGRAVITY_KEYRING)),
                ("opencode", Ok(opencode)),
            ]),
            profile,
        )
    }

    fn path(&self, item: &str) -> Result<&PathBuf, &'static str> {
        self.0
            .get(item)
            .ok_or("Unknown agent.")?
            .as_ref()
            .map_err(|note| *note)
    }

    /// The sign-in, `None` when signed out here.
    fn read(&self, item: &str) -> Result<Option<Vec<u8>>, &'static str> {
        let path = self.path(item)?;
        match noyce_platform::read_from_offset(path, 0) {
            Ok(chunk) => match parse_sign_in(item, &chunk.bytes) {
                Ok(true) => Ok(Some(chunk.bytes)),
                Ok(false) => Ok(None),
                Err(()) => Err("The sign-in file is not complete; trying again next round."),
            },
            // Not `!exists()`: that is also true when the folder cannot be read.
            Err(_) if matches!(path.try_exists(), Ok(false)) => Ok(None),
            Err(_) => Err("Could not read the sign-in file."),
        }
    }

    /// Claude Code's `.claude.json`, which names the account its sign-in is for: in
    /// `CLAUDE_CONFIG_DIR` when set, else in the home folder, as Claude Code keeps it.
    /// `None`: there is none. Err: it could not be read, which is not the same, also when it
    /// does not parse (Claude Code is part way through writing it).
    fn profile(&self) -> Result<Option<Vec<u8>>, ()> {
        match noyce_platform::read_from_offset(&self.1, 0) {
            Ok(chunk) if serde_json::from_slice::<Value>(&chunk.bytes).is_ok() => {
                Ok(Some(chunk.bytes))
            }
            Ok(_) => Err(()),
            Err(_) if matches!(self.1.try_exists(), Ok(false)) => Ok(None),
            Err(_) => Err(()),
        }
    }

    /// Replaces the sign-in. The first file it replaces is kept as `<name>.noyce-backup`.
    fn write(&self, item: &str, bytes: &[u8]) -> Result<(), &'static str> {
        let path = self.path(item)?;
        if !matches!(parse_sign_in(item, bytes), Ok(true)) {
            return Err("The sign-in received is not a sign-in file.");
        }
        let mut backup = path.clone().into_os_string();
        backup.push(BACKUP_SUFFIX);
        let backup = PathBuf::from(backup);
        if !backup.exists()
            && let Ok(old) = noyce_platform::read_from_offset(path, 0)
        {
            noyce_platform::write_private_file(&backup, &old.bytes)
                .map_err(|_| "Could not back up the sign-in file, so it was left as it was.")?;
        }
        noyce_platform::write_private_file(path, bytes)
            .map_err(|_| "Could not write the sign-in file.")
    }
}

/// Codex keeps `auth.json` unless its config.toml sets `cli_auth_credentials_store` to another
/// store (`keyring`, `auto`). `None`: config.toml is there but could not be read.
fn codex_uses_file(codex_home: &Path) -> Option<bool> {
    let text = match std::fs::read_to_string(codex_home.join("config.toml")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Some(true),
        Err(_) => return None,
    };
    let file = text
        .lines()
        .map(str::trim)
        .take_while(|line| !line.starts_with('['))
        .filter_map(|line| line.strip_prefix("cli_auth_credentials_store"))
        .filter_map(|rest| rest.trim_start().strip_prefix('='))
        .map(|value| {
            value
                .split('#')
                .next()
                .unwrap_or_default()
                .trim()
                .trim_matches(['"', '\''])
        })
        .all(|value| value == "file");
    Some(file)
}

/// Validates a sign-in file for `item`:
/// - `Err(())`: over the sync size limit or not a JSON object (e.g. half-written).
/// - `Ok(false)`: valid JSON, but cleared / signed out (for Claude Code, empty tokens after a
///   failed single-use refresh), so it must not be propagated as an active sign-in.
/// - `Ok(true)`: usable sign-in.
fn parse_sign_in(item: &str, bytes: &[u8]) -> Result<bool, ()> {
    if bytes.len() > MAX_PLAINTEXT {
        return Err(());
    }
    let value = serde_json::from_slice::<Value>(bytes).map_err(|_| ())?;
    if !value.is_object() {
        return Err(());
    }
    if item == "claude-code" && !claude_has_credentials(&value) {
        return Ok(false);
    }
    Ok(true)
}

/// Whether a Claude Code `.credentials.json` holds a usable sign-in rather than a cleared shell.
///
/// When a single-use refresh fails, Claude Code clears `accessToken` and `refreshToken` to `""`
/// and sets `expiresAt` to `0` while keeping metadata (`scopes`, `subscriptionType`, `mcpOAuth`).
/// Treating that as signed out stops sign-in sync from propagating the wipe to other machines.
fn claude_has_credentials(value: &Value) -> bool {
    let Some(oauth) = value.get("claudeAiOauth").and_then(Value::as_object) else {
        return false;
    };
    let non_empty = |key: &str| {
        oauth
            .get(key)
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    };
    if non_empty("refreshToken") {
        return true;
    }
    non_empty("accessToken") && oauth.get("expiresAt").and_then(Value::as_i64) != Some(0)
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
    /// Running WSL distros that hold a project or have an agent CLI.
    distros: Vec<String>,
    /// WSL distro -> note.
    distro_notes: BTreeMap<String, String>,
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

/// Whether sign-in sync contacts the account from `home` (for `noyce doctor --network`): on, or
/// turned off and still withdrawing this computer's key.
pub(crate) fn enabled_in(home: &std::path::Path) -> bool {
    let state = load(&home.join(STATE_FILE));
    state.enabled || state.published
}

fn private_key(state: &State) -> Option<[u8; 32]> {
    sealing::parse_key(&state.private).ok()
}

/// Settings follow this machine's account. The first sign-in adopts them; signing out changes
/// nothing; another account keeps the choices but starts over with a new key, so its hosts must
/// approve this one. (The old account still lists the old key until this desktop is removed
/// there, but its private half is gone.)
fn adopt_owner(state: &mut State, owner: &str) {
    if owner.is_empty() || state.owner == owner {
        return;
    }
    if !state.owner.is_empty() {
        *state = State {
            enabled: state.enabled,
            items: std::mem::take(&mut state.items),
            ssh: std::mem::take(&mut state.ssh),
            ssh_to: std::mem::take(&mut state.ssh_to),
            repointed: std::mem::take(&mut state.repointed),
            wsl: std::mem::take(&mut state.wsl),
            ..State::default()
        };
    }
    state.owner = owner.to_owned();
    if apply_settings(state, None, None).is_err() {
        tracing::warn!("could not make a sign-in sync key");
    }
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
    let hosts = cloud.hosts().await?;
    // Listed already with this key and these sign-ins: no write this round.
    let listed = hosts.iter().any(|h| {
        h.id == state.host_id
            && h.public_key == public
            && h.items.iter().collect::<BTreeSet<_>>() == state.items.iter().collect()
    });
    if !listed {
        cloud.publish(&state.host_id, &public, &items).await?;
    }
    state.published = true;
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
    // Approved hosts that want this sign-in, in a fixed order and no more than the server takes,
    // so the same hosts count as recipients every round.
    let mut recipients: Vec<&HostRow> = hosts
        .iter()
        .filter(|h| {
            h.id != me
                && state.peers.contains_key(&h.id)
                && h.items.iter().any(|i| i == item)
                && sealing::parse_key(&h.public_key).is_ok()
        })
        .collect();
    recipients.sort_by(|x, y| x.id.cmp(&y.id));
    recipients.truncate(sealing::MAX_RECIPIENTS);
    let sender = row.and_then(|r| {
        let host = hosts
            .iter()
            .find(|h| h.id == r.source_id && state.peers.contains_key(&h.id))?;
        Some((r, host.public_key.as_str()))
    });
    let published = row.map(|r| Published {
        version: r.version,
        mine: r.source_id == me,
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
            let hash = digest(&bytes);
            let same = local_hash.as_ref() == Some(&hash);
            if !same && let Err(note) = files.write(item, &bytes) {
                return Ok(note.to_owned());
            }
            state.synced.insert(item.to_owned(), (version, hash));
            Ok(if same {
                "In step.".to_owned()
            } else {
                "Updated from another host. Restart running chats of this agent to use it."
                    .to_owned()
            })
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
            for host in &recipients {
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

/// Why an SSH machine's sign-in could not be read or written.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum MachineError {
    /// This sign-in only; the others are still tried.
    Item(String),
    /// The machine did not answer: the rest of its round is skipped.
    Unreachable(String),
}

/// An SSH machine's copy of each sign-in, read and written over SSH.
pub(crate) trait Machine {
    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError>;
    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), MachineError>;
    /// The file that names the account `item` is signed in to there, when it is not the sign-in
    /// file itself (Claude Code's `.claude.json`). `None`: there is none.
    async fn profile(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError>;
}

/// Keeps one SSH machine or WSL distro in step with this computer. `written`: item -> hash of
/// the sign-in Noyce last wrote or took there. A sign-in that machine renewed after Noyce wrote it
/// comes back here (and from here to the other hosts) only for the same account
/// ([`account_of`]): a renewal there can retire the refresh token this computer holds too, so
/// taking it back keeps this computer signed in. A changed file for another or an unnamed
/// account is left there until this computer's sign-in renews; a renewal here always wins and
/// is written there. Signed out on either side after a sync: neither is signed back in.
/// `written` also keeps `claude-code profile`: the account Claude Code's `.claude.json` there
/// named (empty: none) when Noyce last wrote this computer's sign-in there, if not this one's.
pub(crate) async fn machine_round<M: Machine>(
    items: &BTreeSet<String>,
    written: &mut BTreeMap<String, String>,
    files: &Files,
    machine: &M,
) -> String {
    let mut notes = Vec::new();
    for item in items.iter().cloned() {
        let name = label(&item);
        let local = match files.read(&item) {
            Ok(local) => local,
            Err(note) => {
                notes.push(format!("{name}: {note}"));
                continue;
            }
        };
        let remote = match machine.read(&item).await {
            Ok(remote) => remote,
            Err(MachineError::Item(note)) => {
                notes.push(format!("{name}: {note}"));
                continue;
            }
            Err(MachineError::Unreachable(note)) => {
                notes.push(note);
                break;
            }
        };
        let remote = match remote {
            Some(bytes) => match parse_sign_in(&item, &bytes) {
                Ok(true) => Some(bytes),
                Ok(false) => None,
                Err(()) => {
                    notes.push(format!(
                        "{name}: the sign-in file there is not complete; trying again next round."
                    ));
                    continue;
                }
            },
            None => None,
        };
        let last = written.get(&item).cloned();
        let record = format!("{item} profile");
        let local_hash = local.as_deref().map(digest);
        let remote_hash = remote.as_deref().map(digest);
        let mut wrote = None;
        match (&local, &remote, &last) {
            (_, None, Some(_)) => notes.push(format!(
                "{name}: signed out there, so Noyce leaves it signed out. Turn this machine off and on here to sign it in again."
            )),
            (None, Some(_), Some(_)) => notes.push(format!(
                "{name}: signed out on this computer, so Noyce leaves that machine as it is."
            )),
            (Some(local), Some(remote), Some(last))
                if remote_hash.as_ref() != Some(last)
                    && remote_hash != local_hash
                    && local_hash.as_ref() == Some(last) =>
            {
                // A renewal there reaches every host from here, so only the same account's comes
                // back. Neither side is written otherwise, until this computer's renews.
                let (here, there) = if item == "claude-code" {
                    match profiles(files, machine).await {
                        Ok(both) => both,
                        Err(note) => {
                            notes.push(format!("{name}: {note}"));
                            continue;
                        }
                    }
                } else {
                    (None, None)
                };
                let here = account_of(&item, local, here.as_deref());
                let mut there = account_of(&item, remote, there.as_deref());
                // Claude Code rewrites `.claude.json` when it signs in, not when it renews: one
                // still as it was when Noyce wrote this computer's sign-in there is out of date.
                // shortcut: signing in there again to the account it named then looks the same;
                // upgrade if Claude Code names the account in its sign-in file.
                if written.get(&record) == Some(&there.clone().unwrap_or_default()) {
                    there = here.clone();
                }
                match (here, there) {
                    (Some(here), Some(there)) if here == there => match files.write(&item, remote) {
                        Ok(()) => wrote = remote_hash.clone(),
                        Err(note) => notes.push(format!("{name}: {note}")),
                    },
                    (Some(_), Some(_)) => notes.push(format!(
                        "{name}: the sign-in there is for another account, so Noyce did not take it. This computer's sign-in goes there when it next renews here, or now if you turn this machine off and on here."
                    )),
                    _ => notes.push(format!(
                        "{name}: the sign-in there changed, but Noyce cannot tell which account it is for, so it did not take it. This computer's sign-in goes there when it next renews here, or now if you turn this machine off and on here."
                    )),
                }
            }
            (Some(local), _, _) if local_hash != remote_hash => {
                // Read first: a machine whose account cannot be read gets nothing this round.
                let named = match profile_record(&item, local, files, machine).await {
                    Ok(named) => named,
                    Err(note) => {
                        notes.push(format!("{name}: {note}"));
                        continue;
                    }
                };
                match machine.write(&item, local).await {
                    Ok(()) => {
                        wrote = local_hash.clone();
                        keep_record(written, record, named);
                    }
                    Err(MachineError::Item(note)) => notes.push(format!("{name}: {note}")),
                    Err(MachineError::Unreachable(note)) => {
                        notes.push(note);
                        break;
                    }
                }
            }
            // Newly in step (a round whose results were dropped, or the same file there already):
            // recorded as if written now.
            (Some(local), _, _) if last != local_hash => {
                let named = match profile_record(&item, local, files, machine).await {
                    Ok(named) => named,
                    Err(note) => {
                        notes.push(format!("{name}: {note}"));
                        continue;
                    }
                };
                wrote = local_hash.clone();
                keep_record(written, record, named);
            }
            // In step, or signed out here and nothing written there yet.
            _ => {}
        }
        if let Some(hash) = wrote {
            written.insert(item, hash);
        }
    }
    if notes.is_empty() {
        "In step.".to_owned()
    } else {
        notes.join(" ")
    }
}

/// What `written` keeps as `<item> profile` once `local` is there: for Claude Code, the account
/// its `.claude.json` there names (empty: none) when it is not the one this computer's names;
/// `None` otherwise. Err: the note for the `.claude.json` that could not be read.
async fn profile_record<M: Machine>(
    item: &str,
    local: &[u8],
    files: &Files,
    machine: &M,
) -> Result<Option<String>, &'static str> {
    if item != "claude-code" {
        return Ok(None);
    }
    let (here, there) = profiles(files, machine).await?;
    let named = account_of(item, local, there.as_deref());
    Ok((named != account_of(item, local, here.as_deref())).then(|| named.unwrap_or_default()))
}

/// Claude Code's `.claude.json` here and there. Err: the note for the one that could not be read.
async fn profiles<M: Machine>(
    files: &Files,
    machine: &M,
) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), &'static str> {
    let here = files.profile().map_err(|()| ACCOUNT_UNREAD_HERE)?;
    let there = machine
        .profile("claude-code")
        .await
        .map_err(|_| ACCOUNT_UNREAD)?;
    Ok((here, there))
}

fn keep_record(written: &mut BTreeMap<String, String>, record: String, named: Option<String>) {
    match named {
        Some(named) => written.insert(record, named),
        None => written.remove(&record),
    };
}

/// The account a sign-in is for, when the agent names it: Codex names the ChatGPT account
/// (`tokens.account_id`) and the user in it (`sub` of `tokens.id_token`; workspace members share
/// the account) in its `auth.json`; Claude Code names its account and the organization that pays
/// for it (`oauthAccount.accountUuid`, `organizationUuid`; none for a personal plan) in `profile`,
/// its `.claude.json`. OpenCode's `auth.json` holds bare tokens for each provider and names none.
pub(crate) fn account_of(item: &str, bytes: &[u8], profile: Option<&[u8]>) -> Option<String> {
    if item == "claude-code" {
        let file: Value = serde_json::from_slice(profile?).ok()?;
        let account = &file["oauthAccount"];
        let id = account["accountUuid"]
            .as_str()
            .filter(|id| !id.is_empty())?;
        let org = account["organizationUuid"].as_str().unwrap_or_default();
        return Some(format!("{id} {org}"));
    }
    if item != "codex" {
        return None;
    }
    let file: Value = serde_json::from_slice(bytes).ok()?;
    let account = file
        .pointer("/tokens/account_id")?
        .as_str()
        .filter(|id| !id.is_empty())?;
    let claims = codex_claims(&file)?;
    let user = claims["sub"].as_str().filter(|sub| !sub.is_empty())?;
    Some(format!("{account} {user}"))
}

/// What the `id_token` in Codex's `auth.json` says about the person signed in.
pub(crate) fn codex_claims(file: &Value) -> Option<Value> {
    let payload = file
        .pointer("/tokens/id_token")?
        .as_str()?
        .split('.')
        .nth(1)?;
    let payload = crate::plugins::decode_base64(&payload.replace('-', "+").replace('_', "/"))?;
    serde_json::from_slice(&payload).ok()
}

/// The sign-in file of `item` on a POSIX machine, as `$f`. Exit 4: not kept in a file there; 5:
/// Codex's config.toml, which says where, could not be read.
pub(crate) fn remote_file(item: &str) -> &'static str {
    match item {
        "claude-code" => {
            r#"[ "$(uname -s)" = Darwin ] && exit 4; f=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/.credentials.json"#
        }
        "codex" => {
            r#"c=${CODEX_HOME:-$HOME/.codex}; t=$c/config.toml; if [ -e "$t" ] && ! { [ -f "$t" ] && [ -r "$t" ]; }; then exit 5; fi; s=$(sed -n '/^[[:space:]]*\[/q;s/^[[:space:]]*cli_auth_credentials_store[[:space:]]*=[^a-z]*\([a-z]*\).*/\1/p' "$t" 2>/dev/null); [ -z "$s" ] || [ "$s" = file ] || exit 4; f=$c/auth.json"#
        }
        "antigravity" => "exit 4",
        _ => r#"f=${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json"#,
    }
}

/// Prints, between the read script's marks, only the account and organization ids in the
/// `oauthAccount` of Claude Code's `.claude.json` (in `CLAUDE_CONFIG_DIR` when set, else the home
/// folder), as `{"oauthAccount":{"accountUuid":..,"organizationUuid":..}}`, each `null` unless
/// shaped like an id: the rest of that file stays there. Braces inside strings (escapes dropped
/// first) are taken out, so a name like `Acme {Labs}` does not end the object. Every step takes
/// time in step with the file, also in BusyBox and mawk (a multi-megabyte file answers well
/// inside [`SSH_TIMEOUT`]): escapes go line by line, before the lines are joined (an escape never
/// spans one), and each string is its own awk record, as editing fields of one long record is not. Exit 3: no such
/// file; 4: `item` names its account in its sign-in file, or names none; 5: not readable.
pub(crate) fn profile_script(item: &str) -> String {
    if item != "claude-code" {
        return "exit 4".to_owned();
    }
    r#"f=${CLAUDE_CONFIG_DIR:-$HOME}/.claude.json
[ -e "$f" ] || exit 3
[ -f "$f" ] && [ -r "$f" ] || exit 5
o=$(sed 's/\\.//g' < "$f" | tr -d '\n' | awk 'BEGIN{RS="\"";ORS="\""}NR%2==0{gsub(/[{}]/,"")}1' | grep -o '"oauthAccount"[[:space:]]*:[[:space:]]*{[^}]*}' | head -n 1)
v() { printf '%s' "$o" | grep -o "\"$1\"[[:space:]]*:[[:space:]]*\"[0-9A-Fa-f-]*\"" | head -n 1 | sed 's/.*:[[:space:]]*//'; }
a=$(v accountUuid); g=$(v organizationUuid)
printf '\036NOYCE-SIGN-IN\036{"oauthAccount":{"accountUuid":%s,"organizationUuid":%s}}\036NOYCE-END\036' "${a:-null}" "${g:-null}""#
        .to_owned()
}

/// Marks around the file in the read script's output; a login shell may print before or after.
const READ_START: &[u8] = b"\x1eNOYCE-SIGN-IN\x1e";
const READ_END: &[u8] = b"\x1eNOYCE-END\x1e";

fn read_script(item: &str) -> String {
    format!(
        "{}\n[ -f \"$f\" ] || exit 3\nprintf '\\036NOYCE-SIGN-IN\\036'\ncat \"$f\" || exit 5\nprintf '\\036NOYCE-END\\036'",
        remote_file(item)
    )
}

/// The file between the read script's marks, `None` when they are missing.
pub(crate) fn between_marks(output: &[u8]) -> Option<&[u8]> {
    let find = |hay: &[u8], needle: &[u8]| hay.windows(needle.len()).position(|w| w == needle);
    let rest = &output[find(output, READ_START)? + READ_START.len()..];
    Some(&rest[..find(rest, READ_END)?])
}

/// Writes stdin (exactly `$1` bytes, or nothing is replaced) to the sign-in file. The first file
/// it replaces is kept as `<name>.noyce-backup`. Exit 4: not kept in a file there; 5: failed.
fn write_script(item: &str) -> String {
    format!(
        "{}\numask 077\nmkdir -p \"${{f%/*}}\" || exit 5\nb=\"$f{BACKUP_SUFFIX}\"\nif [ -f \"$f\" ] && [ ! -e \"$b\" ]; then cp -p \"$f\" \"$b\" || exit 5; fi\nt=\"$f.noyce-tmp.$$\"\nif cat > \"$t\" && [ \"$(($(wc -c < \"$t\")))\" -eq \"$1\" ] && mv -f \"$t\" \"$f\"; then exit 0; fi\nrm -f \"$t\"; exit 5",
        remote_file(item)
    )
}

struct Ssh(SshTarget);

fn unreachable(error: &crate::ssh_remote::RunError) -> MachineError {
    MachineError::Unreachable(
        error.reply()["message"]
            .as_str()
            .unwrap_or("not reachable.")
            .to_owned(),
    )
}

/// The read script's answer: exit 0 the file between the marks, 3 signed out, 4 not a file there.
fn read_answer(code: i32, stdout: &[u8]) -> Result<Option<Vec<u8>>, MachineError> {
    let failed = || MachineError::Item("could not read the sign-in there.".to_owned());
    match code {
        0 => between_marks(stdout)
            .map(|bytes| Some(bytes.to_vec()))
            .ok_or_else(failed),
        3 => Ok(None),
        4 => Err(MachineError::Item(NOT_A_FILE_THERE.to_owned())),
        _ => Err(failed()),
    }
}

/// The write script's answer: exit 0 written, 4 not a file there.
fn write_answer(code: i32) -> Result<(), MachineError> {
    match code {
        0 => Ok(()),
        4 => Err(MachineError::Item(NOT_A_FILE_THERE.to_owned())),
        _ => Err(MachineError::Item(
            "could not write the sign-in there.".to_owned(),
        )),
    }
}

impl Machine for Ssh {
    async fn profile(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        match crate::ssh_remote::run_raw(&self.0, &profile_script(item), &[], None, SSH_TIMEOUT)
            .await
        {
            Ok(ran) => read_answer(ran.code, &ran.stdout),
            Err(error) => Err(unreachable(&error)),
        }
    }

    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        match crate::ssh_remote::run_raw(&self.0, &read_script(item), &[], None, SSH_TIMEOUT).await
        {
            Ok(ran) => read_answer(ran.code, &ran.stdout),
            Err(error) => Err(unreachable(&error)),
        }
    }

    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), MachineError> {
        let size = bytes.len().to_string();
        match crate::ssh_remote::run_raw(
            &self.0,
            &write_script(item),
            &[&size],
            Some(bytes.to_vec()),
            SSH_TIMEOUT,
        )
        .await
        {
            Ok(ran) => write_answer(ran.code),
            Err(error) => Err(unreachable(&error)),
        }
    }
}

/// `wsl.exe` arguments that run `script` with `args` in `distro`, in a login `sh` as over SSH.
/// `None` for an unsafe distro name.
pub(crate) fn wsl_args(distro: &str, script: &str, args: &[&str]) -> Option<Vec<String>> {
    if !noyce_pty::wsl::valid_distro(distro) {
        return None;
    }
    let mut all: Vec<String> = ["-d", distro, "--exec", "sh", "-lc", script, "sh"]
        .map(str::to_owned)
        .to_vec();
    all.extend(args.iter().map(|arg| (*arg).to_owned()));
    Some(all)
}

/// `wsl.exe` with `args`, no window, and none of this computer's variables passed in (`WSLENV`),
/// so the distro's own `CODEX_HOME` and the like decide where its sign-ins are.
pub(crate) fn wsl_exe(args: &[String]) -> std::process::Command {
    let mut command = std::process::Command::new("wsl.exe");
    command.args(args).env_remove("WSLENV");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Builds the command for [`wsl_args`]: [`wsl_exe`], or a local `sh` in a test.
type WslCommand = Box<dyn Fn(&[String]) -> std::process::Command + Send + Sync>;

/// A running WSL distro's copy of each sign-in, read and written by the same scripts as an SSH
/// machine. The caller checks that it runs: this never starts a stopped distro on its own.
struct Wsl {
    distro: String,
    command: WslCommand,
}

impl Wsl {
    fn new(distro: String) -> Self {
        Self {
            distro,
            command: Box::new(wsl_exe),
        }
    }

    async fn run(
        &self,
        script: &str,
        args: &[&str],
        stdin: Option<Vec<u8>>,
    ) -> Result<(i32, Vec<u8>), MachineError> {
        let gone = || MachineError::Unreachable(format!("WSL did not run {}.", self.distro));
        let args = wsl_args(&self.distro, script, args).ok_or_else(gone)?;
        let command = tokio::process::Command::from((self.command)(&args));
        let work =
            crate::ssh_remote::run_piped(command, stdin, MAX_PLAINTEXT + 64 * 1024, 64 * 1024);
        match tokio::time::timeout(SSH_TIMEOUT, work).await {
            Ok(Ok(output)) => Ok((output.status.code().ok_or_else(gone)?, output.stdout)),
            _ => Err(gone()),
        }
    }
}

impl Machine for Wsl {
    async fn profile(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        let (code, stdout) = self.run(&profile_script(item), &[], None).await?;
        read_answer(code, &stdout)
    }

    async fn read(&self, item: &str) -> Result<Option<Vec<u8>>, MachineError> {
        let (code, stdout) = self.run(&read_script(item), &[], None).await?;
        read_answer(code, &stdout)
    }

    async fn write(&self, item: &str, bytes: &[u8]) -> Result<(), MachineError> {
        let size = bytes.len().to_string();
        let (code, _) = self
            .run(&write_script(item), &[&size], Some(bytes.to_vec()))
            .await?;
        write_answer(code)
    }
}

/// An SSH machine's address: what sign-in sync was turned on for.
fn destination(target: &SshTarget) -> String {
    format!(
        "{}@{}:{}",
        target.user.as_deref().unwrap_or_default(),
        target.host,
        target.port.map(|port| port.to_string()).unwrap_or_default()
    )
}

/// Drops removed SSH machines, and turns off each one whose address changed after it was turned
/// on (an edited target can point at another machine, which holds another sign-in): its sign-in
/// is never taken here, and this computer's never goes to a machine the person did not pick.
fn check_machines(state: &mut State, targets: &[SshTarget]) {
    let saved = |id: &String| targets.iter().any(|t| &t.id == id);
    state.ssh.retain(|id, _| saved(id));
    state.ssh_to.retain(|id, _| saved(id));
    state.repointed.retain(saved);
    for target in targets {
        if state.ssh.contains_key(&target.id)
            && state.ssh_to.get(&target.id) != Some(&destination(target))
        {
            state.ssh.remove(&target.id);
            state.ssh_to.remove(&target.id);
            state.repointed.insert(target.id.clone());
        }
    }
}

/// `running` distros that hold one of `projects` or where `has_cli` finds an agent CLI.
fn offered_distros(
    running: Vec<String>,
    projects: &[String],
    has_cli: impl Fn(&str) -> bool,
) -> Vec<String> {
    running
        .into_iter()
        .filter(|distro| {
            projects.iter().any(|folder| {
                noyce_core::wsl::distro_of(folder).is_some_and(|d| d.eq_ignore_ascii_case(distro))
            }) || has_cli(distro)
        })
        .collect()
}

/// `(running distros, the ones sign-in sync offers)`. Blocking: runs `reg.exe` and `wsl.exe`
/// scans, so it stays off the async workers. Never starts a stopped distro.
fn scan_distros(projects: &[String]) -> (Vec<String>, Vec<String>) {
    let running = noyce_platform::wsl::running_distros();
    let offered = offered_distros(running.clone(), projects, |distro| {
        noyce_platform::wsl::agent_clis(distro, false).is_some_and(|scan| !scan.found.is_empty())
    });
    (running, offered)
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
        // PostgREST answers 404 (PGRST205) for a table the account does not have yet, and 409 for
        // a host row whose desktop is not in the account (foreign key).
        match response.status() {
            reqwest::StatusCode::NOT_FOUND => return Err(CloudError::NotSetUp),
            reqwest::StatusCode::CONFLICT => return Err(CloudError::NotRegistered),
            _ => {}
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
    let path = state_path();
    let owner = session_owner().unwrap_or_default();
    // The lock is held only to read and to save: a slow account or SSH machine never keeps
    // Settings waiting.
    let mut state = {
        let _guard = LOCK.lock().await;
        let mut state = load(&path);
        let loaded = state.clone();
        adopt_owner(&mut state, &owner);
        if state != loaded && save(&path, &state).is_err() {
            tracing::warn!("could not save sign-in sync state");
            return;
        }
        state
    };
    // Off and nothing left to withdraw: nothing to do.
    if !state.enabled && !state.published {
        return;
    }
    let before = state.clone();
    let files = Files::current();
    let auth = if owner.is_empty() {
        None
    } else {
        crate::sync::read_cloud_auth(client, &noyce_platform::noyce_home().join("session.json"))
            .await
            .ok()
            .flatten()
    };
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
                        Err(CloudError::NotRegistered) => Some(
                            "This computer is not registered in your account right now; trying again in two minutes. If it was removed from your account, sign in again on it.",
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
        _ => Some(
            "Sign in to your Noyce account on this machine to sync with your other hosts. SSH machines still sync from this computer.",
        ),
    };
    let mut machines = BTreeMap::new();
    let mut distros = Vec::new();
    let mut distro_notes = BTreeMap::new();
    if state.enabled {
        let (targets, projects) = {
            let db = db.lock().await;
            (
                crate::ssh::load_targets(&db),
                db.known_workspace_folders().unwrap_or_default(),
            )
        };
        check_machines(&mut state, &targets);
        let chosen: Vec<SshTarget> = targets
            .into_iter()
            .filter(|t| state.ssh.contains_key(&t.id))
            .collect();
        for target in chosen {
            let id = target.id.clone();
            let written = state.ssh.entry(id.clone()).or_default();
            let note = machine_round(&state.items, written, &files, &Ssh(target)).await;
            machines.insert(id, note);
        }
        let (running, offered) = tokio::task::spawn_blocking(move || scan_distros(&projects))
            .await
            .unwrap_or_default();
        distros = offered;
        for (distro, written) in &mut state.wsl {
            let note = if running.iter().any(|r| r.eq_ignore_ascii_case(distro)) {
                machine_round(&state.items, written, &files, &Wsl::new(distro.clone())).await
            } else {
                DISTRO_STOPPED.to_owned()
            };
            distro_notes.insert(distro.clone(), note);
        }
    }
    {
        let _guard = LOCK.lock().await;
        if load(&path) != before {
            // A setting changed during the round: its results are dropped and it runs again
            // (repeating a round only re-sends what is already in step).
            WAKE.notify_one();
        } else if state != before && save(&path, &state).is_err() {
            tracing::warn!("could not save sign-in sync state");
        }
    }
    set_status(|s| {
        s.account = account.map(str::to_owned);
        s.machines = machines;
        s.distros = distros;
        s.distro_notes = distro_notes;
    });
}

/// Approves a listed host, only with the code the person typed from that host's own screen. The
/// code is never shown here for another host: a code read off this screen would only confirm the
/// key the account handed out, so a key the account swapped in would pass.
fn approve(state: &mut State, hosts: &[HostRow], host_id: &str, typed: &str) -> Result<(), String> {
    let Some(h) = hosts
        .iter()
        .find(|h| h.id == host_id && h.id != state.host_id)
    else {
        return Err("That host is not in sign-in sync.".to_owned());
    };
    let digits = |code: &str| -> String {
        code.chars()
            .filter(char::is_ascii_hexdigit)
            .map(|c| c.to_ascii_lowercase())
            .collect()
    };
    let expected = digits(&sealing::fingerprint(&state.owner, &h.id, &h.public_key));
    let typed = digits(typed);
    // The whole 20-digit (80-bit) code: a shorter part could be matched by a key made for it.
    if typed.len() != expected.len()
        || !noyce_core::spotify::constant_time_eq(typed.as_bytes(), expected.as_bytes())
    {
        return Err(format!(
            "That code does not match {}. Type the code {} shows as its own under Sign-in sync. If it still does not match, do not approve it: the key your account lists for it is not that machine's.",
            h.name, h.name
        ));
    }
    state.peers.insert(h.id.clone(), h.pin());
    Ok(())
}

/// This host's own code, to type on the others: once it has a key, an account and a host id.
fn own_code(state: &State) -> Option<String> {
    private_key(state)
        .filter(|_| !state.owner.is_empty() && sealing::valid_host_id(&state.host_id))
        .map(|private| {
            sealing::fingerprint(
                &state.owner,
                &state.host_id,
                &sealing::public_key_hex(private),
            )
        })
}

/// `noyce sign-in-code`: this machine's sign-in sync code, or why it has none, in plain words.
/// Reads the saved state only; for a VM or server without a screen.
///
/// # Errors
/// Returns the plain-words reason when sign-in sync is off or this machine has no code yet.
pub fn own_code_text() -> Result<String, String> {
    let state = load(&state_path());
    if !state.enabled {
        return Err("Sign-in sync is off on this machine. Turn it on in Settings > Machines, or on a machine without a screen from your phone or the website under Settings > Account while connected to it.".to_owned());
    }
    own_code(&state).ok_or_else(|| {
        "This machine gets its code after its first sync with your account. Check that Noyce is running and signed in here, then try again in a few minutes.".to_owned()
    })
}

/// `{type:"credential_sync"}`: the view; with `action` `set` (`enabled`, `items`), `approve`
/// (`host_id`, `code` as typed from that host's screen) or `forget` (`host_id`), `machine` (`target_id`, `on`) or `distro`
/// (`distro`, `on`), changes it first. `read_only`: asked from a phone or browser, which may only look (see `remote_scope`).
pub(crate) async fn command(db: &Arc<Mutex<Database>>, request: &Value, read_only: bool) -> Value {
    let error = |message: &str| json!({"type": "error", "message": message});
    // A second guard after `remote_scope`: a phone or browser only looks, before anything is read.
    if read_only && request.get("action").is_some() {
        return error(crate::remote_scope::SIGN_IN_SYNC_FROM_REMOTE);
    }
    let owner = session_owner().unwrap_or_default();
    let files = Files::current();
    let _guard = LOCK.lock().await;
    let path = state_path();
    let mut state = load(&path);
    adopt_owner(&mut state, &owner);
    let before = load(&path);
    let targets = crate::ssh::load_targets(&*db.lock().await);
    check_machines(&mut state, &targets);
    let host = request["host_id"].as_str().unwrap_or_default();
    let result = match request["action"].as_str() {
        None => Ok(()),
        Some("set") => apply_settings(
            &mut state,
            request["enabled"].as_bool(),
            request["items"].as_array().map(Vec::as_slice),
        ),
        Some("approve") => approve(
            &mut state,
            &status().hosts,
            host,
            request["code"].as_str().unwrap_or_default(),
        ),
        Some("forget") => {
            state.peers.remove(host);
            Ok(())
        }
        Some("machine") => {
            let id = request["target_id"].as_str().unwrap_or_default();
            match targets.iter().find(|t| t.id == id) {
                None => Err("That SSH machine is not saved.".to_owned()),
                Some(target) => {
                    // On: for the address it has now, so a later change turns it off again.
                    state.repointed.remove(id);
                    if request["on"].as_bool() == Some(true) {
                        state.ssh.entry(id.to_owned()).or_default();
                        state.ssh_to.insert(id.to_owned(), destination(target));
                    } else {
                        state.ssh.remove(id);
                        state.ssh_to.remove(id);
                    }
                    Ok(())
                }
            }
        }
        Some("distro") => {
            let distro = request["distro"].as_str().unwrap_or_default();
            if request["on"].as_bool() != Some(true) {
                state.wsl.remove(distro);
                Ok(())
            } else if status().distros.iter().any(|d| d == distro) {
                state.wsl.entry(distro.to_owned()).or_default();
                Ok(())
            } else {
                Err("That WSL distro is not running, or holds no project and no agent.".to_owned())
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
    view(&state, &files, read_only)
}

/// The other hosts as Settings lists them. No code: the person types the one each host shows.
fn host_rows(state: &State, hosts: &[HostRow]) -> Vec<Value> {
    hosts
        .iter()
        .map(|h| {
            json!({
                "id": h.id,
                "name": h.name,
                "items": h.items,
                "approved": state.peers.get(&h.id) == Some(&h.pin()),
                // When the account listed its key, to tell apart hosts with one name.
                "since": h.since,
                // Another listed host has this name: one of them may not be the machine it says.
                "same_name": hosts.iter().filter(|o| o.name == h.name).count() > 1,
            })
        })
        .collect()
}

fn view(state: &State, files: &Files, read_only: bool) -> Value {
    let status = status();
    let own = own_code(state);
    let hosts = host_rows(state, &status.hosts);
    let agents: Vec<Value> = ITEMS
        .iter()
        .map(|item| {
            let unavailable = files.path(item).err();
            json!({
                "id": item,
                "name": label(item),
                "on": state.items.contains(*item),
                "available": unavailable.is_none(),
                "note": unavailable.or_else(|| status.items.get(*item).map(String::as_str)),
            })
        })
        .collect();
    let machines: Vec<Value> = state
        .ssh
        .keys()
        .map(|id| json!({"target_id": id, "on": true, "note": status.machines.get(id)}))
        .chain(
            state
                .repointed
                .iter()
                .map(|id| json!({"target_id": id, "on": false, "note": REPOINTED})),
        )
        .collect();
    let names: BTreeSet<&String> = status.distros.iter().chain(state.wsl.keys()).collect();
    let distros: Vec<Value> = names
        .into_iter()
        .map(|name| {
            json!({
                "name": name,
                "on": state.wsl.contains_key(name),
                "note": status.distro_notes.get(name),
            })
        })
        .collect();
    json!({
        "type": "credential_sync",
        "enabled": state.enabled,
        "read_only": read_only,
        // Turned off, but this machine's key is still listed (offline or signed out).
        "withdrawing": !state.enabled && state.published,
        "fingerprint": own,
        "agents": agents,
        "hosts": hosts,
        "machines": machines,
        "distros": distros,
        "account_note": status.account,
    })
}

#[cfg(test)]
#[path = "credential_sync_tests.rs"]
mod tests;
