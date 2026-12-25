//! The person's machines Jake can run on. Which one has him is decided in [`super::home`].

use serde::{Deserialize, Serialize};

/// One machine Jake may run on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JakeMachine {
    /// Its id in the account's list of computers.
    pub id: String,
    /// What the person calls it.
    pub name: String,
}

impl JakeMachine {
    /// Whether the person means this one, by its id or its name.
    #[must_use]
    pub fn is(&self, called: &str) -> bool {
        self.id == called || self.name.eq_ignore_ascii_case(called.trim())
    }
}
