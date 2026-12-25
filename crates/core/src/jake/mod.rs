//! Jake, the assistant that runs the person's own agents while they are away: what the watched
//! sources report, what to do about it, and how a task moves through its steps. Pure rules; the
//! daemon does the watching and the work.

mod chat;
mod day;
mod draft;
pub mod home;
mod hop;
pub mod join;
pub mod keyring;
mod list;
mod load;
pub mod lost;
mod memory;
mod mood;
mod morning;
mod nudge;
mod picker;
mod pipeline;
mod poll;
mod projects;
mod prompt;
pub mod recovery;
mod reminder;
pub mod roster;
mod rules;
mod seen;
mod types;
pub mod vault;

pub use chat::*;
pub use day::*;
pub use draft::*;
pub use hop::*;
pub use list::*;
pub use load::*;
pub use memory::*;
pub use mood::*;
pub use morning::*;
pub use nudge::*;
pub use picker::*;
pub use pipeline::*;
pub use poll::*;
pub use projects::*;
pub use prompt::*;
pub use reminder::*;
pub use rules::*;
pub use seen::*;
pub use types::*;
