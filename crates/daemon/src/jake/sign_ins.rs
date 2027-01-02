//! The GitHub, GitLab, Linear, Jira and Bitbucket sign-ins the person's computers share: those of
//! the default profile, each as one sealed item of the account, `connection/<provider>`.
//!
//! These services accept a renewal token once, so only the computer Jake is on renews. It says so
//! in the account before it asks the service: that write is refused for a computer that has lost
//! him, which then has not used the token up. What the service answers is nowhere else, so it is
//! kept here, sealed, before anything else is done with it, also when this computer uses a sign-in
//! of its own, and it is written to the account until the account has it.
//!
//! What it says in the account names the computer. Another one that takes over does not use that
//! token again: it waits for the computer that may have the new one, then says that the service
//! has to be connected again. That is taken back when the new one still comes.
//!
//! Versions are told apart by when the person signed in and how often that sign-in was renewed.
//! A computer with a newer one than the account hands it over. Signing out is written as
//! such: something that is merely missing in the account signs nobody out.
//!
//! While nobody has Jake, as with Stay on and his computer off, a computer that waits renews on an
//! errand ([`super::house`]): under the same rules, and without him.
//!
//! What `gh` itself is signed in with is not Noyce's, and is never read here.

use super::account::{follow, new_id};
use super::house::{House, house};
use crate::connections::{
    BrokerError, ConnError, Connection, Endpoints, Provider, Tokens, connection, delete_tokens,
    load_tokens, needs_sign_in, refresh_lock, renew_post, renewal_waits, save_tokens,
    set_connection, sync_gh, tokens_from,
};
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::{Arc, LazyLock};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

pub(crate) use super::house::Standing;

/// The profile pref with what was signed out here and is not told yet.
const OUT_SCOPE: &str = "connections_out";
/// How often the new version is written before it is left for the next look.
const TRIES: u32 = 3;
/// What was left for the computer that has him is left again after so many minutes when nothing
/// came of it: that one may have stopped right after it took the message.
const LEFT_AGAIN: i64 = 60;
/// How many minutes the others wait for a computer that was cut off while it renewed.
const WAITS: i64 = 10;

/// What the sign-ins need of the account.
pub(crate) trait Account: Send + Sync {
    fn standing(&self) -> Standing;
    /// An item, opened, as far as this computer has heard. After `write` it is what was written.
    fn read(&self, name: &str) -> Option<Value>;
    /// Writes an item. `Ok` only once the account has it, under the epoch of this computer.
    fn write<'a>(&'a self, name: &'a str, value: Value) -> BoxFuture<'a, Result<(), String>>;
    /// This computer's id among his.
    fn me(&self) -> String;
    /// What this computer keeps for the account under a name, sealed, until the account has it.
    fn safe<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Option<Value>>;
    /// Keeps it, or with `None` no longer.
    fn keep_safe<'a>(
        &'a self,
        name: &'a str,
        value: Option<Value>,
    ) -> BoxFuture<'a, Result<(), String>>;
    /// Leaves something for the computer that has him, which gives it to [`asked`].
    fn leave(&self, request: Value) -> BoxFuture<'_, Result<(), String>>;
    /// Ends when an item under `connection/` or the standing changed. May be dropped while waiting.
    fn changed(&self) -> BoxFuture<'_, ()>;
    /// While nobody has him: does this with the account of a computer that has.
    fn errand(&self, work: Work) -> BoxFuture<'_, ()> {
        drop(work);
        Box::pin(async {})
    }
}

/// Something short to do in the account.
pub(crate) type Work = Box<dyn FnOnce(Arc<dyn Account>) -> BoxFuture<'static, ()> + Send>;

/// This computer's account. Without a house Noyce has just started.
pub(super) struct Live(pub Option<Arc<House>>);

impl Live {
    fn house(&self) -> Result<&Arc<House>, String> {
        let house = self.0.as_ref();
        house.ok_or_else(|| "Noyce has just started. Try again in a moment.".to_owned())
    }
}

impl Account for Live {
    fn standing(&self) -> Standing {
        match &self.0 {
            None => Standing::Unknown,
            Some(house) if house.is_cut_off_alone() => Standing::Alone,
            Some(house) => house.standing(),
        }
    }

    fn read(&self, name: &str) -> Option<Value> {
        self.0.as_ref()?.account.read(name)
    }

    fn write<'a>(&'a self, name: &'a str, value: Value) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move { self.house()?.write(name, value).await })
    }

    fn me(&self) -> String {
        let seat = self.0.as_ref().and_then(|it| it.seat());
        seat.map(|it| it.me.clone()).unwrap_or_default()
    }

    fn safe<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Option<Value>> {
        Box::pin(async move {
            let house = self.0.as_ref()?;
            let seat = house.seat()?;
            house.account.safe(&seat, name).await
        })
    }

    fn keep_safe<'a>(
        &'a self,
        name: &'a str,
        value: Option<Value>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let house = self.house()?;
            let seat = house.seat().ok_or("This computer is not one of Jake's.")?;
            house.account.keep_safe(&seat, name, value.as_ref()).await
        })
    }

    fn leave(&self, request: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let content = json!({"kind": "do", "request": request});
            self.house()?.leave(&new_id()?, content).await
        })
    }

    fn changed(&self) -> BoxFuture<'_, ()> {
        static NEWS: LazyLock<Arc<Notify>> = LazyLock::new(|| follow("connection/"));
        Box::pin(NEWS.notified())
    }

    fn errand(&self, work: Work) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            if let Some(house) = &self.0 {
                house.errand(work).await;
            }
        })
    }
}

/// The account the sign-ins of `profile` are shared through. Other profiles keep theirs here.
pub(crate) fn account(profile: &str) -> Option<Arc<dyn Account>> {
    #[cfg(test)]
    if let Some(stand_in) = tests::stand_in(profile) {
        return Some(stand_in);
    }
    if cfg!(test) || profile != DEFAULT_PROFILE_ID {
        return None;
    }
    Some(Arc::new(Live(house().cloned())))
}

/// Ends when there is something to look at in the account.
pub(crate) async fn changed() {
    match account(DEFAULT_PROFILE_ID) {
        Some(account) => account.changed().await,
        None => std::future::pending().await,
    }
}

/// A sign-in as the account has it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct SignIn {
    record: Connection,
    tokens: Tokens,
    /// A computer renews it. Left behind, the renewal token may be used up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    renewing: Option<Renewing>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Renewing {
    at: DateTime<Utc>,
    /// Only this one can have what the service answered.
    by: String,
}

/// A renewed sign-in that is only on this computer.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Fresh {
    it: SignIn,
    /// When it was last left for the computer that has him.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    left: Option<DateTime<Utc>>,
}

/// The person signed out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Out {
    account: String,
    at: DateTime<Utc>,
    /// Only here: when it was left for the computer that has him.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    told: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
enum Kept {
    Out { signed_out: Out },
    In(Box<SignIn>),
}

/// The same two, without the tokens, which are only read when they are needed.
#[derive(Clone, Copy)]
enum Has<'a> {
    Out(&'a Out),
    In(&'a Connection),
}

impl Kept {
    fn has(&self) -> Has<'_> {
        match self {
            Self::Out { signed_out } => Has::Out(signed_out),
            Self::In(it) => Has::In(&it.record),
        }
    }
}

fn item(provider: Provider) -> String {
    format!("connection/{}", provider.id())
}

/// What the account has. One that a later Noyce wrote is left alone.
fn kept(account: &dyn Account, provider: Provider) -> Result<Option<Kept>, String> {
    let Some(value) = account.read(&item(provider)) else {
        return Ok(None);
    };
    let it = serde_json::from_value(value).map_err(|_| {
        format!(
            "The {} sign-in was saved by a newer Noyce. Update this one.",
            provider.name()
        )
    })?;
    Ok(Some(it))
}

fn signed_in_at(record: &Connection) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(&record.connected_at)
        .map_or(DateTime::UNIX_EPOCH, |it| it.to_utc())
}

fn version(record: &Connection) -> (DateTime<Utc>, u32) {
    (signed_in_at(record), record.renewals)
}

/// Whether a sign-in of this computer is, or is to be, the shared one.
fn belongs(mine: &Connection, theirs: &str) -> bool {
    mine.shared || mine.account.id == theirs
}

/// Whether what a computer has takes the place of what the account has.
fn replaces(new: Has<'_>, old: Option<Has<'_>>) -> bool {
    match (new, old) {
        (Has::In(new), _) if new.status != "ok" => false,
        (Has::In(_), None) => true,
        (Has::In(new), Some(Has::Out(old))) => signed_in_at(new) > old.at,
        (Has::In(new), Some(Has::In(old))) => {
            belongs(new, &old.account.id) && version(new) > version(old)
        }
        (Has::Out(new), Some(Has::In(old))) => {
            new.account == old.account.id && new.at >= signed_in_at(old)
        }
        (Has::Out(_), None | Some(Has::Out(_))) => false,
    }
}

fn is_within(at: DateTime<Utc>, minutes: i64) -> bool {
    // A clock that was put back does not make it wait longer.
    (Utc::now() - at).abs() < chrono::Duration::minutes(minutes)
}

fn is_lately(left: Option<DateTime<Utc>>) -> bool {
    left.is_some_and(|it| is_within(it, LEFT_AGAIN))
}

/// The renewed sign-in that is only here, while it is newer than what the account has.
async fn fresh(account: &dyn Account, provider: Provider, there: Option<&Kept>) -> Option<Fresh> {
    let fresh = only_here(account, provider).await?;
    replaces(Has::In(&fresh.it.record), there.map(Kept::has)).then_some(fresh)
}

/// What is kept for the account, if it can be opened.
async fn only_here(account: &dyn Account, provider: Provider) -> Option<Fresh> {
    serde_json::from_value(account.safe(&item(provider)).await?).ok()
}

/// First what the account does not have yet. Answers whether that waits with another computer.
async fn hand_over(
    account: &dyn Account,
    provider: Provider,
    there: Option<&Kept>,
) -> Result<bool, String> {
    let name = item(provider);
    // One that cannot be opened now may be all there is, so it stays.
    let Some(mut fresh) = only_here(account, provider).await else {
        return Ok(false);
    };
    if !replaces(Has::In(&fresh.it.record), there.map(Kept::has)) {
        // The account has it, or something newer.
        account.keep_safe(&name, None).await?;
        return Ok(false);
    }
    if account.standing() != Standing::Standby {
        write(account, provider, fresh.it).await?;
        account.keep_safe(&name, None).await?;
        return Ok(false);
    }
    if !is_lately(fresh.left) {
        let it = Kept::In(Box::new(fresh.it.clone()));
        account.leave(request(provider, &it)).await?;
        fresh.left = Some(Utc::now());
        account.keep_safe(&name, Some(json!(fresh))).await?;
    }
    Ok(true)
}

/// The record without what is only about this computer.
fn plain(record: &Connection) -> Connection {
    Connection {
        shared: false,
        offered: None,
        ..record.clone()
    }
}

fn load_out(db: &Database, profile: &str, provider: Provider) -> Option<Out> {
    let all = db.get_profile_pref(profile, OUT_SCOPE).ok()??;
    let mut all: Value = serde_json::from_str(&all).ok()?;
    serde_json::from_value(all[provider.id()].take()).ok()
}

fn save_out(
    db: &Database,
    profile: &str,
    provider: Provider,
    out: Option<&Out>,
) -> Result<(), String> {
    let all = db.get_profile_pref(profile, OUT_SCOPE);
    let all = all.map_err(|error| error.to_string())?;
    let mut all: serde_json::Map<String, Value> = all
        .and_then(|it| serde_json::from_str(&it).ok())
        .unwrap_or_default();
    match out {
        Some(out) => all.insert(provider.id().to_owned(), json!(out)),
        None => all.remove(provider.id()),
    };
    db.set_profile_pref(profile, OUT_SCOPE, &Value::Object(all).to_string())
        .map_err(|error| error.to_string())
}

/// Makes this computer and the account agree on one service. The caller holds its
/// [`refresh_lock`].
pub(crate) async fn settle(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
) -> Result<(), String> {
    let standing = account.standing();
    match standing {
        Standing::Off => return Ok(()),
        Standing::Unknown => return Err("The account has not answered yet.".to_owned()),
        Standing::Standby | Standing::Holder | Standing::Alone => {}
    }
    let mut there = kept(account, provider)?;
    let has = there.as_ref().map(Kept::has);
    let (here, out) = {
        let db = db.lock().await;
        (
            connection(&db, profile, provider),
            load_out(&db, profile, provider),
        )
    };
    if let Some(mut out) = out {
        if !replaces(Has::Out(&out), has) {
            save_out(&*db.lock().await, profile, provider, None)?;
        } else if standing != Standing::Standby {
            let gone = Kept::Out { signed_out: out };
            account.write(&item(provider), json!(gone)).await?;
            return save_out(&*db.lock().await, profile, provider, None);
        } else {
            // What waits with the other computer does not come back here meanwhile.
            if !is_lately(out.told) {
                let gone = Kept::Out {
                    signed_out: out.clone(),
                };
                account.leave(request(provider, &gone)).await?;
                out.told = Some(Utc::now());
                save_out(&*db.lock().await, profile, provider, Some(&out))?;
            }
            return Ok(());
        }
    }
    if hand_over(account, provider, there.as_ref()).await? {
        return Ok(());
    }
    there = kept(account, provider)?;
    let has = there.as_ref().map(Kept::has);
    let Some(mut here) = here else {
        return match there {
            Some(Kept::In(it)) => take(db, profile, provider, Some(*it)).await,
            _ => Ok(()),
        };
    };
    if replaces(Has::In(&here), has) {
        let standby = standing == Standing::Standby;
        if standby && is_lately(here.offered) {
            return Ok(());
        }
        let tokens = load_tokens(profile, provider).map_err(|error| error.to_string())?;
        let mine = SignIn {
            record: Connection {
                offered: None,
                ..here.clone()
            },
            tokens: tokens.ok_or("The sign-in is missing from the system keychain.")?,
            renewing: None,
        };
        if standby {
            let mine = Kept::In(Box::new(mine));
            account.leave(request(provider, &mine)).await?;
            here.offered = Some(Utc::now());
        } else {
            write(account, provider, mine).await?;
            here.offered = None;
        }
        here.shared = true;
        return set_connection(&*db.lock().await, profile, provider, Some(here))
            .map_err(|error| error.to_string());
    }
    match there {
        Some(Kept::Out { signed_out })
            if belongs(&here, &signed_out.account) && signed_in_at(&here) <= signed_out.at =>
        {
            take(db, profile, provider, None).await
        }
        Some(Kept::In(it))
            if belongs(&here, &it.record.account.id)
                && (version(&it.record) >= version(&here) || here.status != "ok")
                && (!here.shared || plain(&here) != it.record) =>
        {
            take(db, profile, provider, Some(*it)).await
        }
        _ => Ok(()),
    }
}

/// [`settle`] for who goes on with what is here when it does not work. It is tried again.
pub(crate) async fn settle_quietly(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
) {
    if let Err(why) = settle(db, account, profile, provider).await {
        tracing::debug!(provider = provider.id(), "shared sign-in: {why}");
    }
}

fn request(provider: Provider, value: &Kept) -> Value {
    json!({"type": "jake_sign_in", "provider": provider.id(), "value": value})
}

async fn write(account: &dyn Account, provider: Provider, it: SignIn) -> Result<(), String> {
    let it = SignIn {
        record: plain(&it.record),
        ..it
    };
    let value = json!(Kept::In(Box::new(it)));
    account.write(&item(provider), value).await
}

/// Puts the shared sign-in in place of what is here, or removes what is here.
async fn take(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    it: Option<SignIn>,
) -> Result<(), String> {
    let record = match it {
        Some(it) => {
            save_tokens(profile, provider, &it.tokens).map_err(|error| error.to_string())?;
            Some(Connection {
                shared: true,
                offered: None,
                ..it.record
            })
        }
        None => {
            delete_tokens(profile, provider)?;
            None
        }
    };
    set_connection(&*db.lock().await, profile, provider, record)
        .map_err(|error| error.to_string())?;
    sync_gh(db).await;
    crate::changes::notify(&["settings"], Vec::new());
    Ok(())
}

/// Hears of what changed in the account, tells what changed here, and renews what runs out
/// within `within` seconds or was left half renewed, if this is the computer that renews.
pub(crate) async fn look(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    endpoints: &Endpoints,
    within: i64,
) {
    let Some(account) = account(profile) else {
        return;
    };
    if round(db, &*account, profile, endpoints, within).await {
        let (db, profile, endpoints) = (Arc::clone(db), profile.to_owned(), endpoints.clone());
        let work: Work = Box::new(move |errand| {
            Box::pin(async move {
                round(&db, &*errand, &profile, &endpoints, within).await;
            })
        });
        account.errand(work).await;
    }
}

/// One look at every service. True when something is due that only the computer that has him may
/// do, and this is not the one.
async fn round(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    endpoints: &Endpoints,
    within: i64,
) -> bool {
    let mut waits = false;
    if account.standing() == Standing::Off {
        return waits;
    }
    for provider in Provider::ALL {
        let lock = refresh_lock(profile, provider);
        let _held = lock.lock().await;
        settle_quietly(db, account, profile, provider).await;
        let Ok(there) = kept(account, provider) else {
            continue;
        };
        let standing = account.standing();
        if standing == Standing::Standby {
            waits |= has_to_say(db, account, profile, provider, there.as_ref()).await;
        }
        let fresh = fresh(account, provider, there.as_ref()).await;
        let it = match (fresh, there) {
            // The account still has the one before it, whose renewal token is used up.
            (Some(fresh), _) => Box::new(fresh.it),
            (None, Some(Kept::In(it))) => it,
            _ => continue,
        };
        let soon = Utc::now().timestamp() + within;
        let runs_out = it.tokens.expires_at.is_some_and(|at| at <= soon);
        let ok = it.record.status == "ok";
        let due = match &it.renewing {
            // Also when the others have given it up: nobody else can say what became of it.
            Some(mark) if mark.by == account.me() => true,
            Some(mark) => ok && !is_within(mark.at, WAITS),
            None => ok && runs_out,
        };
        if !due {
            continue;
        }
        if !matches!(standing, Standing::Holder | Standing::Alone) {
            waits |= standing == Standing::Standby;
            continue;
        }
        let here = connection(&*db.lock().await, profile, provider)
            .filter(|here| here.shared && version(here) >= version(&it.record));
        let done = match (here, load_tokens(profile, provider)) {
            // A renewal that failed is asked for again after its wait, not at every look.
            (Some(_), Ok(Some(tokens))) if held_back(profile, provider, &tokens) => continue,
            // With the tokens here, which may be newer.
            (Some(record), Ok(Some(tokens))) => {
                renew_here(db, account, profile, provider, endpoints, record, tokens).await
            }
            _ if held_back(profile, provider, &it.tokens) => continue,
            // This computer has one of its own, and looks after the shared one all the same.
            _ => renew(db, account, profile, provider, endpoints, *it, false).await,
        };
        if let Err(error) = done {
            tracing::warn!(provider = provider.id(), "shared sign-in renewal: {error}");
        }
    }
    waits
}

/// Whether the renewal with these tokens failed a short while ago and is not asked for again yet.
fn held_back(profile: &str, provider: Provider, tokens: &Tokens) -> bool {
    let refresh = tokens.refresh.as_deref();
    refresh.is_some_and(|refresh| renewal_waits(profile, provider, refresh).is_some())
}

/// Whether a sign-in or sign-out of this computer is not in the account yet.
async fn has_to_say(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    there: Option<&Kept>,
) -> bool {
    if fresh(account, provider, there).await.is_some() {
        return true;
    }
    let db = db.lock().await;
    let has = there.map(Kept::has);
    let out = load_out(&db, profile, provider);
    let here = connection(&db, profile, provider);
    out.is_some_and(|it| replaces(Has::Out(&it), has))
        || here.is_some_and(|it| replaces(Has::In(&it), has))
}

/// Renews the shared sign-in this computer uses. The caller holds its [`refresh_lock`].
pub(crate) async fn renew_here(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
    record: Connection,
    tokens: Tokens,
) -> Result<Tokens, ConnError> {
    let standing = account.standing();
    if standing == Standing::Unknown {
        return Err(ConnError::Unavailable(format!(
            "Your computers share the {} sign-in through your Noyce account, and this one cannot reach it now. Settings > Jake shows why.",
            provider.name()
        )));
    }
    if !matches!(standing, Standing::Holder | Standing::Alone) {
        return Err(ConnError::Unavailable(format!(
            "The computer Jake is on renews the {} sign-in for all of your computers, and the new one has not arrived here yet. Try again in a moment.",
            provider.name()
        )));
    }
    let renewing = match kept(account, provider) {
        // A newer one here is what came of it.
        Ok(Some(Kept::In(it))) if version(&it.record) >= version(&record) => it.renewing,
        _ => None,
    };
    let it = SignIn {
        record,
        tokens,
        renewing,
    };
    renew(db, account, profile, provider, endpoints, it, true).await
}

async fn renew(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    endpoints: &Endpoints,
    mut it: SignIn,
    here: bool,
) -> Result<Tokens, ConnError> {
    let name = provider.name();
    let was_cut_off = it.renewing.is_some();
    let now = Utc::now();
    let me = account.me();
    if let Some(mark) = it.renewing.as_ref().filter(|it| it.by != me) {
        if is_within(mark.at, WAITS) {
            return Err(ConnError::Unavailable(format!(
                "Another of your computers was cut off while it renewed the {name} sign-in. Noyce waits a few minutes for it."
            )));
        }
        // The mark stays, so that computer can still find out.
        let why = format!(
            "Another of your computers was cut off while it renewed the {name} sign-in, and has not come back."
        );
        return Err(broken(db, account, profile, provider, it, here, why).await);
    }
    let Some(refresh) = it.tokens.refresh.clone() else {
        if it.tokens.expires_at.is_none_or(|at| at > now.timestamp()) {
            return Ok(it.tokens);
        }
        let why = format!("The {name} sign-in expired.");
        return Err(broken(db, account, profile, provider, it, here, why).await);
    };
    // A use of the sign-in comes here as well as the look every minute: neither asks the service
    // again before the wait after a failed renewal is over, and the mark is left as it is.
    if let Some(waits) = renewal_waits(profile, provider, &refresh) {
        return Err(ConnError::Unavailable(waits.message(provider)));
    }
    // From here on the token may be used up, and every computer can see that. One that no longer
    // has Jake is refused, and has used up nothing.
    it.renewing = Some(Renewing { at: now, by: me });
    if let Err(why) = write(account, provider, it.clone()).await {
        tracing::debug!(provider = provider.id(), "renewal not begun: {why}");
        if !here || account.standing() != Standing::Alone {
            return Err(ConnError::Unavailable(format!(
                "Noyce could not reach your account, so it has not renewed the {name} sign-in yet. It tries again by itself."
            )));
        }
    }
    match renew_post(endpoints, profile, provider, &refresh).await {
        Ok(reply) => {
            let now = Utc::now();
            it.tokens = tokens_from(&reply, now.timestamp(), Some(&it.tokens))?;
            it.renewing = None;
            it.record.renewals = it.record.renewals.saturating_add(1);
            it.record.refreshed_at = Some(now.to_rfc3339());
            it.record.expires_at = it.tokens.expires_at;
            "ok".clone_into(&mut it.record.status);
            it.record.last_error = None;
            // First where nothing can come between. The old one is used up, so this is all there is.
            let fresh = json!(Fresh {
                it: SignIn {
                    record: plain(&it.record),
                    ..it.clone()
                },
                left: None,
            });
            let name = item(provider);
            if let Err(why) = account.keep_safe(&name, Some(fresh)).await {
                tracing::warn!(provider = provider.id(), "the renewed sign-in: {why}");
            }
            let saved = if here {
                keep(db, profile, provider, &it).await
            } else {
                Ok(())
            };
            for again in 1..=TRIES {
                match write(account, provider, it.clone()).await {
                    Ok(()) => {
                        // What stays by mistake is seen to be old at the next look.
                        let _ = account.keep_safe(&name, None).await;
                        break;
                    }
                    Err(why) => tracing::warn!(
                        provider = provider.id(),
                        "the renewed sign-in is not in the account yet: {why}"
                    ),
                }
                if again < TRIES {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
            saved.map(|()| it.tokens)
        }
        Err(BrokerError::Rejected { code, message }) if code == "invalid_grant" => {
            let why = if was_cut_off {
                format!("Renewing the {name} sign-in was cut off before the new one was saved.")
            } else {
                message
            };
            it.renewing = None;
            Err(broken(db, account, profile, provider, it, here, why).await)
        }
        // It may have been renewed all the same, so the mark stays.
        Err(error) => Err(ConnError::Unavailable(error.message(provider))),
    }
}

async fn keep(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    provider: Provider,
    it: &SignIn,
) -> Result<(), ConnError> {
    save_tokens(profile, provider, &it.tokens)?;
    let record = Connection {
        shared: true,
        offered: None,
        ..it.record.clone()
    };
    set_connection(&*db.lock().await, profile, provider, Some(record))
}

/// The person has to connect it again, and every computer says so.
async fn broken(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    mut it: SignIn,
    here: bool,
    why: String,
) -> ConnError {
    "needs_sign_in".clone_into(&mut it.record.status);
    it.record.last_error = Some(why.clone());
    if here && let Err(error) = keep(db, profile, provider, &it).await {
        tracing::warn!(provider = provider.id(), "{error}");
    }
    if let Err(error) = write(account, provider, it).await {
        tracing::debug!(provider = provider.id(), "shared sign-in: {error}");
    }
    crate::changes::notify(&["settings"], Vec::new());
    needs_sign_in(provider, Some(&why))
}

/// Before a new sign-in is saved here: whether it is for all of the person's computers. It is,
/// unless this computer had one of its own.
pub(crate) fn before_sign_in(
    db: &Database,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    new: &mut Connection,
) {
    if account.standing() == Standing::Off {
        return;
    }
    let old = connection(db, profile, provider);
    new.shared = old.as_ref().is_none_or(|old| old.shared);
    // Later than the one before it, whatever the clock says.
    let there = kept(account, provider).ok().flatten();
    let there = there.as_ref().map(|it| match it.has() {
        Has::Out(it) => it.at,
        Has::In(it) => signed_in_at(it),
    });
    let before = old.as_ref().map(signed_in_at).max(there);
    if let Some(before) = before.filter(|it| *it >= signed_in_at(new)) {
        new.connected_at = (before + chrono::Duration::milliseconds(1)).to_rfc3339();
    }
    if let Err(why) = save_out(db, profile, provider, None) {
        tracing::warn!(provider = provider.id(), "shared sign-in: {why}");
    }
}

/// After `record` was removed here: withdraws it on every computer, and tells the person.
pub(crate) async fn signed_out(
    db: &Arc<Mutex<Database>>,
    account: &dyn Account,
    profile: &str,
    provider: Provider,
    record: &Connection,
) -> Option<String> {
    if account.standing() == Standing::Off {
        return None;
    }
    let name = provider.name();
    let told = if record.shared {
        let out = Out {
            account: record.account.id.clone(),
            at: Utc::now().max(signed_in_at(record)),
            told: None,
        };
        let saved = save_out(&*db.lock().await, profile, provider, Some(&out));
        match saved {
            Ok(()) => settle(db, account, profile, provider).await,
            Err(why) => Err(why),
        }
    } else {
        settle_quietly(db, account, profile, provider).await;
        Ok(())
    };
    if let Some(now) = connection(&*db.lock().await, profile, provider) {
        return Some(format!(
            "Signed out of {name} as {}. This computer now uses the sign-in your computers share, {}.",
            record.account.login, now.account.login
        ));
    }
    match told {
        Ok(()) if !record.shared || account.standing() == Standing::Alone => None,
        Ok(()) => Some(format!(
            "Signed out of {name} on all your computers. One that is off signs out when it is back."
        )),
        Err(why) => {
            tracing::debug!(provider = provider.id(), "shared sign-in: {why}");
            Some(format!(
                "Signed out of {name} here. Your other computers have not heard of it yet: Noyce tells them once your account can be reached."
            ))
        }
    }
}

/// What another computer left for the one that has him (`jake_sign_in`): a new sign-in, or that
/// the person signed out. The same one twice, or one that is old by now, changes nothing.
pub(crate) async fn asked(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    request: &Value,
) -> Result<(), String> {
    let provider = request["provider"].as_str().and_then(Provider::parse);
    let provider = provider.ok_or("Noyce does not know that service.")?;
    let new: Kept = serde_json::from_value(request["value"].clone())
        .map_err(|_| "That sign-in could not be read.".to_owned())?;
    let account = account(profile).ok_or("That profile is not shared.")?;
    let lock = refresh_lock(profile, provider);
    let _held = lock.lock().await;
    if !matches!(account.standing(), Standing::Holder | Standing::Alone) {
        return Err("Jake is on another computer by now.".to_owned());
    }
    // What this computer still has to say comes first.
    settle_quietly(db, &*account, profile, provider).await;
    let there = kept(&*account, provider)?;
    if replaces(new.has(), there.as_ref().map(Kept::has)) {
        match new {
            Kept::In(it) => write(&*account, provider, *it).await?,
            Kept::Out { .. } => account.write(&item(provider), json!(new)).await?,
        }
        settle_quietly(db, &*account, profile, provider).await;
    }
    Ok(())
}

/// This computer is no longer in the account. When it was the only one the sign-ins stay, as its
/// own; otherwise they are the others', and go.
pub(crate) async fn left(
    db: &Arc<Mutex<Database>>,
    profile: &str,
    stay: bool,
) -> Result<(), String> {
    for provider in Provider::ALL {
        let lock = refresh_lock(profile, provider);
        let _held = lock.lock().await;
        save_out(&*db.lock().await, profile, provider, None)?;
        let here = connection(&*db.lock().await, profile, provider);
        let Some(record) = here.filter(|it| it.shared) else {
            continue;
        };
        if stay {
            let own = Some(plain(&record));
            set_connection(&*db.lock().await, profile, provider, own)
                .map_err(|error| error.to_string())?;
        } else {
            take(db, profile, provider, None).await?;
        }
    }
    Ok(())
}

#[cfg(test)]
pub(super) use tests::register;

#[cfg(test)]
mod tests {
    use super::Account;
    use std::collections::HashMap;
    use std::sync::{Arc, LazyLock, Mutex};

    type All = Mutex<HashMap<String, Arc<dyn Account>>>;
    static STAND_INS: LazyLock<All> = LazyLock::new(All::default);

    /// Each computer of a test has a profile of its own, because tests share one secret store.
    pub(in crate::jake) fn register(profile: &str, account: Arc<dyn Account>) {
        STAND_INS
            .lock()
            .unwrap()
            .insert(profile.to_owned(), account);
    }

    pub(super) fn stand_in(profile: &str) -> Option<Arc<dyn Account>> {
        STAND_INS.lock().unwrap().get(profile).cloned()
    }
}
