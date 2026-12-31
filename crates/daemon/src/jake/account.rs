//! What is Jake's, in the person's account: his messages, tasks, lists, reminders, settings,
//! memory and accounts, one sealed item each, and the messages that wait for him.
//!
//! Only the computer that has him writes ([`super::house`] says which one that is); its epoch goes
//! with every write, so one that lost him is refused by the database. The others read what changed
//! and keep an exact copy, so the next one can go on at once.
//!
//! What this computer knows of the account is kept next to his rows and changes in the same step,
//! so a crash leaves both as they were. From that and from what is here follows what has to be
//! written: nothing else has to be noted when something of his changes.
//!
//! An item with no other place on this computer can be a sign-in. It is kept as the sealed bytes the
//! account has and opened only in memory, and so is what waits to be left for him: copies of the
//! database are made, and nothing in them may open a service.
//!
//! An item is `{"name","value","by"}`, format [`FORMAT`]. `by` is the device that wrote it.
//! Files and unfinished code are never in the account, only what they are called and who has them.

use super::accounts::{self, print};
use super::devices_cloud::{CloudError, Rest, bytea, hex, unhex};
use super::{chat, link, memory};
use crate::automation::store;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::keyring::Keyring;
use noyce_core::jake::roster::Member;
use noyce_core::jake::vault::{Item, MAX_ITEM, Message, Read, Seen, VaultError, missed};
use noyce_core::jake::{JakeMachine, JakeSettings, QUIET, SAID, thread};
use noyce_store::{Database, Error, JakeItem};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

/// How items and messages are written today.
pub(super) const FORMAT: u32 = 1;
/// A place in a text for the folder of the files sent to Jake, which differs between computers.
const HERE: &str = "{jake's folder}/";
/// Longest plain name of an item, in bytes.
const LONGEST_NAME: usize = 200;
/// Said where something was cut to fit into the account.
const CUT: &str = "\n[Shortened: it was too long to keep in your account.]";
/// Items written in one call, and about how large that call may be.
const AT_ONCE: usize = 100;
const SIZE_AT_ONCE: usize = 384 * 1024;
/// Items read in one call, and how many when that took too long.
const PAGE: usize = 200;
const SMALL_PAGE: usize = 10;
/// The pref with [`Mark`], and the one with messages that wait to be sent from here.
const MARK: &str = "jake_account";
const LEAVING: &str = "jake_leaving";
/// The pref with when each message that cannot be taken and holds an older key was first seen here.
const STUCK: &str = "jake_stuck";
/// How long, in seconds, such a message holds that key.
const HOLDS: i64 = 30 * 86_400;
/// Messages read in one call.
pub(super) const WAITING: usize = 100;
/// The pref with values the account has to get and may not have yet, sealed, by their names.
const SAFE: &str = "jake_safe";
/// The item that says what all the others are: a hash over the last version of each. It is written
/// with every change, so whoever reads everything can tell whether the account left something out.
/// Its format stays 1 for good, because an older Noyce has to go on writing it.
const ALL: &str = "all";
/// Settings that belong to a computer and not to the person. `machines` and `stay` travel as the
/// item `computers`.
const OWN_SETTINGS: [&str; 7] = [
    "machines",
    "stay",
    "concurrency",
    "min_free_memory_bytes",
    "min_free_disk_bytes",
    "max_worktrees",
    "user_active_secs",
];

/// Worked out for a phone and written along with a row (`phone.rs`). Not from a newer Noyce.
const FOR_PHONES: [&str; 3] = ["shown", "said", "rows"];

/// Jake's storage in the account, as far as items and messages go.
pub(super) trait Storage: Send + Sync {
    /// Calls one of the account's functions.
    fn call<'a>(
        &'a self,
        name: &'a str,
        with: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, CloudError>>;
    /// The next items written after a position, each with its own.
    fn items(&self, after: i64, most: usize)
    -> BoxFuture<'_, Result<Vec<(i64, Item)>, CloudError>>;
    /// The messages that wait, the oldest first: at most [`WAITING`], after the first `skip`.
    fn waiting(&self, skip: usize) -> BoxFuture<'_, Result<Vec<Message>, CloudError>>;
}

/// The account this computer is signed in to.
pub(super) struct Live(pub reqwest::Client);

impl Storage for Live {
    fn call<'a>(
        &'a self,
        name: &'a str,
        with: Value,
        within: Duration,
    ) -> BoxFuture<'a, Result<Value, CloudError>> {
        Box::pin(async move {
            let auth = link::auth(&self.0).await.map_err(|_| CloudError::Failed)?;
            let rest = Rest {
                client: &self.0,
                auth: &auth,
            };
            rest.ask(name, with, within).await
        })
    }

    fn items(
        &self,
        after: i64,
        most: usize,
    ) -> BoxFuture<'_, Result<Vec<(i64, Item)>, CloudError>> {
        Box::pin(async move {
            let auth = link::auth(&self.0).await.map_err(|_| CloudError::Failed)?;
            let rest = Rest {
                client: &self.0,
                auth: &auth,
            };
            let query = format!(
                "&position=gt.{after}&select=position,name,version,generation,format,deleted,sealed&order=position&limit={most}"
            );
            let rows = rest.rows(&rest.table("noyce_jake_items", &query)).await?;
            let read = |row: &Value| {
                let item = Item {
                    name: row["name"].as_str()?.to_owned(),
                    version: row["version"].as_i64()?,
                    generation: row["generation"].as_i64()?,
                    format: row["format"].as_u64()?.try_into().ok()?,
                    deleted: row["deleted"].as_bool()?,
                    sealed: unhex(row["sealed"].as_str()?)?,
                };
                Some((row["position"].as_i64()?, item))
            };
            rows.iter()
                .map(|row| read(row).ok_or(CloudError::Failed))
                .collect()
        })
    }

    fn waiting(&self, skip: usize) -> BoxFuture<'_, Result<Vec<Message>, CloudError>> {
        Box::pin(async move {
            let auth = link::auth(&self.0).await.map_err(|_| CloudError::Failed)?;
            let rest = Rest {
                client: &self.0,
                auth: &auth,
            };
            let query = format!(
                "&taken_at=is.null&select=id,sender,generation,format,sealed&order=created_at,id&limit={WAITING}&offset={skip}"
            );
            let rows = rest.rows(&rest.table("noyce_jake_inbox", &query)).await?;
            let read = |row: &Value| {
                Some(Message {
                    id: row["id"].as_str()?.to_owned(),
                    from: row["sender"].as_str()?.to_owned(),
                    generation: row["generation"].as_i64()?,
                    format: row["format"].as_u64()?.try_into().ok()?,
                    sealed: unhex(row["sealed"].as_str()?)?,
                })
            };
            Ok(rows.iter().filter_map(read).collect())
        })
    }
}

/// A computer that has Jake's key: who it is, and who else has it.
pub(super) struct Seated {
    /// The account.
    pub owner: String,
    /// This computer's id for Jake.
    pub me: String,
    pub ring: Keyring,
    /// Shows the account that this computer has the current key, in hex.
    pub proof: String,
    /// Shown to the person's other computers, never to the account.
    pub between: String,
    pub devices: Vec<Member>,
    /// Of the list of devices this computer has read.
    pub roster_version: i64,
    /// When it got his key without another device, in seconds: it is the first one, or came back
    /// with the recovery code.
    pub alone_since: Option<i64>,
}

impl Seated {
    /// The computers he can live on.
    pub(super) fn computers(&self) -> impl Iterator<Item = JakeMachine> + '_ {
        let computer = |it: &&Member| it.kind == "computer";
        self.devices.iter().filter(computer).map(|it| JakeMachine {
            id: it.id.clone(),
            name: it.name.clone(),
        })
    }

    /// Whether no other computer can have him.
    pub(super) fn alone(&self) -> bool {
        self.computers().all(|it| it.id == self.me)
    }
}

/// Why the account did not do something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Trouble {
    /// Another computer took him.
    Lost,
    /// Another computer has him and was heard of lately.
    Held,
    /// Jake has a newer key than this computer knows of.
    Key,
    /// The account has no storage for him.
    NotSetUp,
    /// Something was written that this computer has not read.
    Behind,
    Full,
    /// No answer. Whether it was done is not known.
    Away,
    /// Something here went wrong.
    Here(String),
}

impl From<CloudError> for Trouble {
    fn from(error: CloudError) -> Self {
        match error {
            CloudError::NotSetUp => Self::NotSetUp,
            CloudError::Unproven => Self::Key,
            CloudError::Full => Self::Full,
            CloudError::Failed => Self::Away,
            CloudError::Refused(word) => match word.as_str() {
                "old_epoch" | "not_a_computer" => Self::Lost,
                "held" => Self::Held,
                "old_generation" => Self::Key,
                "wrong_version" | "already_taken" => Self::Behind,
                _ => Self::Here(format!("The account said {word}.")),
            },
        }
    }
}

impl From<String> for Trouble {
    fn from(why: String) -> Self {
        Self::Here(why)
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Lost | Self::Held => "Jake is on another computer by now.",
            Self::Key => "This computer is getting Jake's new key. Try again in a moment.",
            Self::NotSetUp => "Your account is not ready for Jake yet.",
            Self::Behind => "Something of Jake's changed at the same moment. Try again.",
            Self::Full => {
                "Your account has no room for more of Jake. Delete old messages or lists."
            }
            Self::Away => "Noyce cannot reach your account. Check the connection.",
            Self::Here(why) => why,
        })
    }
}

/// How far this computer is with the account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Mark {
    /// The account and the device the rest belongs to.
    pub owner: String,
    pub me: String,
    /// Everything up to here was read.
    pub position: i64,
    /// Written with this version of Noyce: a newer one reads everything again.
    pub version: String,
    /// There were other computers he could live on.
    pub others: bool,
    /// What is his here and what the account has belong together.
    pub follows: bool,
    /// The person keeps the Jake of this computer, so what the account has makes room for him.
    pub mine: bool,
    /// Another device took this computer off, and it gave up what opens the person's services.
    pub taken_off: bool,
    /// What is here is his copy from when he went on at other computers, and it is new to the
    /// account. Until the person says which Jake they keep, it does not run.
    pub old_copy: bool,
    /// The account left something out that nothing proves deleted. Once he is here everything is
    /// read again, and what is missing is written again.
    pub doubt: bool,
    /// The newest [`ALL`] that something known here was written with: the generation of its key
    /// and its version. An older one says nothing about what is missing. It begins again with each
    /// key, whatever a device wrote that was removed since.
    pub with: (i64, i64),
}

impl Mark {
    /// Whether he goes on at another computer, whatever this one can do now.
    pub(super) fn is_elsewhere(&self) -> bool {
        self.old_copy || self.follows && self.others
    }
}

#[derive(Default)]
struct Kept {
    mark: Mark,
    items: BTreeMap<String, JakeItem>,
    /// Items that could not be opened, by what the account calls them: left alone until a restart.
    stuck: HashSet<String>,
    /// Items an older Noyce did not know all of, which this one reads again.
    again: HashSet<String>,
    /// The account refused a change as made without knowing its last one.
    behind: bool,
    /// Items that count from a lower version than was seen here, by what the account calls them,
    /// with the hash of each. One of his devices wrote them. Whether they are the last ones is
    /// decided once everything new was read.
    older: BTreeMap<String, (String, Item)>,
    /// What the account did not have when all of it was read, by what it calls them. It counts
    /// from one again when it is written.
    lost: HashSet<String>,
}

impl Kept {
    /// The version of [`ALL`] that the next change is written with.
    fn next(&self) -> i64 {
        let all = self.items.get(ALL);
        let all = all.filter(|it| !self.lost.contains(&it.hashed));
        all.map_or(0, |it| it.seen.version) + 1
    }

    fn called(&self, hashed: &str) -> Option<&JakeItem> {
        // Few are asked for at a time, and never while something waits.
        self.items.values().find(|it| it.hashed == hashed)
    }
}

/// What came of looking at the account once.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Pulled {
    /// Plain names of what is new here.
    pub names: Vec<String>,
    /// Something in the account is not what one of the person's devices wrote last.
    pub wrong: bool,
    /// A newer Noyce wrote something this one cannot read.
    pub newer: bool,
    /// The same, but nothing that old is read any more, whatever Noyce is here.
    pub late: bool,
    /// The account left something out that nothing proves deleted. It stays here.
    pub missing: bool,
}

/// What one call wrote, and how much is left.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Pushed {
    pub wrote: usize,
    pub left: usize,
}

/// One message that waited, opened.
pub(super) struct Waited {
    pub id: String,
    pub from: String,
    /// Sealed with an older key than the newest one.
    pub old: bool,
    pub content: Value,
}

/// What waits for him in the account.
#[derive(Default)]
pub(super) struct Waiting {
    pub all: Vec<Waited>,
    /// So many a newer Noyce wrote. They stay until this one is updated.
    pub newer: usize,
    /// So many could not be read or kept here. They stay, and the person hears of it.
    pub unread: usize,
    /// Those of all these under an older key, by id: nothing older is given up while they wait.
    pub stuck: Vec<String>,
}

/// Jake's items in the account and what this computer knows of them.
pub(super) struct Account {
    db: Arc<Mutex<Database>>,
    pub(super) storage: Arc<dyn Storage>,
    kept: Mutex<Kept>,
    /// A copy of the one in `kept`, to be read while something is being written.
    mark: StdMutex<Mark>,
    /// The values that have no other place here, opened, as they are in the account.
    held: StdMutex<BTreeMap<String, Value>>,
}

/// Everything about an item that is new to this computer.
struct Opened {
    known: JakeItem,
    /// `None` when it was deleted.
    value: Option<Value>,
    /// This computer wrote it itself, and what is here is at least as new.
    own: bool,
}

/// Something of his here that has a version in the account, or gets one.
enum Local {
    Ready(Value),
    /// With passwords, so it is read only when it is written.
    Accounts,
}

impl Account {
    pub(super) fn new(db: Arc<Mutex<Database>>, storage: Arc<dyn Storage>) -> Self {
        Self {
            db,
            storage,
            kept: Mutex::default(),
            mark: StdMutex::default(),
            held: StdMutex::default(),
        }
    }

    fn held(&self) -> MutexGuard<'_, BTreeMap<String, Value>> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reads what was known before Noyce was closed.
    pub(super) async fn load(&self) -> Result<Mark, String> {
        let mut kept = self.kept.lock().await;
        let (mark, items) = store(&self.db, |db| {
            let mark = db.conn_query_pref(MARK)?;
            Ok((mark, db.jake_items()?))
        })
        .await?;
        let mut mark: Mark = mark
            .and_then(|it| serde_json::from_str(&it).ok())
            .unwrap_or_default();
        kept.items = items.into_iter().map(|it| (it.name.clone(), it)).collect();
        if mark.version != env!("CARGO_PKG_VERSION") {
            // This one may know what an older one could only keep.
            mark.position = 0;
            let unknown = |it: &&JakeItem| {
                it.more.is_some()
                    || it.sealed.is_some() && !matches!(Place::of(&it.name), Place::Held)
            };
            let again = kept.items.values().filter(unknown);
            kept.again = again.map(|it| it.hashed.clone()).collect();
        }
        self.marked(&mut kept, mark.clone());
        Ok(mark)
    }

    /// Opens what is kept sealed here. What needs a key this computer does not have any more is
    /// read from the account again once it is sealed with the newest one.
    pub(super) async fn unlock(&self, seat: &Seated) {
        let kept = self.kept.lock().await;
        let held = |it: &&JakeItem| matches!(Place::of(&it.name), Place::Held);
        let all = kept.items.values().filter(held);
        let all = all.filter_map(|it| Some((it.name.clone(), opened(seat, it)?)));
        *self.held() = all.collect();
    }

    pub(super) fn mark(&self) -> Mark {
        let mark = self.mark.lock().unwrap_or_else(PoisonError::into_inner);
        mark.clone()
    }

    fn marked(&self, kept: &mut Kept, mark: Mark) {
        let mut seen = self.mark.lock().unwrap_or_else(PoisonError::into_inner);
        seen.clone_from(&mark);
        kept.mark = mark;
    }

    /// Forgets the sign-ins that were opened. On the disk they are sealed.
    pub(super) fn lock_up(&self) {
        self.held().clear();
    }

    /// Whether what is known here was sealed with this computer's keys. It was not after Jake was
    /// started over.
    pub(super) async fn fits(&self, seat: &Seated) -> bool {
        let kept = self.kept.lock().await;
        let known = kept.items.values().find(|it| !it.name.starts_with('?'));
        known.is_none_or(|it| {
            seat.ring.newest().item_name(&it.name).ok().as_ref() == Some(&it.hashed)
        })
    }

    /// Changes how far this computer is.
    pub(super) async fn set_mark(&self, change: impl FnOnce(&mut Mark)) -> Result<(), String> {
        let mut kept = self.kept.lock().await;
        let mut mark = kept.mark.clone();
        change(&mut mark);
        if mark != kept.mark {
            let text = said_mark(&mark)?;
            store(&self.db, move |db| db.conn_execute_pref(MARK, &text)).await?;
            self.marked(&mut kept, mark);
        }
        Ok(())
    }

    /// Forgets what is known of the account, and nothing of what is his here.
    pub(super) async fn forget(&self, owner: &str, me: &str, old_copy: bool) -> Result<(), String> {
        let mut kept = self.kept.lock().await;
        let mark = Mark {
            owner: owner.to_owned(),
            me: me.to_owned(),
            old_copy,
            ..Mark::default()
        };
        let text = said_mark(&mark)?;
        store(&self.db, move |db| {
            db.atomically(|db| {
                db.jake_forget_items()?;
                db.conn_execute_pref(LEAVING, "[]")?;
                db.conn_execute_pref(SAFE, "{}")?;
                db.conn_execute_pref(MARK, &text)
            })
        })
        .await?;
        *kept = Kept::default();
        self.marked(&mut kept, mark);
        self.held().clear();
        Ok(())
    }

    /// Reads what is new in the account up to now and makes what is here the same. With
    /// `mine` in the mark only notes what is there: the person keeps what is here.
    ///
    /// `swept` is up to where the account cleared deletions away. `holds`: he is on this computer.
    pub(super) async fn pull(
        &self,
        seat: &Seated,
        mut swept: i64,
        holds: bool,
    ) -> Result<Pulled, Trouble> {
        let mut kept = self.kept.lock().await;
        let mut all = Pulled::default();
        let mut whole = missed(kept.mark.position, swept) || holds && kept.mark.doubt;
        loop {
            let began = kept.mark.position;
            let first = if whole { 0 } else { began };
            let (mut at, mut most) = (first, PAGE);
            let mut there = HashSet::new();
            loop {
                let page = match self.storage.items(at, most).await {
                    // A slow line gets smaller parts.
                    Err(CloudError::Failed) if most > SMALL_PAGE => {
                        most = SMALL_PAGE;
                        continue;
                    }
                    page => page?,
                };
                let Some(last) = page.last().map(|it| it.0) else {
                    break;
                };
                there.extend(page.iter().map(|it| it.1.name.clone()));
                let news = open(seat, &mut kept, page, &mut all, false)?;
                self.take_in(&mut kept, news, last, &mut all).await?;
                at = last;
            }
            kept.again.clear();
            // With nothing new to read, it is a deletion the account has cleared away since: the
            // name is known here and starts again there.
            let cleared = std::mem::take(&mut kept.behind) && at == first && !whole;
            if cleared {
                whole = true;
                continue;
            }
            if at == first && !whole && kept.older.is_empty() {
                break;
            }
            // Something may have been cleared away while it was read.
            let told = self.home(seat).await?;
            if told.swept != swept && (whole || began == 0 || missed(began, told.swept)) {
                (whole, swept) = (true, told.swept);
                continue;
            }
            let there = whole.then_some(&there);
            self.settle(seat, &mut kept, there, swept.min(told.position), &mut all)
                .await?;
            break;
        }
        if all.names.iter().any(|it| it == "settings")
            && let Err(error) = super::chat::forget_old(&self.db).await
        {
            tracing::warn!("Jake's old messages could not be deleted: {error}");
        }
        if !all.names.is_empty() {
            self.tell(&all.names);
        }
        Ok(all)
    }

    /// Decides about what counts from one again and, when all of it was read (`there`), about what
    /// the account does not have any more. Neither is believed on its word alone: only when what
    /// the computer that wrote last said of all of it, sealed, is what was read.
    async fn settle(
        &self,
        seat: &Seated,
        kept: &mut Kept,
        there: Option<&HashSet<String>>,
        position: i64,
        all: &mut Pulled,
    ) -> Result<(), Trouble> {
        if there.is_none() && kept.older.is_empty() {
            return Ok(());
        }
        let proven = self.proven(kept, there);
        let mut news = Vec::new();
        if proven {
            let older = std::mem::take(&mut kept.older);
            kept.stuck.retain(|it| !older.contains_key(it));
            let older = older.into_values().map(|it| (0, it.1)).collect();
            news = open(seat, kept, older, all, true)?;
        } else if !kept.older.is_empty() {
            tracing::warn!("the account has an older version of something of Jake's");
            all.wrong = true;
            kept.stuck.extend(kept.older.keys().cloned());
        }
        let mut lost = None;
        if let Some(there) = there {
            let gone = kept.items.values().filter(|it| !there.contains(&it.hashed));
            let gone: Vec<JakeItem> = gone.cloned().collect();
            lost = Some(gone.iter().map(|it| it.hashed.clone()).collect());
            all.missing = !proven && gone.iter().any(lives);
            kept.mark.doubt = all.missing;
            let gone = gone.into_iter().filter(|it| proven || !lives(it));
            news.extend(gone.map(|it| Opened {
                // What was deleted before may have been written again here since.
                own: !lives(&it),
                value: None,
                known: JakeItem {
                    print: None,
                    sealed: None,
                    more: None,
                    seen: Seen {
                        // Nothing is left there to seal with a newer key, or to read.
                        generation: seat.ring.generation(),
                        understood: true,
                        ..it.seen
                    },
                    ..it
                },
            }));
        }
        self.take_in(kept, news, position, all).await?;
        if let Some(lost) = lost {
            kept.lost = lost;
        }
        Ok(())
    }

    /// Whether what is known of the account, or all that is `there`, is what the computer that
    /// wrote last said it is.
    fn proven(&self, kept: &Kept, there: Option<&HashSet<String>>) -> bool {
        let there = |it: &str| there.is_none_or(|there| there.contains(it));
        let older = |it: &str| kept.older.contains_key(it);
        let Some(all) = kept.items.get(ALL) else {
            return false;
        };
        if older(&all.hashed) || !there(&all.hashed) {
            return false;
        }
        if (all.seen.generation, all.seen.version) < kept.mark.with {
            return false;
        }
        let known = kept.items.values().filter(|it| lives(it) && it.name != ALL);
        let known = known.filter(|it| there(&it.hashed) && !older(&it.hashed));
        let older = kept.older.values().filter(|it| !it.1.deleted);
        let is = sum(known
            .map(|it| &*it.seen.digest)
            .chain(older.map(|it| &*it.0)));
        self.held().get(ALL) == Some(&json!(is))
    }

    /// Makes what is here the same as `news` and remembers it, in one step.
    async fn take_in(
        &self,
        kept: &mut Kept,
        news: Vec<Opened>,
        position: i64,
        all: &mut Pulled,
    ) -> Result<(), Trouble> {
        let learn = kept.mark.mine;
        let mut rows = Vec::new();
        // With the values that are kept in memory.
        let mut done: Vec<(JakeItem, Option<Value>)> = Vec::new();
        for mut it in news {
            let name = it.known.name.clone();
            let place = Place::of(&name);
            // The bytes stay only of what has no other place here.
            let sealed = it.known.sealed.take();
            if let Place::Held = place {
                let file = name.strip_prefix("file/").filter(|_| it.value.is_none());
                // Without a value it can also be one that this Noyce cannot read.
                let told = !learn && !it.own && it.known.seen.understood;
                if let Some(file) = file.and_then(super::hop::own_file).filter(|_| told) {
                    let _ = tokio::fs::remove_file(file).await;
                }
                all.names.push(name);
                it.known.sealed = sealed.filter(|_| it.value.is_some());
                done.push((it.known, it.value));
                continue;
            }
            if learn || it.own || !it.known.seen.understood {
                it.known.more = kept.items.get(&name).and_then(|it| it.more.clone());
                done.push((it.known, None));
                continue;
            }
            all.names.push(name.clone());
            let value = it.value.map(at_home);
            match place {
                Place::Held => {}
                Place::Rows => {
                    rows.push((it.known, value));
                    continue;
                }
                Place::Accounts => {
                    let carried = value.unwrap_or_else(|| json!({"accounts": []}));
                    if let Err(error) = accounts::settle(&self.db, carried).await {
                        // A computer without a place for passwords runs him without them.
                        tracing::warn!("Jake's accounts could not be kept here: {error}");
                        it.known.sealed = sealed;
                    }
                }
                Place::Memory => {
                    let file = name.trim_start_matches("memory/").to_owned();
                    let text = value.map(|it| it.as_str().unwrap_or_default().to_owned());
                    let kept = tokio::task::spawn_blocking(move || match text {
                        Some(text) => memory::change(&file, |_| Ok((Some(text), ()))),
                        None => {
                            memory::remove(&file);
                            Ok(())
                        }
                    });
                    // A name this system cannot have is one memory less here, and not a deletion.
                    if let Err(error) = kept.await.map_err(|it| it.to_string())? {
                        tracing::warn!("a memory of Jake's could not be kept here: {error}");
                        it.known.sealed = sealed;
                    }
                }
            }
            done.push((it.known, None));
        }
        let mut mark = kept.mark.clone();
        mark.position = mark.position.max(position);
        env!("CARGO_PKG_VERSION").clone_into(&mut mark.version);
        let text = said_mark(&mark)?;
        let done = store(&self.db, move |db| {
            db.atomically(|db| {
                for (mut known, value) in rows {
                    known.more = put(db, &known.name, value)?;
                    done.push((known, None));
                }
                for (known, _) in &done {
                    db.jake_keep_item(known)?;
                }
                db.conn_execute_pref(MARK, &text)?;
                Ok::<_, Error>(done)
            })
        })
        .await?;
        // Its name may not have been known until now.
        kept.items
            .retain(|_, it| !done.iter().any(|(known, _)| known.hashed == it.hashed));
        self.remember(kept, done);
        self.marked(kept, mark);
        Ok(())
    }

    /// The same in memory as on the disk.
    fn remember(&self, kept: &mut Kept, done: Vec<(JakeItem, Option<Value>)>) {
        let mut held = self.held();
        for (known, value) in done {
            match value {
                Some(value) => held.insert(known.name.clone(), value),
                None => held.remove(&known.name),
            };
            kept.lost.remove(&known.hashed);
            kept.items.remove(&unnamed(&known.hashed));
            kept.items.insert(known.name.clone(), known);
        }
    }

    /// Writes the next part of what changed here. `hurry`: also what can wait. `only` names the
    /// items it is about, all when there are none, and `inbox` a waiting message that is taken in
    /// the same step.
    pub(super) async fn push(
        &self,
        seat: &Seated,
        epoch: i64,
        hurry: bool,
        only: &[String],
        inbox: Option<&str>,
    ) -> Result<Pushed, Trouble> {
        let mut kept = self.kept.lock().await;
        let me = seat.me.clone();
        let here = crate::reads::read(&self.db, move |db| collect(db, &me)).await;
        let here = here.ok_or_else(|| "Jake's data could not be read.".to_owned())?;
        let mut here = here.map_err(|error| error.to_string())?;
        if !only.is_empty() {
            here.retain(|it, _| only.contains(it));
        }
        let mut todo = changed_here(seat, &kept, &self.held(), &mut here, only.is_empty());
        let waits = |it: &Todo| it.name.starts_with("row/jake_cursor/");
        if !hurry && todo.iter().all(waits) {
            // Where he left off with a service. Noted with the next change of something else.
            todo.clear();
        }
        // What points to something comes after it. Where he left off is last: with it, nothing
        // that was seen is looked for again.
        todo.sort_by_key(|it| (waits(it), it.value.is_none(), !is_first(&it.name)));
        let count = todo.len();
        let (mut call, mut done, mut size) = (Vec::new(), Vec::new(), 0);
        let with = kept.next();
        for it in todo {
            if call.len() == AT_ONCE || size >= SIZE_AT_ONCE {
                break;
            }
            let known = kept.items.get(&it.name);
            let value = match it.value {
                Some(Local::Ready(value)) => Some(value),
                Some(Local::Accounts) => Some(accounts::carry(&self.db).await?),
                None => None,
            };
            let content = value.map(|value| fit(&it.name, value, &seat.me, with));
            let (item, seen) = next(seat, &kept, &it.name, content.as_deref())?;
            size += item.sealed.len();
            call.push(written(&item, inbox.filter(|_| call.is_empty())));
            let place = Place::of(&it.name);
            let value = content.as_deref().filter(|_| matches!(place, Place::Held));
            // Also what this computer could not put in its place.
            let keep = value.is_some() || known.is_some_and(|it| it.sealed.is_some());
            let known = JakeItem {
                hashed: item.name,
                seen,
                print: it.print,
                sealed: (keep && content.is_some()).then_some(item.sealed),
                format: FORMAT,
                more: known.and_then(|it| it.more.clone()),
                name: it.name,
            };
            done.push((known, value.and_then(content_value)));
        }
        if call.is_empty() {
            return Ok(Pushed::default());
        }
        let wrote = call.len();
        add_all(seat, &kept, &mut call, &mut done)?;
        let with = json!({"p_proof": bytea(&seat.proof), "p_epoch": epoch, "p_items": call});
        let within = Duration::from_secs(30);
        let last = self.storage.call("noyce_jake_put_all", with, within).await;
        let last = last.map_err(Trouble::from).inspect_err(|why| {
            kept.behind = *why == Trouble::Behind && inbox.is_none();
        })?;
        self.wrote(&mut kept, done, last.as_i64()).await?;
        Ok(Pushed {
            wrote,
            left: count - wrote,
        })
    }

    /// Remembers what the account took.
    async fn wrote(
        &self,
        kept: &mut Kept,
        done: Vec<(JakeItem, Option<Value>)>,
        last: Option<i64>,
    ) -> Result<(), Trouble> {
        let mut mark = kept.mark.clone();
        let many = i64::try_from(done.len()).unwrap_or(i64::MAX);
        // Only this computer writes, so nothing of another one can be between.
        if last == Some(mark.position + many) {
            mark.position += many;
        }
        let text = said_mark(&mark)?;
        let keep: Vec<JakeItem> = done.iter().map(|it| it.0.clone()).collect();
        store(&self.db, move |db| {
            db.atomically(|db| {
                keep.iter().try_for_each(|it| db.jake_keep_item(it))?;
                db.conn_execute_pref(MARK, &text)
            })
        })
        .await?;
        self.remember(kept, done);
        self.marked(kept, mark);
        Ok(())
    }

    /// Writes one item that has no other place here. `Ok` only once the account has it.
    pub(super) async fn write(
        &self,
        seat: &Seated,
        epoch: i64,
        name: &str,
        value: Option<Value>,
    ) -> Result<(), Trouble> {
        if name.len() > LONGEST_NAME || !matches!(Place::of(name), Place::Held) {
            return Err(format!("{name} is not written this way.").into());
        }
        let mut kept = self.kept.lock().await;
        let value = value.map(portable);
        let known = kept.items.get(name);
        let same = self.held().get(name) == value.as_ref();
        if same && known.is_none_or(|it| it.seen.generation == seat.ring.generation()) {
            return Ok(());
        }
        let content = value
            .as_ref()
            .map(|it| said(name, it, &seat.me, kept.next()));
        if content.as_ref().is_some_and(|it| it.len() > MAX_ITEM) {
            return Err(format!("{name} is too large for the account.").into());
        }
        let (item, seen) = next(seat, &kept, name, content.as_deref())?;
        let mut call = vec![written(&item, None)];
        let known = JakeItem {
            name: name.to_owned(),
            hashed: item.name,
            seen,
            print: value.as_ref().map(|it| short_print(&it.to_string())),
            sealed: value.is_some().then_some(item.sealed),
            format: FORMAT,
            more: None,
        };
        let mut done = vec![(known, value)];
        add_all(seat, &kept, &mut call, &mut done)?;
        let with = json!({"p_proof": bytea(&seat.proof), "p_epoch": epoch, "p_items": call});
        let within = Duration::from_secs(20);
        let last = self.storage.call("noyce_jake_put_all", with, within).await;
        self.wrote(&mut kept, done, last?.as_i64()).await?;
        drop(kept);
        self.tell(&[name.to_owned()]);
        Ok(())
    }

    /// Keeps a copy of the Jake the account has in a file of Noyce's folder, without passwords.
    pub(super) async fn set_theirs_aside(&self, seat: &Seated) -> Result<PathBuf, Trouble> {
        let (mut all, mut at) = (Map::new(), 0);
        loop {
            let page = self.storage.items(at, SMALL_PAGE * 5).await?;
            let Some(last) = page.last() else { break };
            at = last.0;
            for (_, item) in page {
                let read = seat.ring.read_item(&seat.owner, &item, None, FORMAT);
                let Ok(Read::New {
                    content: Some(content),
                    ..
                }) = read
                else {
                    continue;
                };
                let mut content: Value = serde_json::from_slice(&content).unwrap_or_default();
                let name = content["name"].as_str().unwrap_or_default().to_owned();
                if name != "accounts" && !name.starts_with("connection/") {
                    all.insert(name, at_home(content["value"].take()));
                }
            }
        }
        Ok(aside(&Value::Object(all))?)
    }

    pub(super) fn read(&self, name: &str) -> Option<Value> {
        self.held().get(name).cloned().map(at_home)
    }

    fn tell(&self, names: &[String]) {
        changed(names);
        crate::changes::notify(&["jake"], Vec::new());
    }

    /// Who has him, as the account says it.
    pub(super) async fn home(&self, seat: &Seated) -> Result<Told, Trouble> {
        self.asks("noyce_jake_home", json!({"p_proof": bytea(&seat.proof)}))
            .await
    }

    /// The computer that has him is still there.
    pub(super) async fn beat(&self, seat: &Seated, epoch: i64) -> Result<Told, Trouble> {
        let with = json!({"p_proof": bytea(&seat.proof), "p_epoch": epoch});
        self.asks("noyce_jake_beat", with).await
    }

    async fn asks(&self, name: &str, with: Value) -> Result<Told, Trouble> {
        let reply = self
            .storage
            .call(name, with, Duration::from_secs(5))
            .await?;
        serde_json::from_value(reply).map_err(|_| Trouble::Away)
    }

    /// Takes him for this computer. Answers the new epoch.
    pub(super) async fn take(&self, seat: &Seated, last: i64) -> Result<i64, Trouble> {
        let with = json!({"p_proof": bytea(&seat.proof), "p_device": seat.me, "p_epoch": last});
        let within = Duration::from_secs(5);
        let taken = self.storage.call("noyce_jake_take", with, within).await?;
        taken.as_i64().ok_or(Trouble::Away)
    }

    pub(super) async fn release(&self, seat: &Seated, epoch: i64) -> Result<(), Trouble> {
        let with = json!({"p_proof": bytea(&seat.proof), "p_epoch": epoch});
        let within = Duration::from_secs(3);
        self.storage
            .call("noyce_jake_release", with, within)
            .await?;
        Ok(())
    }

    /// Takes a waiting message that becomes no item. True for the one call that took it.
    pub(super) async fn taken(&self, seat: &Seated, epoch: i64, id: &str) -> Result<bool, Trouble> {
        let with = json!({"p_proof": bytea(&seat.proof), "p_epoch": epoch, "p_id": id});
        let within = Duration::from_secs(10);
        let taken = self.storage.call("noyce_jake_taken", with, within).await?;
        Ok(taken == Value::Bool(true))
    }

    /// The messages that wait and can be opened. Only what no approved device wrote is thrown away.
    pub(super) async fn waiting(&self, seat: &Seated, epoch: i64) -> Result<Waiting, Trouble> {
        let mut waits = Waiting::default();
        // Those that stay come first each time and hide nothing. The account keeps a thousand.
        for _ in 0..10 {
            let page = self.storage.waiting(waits.newer + waits.unread).await?;
            let last = page.len() < WAITING;
            for it in page {
                self.look_at(seat, epoch, it, &mut waits).await?;
            }
            if last || !waits.all.is_empty() {
                break;
            }
        }
        Ok(waits)
    }

    async fn look_at(
        &self,
        seat: &Seated,
        epoch: i64,
        it: Message,
        waits: &mut Waiting,
    ) -> Result<(), Trouble> {
        let old = it.generation < seat.ring.generation();
        let known = seat.devices.iter().any(|device| device.id == it.from);
        let content = match seat.ring.key(it.generation) {
            // Its key is on the way here.
            Err(VaultError::OtherGeneration(of)) if of > seat.ring.generation() => {
                return Err(Trouble::Key);
            }
            // A device that was removed has that key too, so this may not be from who it says.
            Err(_) if known => {
                waits.unread += 1;
                waits.stuck.extend(old.then_some(it.id));
                return Ok(());
            }
            Ok(key) if known => match key.open_message(&seat.owner, &it, FORMAT) {
                Err(VaultError::NewerFormat) => {
                    waits.newer += 1;
                    waits.stuck.extend(old.then_some(it.id));
                    return Ok(());
                }
                content => content.ok(),
            },
            _ => None,
        };
        match content.and_then(|it| serde_json::from_slice(&it).ok()) {
            Some(content) => waits.all.push(Waited {
                id: it.id,
                from: it.from,
                old,
                content,
            }),
            None => {
                tracing::warn!("a message for Jake was not written by one of his devices");
                self.taken(seat, epoch, &it.id).await?;
            }
        }
        Ok(())
    }

    /// Gives up what cannot be taken and has held an older key for too long. `stuck` is all of
    /// that now. Counted from when this computer first saw it: what the account says of its age
    /// is only its word. Answers how many went.
    pub(super) async fn give_up(
        &self,
        seat: &Seated,
        epoch: i64,
        stuck: Vec<String>,
        now: DateTime<Utc>,
    ) -> Result<usize, Trouble> {
        let now = now.timestamp();
        let since = store(&self.db, move |db| {
            let kept = db.conn_query_pref(STUCK)?;
            let before: BTreeMap<String, i64> = kept
                .and_then(|it| serde_json::from_str(&it).ok())
                .unwrap_or_default();
            let first = |id: &str| before.get(id).map_or(now, |it| now.min(*it));
            let since = stuck.into_iter().map(|id| (first(&id), id));
            let since: BTreeMap<String, i64> = since.map(|(first, id)| (id, first)).collect();
            if since != before {
                db.conn_execute_pref(STUCK, &json!(since).to_string())?;
            }
            Ok(since)
        });
        let mut gone = 0;
        for (id, _) in since.await?.iter().filter(|it| now - *it.1 >= HOLDS) {
            tracing::warn!("a message for Jake that could not be read or kept was given up");
            gone += usize::from(self.taken(seat, epoch, id).await?);
        }
        Ok(gone)
    }

    /// Leaves something for the computer that has him. Kept here, sealed, until the account has it.
    pub(super) async fn leave(
        &self,
        seat: &Seated,
        id: &str,
        content: &Value,
    ) -> Result<(), String> {
        let new = json!(seal(seat, id, content.to_string().as_bytes())?);
        store(&self.db, move |db| {
            db.atomically(|db| {
                let mut all = leaving(db)?;
                if all.iter().all(|it| it["id"] != new["id"]) {
                    all.push(new);
                }
                db.conn_execute_pref(LEAVING, &json!(all).to_string())
            })
        })
        .await
    }

    /// Keeps a value on this computer that is nowhere else yet, or with `None` no longer. Whoever
    /// kept it writes it to the account.
    pub(super) async fn keep_safe(
        &self,
        seat: &Seated,
        name: &str,
        value: Option<&Value>,
    ) -> Result<(), String> {
        let sealed = value.map(|it| seal(seat, &inbox_id(name), it.to_string().as_bytes()));
        let sealed = sealed.transpose()?.map(|it| json!(it));
        let name = name.to_owned();
        store(&self.db, move |db| {
            db.atomically(|db| {
                let mut all = kept_safe(db)?;
                let changes = sealed.is_some() || all.contains_key(&name);
                match sealed {
                    Some(sealed) => all.insert(name, sealed),
                    None => all.remove(&name),
                };
                if changes {
                    db.conn_execute_pref(SAFE, &Value::Object(all).to_string())?;
                }
                Ok(())
            })
        })
        .await
    }

    /// What [`Self::keep_safe`] keeps under this name.
    pub(super) async fn safe(&self, seat: &Seated, name: &str) -> Option<Value> {
        let kept = store(&self.db, kept_safe).await.ok()?.remove(name)?;
        let message = Leaving::deserialize(kept).ok()?.sealed()?;
        // Sealed here, so it is also read when no older key is taken from the account any more.
        let key = seat.ring.held(message.generation)?;
        let content = key.open_message(&seat.owner, &message, FORMAT).ok()?;
        serde_json::from_slice(&content).ok()
    }

    /// Whether something waits here to be left for him.
    pub(super) async fn is_leaving(&self) -> bool {
        let all = store(&self.db, leaving).await;
        all.is_ok_and(|it| !it.is_empty())
    }

    /// Sends what waits here to the account. Answers how many cannot be opened here any more.
    pub(super) async fn send(&self, seat: &Seated) -> Result<usize, Trouble> {
        let mut lost = 0;
        for it in store(&self.db, leaving).await? {
            let id = it["id"].as_str().unwrap_or_default().to_owned();
            let mut message = Leaving::deserialize(it).map_err(|error| error.to_string())?;
            if message.generation != seat.ring.generation() || message.from != seat.me {
                // Jake has a newer key since, and nothing older may be read by now. This is no
                // message from elsewhere: it was sealed here.
                let was = message.sealed();
                let was = was.as_ref().zip(seat.ring.held(message.generation));
                let content =
                    was.and_then(|(it, key)| key.open_message(&seat.owner, it, FORMAT).ok());
                match content {
                    Some(content) => message = seal(seat, &id, &content)?,
                    None => {
                        tracing::warn!("a message for Jake cannot be sent any more");
                        lost += 1;
                    }
                }
            }
            if message.generation == seat.ring.generation() {
                let with = json!({
                    "p_proof": bytea(&seat.proof), "p_device": seat.me, "p_id": id,
                    "p_generation": message.generation, "p_format": message.format,
                    "p_sealed": bytea(&message.sealed),
                });
                let within = Duration::from_secs(20);
                self.storage.call("noyce_jake_send", with, within).await?;
            }
            store(&self.db, move |db| {
                db.atomically(|db| {
                    let mut all = leaving(db)?;
                    all.retain(|it| it["id"] != *id);
                    db.conn_execute_pref(LEAVING, &json!(all).to_string())
                })
            })
            .await?;
        }
        Ok(lost)
    }
}

/// A message that waits to be left for him.
#[derive(Serialize, Deserialize)]
struct Leaving {
    id: String,
    from: String,
    generation: i64,
    format: u32,
    /// In hex.
    sealed: String,
}

impl Leaving {
    fn sealed(&self) -> Option<Message> {
        Some(Message {
            id: self.id.clone(),
            from: self.from.clone(),
            generation: self.generation,
            format: self.format,
            sealed: unhex(&self.sealed)?,
        })
    }
}

fn seal(seat: &Seated, id: &str, content: &[u8]) -> Result<Leaving, String> {
    let key = seat.ring.newest();
    let sealed = key.seal_message(&seat.owner, id, &seat.me, FORMAT, salt()?, content);
    let sealed = sealed.map_err(|error| error.to_string())?;
    Ok(Leaving {
        id: sealed.id,
        from: sealed.from,
        generation: sealed.generation,
        format: sealed.format,
        sealed: hex(&sealed.sealed),
    })
}

/// What the account says of who has him.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub(super) struct Told {
    pub holder: Option<String>,
    pub epoch: i64,
    /// How long ago the one that has him was heard of. `None` when nobody ever was.
    pub age_ms: Option<i64>,
    pub released: bool,
    pub position: i64,
    pub swept: i64,
    pub generation: i64,
    #[serde(default)]
    pub roster_version: Option<i64>,
    pub waiting: i64,
}

fn kept_safe(db: &Database) -> Result<Map<String, Value>, Error> {
    let kept = db.conn_query_pref(SAFE)?;
    Ok(kept
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default())
}

fn leaving(db: &Database) -> Result<Vec<Value>, Error> {
    let kept = db.conn_query_pref(LEAVING)?;
    Ok(kept
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default())
}

fn said_mark(mark: &Mark) -> Result<String, String> {
    serde_json::to_string(mark).map_err(|error| error.to_string())
}

/// The value of an item that is kept sealed here. It was read when its key was in use, so it opens
/// also when nothing that old is read from the account any more.
fn opened(seat: &Seated, known: &JakeItem) -> Option<Value> {
    if !known.seen.understood {
        return None;
    }
    let key = seat.ring.held(known.seen.generation)?;
    let item = Item {
        name: known.hashed.clone(),
        version: known.seen.version,
        generation: known.seen.generation,
        format: known.format,
        deleted: false,
        sealed: known.sealed.clone()?,
    };
    match key.read_item(&seat.owner, &item, None, FORMAT).ok()? {
        Read::New { content, .. } => content_value(content.as_deref()?),
        _ => None,
    }
}

fn salt() -> Result<[u8; 16], String> {
    let mut salt = [0; 16];
    getrandom::fill(&mut salt).map_err(|_| "Noyce could not make a key.".to_owned())?;
    Ok(salt)
}

/// A new id for a message to him.
pub(super) fn new_id() -> Result<String, String> {
    Ok(hex(&salt()?))
}

/// The id the account keeps a message under. The same message has the same one from everywhere.
pub(super) fn inbox_id(message: &str) -> String {
    print(message)[..32].to_owned()
}

fn short_print(value: &str) -> String {
    print(value)[..16].to_owned()
}

/// Where an item is kept on this computer.
enum Place {
    /// In a table of his, or in the settings.
    Rows,
    Memory,
    Accounts,
    /// Only as the item it is: of another part of Noyce, or of a newer one.
    Held,
}

impl Place {
    fn of(name: &str) -> Self {
        match name.split_once('/') {
            Some(("row", key)) if Database::jake_has_row(key) => Self::Rows,
            Some(("said", _)) => Self::Rows,
            Some(("memory", _)) => Self::Memory,
            None if matches!(name, "settings" | "computers") => Self::Rows,
            None if name == "accounts" => Self::Accounts,
            _ => Self::Held,
        }
    }
}

/// What others point to.
fn is_first(name: &str) -> bool {
    !name.starts_with("row/") && !name.starts_with("said/")
}

/// The name of an item. One that is too long ends with what tells it apart.
fn short(name: String) -> String {
    if name.len() <= LONGEST_NAME {
        return name;
    }
    let mut end = LONGEST_NAME - 17;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}~{}", &name[..end], short_print(&name))
}

/// The content of an item. `with` is the version of [`ALL`] it is written with: whoever sees the
/// one and not the other knows that something is held back.
fn said(name: &str, value: &Value, by: &str, with: i64) -> Vec<u8> {
    json!({"name": name, "value": value, "by": by, "all": with})
        .to_string()
        .into_bytes()
}

/// The value in the content of an item.
fn content_value(content: &[u8]) -> Option<Value> {
    let mut content: Value = serde_json::from_slice(content).ok()?;
    Some(content["value"].take())
}

/// The content of an item, with its longest texts cut until the account takes it.
fn fit(name: &str, mut value: Value, by: &str, with: i64) -> Vec<u8> {
    fn longest(value: &mut Value) -> Option<&mut String> {
        match value {
            Value::String(text) => Some(text),
            Value::Array(all) => all.iter_mut().filter_map(longest).max_by_key(|it| it.len()),
            Value::Object(all) => all
                .values_mut()
                .filter_map(longest)
                .max_by_key(|it| it.len()),
            _ => None,
        }
    }
    loop {
        let content = said(name, &value, by, with);
        let over = content.len().saturating_sub(MAX_ITEM);
        if over == 0 {
            return content;
        }
        let Some(text) = longest(&mut value).filter(|it| it.len() > 2 * CUT.len()) else {
            // Nothing in it is long, so it is many small things. It is said and not kept.
            return said(name, &json!(CUT.trim()), by, with);
        };
        // Signs that are written as several bytes count more, so it takes a few rounds.
        let less = (over * text.len() / content.len()).max(64);
        let mut end = text.len().saturating_sub(less + CUT.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
        text.push_str(CUT);
    }
}

/// Whether the account has it, and not only the note that it was deleted.
fn lives(it: &JakeItem) -> bool {
    it.print.is_some() || it.sealed.is_some() || !it.seen.understood
}

/// One hash over the hashes of all that is there, in whatever order they come.
fn sum<'a>(all: impl Iterator<Item = &'a str>) -> String {
    let mut all: Vec<&str> = all.collect();
    all.sort_unstable();
    print(&all.concat())
}

/// Seals the next version of an item.
fn next(
    seat: &Seated,
    kept: &Kept,
    name: &str,
    content: Option<&[u8]>,
) -> Result<(Item, Seen), String> {
    // Deleted in the account before its name was known here, and it counts on from there.
    let unnamed = || {
        let hashed = seat.ring.newest().item_name(name).ok()?;
        kept.items.get(&unnamed(&hashed))
    };
    let known = kept.items.get(name).or_else(unnamed);
    let seen = known.filter(|it| !kept.lost.contains(&it.hashed));
    let seen = seen.map(|it| &it.seen);
    let item = seat
        .ring
        .write_item(&seat.owner, name, seen, FORMAT, salt()?, content);
    item.map_err(|error| error.to_string())
}

/// An item as the account takes it.
fn written(item: &Item, inbox: Option<&str>) -> Value {
    json!({
        "name": item.name, "previous": item.version - 1, "generation": item.generation,
        "format": item.format, "deleted": item.deleted, "sealed": hex(&item.sealed),
        "inbox": inbox,
    })
}

/// Adds what says what all of it is once `done` is there too.
fn add_all(
    seat: &Seated,
    kept: &Kept,
    call: &mut Vec<Value>,
    done: &mut Vec<(JakeItem, Option<Value>)>,
) -> Result<(), String> {
    let new: HashSet<&str> = done.iter().map(|it| &*it.0.name).collect();
    let old = kept.items.values().filter(|it| !new.contains(&*it.name));
    let is = old.chain(done.iter().map(|it| &it.0));
    let is = is.filter(|it| lives(it) && it.name != ALL);
    let value = json!(sum(is.map(|it| &*it.seen.digest)));
    let (item, seen) = next(
        seat,
        kept,
        ALL,
        Some(&said(ALL, &value, &seat.me, kept.next())),
    )?;
    call.push(written(&item, None));
    let known = JakeItem {
        name: ALL.to_owned(),
        hashed: item.name,
        seen,
        print: Some(short_print(&value.to_string())),
        sealed: Some(item.sealed),
        format: FORMAT,
        more: None,
    };
    done.push((known, Some(value)));
    Ok(())
}

/// What something is kept under here while its name is not known.
fn unnamed(hashed: &str) -> String {
    format!("?{hashed}")
}

/// Opens what the account has. What cannot be opened stays as it is here. `anew`: whatever was
/// seen of it.
fn open(
    seat: &Seated,
    kept: &mut Kept,
    page: Vec<(i64, Item)>,
    all: &mut Pulled,
    anew: bool,
) -> Result<Vec<Opened>, Trouble> {
    let mut news = Vec::new();
    for (_, item) in page {
        kept.older.remove(&item.name);
        let known = kept.called(&item.name);
        let name = known.map(|it| it.name.clone());
        let seen = known.filter(|_| !anew).map(|it| {
            let mut seen = it.seen.clone();
            seen.understood &= !kept.again.contains(&item.name);
            seen
        });
        let read = seat
            .ring
            .read_item(&seat.owner, &item, seen.as_ref(), FORMAT);
        let known = |name: String, seen, print| JakeItem {
            name,
            hashed: item.name.clone(),
            seen,
            print,
            sealed: Some(item.sealed.clone()),
            format: item.format,
            more: None,
        };
        let unnamed = || unnamed(&item.name);
        match read {
            Ok(Read::Same) => {}
            Ok(Read::New {
                content: Some(content),
                seen,
            }) => {
                let content: Value = serde_json::from_slice(&content).unwrap_or_default();
                let name = content["name"].as_str().unwrap_or_default();
                if seat.ring.newest().item_name(name).ok().as_ref() != Some(&item.name) {
                    all.wrong = true;
                    kept.stuck.insert(item.name.clone());
                    continue;
                }
                let with = content["all"].as_i64().unwrap_or_default();
                kept.mark.with = kept.mark.with.max((seen.generation, with));
                let value = content["value"].clone();
                // It was written here and the answer was lost, or Noyce was closed.
                let own = kept.mark.follows
                    && content["by"] == *seat.me
                    && !kept.again.contains(&item.name);
                let print = match Place::of(name) {
                    Place::Accounts => value["accounts"].to_string(),
                    _ => value.to_string(),
                };
                news.push(Opened {
                    known: known(name.to_owned(), seen, Some(short_print(&print))),
                    value: Some(value),
                    own,
                });
            }
            Ok(Read::New {
                content: None,
                seen,
            }) => news.push(Opened {
                known: known(name.unwrap_or_else(unnamed), seen, None),
                value: None,
                own: false,
            }),
            Ok(Read::Newer { seen }) => {
                all.newer = true;
                news.push(Opened {
                    known: known(name.unwrap_or_else(unnamed), seen, None),
                    value: None,
                    own: false,
                });
            }
            Err(VaultError::OtherGeneration(of)) if of > seat.ring.generation() => {
                return Err(Trouble::Key);
            }
            // Nothing that old is read any more, and whoever could have read it did not seal it
            // again. It is still there: it counts, unread.
            Err(_) if item.generation < seat.ring.floor() => {
                let all_of_it = seat.ring.newest().item_name(ALL).ok();
                let is_all = all_of_it.as_ref() == Some(&item.name);
                // This one is written with every change, so its version has to be known.
                let now = Seen::of(&item, item.deleted || is_all);
                match kept.called(&item.name).filter(|_| !anew) {
                    Some(had) if had.seen.digest == now.digest => all.late |= !had.seen.understood,
                    // In place of something that was seen here. A removed device can write that,
                    // so only what he has there tells whether it is the last one.
                    Some(_) => {
                        kept.older.insert(item.name.clone(), (now.digest, item));
                    }
                    None => {
                        all.late |= !now.understood;
                        let name = is_all.then(|| ALL.to_owned()).or(name);
                        news.push(Opened {
                            known: known(name.unwrap_or_else(unnamed), now, None),
                            value: None,
                            own: false,
                        });
                    }
                }
            }
            Err(error) => {
                let read = seat.ring.read_item(&seat.owner, &item, None, FORMAT);
                if let Ok(Read::New { seen, .. } | Read::Newer { seen }) = read {
                    kept.older.insert(item.name.clone(), (seen.digest, item));
                    continue;
                }
                tracing::warn!("an item of Jake's is not what one of his devices wrote: {error}");
                all.wrong = true;
                kept.stuck.insert(item.name.clone());
            }
        }
    }
    Ok(news)
}

/// Something to write, or with no value to delete.
struct Todo {
    name: String,
    value: Option<Local>,
    print: Option<String>,
}

/// What of `here` the account does not have, and what it has that is gone here.
fn changed_here(
    seat: &Seated,
    kept: &Kept,
    held: &BTreeMap<String, Value>,
    here: &mut BTreeMap<String, (String, Local)>,
    all: bool,
) -> Vec<Todo> {
    let now = seat.ring.generation();
    // Under an older key, or not in the account although nobody deleted it.
    let is_old =
        |it: &JakeItem| it.seen.generation < now || lives(it) && kept.lost.contains(&it.hashed);
    let mut todo = Vec::new();
    let mut gone = Vec::new();
    for known in kept.items.values().filter(|_| all) {
        let old = is_old(known);
        if !known.seen.understood
            // Written with every change.
            || known.name == ALL
            || known.name.starts_with('?')
            || kept.stuck.contains(&known.hashed)
            || here.contains_key(&known.name)
        {
            continue;
        }
        let file = known.name.starts_with("file/");
        let value = if known.sealed.is_some() {
            if !old && !file {
                continue;
            }
            let value = held.get(&known.name).cloned();
            let Some(value) = value.or_else(|| opened(seat, known)) else {
                // Whoever has its key seals it again.
                continue;
            };
            // A file that was here and is not any more. One on another computer is not known of.
            let gone = file && value["device"] == *seat.me;
            if !old && !gone {
                continue;
            }
            (!gone).then_some(value)
        } else if known.print.is_none() && !old {
            // Deleted already.
            continue;
        } else {
            None
        };
        // Also sealed again with the newest key: a device that was removed has the older ones.
        gone.push(Todo {
            name: known.name.clone(),
            print: known.print.clone().filter(|_| value.is_some()),
            value: value.map(Local::Ready),
        });
    }
    let new = std::mem::take(here).into_iter();
    for (name, (mut print, mut value)) in new {
        let known = kept.items.get(&name);
        if let (Some(more), Local::Ready(Value::Object(value))) =
            (known.and_then(|it| it.more.as_deref()), &mut value)
        {
            // From a newer Noyce, which wants it back.
            let more: Map<String, Value> = serde_json::from_str(more).unwrap_or_default();
            for (key, it) in more {
                value.entry(key).or_insert(it);
            }
            print = short_print(&json!(value).to_string());
        }
        let same = known.is_some_and(|it| {
            !it.seen.understood
                || kept.stuck.contains(&it.hashed)
                || it.print.as_ref() == Some(&print) && !is_old(it)
                // It is on another computer too, and which one is named does not matter.
                || name.starts_with("file/") && it.print.is_some() && !is_old(it)
        });
        // A newer Noyce wrote it, and this one cannot know under which name it had it.
        let hashed = || seat.ring.newest().item_name(&name).ok();
        let theirs = known.is_none()
            && hashed()
                .and_then(|it| kept.called(&it))
                .is_some_and(|it| !it.seen.understood);
        if !same && !theirs {
            todo.push(Todo {
                name,
                value: Some(value),
                print: Some(print),
            });
        }
    }
    todo.extend(gone);
    todo
}

/// Everything he has here that belongs into the account, by name.
fn collect(db: &Database, me: &str) -> Result<BTreeMap<String, (String, Local)>, Error> {
    let mut all = BTreeMap::new();
    let mut add = |name: String, value: Value| {
        let value = portable(value);
        let print = short_print(&value.to_string());
        all.insert(short(name), (print, Local::Ready(value)));
    };
    let mut rows = db.jake_rows()?;
    // What a phone cannot work out goes into the rows here, before they are named and sealed.
    super::phone::ready(db, &mut rows)?;
    for (key, row) in rows {
        add(format!("row/{key}"), row);
    }
    let settings = db.jake_settings()?;
    if settings.machines.len() > 1 {
        let order: Vec<&str> = settings.machines.iter().map(|it| it.id.as_str()).collect();
        add(
            "computers".into(),
            json!({"order": order, "stay": settings.stay}),
        );
    }
    let mut settings = json!(settings);
    if let Some(all) = settings.as_object_mut() {
        all.retain(|key, _| !OWN_SETTINGS.contains(&key.as_str()));
    }
    add("settings".into(), settings);
    let said = db.jake_said(DateTime::UNIX_EPOCH)?;
    let (mut said, _) = thread(Vec::new(), &said, Vec::new(), false);
    said.retain(|it| it.text.trim() != QUIET);
    for it in said.into_iter().chain(db.jake_said_elsewhere()?) {
        add(
            format!("said/{}", it.id),
            json!({"text": it.text, "at": it.at}),
        );
    }
    for (name, text) in memory::all() {
        add(format!("memory/{name}"), json!(text));
    }
    for file in files() {
        add(
            format!("file/{}", file.0),
            json!({"name": file.0, "type": file_type(&file.0), "size": file.1, "device": me}),
        );
    }
    let known = accounts::all(db)?;
    if !known.is_empty() {
        all.insert(
            "accounts".into(),
            (short_print(&json!(known).to_string()), Local::Accounts),
        );
    }
    Ok(all)
}

/// The files sent to Jake that are on this computer, with their sizes.
pub(super) fn files() -> Vec<(String, u64)> {
    let files = std::fs::read_dir(chat::folder()).into_iter().flatten();
    let one = |it: std::fs::DirEntry| {
        let about = it.metadata().ok().filter(std::fs::Metadata::is_file)?;
        Some((it.file_name().into_string().ok()?, about.len()))
    };
    files.flatten().filter_map(one).collect()
}

fn file_type(name: &str) -> &'static str {
    noyce_core::file_preview::classify(name, &[]).mime_type
}

/// Makes one row, a thing he said, the settings or the order of computers as the account has it.
/// Answers what this Noyce does not know, to be handed back.
fn put(db: &Database, name: &str, value: Option<Value>) -> Result<Option<String>, Error> {
    let more = match (name.split_once('/'), value) {
        (Some(("row", key)), Some(Value::Object(row))) => {
            // A message that waited is kept under another id than on the computer it was written
            // on, where it was shown until now.
            let late = key.strip_prefix("jake_message/late-");
            if let Some((_, id)) = late.and_then(|it| it.split_once('-')) {
                db.jake_drop_row(&format!("jake_message/{id}"))?;
            }
            db.jake_put_row(key, &row)?
        }
        (Some(("row", key)), _) => {
            // The key of a row whose name was too long is only in the row.
            if db.jake_drop_row(key)? == 0 && name.contains('~') {
                for key in db.jake_rows()?.into_keys() {
                    if short(format!("row/{key}")) == name {
                        db.jake_drop_row(&key)?;
                    }
                }
            }
            Map::new()
        }
        (Some((_, id)), value) => {
            db.jake_unsay(id)?;
            if let Some(value) = value {
                let at = serde_json::from_value(value["at"].clone())?;
                db.jake_add_own(id, SAID, value["text"].as_str().unwrap_or_default(), at)?;
            }
            Map::new()
        }
        (None, Some(value)) if name == "settings" => {
            let (settings, more) = settled(&db.jake_settings()?, value)?;
            db.jake_set_settings(&settings)?;
            more
        }
        (None, Some(value)) => {
            let mut settings = db.jake_settings()?;
            let order: Vec<String> =
                serde_json::from_value(value["order"].clone()).unwrap_or_default();
            // Also one this computer has not heard of yet: its name comes with the list.
            for id in &order {
                if settings.machines.iter().all(|it| it.id != *id) {
                    settings.machines.push(JakeMachine {
                        id: id.clone(),
                        ..JakeMachine::default()
                    });
                }
            }
            sort(&mut settings.machines, &order);
            settings.stay = value["stay"] == true;
            db.jake_set_settings(&settings)?;
            Map::new()
        }
        (None, None) => Map::new(),
    };
    let mut more = more;
    more.retain(|key, _| !FOR_PHONES.contains(&key.as_str()));
    Ok((!more.is_empty()).then(|| json!(more).to_string()))
}

/// In the person's order; one that is not in it comes last.
fn sort(machines: &mut [JakeMachine], order: &[String]) {
    machines.sort_by_key(|it| {
        let place = order.iter().position(|id| *id == it.id);
        place.unwrap_or(usize::MAX)
    });
}

/// The person's settings from the account with what belongs to this computer, and what this
/// Noyce does not know of them.
fn settled(
    here: &JakeSettings,
    theirs: Value,
) -> Result<(JakeSettings, Map<String, Value>), Error> {
    let mut all = json!(here);
    let mut more = Map::new();
    let theirs = match theirs {
        Value::Object(all) => all,
        _ => Map::new(),
    };
    for (key, value) in theirs {
        if OWN_SETTINGS.contains(&key.as_str()) {
            continue;
        }
        match all.get_mut(&key) {
            Some(slot) => *slot = value,
            None => {
                more.insert(key, value);
            }
        }
    }
    Ok((serde_json::from_value(all)?, more))
}

/// The same text on every computer: without the folder his files are in here.
pub(super) fn portable(value: Value) -> Value {
    let folder = chat::folder().to_string_lossy().into_owned();
    let (one, other) = (format!("{folder}/"), format!("{folder}\\"));
    swap(value, &|text| {
        text.replace(&one, HERE).replace(&other, HERE)
    })
}

pub(super) fn at_home(value: Value) -> Value {
    let folder = chat::folder().join("");
    swap(value, &|text| text.replace(HERE, &folder.to_string_lossy()))
}

fn swap(value: Value, with: &impl Fn(&str) -> String) -> Value {
    match value {
        Value::String(text) => with(&text).into(),
        Value::Object(all) => {
            let all = all.into_iter().map(|(key, it)| (key, swap(it, with)));
            Value::Object(all.collect())
        }
        Value::Array(all) => all.into_iter().map(|it| swap(it, with)).collect(),
        other => other,
    }
}

/// Keeps all of his that is here in a file of Noyce's folder, passwords left out. Answers where.
pub(super) async fn set_aside(db: &Arc<Mutex<Database>>) -> Result<PathBuf, String> {
    let here = store(db, |db| collect(db, "")).await?;
    let ready = here.into_iter().filter_map(|(name, (_, it))| match it {
        Local::Ready(value) => Some((name, at_home(value))),
        Local::Accounts => None,
    });
    aside(&Value::Object(ready.collect()))
}

fn aside(all: &Value) -> Result<PathBuf, String> {
    let stamp = Utc::now().format("%Y%m%d-%H%M%S%3f");
    let to = noyce_platform::noyce_home().join(format!("jake-before-{stamp}.json"));
    noyce_platform::write_private_file(&to, all.to_string().as_bytes())
        .map_err(|_| "Noyce could not keep what Jake knew here.".to_owned())?;
    Ok(to)
}

/// Makes this computer forget all that is his. What belongs to the computer stays as it was set.
pub(super) async fn clear(db: &Arc<Mutex<Database>>) -> Result<(), String> {
    accounts::settle(db, json!({"accounts": []})).await?;
    let memories = tokio::task::spawn_blocking(|| {
        for (name, _) in memory::all() {
            memory::remove(&name);
        }
    });
    memories.await.map_err(|error| error.to_string())?;
    store(db, |db| {
        db.atomically(|db| {
            for key in db.jake_rows()?.into_keys() {
                db.jake_drop_row(&key)?;
            }
            for it in db.jake_said_elsewhere()? {
                db.jake_unsay(&it.id)?;
            }
            db.jake_forget_chats()?;
            let person = json!(JakeSettings::default());
            let (settings, _) = settled(&db.jake_settings()?, person)?;
            db.jake_set_settings(&JakeSettings {
                machines: Vec::new(),
                stay: false,
                ..settings
            })
        })
    })
    .await
}

/// Takes the files sent to Jake out of his folder: into the folder `to`, or away.
pub(super) async fn move_files(to: Option<PathBuf>) {
    let moved = tokio::task::spawn_blocking(move || {
        let all = files();
        if let Some(to) = to.as_ref().filter(|_| !all.is_empty()) {
            std::fs::create_dir_all(to)?;
        }
        for (name, _) in all {
            let from = chat::folder().join(&name);
            match &to {
                Some(to) => std::fs::rename(from, to.join(name))?,
                None => std::fs::remove_file(from)?,
            }
        }
        Ok::<_, std::io::Error>(())
    });
    if let Ok(Err(error)) = moved.await {
        tracing::warn!("Jake's files could not be taken out of his folder: {error}");
    }
}

/// Whether a setting belongs to a computer and not to the person.
pub(super) fn is_own(setting: &str) -> bool {
    OWN_SETTINGS.contains(&setting) && !matches!(setting, "machines" | "stay")
}

// What the other parts of Noyce use.

/// Who waits for something under a prefix to change.
static FOLLOWERS: StdMutex<Vec<(&'static str, Arc<Notify>)>> = StdMutex::new(Vec::new());

/// Wakes whoever follows one of these names, or a prefix of one.
pub(crate) fn changed(names: &[String]) {
    let all = FOLLOWERS.lock().unwrap_or_else(PoisonError::into_inner);
    for (prefix, wake) in all.iter() {
        if names.iter().any(|it| it.starts_with(prefix)) {
            // Also when nobody waits at this moment: the next wait ends at once.
            wake.notify_one();
        }
    }
}

/// Told when an item whose name starts with `prefix` changed. Keep it and wait on it again: a
/// change between two waits is not missed. An empty prefix is told of everything.
pub(crate) fn follow(prefix: &'static str) -> Arc<Notify> {
    let wake = Arc::new(Notify::new());
    let mut all = FOLLOWERS.lock().unwrap_or_else(PoisonError::into_inner);
    // Those nobody holds any more go.
    all.retain(|it| Arc::strong_count(&it.1) > 1);
    all.push((prefix, Arc::clone(&wake)));
    wake
}

/// An item with no other place on this computer, such as `connection/github` or `projects`, as
/// far as this computer has heard. After [`write`] it is what was written.
pub(crate) fn read(name: &str) -> Option<Value> {
    super::house::house()?.account.read(name)
}

/// All such items whose name starts with `prefix`.
pub(super) fn names(prefix: &str) -> Vec<(String, Value)> {
    let Some(house) = super::house::house() else {
        return Vec::new();
    };
    let held = house.account.held();
    let held = held.iter().filter(|it| it.0.starts_with(prefix));
    held.map(|(name, value)| (name.clone(), value.clone()))
        .collect()
}

/// Writes such an item, or deletes it with `null`. `Ok` only once the account has it under the
/// epoch of this computer.
///
/// # Errors
/// In plain words, always on a computer Jake is not on.
pub(crate) async fn write(name: &str, value: Value) -> Result<(), String> {
    let house = super::house::house().ok_or_else(|| Trouble::NotSetUp.to_string())?;
    house.write(name, value).await
}

/// Leaves a request for the computer Jake is on, wherever that is. It is kept here until the
/// account has it.
///
/// # Errors
/// In plain words, when this computer is not one of his.
pub(crate) async fn leave(request: Value) -> Result<(), String> {
    let house = super::house::house().ok_or_else(|| Trouble::NotSetUp.to_string())?;
    house
        .leave(&new_id()?, json!({"kind": "do", "request": request}))
        .await
}

#[cfg(test)]
#[path = "account_tests.rs"]
mod tests;
