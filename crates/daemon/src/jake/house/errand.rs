//! An errand: a computer that waits writes something of the person's sign-ins to the account while
//! nobody has Jake. With Stay on and his computer off for a day, the sign-ins all of the person's
//! computers share would run out otherwise.
//!
//! It takes the epoch as a computer does that takes him, so two never do it at once and a home
//! that comes back is refused or waits. He never begins here with it: the role stays
//! [`Role::Standby`]. Before it is taken that is noted on the disk, so one that was cut off gives
//! back what it took, and does not find itself the computer that has him.

use super::super::account::{Seated, Told, Trouble};
use super::super::sign_ins::{self, Work};
use super::{House, Moment, Role, Standing, State};
use crate::automation::store;
use futures_util::future::BoxFuture;
use noyce_store::Database;
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Mutex;

/// Nobody has had him for this long, in seconds: twice what the database keeps him for one that
/// says nothing, so one that comes in his place has come.
const NOBODY: i64 = 60;
/// Something begins only this long after he was taken. A service may take 15 seconds to answer,
/// and what it answers has to be written before the database lets him go.
const BEGINS: i64 = 5;
/// This computer goes again after this long. What could not be done is not tried all the time.
const AGAIN: i64 = 300;
/// The pref with the account and the epoch an errand began from.
const NOTE: &str = "jake_errand";

/// The account as an errand has it.
struct Errand {
    house: Arc<House>,
    seat: Arc<Seated>,
    epoch: i64,
    began: Moment,
}

impl sign_ins::Account for Errand {
    fn standing(&self) -> Standing {
        if self.began.passed(self.house.world.now()).num_seconds() < BEGINS {
            Standing::Holder
        } else {
            Standing::Unknown
        }
    }

    fn read(&self, name: &str) -> Option<Value> {
        self.house.account.read(name)
    }

    fn write<'a>(&'a self, name: &'a str, value: Value) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let done = self.house.write_as(&self.seat, self.epoch, name, value);
            done.await.map_err(|why| why.to_string())
        })
    }

    fn me(&self) -> String {
        self.seat.me.clone()
    }

    fn safe<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Option<Value>> {
        Box::pin(self.house.account.safe(&self.seat, name))
    }

    fn keep_safe<'a>(
        &'a self,
        name: &'a str,
        value: Option<Value>,
    ) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            let kept = &self.house.account;
            kept.keep_safe(&self.seat, name, value.as_ref()).await
        })
    }

    fn leave(&self, _: Value) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Err("Nobody has Jake now.".to_owned()) })
    }

    fn changed(&self) -> BoxFuture<'_, ()> {
        Box::pin(std::future::pending())
    }
}

/// One errand at a time, and none is left behind when it ends in any way.
struct Going(Arc<House>);

impl Drop for Going {
    fn drop(&mut self) {
        self.0.state().errand = false;
    }
}

impl State {
    /// Whether he stays on another computer, so this one never takes him.
    pub(super) fn waits_for_first(&self) -> bool {
        let me = self.seat.as_ref().map(|it| it.me.as_str());
        self.stay && self.order.first().map(|it| it.id.as_str()) != me
    }

    fn may_go(&self, now: Moment) -> bool {
        let long = |it: Moment, secs: i64| it.waited(now).num_seconds() >= secs;
        let told = &self.told;
        let waits = self.role == Role::Standby
            && !self.alone
            && !self.errand
            && !self.failed
            && !self.missing
            && self.rests.is_none();
        waits
            && told.age_ms.is_some_and(|it| it >= NOBODY * 1_000)
            && self.went.is_none_or(|it| long(it, AGAIN))
            // One that may take him does that instead.
            && (self.waits_for_first() || self.free.is_some_and(|it| long(it.1, NOBODY)))
    }
}

impl House {
    /// What was noted before Noyce was started again.
    pub(super) async fn noted(db: &Arc<Mutex<Database>>) -> Option<(String, i64)> {
        let note = store(db, |db| db.conn_query_pref(NOTE)).await.ok()??;
        serde_json::from_str(&note).ok()?
    }

    async fn note(&self, note: Option<(String, i64)>) -> Result<(), String> {
        let text = serde_json::to_string(&note).map_err(|error| error.to_string())?;
        store(&self.db, move |db| db.conn_execute_pref(NOTE, &text)).await?;
        self.state().noted = note;
        Ok(())
    }

    /// Whether an errand could begin now.
    pub(in crate::jake) fn may_go(&self) -> bool {
        let mark = self.account.mark();
        mark.follows && !mark.mine && self.state().may_go(self.world.now())
    }

    /// Does `work` with the account of the computer that has him, when nobody does. Does nothing
    /// otherwise: it is asked again.
    pub(in crate::jake) async fn errand(self: &Arc<Self>, work: Work) {
        if !self.may_go() {
            return;
        }
        let began = {
            let mut state = self.state();
            let Some(seat) = state.seat.clone().filter(|_| !state.errand) else {
                return;
            };
            state.errand = true;
            state.errands += 1;
            (seat, state.told.epoch)
        };
        let going = Going(Arc::clone(self));
        // On its own, so it is finished also when whoever asked for it is gone.
        let done = tokio::spawn(async move {
            let (seat, last) = began;
            if let Err(why) = going.0.go(&seat, last, work).await {
                tracing::debug!("nothing was done in the account while nobody has Jake: {why}");
            }
        });
        if done.await.is_err() {
            tracing::warn!("what was done in the account while nobody has Jake was cut off");
        }
    }

    async fn go(
        self: &Arc<Self>,
        seat: &Arc<Seated>,
        last: i64,
        work: Work,
    ) -> Result<(), Trouble> {
        // Whoever has this lock may wait for a sign-in, so it is not waited for.
        let Ok(_one) = self.moving.try_lock() else {
            return Ok(());
        };
        let began = self.world.now();
        self.state().went = Some(began);
        self.note(Some((seat.owner.clone(), last))).await?;
        // Refused or without an answer the note stays: this request, or one before it, may have
        // taken him all the same. The next look says so.
        let epoch = self.account.take(seat, last).await?;
        // Another one may have done it a moment ago.
        let read = self.pull(seat).await;
        if read.is_ok() {
            let errand = Errand {
                house: Arc::clone(self),
                seat: Arc::clone(seat),
                epoch,
                began,
            };
            work(Arc::new(errand)).await;
        }
        let released = self.account.release(seat, epoch).await;
        {
            let mut state = self.state();
            state.told.epoch = epoch;
            state.told.holder = None;
            state.told.released = true;
            state.told.age_ms = Some(0);
            state.free = None;
            state.asked = None;
        }
        released?;
        self.note(None).await?;
        read
    }

    /// Gives back what an errand took that was cut off. True when this was such a one, or may
    /// still be.
    pub(super) async fn gave_back(&self, seat: &Seated, told: &Told) -> bool {
        let Some((owner, last)) = self.state().noted.clone() else {
            return false;
        };
        let same = owner == seat.owner;
        let his = same && told.epoch == last + 1 && told.holder.as_deref() == Some(&seat.me);
        if his && let Err(why) = self.account.release(seat, told.epoch).await {
            tracing::debug!("Jake was not given back yet: {why}");
            return true;
        }
        if his {
            self.state().asked = None;
        }
        // From the same epoch, a request that is still on its way could take him. That note is in
        // nobody's way: another errand from there writes the same one.
        if (!same || told.epoch > last)
            && let Err(why) = self.note(None).await
        {
            tracing::warn!("{why}");
        }
        his
    }

    /// This computer takes him for good, so what an errand noted does not count any more.
    pub(super) async fn takes_for_good(&self) -> Result<(), String> {
        if self.state().noted.is_none() {
            return Ok(());
        }
        self.note(None).await
    }

    /// The only computer, which was started without a connection: nobody else can have him.
    pub(in crate::jake) fn is_cut_off_alone(&self) -> bool {
        let state = self.state();
        state.role == Role::Unknown && state.alone && state.failed
    }
}
