//! Which computer Jake lives on. The account's database keeps the time and gives the epoch
//! (`supabase/migrations/20261226010000_jake_home.sql`), `noyce_core::jake::home` has the rules,
//! and this follows them.
//!
//! - Without an account, before a device has Jake's key, or while the account has no storage for
//!   him, he lives on this computer and nothing here asks anybody anything ([`Role::Off`]).
//! - As the only computer it has him for good. It asks nothing on its own; only when a phone or
//!   browser also has his key does it look every half minute whether something waits.
//! - With several, the one that has him says so every ten seconds, and the others ask as often:
//!   every three seconds only while it matters, such as when he is free or the person looks at him.
//!
//! Two tasks: [`House::tick`] asks who has him, and never waits for the other one;
//! [`House::carry`] reads, writes, takes in what waits and hands him over.

use super::account::{Account, Mark, Seated, Storage, Told, Trouble, at_home};
use crate::automation::store;
use chrono::{DateTime, Utc};
use futures_util::future::BoxFuture;
use noyce_core::jake::home::{
    Epoch, Freed, LEASE, LOOK, QUIET, RENEW, SILENT, Turn, may_take, turn,
};
use noyce_core::jake::vault::MAX_MESSAGE;
use noyce_core::jake::{JakeMachine, JakeSettings};
use noyce_store::Database;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;
use tokio::sync::{Mutex, Notify};

mod errand;

/// How often the only computer looks for what a phone left, in seconds.
const ROUND: i64 = 30;
/// The same without a phone. Only the recovery code can bring in another computer then.
const ONLY: i64 = 120;
/// How often an account without storage for him is asked again.
const NOT_THERE: i64 = 3_600;
/// A computer that just joined waits this long before it takes him from one that says nothing:
/// that one may not have heard yet that it is not alone any more.
const JOINED: i64 = ROUND + 15;
/// The same for one that came with the recovery code: nobody told the others.
const BACK: i64 = ONLY + 45;
/// After he was given back for sleep or at the end, this computer does not take him this long.
const RESTS: i64 = 20;
/// A better computer asks again for him after this long.
const WISH_AGAIN: i64 = 600;
/// After the person looked at him here, or something else that may bring news, this computer asks
/// often for this long.
const STIRRED: i64 = 60;
/// Changes nobody announced are looked for this often.
const LOOK_HERE: i64 = 60;
/// More than this many to write, and the settings show how far it is.
const MANY: usize = 50;
/// How long the last changes may take when this computer stops, and how long the work before them.
const LAST_WORDS: Duration = Duration::from_secs(3);
const LAST_WORK: Duration = Duration::from_millis(1_500);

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
        self.waited(now).max(now.at - self.at)
    }

    /// Time to wait by. Not by the clock: set back by hours, it would end no wait for hours.
    fn waited(self, now: Self) -> chrono::Duration {
        let passed = now.up.saturating_sub(self.up);
        chrono::Duration::from_std(passed).unwrap_or(chrono::Duration::MAX)
    }
}

/// What this computer is to Jake's key.
#[derive(Clone)]
pub(super) enum Seat {
    /// Nobody is signed in here.
    SignedOut,
    /// Signed in, and never one of his devices.
    Without,
    /// Signed in to another account than the one it had his key in.
    Other,
    /// The person took this computer out of his devices, at this computer.
    Left,
    /// Another device did. Whoever has his key can do that, so it is no word of the person's.
    Removed,
    /// It does not have his newest key, or not yet.
    Cannot,
    In(Arc<Seated>),
}

/// What the house needs of the rest of Noyce.
pub(super) trait World: Send + Sync {
    fn now(&self) -> Moment;
    fn seat(&self) -> Seat;
    /// The account that is signed in here.
    fn owner(&self) -> Option<String>;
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
    /// He has everything and is about to begin here. `first`: he just moved into the account.
    fn arrive(&self, first: bool) -> BoxFuture<'_, ()>;
    /// He is here from now on: what waits for an answer gets one.
    fn begin(&self);
    /// Stops the agent that speaks as him here.
    fn end(&self) -> BoxFuture<'_, ()>;
    /// Saves the work of his tasks and gives it to `to`, or to every computer that answers.
    fn pack<'a>(&'a self, to: Option<&'a str>) -> BoxFuture<'a, Result<(), String>>;
    /// A message the person left for him. `far`: from a phone or a browser. Answers the id it is
    /// kept under here.
    fn say<'a>(&'a self, message: &'a Value, far: bool) -> BoxFuture<'a, Result<String, String>>;
    /// He is free: says so to the computers that answer, so none waits for its next look.
    fn free(&self) -> BoxFuture<'_, ()>;
    /// A request one of his devices left for him.
    fn ask(&self, from: String, request: Value, far: bool) -> BoxFuture<'_, ()>;
    /// This computer is out of the account. `last`: it was the only one there.
    fn left(&self, last: bool) -> BoxFuture<'_, Result<(), String>>;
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

/// What is here and what the account has belong together from now on.
fn follow(mark: &mut Mark) {
    (mark.follows, mark.old_copy) = (true, false);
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
    /// When the account was asked last, whether it answered, and when it did.
    asked: Option<Moment>,
    failed: bool,
    heard: Option<Moment>,
    /// The account has no storage for him.
    missing: bool,
    told: Told,
    /// The last computer that had him, and its epoch.
    last: Option<(i64, String)>,
    /// When the person looked at him here, or another computer said that he is free.
    stirred: Option<Moment>,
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
    /// He was told that he is here.
    begun: bool,
    /// The person's order, and whether he stays on the first.
    order: Vec<JakeMachine>,
    stay: bool,
    /// Where he was set aside when his time here is not over yet.
    aside: Option<PathBuf>,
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
    /// An errand is on its way, how many were, when the last one began, and from which account
    /// and epoch one began that is not known to be over.
    errand: bool,
    errands: u64,
    went: Option<Moment>,
    noted: Option<(String, i64)>,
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
            Role::Unknown => LOOK,
            Role::Standby if self.is_stirred(now) => LOOK,
            Role::Standby => RENEW,
            Role::Arriving | Role::Holder if self.alone => {
                let others = self.seat.as_ref().is_some_and(|it| it.devices.len() > 1);
                if others { ROUND } else { ONLY }
            }
            Role::Arriving | Role::Holder if self.failed => LOOK,
            Role::Arriving | Role::Holder => RENEW,
        };
        asked.waited(now).num_seconds() >= every
    }

    /// Whether something may change soon for this computer, which waits. Asked for all day, a small
    /// question every three seconds is a gigabyte a month.
    fn is_stirred(&self, now: Moment) -> bool {
        let lately = |it: Moment| it.waited(now).num_seconds() < STIRRED;
        let told = &self.told;
        let silent = told.age_ms.is_none_or(|it| it > SILENT * 1_000);
        self.sends
            || self.stirred.is_some_and(lately)
            || self.wished.is_some_and(|it| lately(it.1))
            || (told.holder.is_none() || told.released || silent) && !self.waits_for_first()
    }

    /// Whether this computer came with the recovery code just now, so the one that has him may
    /// still believe that it is the only one.
    fn comes_back(&self, now: Moment) -> bool {
        let since = self.seat.as_ref().and_then(|it| it.alone_since);
        since.is_some_and(|it| (0..BACK).contains(&(now.at.timestamp() - it)))
    }

    /// What there is to say about where he is.
    fn said(&self, now: Moment) -> Option<String> {
        let waits = self.role == Role::Standby
            && matches!(self.free, Some((Freed::RanOut, _)))
            && self.comes_back(now);
        let trouble = self.trouble.clone();
        trouble.or_else(|| waits.then(|| COMES_BACK.to_owned()))
    }

    /// Whether another computer has him and was heard of lately.
    fn is_held(&self) -> bool {
        let me = self.seat.as_ref().map(|it| it.me.as_str());
        let holder = self.told.holder.as_deref().filter(|it| Some(*it) != me);
        let lately = self.told.age_ms.is_some_and(|it| it < LEASE * 1_000);
        holder.is_some() && !self.told.released && lately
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
const LEFT_BEHIND: &str = "Jake got a new key that did not reach this computer. Settings > Jake shows how to add it again.";
const CHOOSE: &str = "There is another Jake in your account, and the one here is an older copy. Choose in Settings > Jake which one you keep. Until then he does not run here.";
const TAKEN_OFF: &str = "Another of your devices took this computer off Jake. What he had here is still here, and no other device can read it. He does not run here. Settings > Jake shows what you can do.";
const COPY: &str =
    "Jake lives in your account now. Add this computer in Settings > Jake to go on with him here.";
const COMES_BACK: &str = "Jake will be here in about three minutes. Another computer may still have him, and it has to hear of this one first.";
const MOVING: &str = "Jake is on his way to another computer. That takes less than a minute.";
const OLDER: &str = "Your account answered with an older state of Jake than this computer has seen. Nothing was changed here.";
const WRONG: &str = "Something of Jake's in your account was not written by one of your devices. This computer kept what it had.";
const MISSING: &str = "Your account shows an older state of Jake: things this computer has are missing there, and nothing proves that you deleted them. They stay here, and the computer that has him writes them again.";
const UNREAD: &str = "A message for Jake that waits in your account could not be read or kept here. It stays there. If you miss an answer, write it again.";
const GIVEN_UP: &str = "A message for Jake waited in your account for 30 days and could not be read or kept here. It was given up. If you miss an answer, write it again.";
const UNSENT: &str = "Something you left for Jake on this computer can no longer be sent. If you miss an answer, write it again.";
const LATE: &str = "Something of Jake's in your account was written by a newer Noyce and cannot be read any more. It stays there.";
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
        let noted = Self::noted(&db).await;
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
                noted,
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

    /// Waits a moment until this computer has looked once whether he is here.
    pub(super) async fn known(&self) {
        for _ in 0..30 {
            if self.state().ticked.is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub(super) fn standing(&self) -> Standing {
        let state = self.state();
        match state.role {
            // What the person connects here from then on is this computer's own.
            Role::Away if self.account.mark().taken_off => Standing::Off,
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

    /// Who has him, when it is another computer that was heard of lately, and what the person
    /// should know when nobody has him or it is not known.
    pub(super) fn elsewhere(&self) -> (Option<JakeMachine>, Option<String>) {
        let state = self.state();
        let on = state.told.holder.as_deref().filter(|_| state.is_held());
        let on = on.and_then(|on| state.order.iter().find(|it| it.id == on));
        let why = || match state.order.first() {
            Some(first) if state.waits_for_first() => format!(
                "Jake stays on {} and goes on when it is on again. What you write waits for him.",
                first.name
            ),
            _ => MOVING.to_owned(),
        };
        let said = state.said(self.world.now());
        let why = said.or_else(|| on.is_none().then(why));
        (on.cloned(), why)
    }

    /// Whether this computer can say where he should be, because no other one has him.
    pub(super) fn may_be_told(&self) -> bool {
        let state = self.state();
        state.role == Role::Standby && !state.is_held()
    }

    /// The newest epoch this computer knows of.
    pub(super) fn epoch(&self) -> i64 {
        self.state().told.epoch
    }

    /// What the settings show: `me`, `on`, `arriving`, `list`, `trouble`, and what the person has
    /// to do or may want to know.
    pub(super) fn shown(&self) -> Value {
        let state = self.state();
        let me = state.seat.as_ref().map(|it| it.me.clone());
        let on = match state.role {
            Role::Holder | Role::Arriving => me.clone(),
            // Nobody has him after an errand, and he still belongs there.
            _ => state.told.holder.clone().or_else(|| {
                let first = state.order.first().filter(|_| state.waits_for_first());
                first.map(|it| it.id.clone())
            }),
        };
        let progress = state
            .progress
            .map(|(done, of)| json!({"done": done, "of": of}));
        // Which Jake the person keeps, or whether they go on with the copy that is here.
        let choose = if state.choose {
            Some("which")
        } else {
            (state.role == Role::Away && self.world.is_copy()).then_some("copy")
        };
        json!({
            "account": !matches!(state.role, Role::Off | Role::Away),
            "choose": choose,
            "taken_off": state.role == Role::Away && self.account.mark().taken_off,
            "progress": progress,
            "me": me,
            "on": on,
            "arriving": state.role == Role::Arriving,
            "list": state.order,
            "trouble": state.said(self.world.now()),
        })
    }

    /// Something of his changed here.
    pub(super) fn touched(&self) {
        self.state().changed = true;
    }

    /// The person looks at him on this computer: what is new shows soon.
    pub(super) fn looked(&self) {
        self.state().stirred = Some(self.world.now());
    }

    /// The computer that had him says that he is free.
    pub(super) fn called(&self) {
        let mut state = self.state();
        state.stirred = Some(self.world.now());
        state.asked = None;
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
        self.greet();
        let (epoch, alone, errands) = {
            let mut state = self.state();
            if state.errand || !state.is_due(now) {
                return;
            }
            state.asked = Some(now);
            let epoch = state.epoch.as_ref().map(Epoch::number);
            (epoch, state.alone, state.errands)
        };
        // From before the question: what is written meanwhile is not in the answer.
        let mark = self.account.mark();
        let answer = match epoch {
            Some(epoch) if !alone => self.account.beat(&seat, epoch).await,
            _ => self.account.home(&seat).await,
        };
        {
            let state = self.state();
            if state.epoch.as_ref().map(Epoch::number) != epoch || state.errands != errands {
                // He was given back or lost while this was asked, so the answer is old.
                return;
            }
        }
        let before = self.shown();
        match answer {
            Ok(told) => self.heard(&seat, now, told, mark).await,
            Err(why) => self.refused(&why, now),
        }
        self.show(&before);
        self.greet();
    }

    /// Tells the rest of Noyce once that he is here.
    fn greet(&self) {
        let now = self.world.now();
        let begins = {
            let mut state = self.state();
            let here = state.here(now);
            let was = std::mem::replace(&mut state.begun, here);
            here && !was
        };
        if begins {
            self.world.begin();
        }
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
                state.asked = None;
            }
            let new = !state.seat.as_ref().is_some_and(|it| Arc::ptr_eq(it, seat));
            new || state.role == Role::Away && !state.choose
        };
        if !new {
            return Ok(());
        }
        let mut mark = self.account.mark();
        if mark.is_elsewhere() && mark.owner != seat.owner {
            // It is one of his in another account already.
            self.move_out(true).await?;
            self.state().lose();
            mark = self.account.mark();
        }
        let mut unsent = false;
        // One that was taken off comes back as a new one: nothing in the account may take the place
        // of what is here before the person said so.
        if mark.taken_off || mark.owner != seat.owner || !self.account.fits(seat).await {
            // He was started over, or this computer was taken off, while something waited here.
            unsent = mark.owner == seat.owner && self.account.is_leaving().await;
            // In the same step, so that what is here never counts as a Jake of its own.
            let old_copy = mark.is_elsewhere();
            self.account.forget(&seat.owner, &seat.me, old_copy).await?;
        }
        self.account.unlock(seat).await;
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
        if state.role == Role::Away {
            state.trouble = None;
        }
        if unsent {
            state.trouble = Some(UNSENT.to_owned());
        }
        state.alone = alone;
        state.seat = Some(Arc::clone(seat));
        state.asked = None;
        // A new key: everything is sealed again with it.
        state.changed = true;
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
            next.machines = settings
                .machines
                .iter()
                .filter_map(|it| known(&it.id))
                .collect();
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
        // He goes on elsewhere, and two of him would remind twice and work on the same tickets.
        let elsewhere = mark.is_elsewhere();
        // What the devices keep may be new already for the account that is signed in now.
        let another = elsewhere && self.world.owner().is_some_and(|it| it != mark.owner);
        let seat = if another { Seat::Other } else { seat };
        let (role, trouble) = match seat {
            Seat::SignedOut if elsewhere => (Role::Away, Some(SIGNED_OUT)),
            // Its keys are gone, which says nothing about what the person wants.
            Seat::Cannot | Seat::Without if elsewhere => {
                let why = if mark.taken_off {
                    TAKEN_OFF
                } else {
                    LEFT_BEHIND
                };
                (Role::Away, Some(why))
            }
            // It loses what opens his services, and no word of his.
            Seat::Removed if elsewhere => {
                if !mark.taken_off
                    && let Err(error) = self.give_up_access().await
                {
                    // Tried again with the next look.
                    tracing::warn!("Jake's sign-ins could not be taken off here: {error}");
                    return;
                }
                (Role::Away, Some(TAKEN_OFF))
            }
            Seat::Left | Seat::Other if elsewhere => {
                // Another account is no yes to delete him.
                if let Err(error) = self.move_out(matches!(seat, Seat::Other)).await {
                    tracing::warn!("Jake could not leave this computer: {error}");
                    return;
                }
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
                state.changed = true;
            }
            new
        };
        self.greet();
        if role == Role::Off
            && new
            && let Err(error) = self.stay_apart(!mark.others).await
        {
            tracing::warn!("{error}");
        }
        if role == Role::Off && matches!(seat, Seat::Without | Seat::Other) {
            let due = {
                let mut state = self.state();
                let long = |it: Moment| it.waited(now).num_seconds() >= NOT_THERE;
                // Asked again after a while, and the first time as soon as they met him.
                state.asked.map_or(state.changed, long) && {
                    state.changed = false;
                    true
                }
            };
            if due {
                let used = self.is_used().await;
                self.state().asked = used.then_some(now);
                if used {
                    self.world.set_up().await;
                }
            }
        }
        self.show(&before);
    }

    /// Another device took this computer off: what opens the person's services goes, once.
    async fn give_up_access(&self) -> Result<(), String> {
        let _one = self.moving.lock().await;
        self.state().role = Role::Away;
        self.world.end().await;
        self.world.left(false).await?;
        super::accounts::forget_passwords(&self.db).await?;
        self.account.lock_up();
        self.account.set_mark(|mark| mark.taken_off = true).await
    }

    /// This computer forgets all that is his. With `aside` a copy stays in Noyce's folder.
    async fn move_out(&self, aside: bool) -> Result<(), String> {
        let _one = self.moving.lock().await;
        self.state().role = Role::Away;
        self.world.end().await;
        self.world.left(false).await?;
        let mut kept = self.state().aside.clone();
        if aside && kept.is_none() {
            kept = Some(super::account::set_aside(&self.db).await?);
            self.state().aside.clone_from(&kept);
        }
        super::account::clear(&self.db).await?;
        super::account::move_files(kept.map(|it| it.with_extension("files"))).await;
        self.account.forget("", "", false).await?;
        let mut state = self.state();
        state.aside = None;
        state.ends = true;
        Ok(())
    }

    async fn stay_apart(&self, last: bool) -> Result<(), String> {
        self.world.left(last).await?;
        let own = |mark: &mut Mark| (mark.follows, mark.old_copy) = (false, false);
        self.account.set_mark(own).await?;
        self.mirror(None).await
    }

    /// Whether he may move into the account from here by himself. Where he is off (a server that
    /// only runs agents) he would be there first, in front of the one the person talks to.
    async fn is_used(&self) -> bool {
        let settings = store(&self.db, Database::jake_settings).await;
        settings.is_ok_and(|it| it.met && it.enabled)
    }

    async fn is_met(&self) -> bool {
        let settings = store(&self.db, Database::jake_settings).await;
        settings.is_ok_and(|it| it.met)
    }

    /// Whether there is something here that the person would miss.
    async fn has_own(&self) -> bool {
        let known = tokio::task::spawn_blocking(super::memory::all).await;
        if known.is_ok_and(|it| it.iter().any(|(_, text)| !text.trim().is_empty())) {
            return true;
        }
        let rows = store(&self.db, |db| {
            Ok((db.jake_settings()?.met, db.jake_rows()?))
        })
        .await;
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
    async fn heard(&self, seat: &Seated, sent: Moment, told: Told, mark: Mark) {
        let list = told.roster_version.unwrap_or_default();
        if told.generation != seat.ring.generation() || list > seat.roster_version {
            self.world.follow_key();
        }
        if self.gave_back(seat, &told).await {
            return;
        }
        // The account counts on when he is started over. Nothing was written since, and no other
        // computer can have another Jake.
        let empty = told.swept == told.position && seat.alone();
        let theirs = told.position > mark.position && !empty;
        if !mark.follows && !mark.mine {
            let mut choose = theirs && self.has_own().await;
            if choose && self.world.is_copy() {
                // It was his copy before, so there is nothing to choose.
                if let Err(error) = self.make_room().await {
                    tracing::warn!("Jake's copy could not make room for him: {error}");
                    return;
                }
                self.world.no_copy();
                choose = false;
            }
            if choose || !theirs && told.position == 0 && !self.is_met().await {
                // The person says which one they keep, or there is no Jake yet at all.
                let mut state = self.state();
                // One that had a Jake of its own goes on with him. An old copy would be a second one.
                let waits = choose && mark.old_copy;
                state.role = if waits { Role::Away } else { Role::Off };
                state.choose = choose;
                if state.trouble.as_deref() != Some(UNSENT) {
                    state.trouble = waits.then(|| CHOOSE.to_owned());
                }
                state.missing = false;
                return;
            }
        }
        if told.position < mark.position {
            self.state().trouble = Some(OLDER.to_owned());
            return;
        }
        let holds = told.holder.as_deref() == Some(&seat.me);
        let go = {
            let mut state = self.state();
            state.failed = false;
            state.heard = Some(sent);
            if let Some(on) = &told.holder {
                state.last = Some((told.epoch, on.clone()));
            }
            state.missing = false;
            state.choose = false;
            if matches!(state.trouble.as_deref(), Some(UNREACHED | OLDER | CHOOSE)) {
                state.trouble = None;
            }
            if matches!(state.role, Role::Off | Role::Away) {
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
        if freed == Freed::RanOut && (new || state.comes_back(now)) {
            return false;
        }
        let since = now.at - since.waited(now);
        let by = state.last.as_ref().filter(|it| it.0 == state.told.epoch);
        let by = by.map(|it| it.1.as_str());
        may_take(&state.order, &seat.me, state.stay, freed, by, since, now.at)
    }

    /// This computer had a copy of him: what is here makes room for what the account has. His
    /// files are the same ones.
    async fn make_room(&self) -> Result<(), String> {
        let _one = self.moving.lock().await;
        self.room().await.map(drop)
    }

    /// Keeps what is his here in a file and takes it out. Answers where that file is.
    async fn room(&self) -> Result<PathBuf, String> {
        let kept = super::account::set_aside(&self.db).await?;
        // Until all of the other one is here, this computer has none.
        {
            let mut state = self.state();
            state.role = Role::Standby;
            state.ends = true;
        }
        self.world.end().await;
        super::account::clear(&self.db).await?;
        Ok(kept)
    }

    async fn take(&self, seat: &Seated, last: i64) {
        if let Err(why) = self.takes_for_good().await {
            tracing::warn!("{why}");
            return;
        }
        // Counted from before the request: the database cannot have begun later.
        let sent = self.world.now();
        match self.account.take(seat, last).await {
            // This computer began to stop meanwhile.
            Ok(epoch) if self.state().rests.is_some() => {
                let _ = self.account.release(seat, epoch).await;
            }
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
                .is_some_and(|(mine, theirs)| mine < theirs && (mine == 0 || !state.stay));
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
                let others = self.account.mark().is_elsewhere();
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
                let long = |it: Moment| it.passed(now).num_seconds() >= QUIET;
                if !state.alone && state.heard.is_none_or(long) {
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
        {
            // What went wrong the last time is said again when it still does. What was lost is
            // said only once.
            let mut state = self.state();
            let stays = matches!(
                state.trouble.as_deref(),
                Some(UNREACHED | UNSENT | GIVEN_UP)
            );
            if state.failures > 0 && !stays {
                state.trouble = None;
            }
        }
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
        self.greet();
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
        let (swept, holds) = {
            let state = self.state();
            (state.told.swept, state.holds().is_some())
        };
        let pulled = self.account.pull(seat, swept, holds).await?;
        let mark = self.account.mark();
        let order = pulled.names.iter().any(|it| it == "computers");
        if order {
            self.mirror(Some(seat)).await?;
        }
        let mut state = self.state();
        if order {
            // It may be the better one only now.
            state.wished = None;
        }
        if pulled.wrong {
            state.trouble = Some(WRONG.to_owned());
        } else if pulled.missing {
            state.trouble = Some(MISSING.to_owned());
        } else if pulled.newer {
            state.trouble = Some(NEWER.to_owned());
        } else if pulled.late {
            state.trouble = Some(LATE.to_owned());
        } else if !mark.doubt && state.trouble.as_deref() == Some(MISSING) {
            state.trouble = None;
        }
        state.told.position = state.told.position.max(mark.position);
        Ok(())
    }

    /// Sends what was left here for him.
    async fn send(&self, seat: &Seated) -> Result<(), Trouble> {
        let lost = self.account.send(seat).await?;
        let mut state = self.state();
        state.sends = false;
        if lost > 0 {
            state.trouble = Some(UNSENT.to_owned());
        }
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
            self.send(&seat).await?;
        }
        let mark = self.account.mark();
        if mark.mine || self.state().role != Role::Standby {
            return Ok(());
        }
        if told.position > mark.position {
            self.pull(&seat).await?;
        }
        if !mark.follows {
            self.account.set_mark(follow).await?;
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
        self.account.set_mark(follow).await?;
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
            self.send(&seat).await?;
            let mut state = self.state();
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
        }
        let wanted = self.state().wanted.clone();
        if let Some(to) = wanted
            && self.world.idle().await
        {
            let given = self.give(&seat, epoch, Some(&to)).await;
            // It asks again later. Until then he goes on here.
            self.state().wanted = None;
            given?;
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
        let mut waits = self.account.waiting(seat, epoch).await?;
        for it in std::mem::take(&mut waits.all) {
            let from = seat.devices.iter().find(|device| device.id == it.from);
            let far = from.is_none_or(|device| device.kind != "computer");
            match it.content["kind"].as_str() {
                Some("say") => {
                    let message = at_home(it.content);
                    let name = match self.world.say(&message, far).await {
                        Ok(id) => [format!("row/jake_message/{id}")],
                        Err(error) => {
                            tracing::warn!("a message for Jake could not be kept: {error}");
                            waits.unread += 1;
                            waits.stuck.extend(it.old.then_some(it.id));
                            continue;
                        }
                    };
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
                    let request = content["request"].take();
                    self.asked(seat, epoch, it.from, request, far).await?;
                }
                Some("do") => {}
                _ => {
                    self.account.taken(seat, epoch, &it.id).await?;
                }
            }
        }
        let now = self.world.now().at;
        let gone = self.account.give_up(seat, epoch, waits.stuck, now).await?;
        let mut state = self.state();
        state.told.waiting = 0;
        state.changed = true;
        if gone > 0 {
            state.trouble = Some(GIVEN_UP.to_owned());
        } else if state.trouble.as_deref() == Some(GIVEN_UP) {
            // What still waits does not take its place: nobody might have seen it.
        } else if waits.newer > 0 {
            state.trouble = Some(NEWER.to_owned());
        } else if waits.unread > 0 {
            state.trouble = Some(UNREAD.to_owned());
        } else if state.trouble.as_deref() == Some(UNREAD) {
            state.trouble = None;
        }
        Ok(())
    }

    async fn asked(
        &self,
        seat: &Seated,
        epoch: i64,
        from: String,
        request: Value,
        far: bool,
    ) -> Result<(), Trouble> {
        match request["type"].as_str() {
            Some("jake_home") => {
                let mut state = self.state();
                let place = |id: &str| state.order.iter().position(|it| it.id == id);
                let better = place(&from)
                    .zip(place(&seat.me))
                    .is_some_and(|(theirs, mine)| theirs < mine);
                if better || request["mine"] == true && from != seat.me {
                    state.wanted = Some(from);
                }
            }
            // How his computers reach each other over Remote.
            Some("jake_reach") => {
                let name = format!("reach/{from}");
                let desktop = Some(request["desktop"].clone()).filter(Value::is_string);
                self.account.write(seat, epoch, &name, desktop).await?;
            }
            _ => self.world.ask(from, request, far).await,
        }
        Ok(())
    }

    /// Gives him back once the account has everything. With `to` only when all of it worked;
    /// without, this computer stops and has no time left.
    async fn give(&self, seat: &Seated, epoch: i64, to: Option<&str>) -> Result<(), Trouble> {
        self.state().leaving = true;
        if to.is_none()
            && tokio::time::timeout(LAST_WORK, self.world.pack(None))
                .await
                .is_err()
        {
            tracing::debug!("the newest work of Jake's tasks stays here");
        }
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
        {
            let mut state = self.state();
            state.lose();
            state.asked = None;
        }
        // Without an answer it is not known whether that came through: the next look says it.
        released?;
        let _ = tokio::time::timeout(LAST_WORK, self.world.free()).await;
        Ok(())
    }

    /// This computer stops or goes to sleep: what is left is written, and he is free at once for
    /// the next one.
    pub(super) async fn stop(&self) {
        // Another computer may have been let in since it last looked, a second ago.
        if let Seat::In(seat) = self.world.seat()
            && let Err(error) = self.sit(&seat, self.world.now()).await
        {
            tracing::warn!("Jake's place in the account could not be read: {error}");
        }
        self.state().rests = Some(self.world.now());
        // A first upload is not waited for: it goes on the next time.
        let Ok(_one) = tokio::time::timeout(LAST_WORDS, self.moving.lock()).await else {
            return;
        };
        let (holds, alone) = {
            let state = self.state();
            (state.holds(), state.alone)
        };
        let Some((seat, epoch)) = holds else { return };
        let done = if alone {
            // Nobody else takes him, and without a connection he could not be taken back.
            self.state().rests = None;
            let last = self.write_all(&seat, epoch, true);
            let last = tokio::time::timeout(LAST_WORDS, last).await;
            last.unwrap_or(Err(Trouble::Away))
        } else {
            self.give(&seat, epoch, None).await
        };
        if let Err(why) = done {
            tracing::warn!("Jake's last changes or his leaving did not get through: {why}");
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
        let done = self.write_as(&seat, epoch, name, value).await;
        done.map_err(|why| {
            if why == Trouble::Lost {
                let mut state = self.state();
                state.lose();
                state.asked = None;
            }
            why.to_string()
        })
    }

    async fn write_as(
        &self,
        seat: &Seated,
        epoch: i64,
        name: &str,
        value: Value,
    ) -> Result<(), Trouble> {
        let value = Some(value).filter(|it| !it.is_null());
        let done = self.account.write(seat, epoch, name, value.clone()).await;
        if done != Err(Trouble::Behind) {
            return done;
        }
        self.pull(seat).await?;
        self.account.write(seat, epoch, name, value).await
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
        let seat = self.seat().ok_or_else(|| {
            let why = self.state().trouble.clone();
            why.unwrap_or_else(|| "This computer is not one of Jake's.".to_owned())
        })?;
        if content.to_string().len() > MAX_MESSAGE {
            return Err("That is too long to wait for Jake. Send it in parts.".to_owned());
        }
        self.account.leave(&seat, id, &content).await?;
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
            let kept = self.room().await?;
            super::account::move_files(Some(kept.with_extension("files"))).await;
        }
        let chosen = |mark: &mut Mark| (mark.mine, mark.old_copy) = (this, false);
        self.account.set_mark(chosen).await?;
        let mut state = self.state();
        state.choose = false;
        state.trouble.take_if(|it| it == CHOOSE);
        state.asked = None;
        state.role = Role::Unknown;
        drop(state);
        crate::changes::notify(&["jake"], Vec::new());
        Ok(())
    }

    /// The person changed the order or whether he stays.
    pub(super) fn reorder(&self, settings: &JakeSettings) {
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

/// Keeps him in the account for as long as Noyce runs.
pub(super) async fn start(
    db: &Arc<Mutex<Database>>,
    storage: Arc<dyn Storage>,
    world: Arc<dyn World>,
) -> Result<(), String> {
    let house = Arc::new(House::new(db.clone(), storage, world).await?);
    if HOUSE.set(Arc::clone(&house)).is_err() {
        return Ok(());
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
    tokio::spawn(async move {
        let mut news = crate::changes::subscribe();
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                () = house.wake.notified() => {}
            }
            loop {
                use tokio::sync::broadcast::error::TryRecvError;
                match news.try_recv() {
                    Ok(change) if !change.topics.contains(&"jake") => {}
                    Ok(_) | Err(TryRecvError::Lagged(_)) => house.touched(),
                    Err(_) => break,
                }
            }
            house.carry().await;
        }
    });
    Ok(())
}

#[cfg(test)]
#[path = "house_tests.rs"]
mod tests;
