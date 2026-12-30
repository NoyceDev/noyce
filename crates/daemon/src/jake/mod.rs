//! Jake: watches what the person asked for, turns tickets into tasks and works on them with the
//! person's own agents. The rules are in `noyce_core::jake`; this is what touches the outside.

mod account;
mod accounts;
mod across;
mod app;
mod bitbucket;
mod calendar;
mod chat;
mod chats;
mod control;
mod desk;
pub(crate) mod devices;
mod devices_cloud;
mod engine;
mod far;
mod github;
mod gitlab;
mod guest;
pub(crate) mod hop;
mod house;
mod intake;
mod jira;
mod limits;
mod linear;
pub(crate) mod link;
mod local;
mod mail;
mod memory;
mod nudge;
mod outbox;
mod phone;
mod places;
mod project_view;
mod projects_ready;
mod remind;
mod review;
pub(crate) mod sealed;
mod shell;
pub(crate) mod sign_ins;
mod spot;
mod steps;
mod talks;
mod tools;
mod watch;
mod work;

#[cfg(test)]
mod across_tests;
#[cfg(test)]
mod desk_tests;
#[cfg(test)]
mod engine_tests;
#[cfg(test)]
mod far_tests;
#[cfg(test)]
mod guest_tests;
#[cfg(test)]
mod outbox_tests;
#[cfg(test)]
mod sealed_tests;
#[cfg(test)]
#[cfg(unix)]
mod shell_tests;
#[cfg(test)]
mod sign_ins_tests;
#[cfg(test)]
mod stand_in;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tools_tests;

pub(crate) use accounts::hosts;
pub(crate) use across::{REACHES, on_field};
pub(crate) use chat::{HERE, folder, wrote_meanwhile};
pub(crate) use chats::{late, mark};
#[cfg(test)]
pub(crate) use control::NOT_ON_PHONE;
pub(crate) use control::command;
pub(crate) use engine::{new_worktree, working};
pub(crate) use hop::{answer, rest};
pub(crate) use outbox::CARD;
pub(crate) use places::{listens, receive};
pub(crate) use review::{Review, worktree as review_worktree};
pub(crate) use shell::{Last, last_answer};
pub(crate) use tools::{TELL, call, definitions, needs, only_his, takes_notes};

use noyce_store::Database;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Mutex;

/// How often Jake looks at what is due. Off, this reads one setting.
const TICK: Duration = Duration::from_secs(15);

/// Ends what he runs here as soon as he may be on another computer.
async fn end(db: Arc<Mutex<Database>>, engine: engine::Engine) {
    let mut left: Option<std::time::Instant> = None;
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        if !hop::must_end() {
            left = None;
        } else if left.is_none_or(|it| it.elapsed() >= TICK) {
            engine.leave().await;
            chat::leave(&db).await;
            left = Some(std::time::Instant::now());
        }
    }
}

/// Runs Jake for as long as Noyce runs. He does nothing until the person turns him on.
pub(crate) async fn serve(db: Arc<Mutex<Database>>) {
    let engine = engine::Engine::new(db.clone());
    std::sync::LazyLock::force(&chat::SINCE);
    // Everything below asks whether he is here. When he is, what was written just before Noyce
    // closed is answered.
    hop::start(&db).await;
    tokio::spawn(end(db.clone(), engine.clone()));
    tokio::spawn(remind::serve(db.clone()));
    tokio::spawn(places::serve(db.clone()));
    tokio::spawn(nudge::serve(db.clone()));
    tokio::spawn(hop::serve(db.clone()));
    tokio::spawn(crate::insights::serve());
    tokio::spawn(devices::serve());
    tokio::spawn(projects_ready::serve(db.clone()));
    let mut watcher = watch::Watcher::new(db.clone(), crate::connections::Endpoints::live());
    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        // Also where he is not any more: what he said there stayed there.
        if let Err(error) = chat::tidy(&db).await {
            tracing::warn!("Jake's old messages could not be deleted: {error}");
        }
        if !hop::here() {
            continue;
        }
        chat::rest(&db).await;
        if let Err(error) = watcher.tick().await {
            tracing::warn!("Jake could not look for news: {error}");
        }
        if let Err(error) = chats::look(&db).await {
            tracing::warn!("Jake could not look into a chat he wrote to: {error}");
        }
        across::look(&db);
        if let Err(error) = engine.tick().await {
            tracing::warn!("Jake could not go on with his tasks: {error}");
        }
    }
}
