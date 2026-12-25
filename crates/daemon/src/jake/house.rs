//! Which computer Jake lives on. The account's database keeps the time and gives the epoch
//! (`supabase/migrations/20261226010000_jake_home.sql`), `noyce_core::jake::home` has the rules,
//! and this follows them.
//!
//! - Without an account, before a device has Jake's key, or while the account has no storage for
//!   him, he lives on this computer and nothing here asks anybody anything ([`Role::Off`]).
//! - As the only computer it has him for good. It asks nothing on its own; only when a phone or
//!   browser also has his key does it look every half minute whether something waits.
//! - With several, the one that has him says so every ten seconds, and the others ask every three.
//!
//! Two tasks: [`House::tick`] asks who has him, and never waits for the other one;
//! [`House::carry`] reads, writes, takes in what waits and hands him over.

use super::account::{Account, Mark, Seated, Storage, Told, Trouble, at_home};
use crate::automation::store;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::home::{Epoch, Freed, LEASE, LOOK, RENEW, Turn, may_take, turn};
use noyce_core::jake::vault::MAX_MESSAGE;
use noyce_core::jake::{JakeMachine, JakeSettings};
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

/// How often the only computer looks for what a phone left, in seconds.
const ROUND: i64 = 30;
/// How often an account without storage for him is asked again.
const NOT_THERE: i64 = 3_600;
/// A computer that just joined waits this long before it takes him from one that says nothing:
/// that one may not have heard yet that it is not alone any more.
const JOINED: i64 = ROUND + 15;
/// After he was given back for sleep or at the end, this computer does not take him this long.
const RESTS: i64 = 20;
/// A better computer asks again for him after this long.
const WISH_AGAIN: i64 = 600;
/// Changes nobody announced are looked for this often.
const LOOK_HERE: i64 = 10;
/// More than this many to write, and the settings show how far it is.
const MANY: usize = 50;
/// How long the last changes may take when this computer stops.
const LAST_WORDS: Duration = Duration::from_secs(3);

/// A time that neither a changed clock nor sleep makes younger than it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Moment {
    /// By the clock, which can be changed.
    pub at: DateTime<Utc>,
    /// Since Noyce was started. It may stand still while the computer sleeps.
    pub up: Duration,
}

impl Moment {
    /// Time that passed until `now`, sleep included.
    fn passed(self, now: Self) -> chrono::Duration {
        self.steady(now).max(now.at - self.at)
    }

    /// Time this computer was awake until `now`: what is waited for does not come in sleep.
    fn waited(self, now: Self) -> chrono::Duration {
        self.steady(now)
            .min((now.at - self.at).max(chrono::Duration::zero()))
    }

    fn steady(self, now: Self) -> chrono::Duration {
        let passed = now.up.saturating_sub(self.up);
        chrono::Duration::from_std(passed).unwrap_or(chrono::Duration::MAX)
    }
}

/// What this computer is to Jake's key.
pub(super) enum Seat {
    /// Nobody is signed in here. `others` when he could live on other computers.
    SignedOut { others: bool },
    /// Signed in, without his key.
    Without,
    /// The person took this computer out of his devices.
    Removed,
    /// It cannot follow to his newest key.
    Cannot { others: bool },
    In(Arc<Seated>),
}

/// What the house needs of the rest of Noyce.
pub(super) trait World: Send + Sync {
    fn now(&self) -> Moment;
    fn seat(&self) -> Seat;
    /// Looks at once for a new key or a new list of devices.
    fn follow_key(&self);
    /// This computer had a copy of a Jake who lived on another one, from before he was in the
    /// account.
    fn is_copy(&self) -> bool;
    /// That copy is one no longer.
    fn no_copy(&self);
    /// Sets up his key when he has none in this account. Asked rarely.
    fn set_up(&self) -> BoxFuture<'_, ()>;
    /// Whether he is between two things.
    fn idle(&self) -> BoxFuture<'_, bool>;
    /// He is about to begin here. `first`: he just moved into the account.
    fn arrive(&self, first: bool) -> BoxFuture<'_, ()>;
    /// Saves the work of his tasks and gives it to `to`, or to every computer that answers.
    fn pack<'a>(&'a self, to: Option<&'a str>) -> BoxFuture<'a, Result<(), String>>;
    /// A message the person left for him.
    fn say<'a>(&'a self, message: &'a Value) -> BoxFuture<'a, Result<(), String>>;
    /// A request one of his devices left for him.
    fn ask<'a>(&'a self, from: &'a str, request: Value) -> BoxFuture<'a, ()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Role {
    /// As without an account: he is here.
    #[default]
    Off,
    /// He lives on another computer, and this one cannot follow him now.
    Away,
    /// In the account, which has not answered yet.
    Unknown,
    /// Another computer has him, or will.
    Standby,
    /// It has him and reads what the last one wrote.
    Arriving,
    Holder,
}

/// What this computer is to the account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// Not signed in, not approved, or the storage is not there: all is as without an account.
    Off,
    /// In the account, but it is not known who has him, or not everything was read yet. Also a
    /// computer that had him and is signed out while he lives on others.
    Unknown,
    /// Another computer has him.
    Standby,
    /// He is here, and other computers may take over.
    Holder,
    /// He is here, and this is the only computer.
    Alone,
}

#[derive(Default)]
struct State {
    role: Role,
    seat: Option<Arc<Seated>>,
    /// No other computer can have him.
    alone: bool,
    epoch: Option<Epoch>,
    /// When the last word that was answered was sent.
    renewed: Option<Moment>,
    /// When the account was asked last, and whether it answered.
    asked: Option<Moment>,
    failed: bool,
    /// The account has no storage for him.
    missing: bool,
    told: Told,
    /// Since when he was seen free, and how that came.
    free: Option<(Freed, Moment)>,
    /// Since when this computer is one of his.
    joined: Option<Moment>,
    /// A better computer is there and wants him.
    wanted: Option<String>,
    /// This computer asked for him, at which epoch and when.
    wished: Option<(i64, Moment)>,
    rests: Option<Moment>,
    ticked: Option<Moment>,
    /// Being given back.
    leaving: bool,
    /// The person has to say which Jake they keep.
    choose: bool,
    /// What he ran here has to end, though he may be here again.
    ends: bool,
    /// The person's order, and whether he stays on the first.
    order: Vec<JakeMachine>,
    stay: bool,
    trouble: Option<String>,
    /// How many items were written of how many, while there are many.
    progress: Option<(usize, usize)>,
    /// Something of his changed here.
    changed: bool,
    looked: Option<Moment>,
    /// Something waits here for the computer that has him.
    sends: bool,
    /// Nothing is read or written until then, and how often it failed.
    pause: Option<(Moment, i64)>,
    failures: u32,
}

impl State {
    fn turn(&self, now: Moment) -> Turn {
        match self.renewed {
            _ if self.alone => Turn::Go,
            Some(at) => turn(now.at - at.passed(now), now.at),
            None => Turn::Stop,
        }
    }

    fn here(&self, now: Moment) -> bool {
        match self.role {
            Role::Off => true,
            // Nobody else can have him, so he also works without a connection.
            Role::Unknown => self.alone,
            Role::Holder => !self.leaving && self.turn(now) == Turn::Go,
            Role::Away | Role::Standby | Role::Arriving => false,
        }
    }

    /// Not here any more.
    fn lose(&mut self) {
        if matches!(self.role, Role::Holder | Role::Arriving) {
            self.role = Role::Standby;
        }
        self.epoch = None;
        self.renewed = None;
        self.wanted = None;
        self.free = None;
        self.progress = None;
        self.leaving = false;
        self.told.holder = None;
    }

    fn holds(&self) -> Option<(Arc<Seated>, i64)> {
        let seat = self.seat.clone()?;
        Some((seat, self.epoch.as_ref()?.number()))
    }

    fn is_due(&self, now: Moment) -> bool {
        let Some(asked) = self.asked else {
            return true;
        };
        let every = match self.role {
            _ if self.missing => NOT_THERE,
            Role::Off | Role::Away => ROUND,
            Role::Unknown if self.alone => ROUND,
            Role::Unknown | Role::Standby => LOOK,
            Role::Arriving | Role::Holder if self.alone => {
                // Only a device with his key can leave something or let another one in.
                let others = self.seat.as_ref().is_some_and(|it| it.devices.len() > 1);
                if !others {
                    return false;
                }
                ROUND
            }
            Role::Arriving | Role::Holder if self.failed => LOOK,
            Role::Arriving | Role::Holder => RENEW,
        };
        asked.waited(now).num_seconds() >= every
    }
}

/// Jake's place among the person's computers.
pub(crate) struct House {
    db: Arc<Mutex<Database>>,
    pub(super) account: Account,
    world: Arc<dyn World>,
    state: StdMutex<State>,
    /// Something to do at once.
    pub(super) wake: Notify,
    /// Who has him changes hands: nothing is read or written meanwhile.
    moving: Mutex<()>,
}

/// Said when nobody can be asked who has him.
const UNREACHED: &str = "Noyce cannot ask which computer Jake is on. Check the connection.";
const SIGNED_OUT: &str =
    "Jake is on your other computers. Sign in to Noyce here to go on with him.";
const LEFT_BEHIND: &str =
    "Jake got a new key that did not reach this computer. Settings > Jake shows how to add it again.";
const COPY: &str = "Jake lives in your account now. Add this computer in Settings > Jake to go on with him here.";
const OLDER: &str = "Your account answered with an older state of Jake than this computer has seen. Nothing was changed here.";
const WRONG: &str = "Something of Jake's in your account was not written by one of your devices. This computer kept what it had.";
const NEWER: &str =
    "A newer Noyce wrote something of Jake's that this one cannot read. Update Noyce here.";

impl House {
    pub(super) async fn new(
        db: Arc<Mutex<Database>>,
        storage: Arc<dyn Storage>,
        world: Arc<dyn World>,
    ) -> Result<Self, String> {
        let account = Account::new(db.clone(), storage);
        account.load().await?;
        let sends = account.is_leaving().await;
        Ok(Self {
            db,
            account,
            world,
            state: StdMutex::new(State {
                // Not a Jake without an account before the first look says so.
                role: Role::Unknown,
                alone: false,
                changed: true,
                sends,
                ..State::default()
            }),
            wake: Notify::new(),
            moving: Mutex::const_new(()),
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn here(&self) -> bool {
        self.state().here(self.world.now())
    }

    pub(super) fn standing(&self) -> Standing {
        let state = self.state();
        match state.role {
            Role::Off => Standing::Off,
            Role::Away | Role::Unknown | Role::Arriving => Standing::Unknown,
            Role::Standby => Standing::Standby,
            Role::Holder if state.alone => Standing::Alone,
            Role::Holder if state.here(self.world.now()) => Standing::Holder,
            Role::Holder => Standing::Unknown,
        }
    }

    pub(super) fn alone(&self) -> bool {
        let state = self.state();
        state.role == Role::Off || state.role != Role::Away && state.alone
    }

    pub(super) fn may_begin(&self) -> bool {
        let state = self.state();
        state.here(self.world.now()) && state.wanted.is_none()
    }

    pub(super) fn must_end(&self) -> bool {
        let mut state = self.state();
        match state.role {
            Role::Off => std::mem::take(&mut state.ends),
            Role::Away | Role::Standby => true,
            Role::Unknown | Role::Arriving => false,
            Role::Holder => state.turn(self.world.now()) == Turn::Stop,
        }
    }

    /// The first computer that takes him when the one that has him stops.
    pub(super) fn next_in_line(&self) -> bool {
        let state = self.state();
        let Some(seat) = state.seat.as_ref().filter(|_| state.role == Role::Standby) else {
            return false;
        };
        let on = state.told.holder.as_deref();
        let mut order = state.order.iter();
        if state.stay {
            return order.next().is_some_and(|it| it.id == seat.me);
        }
        order
            .find(|it| Some(it.id.as_str()) != on)
            .is_some_and(|it| it.id == seat.me)
    }

    /// This computer's id among his others. Empty when there are none.
    pub(super) fn own_id(&self) -> String {
        let state = self.state();
        let several = !state.alone && !matches!(state.role, Role::Off | Role::Away);
        let seat = state.seat.as_ref().filter(|_| several);
        seat.map(|it| it.me.clone()).unwrap_or_default()
    }

    /// The seat of this computer while it is one of his.
    pub(super) fn seat(&self) -> Option<Arc<Seated>> {
        let state = self.state();
        let in_it = !matches!(state.role, Role::Off | Role::Away);
        state.seat.clone().filter(|_| in_it)
    }

    /// Who has him, when it is another computer, and what is wrong when nobody knows.
    pub(super) fn elsewhere(&self) -> (Option<JakeMachine>, Option<String>) {
        let state = self.state();
        let me = state.seat.as_ref().map(|it| it.me.as_str());
        let on = state.told.holder.as_deref().filter(|it| Some(*it) != me);
        let on = on.and_then(|on| state.order.iter().find(|it| it.id == on));
        (on.cloned(), state.trouble.clone())
    }

    /// What the settings show: `me`, `on`, `arriving`, `list`, `trouble`, and what the person has
    /// to do or may want to know.
    pub(super) fn shown(&self) -> Value {
        let state = self.state();
        let me = state.seat.as_ref().map(|it| it.me.clone());
        let on = match state.role {
            Role::Holder | Role::Arriving => me.clone(),
            _ => state.told.holder.clone(),
        };
        let progress = state
            .progress
            .map(|(done, of)| json!({"done": done, "of": of}));
        json!({
            "account": !matches!(state.role, Role::Off) || state.choose,
            "choose": state.choose,
            "progress": progress,
            "me": me,
            "on": on,
            "arriving": state.role == Role::Arriving,
            "list": state.order,
            "trouble": state.trouble,
        })
    }

    /// Something of his changed here.
    pub(super) fn touched(&self) {
        self.state().changed = true;
    }

    /// Looks at who has him, when it is time to. Called every second.
    pub(super) async fn tick(&self) {
        let now = self.world.now();
        let seat = match self.world.seat() {
            Seat::In(seat) => seat,
            other => return self.apart(other, now).await,
        };
        if let Err(error) = self.sit(&seat, now).await {
            tracing::warn!("Jake's place in the account could not be read: {error}");
            return;
        }
        let (epoch, alone) = {
            let mut state = self.state();
            if !state.is_due(now) {
                return;
            }
            state.asked = Some(now);
            (state.epoch.as_ref().map(Epoch::number), state.alone)
        };
        let answer = match epoch {
            Some(epoch) if !alone => self.account.beat(&seat, epoch).await,
            _ => self.account.home(&seat).await,
        };
        let before = self.shown();
        match answer {
            Ok(told) => self.heard(&seat, now, told).await,
            Err(why) => self.refused(&why, now),
        }
        self.show(&before);
    }

    fn show(&self, before: &Value) {
        if self.shown() != *before {
            // Whoever follows something in the account also wants to know who has him.
            super::account::changed(&["connection/".to_owned(), "projects".to_owned()]);
            crate::changes::notify(&["jake"], Vec::new());
        }
    }

    /// This computer has his key: takes over what changed about that.
    async fn sit(&self, seat: &Arc<Seated>, now: Moment) -> Result<(), String> {
        let new = {
            let mut state = self.state();
            // Awake again, or a time nobody looked: what was known is old.
            let slept = state.ticked.is_some_and(|it| {
                it.passed(now) - it.waited(now) > chrono::Duration::seconds(5)
                    || it.passed(now) > chrono::Duration::seconds(LEASE)
            });
            state.ticked = Some(now);
            if slept {
                state.rests = None;
                state.pause = None;
                if state.role != Role::Holder || seat.devices.len() > 1 {
                    state.asked = None;
                }
            }
            let new = !state
                .seat
                .as_ref()
                .is_some_and(|it| Arc::ptr_eq(it, seat));
            new || matches!(state.role, Role::Away)
        };
        if !new {
            return Ok(());
        }
        let mark = self.account.mark();
        if mark.owner != seat.owner || !self.account.fits(seat).await {
            self.account.forget(&seat.owner, &seat.me).await?;
        }
        let alone = seat.alone();
        let me = seat.me.clone();
        self.account
            .set_mark(|mark| {
                mark.me = me;
                mark.others = !alone;
            })
            .await?;
        self.mirror(Some(seat)).await?;
        let mut state = self.state();
        if state.alone && !alone && state.role == Role::Holder {
            // From now on it has to say that it has him.
            state.renewed = Some(now);
        }
        if state.seat.is_none() && !self.account.mark().follows {
            state.joined = Some(now);
        }
        state.alone = alone;
        state.seat = Some(Arc::clone(seat));
        state.asked = None;
        if matches!(state.role, Role::Off | Role::Away) && !state.choose {
            state.role = Role::Unknown;
        }
        Ok(())
    }

    /// Keeps the list of computers in the settings the same as the list of his devices, in the
    /// person's order. Where other parts look for his computers, they find these.
    async fn mirror(&self, seat: Option<&Seated>) -> Result<(), String> {
        let there: Vec<JakeMachine> = seat.map(|it| it.computers().collect()).unwrap_or_default();
        let kept = store(&self.db, move |db| {
            let settings = db.jake_settings()?;
            let mut next = settings.clone();
            let known = |id: &str| there.iter().find(|it| it.id == id).cloned();
            next.machines = settings.machines.iter().filter_map(|it| known(&it.id)).collect();
            for it in there {
                if next.machines.iter().all(|known| known.id != it.id) {
                    next.machines.push(it);
                }
            }
            if next.machines.len() < 2 {
                next.machines.clear();
                next.stay = false;
            }
            if next != settings {
                db.jake_set_settings(&next)?;
            }
            Ok(next)
        })
        .await?;
        let mut state = self.state();
        state.order = kept.machines;
        state.stay = kept.stay;
        Ok(())
    }

    /// This computer is not one of his, or cannot be one now.
    async fn apart(&self, seat: Seat, now: Moment) {
        let mark = self.account.mark();
        let before = self.shown();
        let (role, trouble) = match seat {
            Seat::SignedOut { others: true } => (Role::Away, Some(SIGNED_OUT)),
            Seat::Cannot { others: true } => (Role::Away, Some(LEFT_BEHIND)),
            // One that was taken off, or left, forgets all that is his: he goes on elsewhere, and
            // two of him would remind twice and work on the same tickets.
            Seat::Removed | Seat::Without if mark.follows && mark.others => {
                let _one = self.moving.lock().await;
                self.state().role = Role::Away;
                let gone = async {
                    super::account::clear(&self.db).await?;
                    self.account.forget("", "").await
                };
                if let Err(error) = gone.await {
                    // Tried again with the next look.
                    tracing::warn!("Jake could not leave this computer: {error}");
                    return;
                }
                self.state().ends = true;
                (Role::Off, None)
            }
            _ if self.world.is_copy() => (Role::Away, Some(COPY)),
            _ => (Role::Off, None),
        };
        let new = {
            let mut state = self.state();
            let new = state.role != role || state.seat.is_some() || state.ticked.is_none();
            state.lose();
            state.role = role;
            state.seat = None;
            state.choose = false;
            state.trouble = trouble.map(str::to_owned);
            state.ticked = Some(now);
            if new {
                state.asked = None;
            }
            new
        };
        if role == Role::Off {
            let left = async {
                if new {
                    self.account.set_mark(|mark| mark.follows = false).await?;
                    self.mirror(None).await?;
                }
                Ok::<_, String>(())
            };
            if let Err(error) = left.await {
                tracing::warn!("{error}");
            }
            let due = {
                let mut state = self.state();
                let due = state
                    .asked
                    .is_none_or(|it| it.waited(now).num_seconds() >= NOT_THERE);
                if due {
                    state.asked = Some(now);
                }
                due
            };
            if due && matches!(seat, Seat::Without) && self.is_met().await {
                self.world.set_up().await;
            }
        }
        self.show(&before);
    }

    async fn is_met(&self) -> bool {
        let settings = store(&self.db, Database::jake_settings).await;
        settings.is_ok_and(|it| it.met)
    }

    /// Whether there is something here that the person would miss.
    async fn has_own(&self) -> bool {
        let rows = store(&self.db, |db| Ok((db.jake_settings()?.met, db.jake_rows()?))).await;
        rows.is_ok_and(|(met, rows)| {
            met && rows.iter().any(|(key, row)| {
                let theirs = key.starts_with("jake_message/") && row["about"].is_null();
                theirs
                    || ["jake_task/", "jake_list_item/", "jake_reminder/"]
                        .iter()
                        .any(|it| key.starts_with(it))
            })
        })
    }

    /// The account said who has him.
    async fn heard(&self, seat: &Seated, sent: Moment, told: Told) {
        let list = told.roster_version.unwrap_or_default();
        if told.generation != seat.ring.generation() || list > seat.roster_version {
            self.world.follow_key();
        }
        let mark = self.account.mark();
        let theirs = told.position > mark.position;
        if !mark.follows && !mark.mine {
            let choose = theirs && self.has_own().await;
            if choose || !theirs && told.position == 0 && !self.is_met().await {
                // The person says which one they keep, or there is no Jake yet at all.
                let mut state = self.state();
                state.role = Role::Off;
                state.choose = choose;
                state.trouble = None;
                state.missing = false;
                return;
            }
        }
        if told.position < mark.position && mark.version == env!("CARGO_PKG_VERSION") {
            self.state().trouble = Some(OLDER.to_owned());
            return;
        }
        let holds = told.holder.as_deref() == Some(&seat.me);
        let go = {
            let mut state = self.state();
            state.failed = false;
            state.missing = false;
            state.choose = false;
            if state.trouble.as_deref() == Some(UNREACHED) {
                state.trouble = None;
            }
            if state.role == Role::Off {
                state.role = Role::Unknown;
            }
            state.told = told.clone();
            match &state.epoch {
                Some(epoch) if holds && epoch.number() == told.epoch => {
                    state.renewed = Some(sent);
                    drop(state);
                    self.wake.notify_one();
                    return;
                }
                Some(_) => state.lose(),
                None => {}
            }
            state.told = told.clone();
            if state.role == Role::Unknown && !holds {
                state.role = Role::Standby;
            }
            self.may_take(&mut state, seat, &mark, holds, sent)
        };
        if go {
            self.take(seat, told.epoch).await;
        } else {
            self.wish(seat, &mark, sent).await;
        }
        self.wake.notify_one();
    }

    /// Whether this computer takes him now, by what it was just told.
    fn may_take(
        &self,
        state: &mut State,
        seat: &Seated,
        mark: &Mark,
        holds: bool,
        now: Moment,
    ) -> bool {
        if state
            .rests
            .is_some_and(|it| it.waited(now).num_seconds() < RESTS)
        {
            return false;
        }
        state.rests = None;
        if holds {
            // Its own, from before Noyce was started again.
            return true;
        }
        let told = &state.told;
        let freed = if told.holder.is_none() || told.released {
            Freed::Released
        } else if told.age_ms.is_none_or(|it| it >= LEASE * 1_000) {
            Freed::RanOut
        } else {
            state.free = None;
            return false;
        };
        if state.free.is_none_or(|it| it.0 != freed) {
            state.free = Some((freed, now));
        }
        let since = state.free.map_or(now, |it| it.1);
        if state.alone || mark.mine {
            return true;
        }
        let new = state
            .joined
            .is_some_and(|it| it.waited(now).num_seconds() < JOINED);
        if freed == Freed::RanOut && new {
            return false;
        }
        let since = now.at - since.waited(now);
        may_take(&state.order, &seat.me, state.stay, freed, since, now.at)
    }

    async fn take(&self, seat: &Seated, last: i64) {
        // Counted from before the request: the database cannot have begun later.
        let sent = self.world.now();
        match self.account.take(seat, last).await {
            Ok(epoch) => {
                let mut state = self.state();
                state.epoch = Some(Epoch::taken(epoch));
                state.renewed = Some(sent);
                state.role = Role::Arriving;
                state.free = None;
                state.told.epoch = epoch;
                state.told.holder = Some(seat.me.clone());
                state.told.released = false;
            }
            // Another one was faster. The next look says who.
            Err(why) => tracing::debug!("Jake was not free: {why}"),
        }
    }

    /// A computer before the one that has him asks for him, once it has read everything.
    async fn wish(&self, seat: &Seated, mark: &Mark, now: Moment) {
        let wants = {
            let mut state = self.state();
            let place = |id: &str| state.order.iter().position(|it| it.id == id);
            let on = state.told.holder.as_deref().and_then(place);
            let better = place(&seat.me)
                .zip(on)
                .is_some_and(|(mine, theirs)| mine < theirs);
            let ready = mark.follows && mark.position >= state.told.position && better;
            let asked = state.wished.is_some_and(|(epoch, at)| {
                epoch == state.told.epoch && at.waited(now).num_seconds() < WISH_AGAIN
            });
            let rests = state.rests.is_some();
            let wants = (ready || mark.mine && on.is_some()) && !asked && !rests;
            if wants {
                state.wished = Some((state.told.epoch, now));
            }
            wants
        };
        if wants {
            let request = json!({"type": "jake_home", "mine": mark.mine});
            let id = super::account::new_id();
            let left = match id {
                Ok(id) => {
                    let content = json!({"kind": "do", "request": request});
                    self.leave(&id, content).await
                }
                Err(error) => Err(error),
            };
            if let Err(error) = left {
                tracing::warn!("Jake could not be asked back: {error}");
            }
        }
    }

    fn refused(&self, why: &Trouble, now: Moment) {
        let mut state = self.state();
        match why {
            Trouble::NotSetUp => {
                // As without an account, and nothing alarming is said.
                let others = !state.alone && self.account.mark().follows;
                state.lose();
                state.missing = true;
                state.role = if others { Role::Away } else { Role::Off };
                state.trouble = others.then(|| why.to_string());
            }
            Trouble::Key => {
                state.failed = true;
                drop(state);
                self.world.follow_key();
            }
            Trouble::Lost => {
                state.lose();
                state.asked = None;
            }
            _ => {
                state.failed = true;
                if state.role == Role::Holder && state.turn(now) == Turn::Stop {
                    state.lose();
                }
                if !state.alone {
                    state.trouble = Some(UNREACHED.to_owned());
                }
            }
        }
    }

    /// Reads and writes what is due, takes in what waits for him, and hands him over. Called
    /// every second, and when something changed.
    pub(super) async fn carry(&self) {
        let _one = self.moving.lock().await;
        let now = self.world.now();
        let before = {
            let mut state = self.state();
            if let Some((since, secs)) = state.pause
                && since.waited(now).num_seconds() < secs
            {
                return;
            }
            state.pause = None;
            state.role
        };
        let shown = self.shown();
        let done = match before {
            Role::Arriving => self.arrive().await,
            Role::Holder => self.look_after(now).await,
            Role::Standby | Role::Unknown => self.follow().await,
            Role::Off | Role::Away => Ok(()),
        };
        match done {
            Ok(()) => self.state().failures = 0,
            Err(why) => self.stopped(&why, now),
        }
        self.show(&shown);
    }

    fn stopped(&self, why: &Trouble, now: Moment) {
        tracing::debug!("Jake's items: {why}");
        let mut state = self.state();
        state.failures = state.failures.saturating_add(1);
        state.changed = true;
        let secs = match why {
            Trouble::Lost | Trouble::Held => {
                state.lose();
                state.asked = None;
                0
            }
            // The next look says what is there.
            Trouble::Behind => 0,
            Trouble::Key => {
                self.world.follow_key();
                LOOK
            }
            Trouble::NotSetUp => {
                state.asked = None;
                LOOK
            }
            Trouble::Full => {
                state.trouble = Some(why.to_string());
                300
            }
            Trouble::Away => (1 << state.failures.min(5)).min(ROUND),
            Trouble::Here(text) => {
                state.trouble = Some(text.clone());
                ROUND
            }
        };
        state.pause = (secs > 0).then_some((now, secs));
    }

    /// Reads what is new, and says so when something is not right.
    async fn pull(&self, seat: &Seated) -> Result<(), Trouble> {
        let swept = self.state().told.swept;
        let pulled = self.account.pull(seat, swept).await?;
        let mark = self.account.mark();
        if pulled.names.iter().any(|it| it == "computers") {
            self.mirror(Some(seat)).await?;
        }
        let mut state = self.state();
        if pulled.wrong {
            state.trouble = Some(WRONG.to_owned());
        } else if pulled.newer {
            state.trouble = Some(NEWER.to_owned());
        }
        state.told.position = state.told.position.max(mark.position);
        Ok(())
    }

    /// A computer that waits keeps its copy the same as the account.
    async fn follow(&self) -> Result<(), Trouble> {
        let (seat, told, sends) = {
            let state = self.state();
            let Some(seat) = state.seat.clone() else {
                return Ok(());
            };
            (seat, state.told.clone(), state.sends)
        };
        if sends {
            self.account.send(&seat).await?;
            self.state().sends = false;
        }
        let mark = self.account.mark();
        if mark.mine || self.state().role != Role::Standby {
            return Ok(());
        }
        if told.position > mark.position {
            self.pull(&seat).await?;
        }
        if !mark.follows {
            self.account.set_mark(|mark| mark.follows = true).await?;
            self.world.no_copy();
        }
        Ok(())
    }

    /// Reads what the last one wrote, then he is here.
    async fn arrive(&self) -> Result<(), Trouble> {
        let Some((seat, epoch)) = self.state().holds() else {
            return Ok(());
        };
        let first = !self.account.mark().follows && self.state().told.position == 0;
        // Also when nothing seems new: the last write may have come after the last look.
        self.pull(&seat).await?;
        self.account.set_mark(|mark| mark.follows = true).await?;
        self.world.no_copy();
        self.world.arrive(first).await;
        let mut state = self.state();
        let still = state.epoch.as_ref().is_some_and(|it| it.number() == epoch);
        if still && state.role == Role::Arriving {
            state.role = Role::Holder;
            state.changed = true;
            state.looked = None;
        }
        Ok(())
    }

    /// What the computer that has him does for the others.
    async fn look_after(&self, now: Moment) -> Result<(), Trouble> {
        let Some((seat, epoch)) = self.state().holds() else {
            return Ok(());
        };
        if self.state().turn(now) != Turn::Go {
            return Ok(());
        }
        let (waits, sends) = {
            let state = self.state();
            let list = state.told.roster_version.unwrap_or_default();
            // One that is not on this computer's list may be on a newer one.
            let known = list <= seat.roster_version;
            (state.told.waiting > 0 && known, state.sends)
        };
        if waits {
            self.receive(&seat, epoch).await?;
        }
        if sends {
            self.account.send(&seat).await?;
            let mut state = self.state();
            state.sends = false;
            state.told.waiting = state.told.waiting.max(1);
        }
        let due = {
            let state = self.state();
            let since = state
                .looked
                .map_or(i64::MAX, |it| it.waited(now).num_seconds());
            state.changed && since >= 1 || since >= LOOK_HERE
        };
        if due {
            {
                let mut state = self.state();
                state.changed = false;
                state.looked = Some(now);
            }
            self.write_all(&seat, epoch, false).await?;
            if self.account.mark().mine {
                self.account.set_mark(|mark| mark.mine = false).await?;
            }
            let mut state = self.state();
            if state.trouble.as_deref() == Some(&Trouble::Full.to_string()) {
                state.trouble = None;
            }
        }
        let wanted = self.state().wanted.clone();
        if let Some(to) = wanted
            && self.world.idle().await
        {
            self.give(&seat, epoch, Some(&to)).await?;
        }
        Ok(())
    }

    /// Writes everything that is not in the account yet, a part at a time, as long as he is here.
    async fn write_all(&self, seat: &Seated, epoch: i64, hurry: bool) -> Result<(), Trouble> {
        let mut done = 0;
        let mut behind = false;
        loop {
            let pushed = match self.account.push(seat, epoch, hurry, &[], None).await {
                // Its own, from a call whose answer was lost.
                Err(Trouble::Behind) if !behind => {
                    behind = true;
                    self.pull(seat).await?;
                    continue;
                }
                pushed => pushed?,
            };
            behind = false;
            done += pushed.wrote;
            let of = done + pushed.left;
            let shown = (pushed.left > 0 && of > MANY).then_some((done, of));
            let changed = {
                let mut state = self.state();
                let changed = state.progress != shown;
                state.progress = shown;
                if !state.epoch.as_ref().is_some_and(|it| it.number() == epoch) {
                    return Err(Trouble::Lost);
                }
                changed
            };
            if changed {
                crate::changes::notify(&["jake"], Vec::new());
            }
            if pushed.left == 0 {
                return Ok(());
            }
        }
    }

    /// Takes in what the person's devices left for him. Each counts once, by its id.
    async fn receive(&self, seat: &Seated, epoch: i64) -> Result<(), Trouble> {
        let (all, newer) = self.account.waiting(seat, epoch).await?;
        for it in all {
            match it.content["kind"].as_str() {
                Some("say") => {
                    let message = at_home(it.content);
                    if let Err(error) = self.world.say(&message).await {
                        tracing::warn!("a message for Jake could not be taken: {error}");
                    }
                    let id = message["id"].as_str().unwrap_or_default();
                    let name = [format!("row/jake_message/{id}")];
                    // The message and that it was taken are written as one.
                    let taken = self.account.push(seat, epoch, true, &name, Some(&it.id));
                    match taken.await {
                        Ok(pushed) if pushed.wrote > 0 => {}
                        // It was here before.
                        Ok(_) | Err(Trouble::Behind) => {
                            self.account.taken(seat, epoch, &it.id).await?;
                        }
                        Err(why) => return Err(why),
                    }
                }
                Some("do") if self.account.taken(seat, epoch, &it.id).await? => {
                    let mut content = it.content;
                    self.asked(seat, epoch, &it.from, content["request"].take())
                        .await?;
                }
                Some("do") => {}
                _ => {
                    self.account.taken(seat, epoch, &it.id).await?;
                }
            }
        }
        let mut state = self.state();
        state.told.waiting = 0;
        state.changed = true;
        if newer > 0 {
            state.trouble = Some(NEWER.to_owned());
        }
        Ok(())
    }

    async fn asked(
        &self,
        seat: &Seated,
        epoch: i64,
        from: &str,
        request: Value,
    ) -> Result<(), Trouble> {
        match request["type"].as_str() {
            Some("jake_home") => {
                let mut state = self.state();
                let place = |id: &str| state.order.iter().position(|it| it.id == id);
                let better = place(from)
                    .zip(place(&seat.me))
                    .is_some_and(|(theirs, mine)| theirs < mine);
                if better || request["mine"] == true && from != seat.me {
                    state.wanted = Some(from.to_owned());
                }
            }
            // How his computers reach each other over Remote.
            Some("jake_reach") => {
                let name = format!("reach/{from}");
                let desktop = Some(request["desktop"].clone()).filter(Value::is_string);
                self.account.write(seat, epoch, &name, desktop).await?;
            }
            _ => self.world.ask(from, request).await,
        }
        Ok(())
    }

    /// Gives him back once the account has everything. With `to` only when all of it worked;
    /// without, this computer stops and has no time left.
    async fn give(&self, seat: &Seated, epoch: i64, to: Option<&str>) -> Result<(), Trouble> {
        self.state().leaving = true;
        let last = async {
            if to.is_some() {
                self.world.pack(to).await?;
            }
            self.write_all(seat, epoch, true).await
        };
        let written = if to.is_some() {
            last.await
        } else {
            let last = tokio::time::timeout(LAST_WORDS, last).await;
            last.unwrap_or(Err(Trouble::Away))
        };
        if let Err(why) = written {
            if to.is_some() {
                self.state().leaving = false;
                return Err(why);
            }
            tracing::warn!("Jake's last changes are not in the account yet: {why}");
        }
        let released = self.account.release(seat, epoch).await;
        let mut state = self.state();
        state.lose();
        state.asked = None;
        // It is not known whether that came through: the next look says it.
        released
    }

    /// This computer stops or goes to sleep: what is left is written, and he is free at once for
    /// the next one.
    pub(super) async fn stop(&self) {
        self.state().rests = Some(self.world.now());
        // A first upload is not waited for: it goes on the next time.
        let Ok(_one) = tokio::time::timeout(LAST_WORDS, self.moving.lock()).await else {
            return;
        };
        let holds = self.state().holds();
        if let Some((seat, epoch)) = holds
            && let Err(why) = self.give(&seat, epoch, None).await
        {
            tracing::warn!("Jake was not given back: {why}");
        }
    }

    /// Writes an item for another part of Noyce. `Ok` only once the account has it.
    pub(super) async fn write(&self, name: &str, value: Value) -> Result<(), String> {
        let holds = {
            let state = self.state();
            let here = state.here(self.world.now()) && state.role == Role::Holder;
            state.holds().filter(|_| here)
        };
        let (seat, epoch) = holds.ok_or("Jake is on another computer.")?;
        let value = Some(value).filter(|it| !it.is_null());
        let mut done = self.account.write(&seat, epoch, name, value.clone()).await;
        if done == Err(Trouble::Behind) {
            self.pull(&seat).await.map_err(|why| why.to_string())?;
            done = self.account.write(&seat, epoch, name, value).await;
        }
        done.map_err(|why| {
            if why == Trouble::Lost {
                let mut state = self.state();
                state.lose();
                state.asked = None;
            }
            why.to_string()
        })
    }

    /// Notes in the account that something is about to be sent, before it is. Whoever takes over
    /// then knows of it, and never sends it by itself.
    pub(super) async fn about_to_send(&self, names: &[String]) -> Result<(), String> {
        let (role, alone, holds) = {
            let state = self.state();
            let here = state.here(self.world.now());
            (state.role, state.alone, state.holds().filter(|_| here))
        };
        if role == Role::Off {
            return Ok(());
        }
        let done = match holds {
            Some((seat, epoch)) => {
                let push = || self.account.push(&seat, epoch, true, names, None);
                match push().await {
                    Err(Trouble::Behind) => match self.pull(&seat).await {
                        Ok(()) => push().await.map(drop),
                        Err(why) => Err(why),
                    },
                    done => done.map(drop),
                }
            }
            // The only computer, which has not reached the account since it was started.
            None if alone => Err(Trouble::Away),
            None => Err(Trouble::Lost),
        };
        match done {
            Ok(()) => Ok(()),
            // Nobody else can take over, so nobody else can send it a second time.
            Err(Trouble::Away | Trouble::NotSetUp | Trouble::Full) if alone => Ok(()),
            Err(why) => {
                if why == Trouble::Lost {
                    let mut state = self.state();
                    state.lose();
                    state.asked = None;
                }
                Err(why.to_string())
            }
        }
    }

    /// Leaves something for the computer that has him. It is kept here until the account has it.
    pub(super) async fn leave(&self, id: &str, content: Value) -> Result<(), String> {
        if self.state().seat.is_none() {
            return Err("This computer is not one of Jake's.".to_owned());
        }
        if content.to_string().len() > MAX_MESSAGE {
            return Err("That is too long to wait for Jake. Send it in parts.".to_owned());
        }
        self.account.leave(id, content).await?;
        self.state().sends = true;
        self.wake.notify_one();
        Ok(())
    }

    /// The person said which Jake they keep. A copy of the other one stays in Noyce's folder.
    pub(super) async fn choose(&self, this: bool) -> Result<(), String> {
        let _one = self.moving.lock().await;
        if self.world.is_copy() && self.state().seat.is_none() {
            // Nobody else has him: this computer goes on with its copy, or waits to be added.
            if this {
                self.world.no_copy();
            }
            return Ok(());
        }
        let seat = {
            let state = self.state();
            state.seat.clone().filter(|_| state.choose)
        };
        let seat = seat.ok_or("There is only one Jake to keep.")?;
        if this {
            self.account
                .set_theirs_aside(&seat)
                .await
                .map_err(|why| why.to_string())?;
        } else {
            super::account::set_aside(&self.db).await?;
            // Until all of the other one is here, this computer has none.
            {
                let mut state = self.state();
                state.role = Role::Standby;
                state.ends = true;
            }
            super::account::clear(&self.db).await?;
        }
        self.account.set_mark(|mark| mark.mine = this).await?;
        let mut state = self.state();
        state.choose = false;
        state.asked = None;
        state.role = Role::Unknown;
        drop(state);
        crate::changes::notify(&["jake"], Vec::new());
        Ok(())
    }

    /// The person changed the order or whether he stays.
    pub(super) async fn reorder(&self, settings: &JakeSettings) {
        let mut state = self.state();
        state.order.clone_from(&settings.machines);
        state.stay = settings.stay;
        state.changed = true;
        // One that stopped being the best may have been asked for.
        state.wanted = None;
    }
}

static HOUSE: OnceLock<Arc<House>> = OnceLock::new();

/// This computer's, once Noyce has started it.
pub(crate) fn house() -> Option<&'static Arc<House>> {
    HOUSE.get()
}

/// The first computer that takes him when the one that has him stops.
pub(crate) fn next_in_line() -> bool {
    house().is_some_and(|it| it.next_in_line())
}

/// What this computer is to the account.
pub(crate) fn standing() -> Standing {
    // Not started is not known: only a look can say that there is no account.
    house().map_or(Standing::Unknown, |it| it.standing())
}

/// Before Noyce stops or this computer sleeps: he is free for the next one at once.
pub(crate) async fn stop() {
    if let Some(house) = house() {
        house.stop().await;
    }
}

/// Keeps him in the account for as long as Noyce runs.
pub(super) async fn serve(db: Arc<Mutex<Database>>, storage: Arc<dyn Storage>, world: Arc<dyn World>) {
    let house = match House::new(db, storage, world).await {
        Ok(house) => Arc::new(house),
        Err(error) => {
            tracing::error!("Jake's place in the account could not be read: {error}");
            return;
        }
    };
    if HOUSE.set(Arc::clone(&house)).is_err() {
        return;
    }
    let looks = Arc::clone(&house);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            looks.tick().await;
        }
    });
    let mut news = crate::changes::subscribe();
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = ticker.tick() => {}
            () = house.wake.notified() => {}
        }
        loop {
            match news.try_recv() {
                Ok(change) if !change.topics.contains(&"jake") => {}
                Ok(_) | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {
                    house.touched();
                }
                Err(_) => break,
            }
        }
        house.carry().await;
    }
}

#[cfg(test)]
#[path = "house_tests.rs"]
mod tests;
