//! Legacy single-profile Discord lease facade delegating to [`crate::bot_lease`].

use crate::bots::ConnectorKind;
use noyce_core::profiles::DEFAULT_PROFILE_ID;
use serde_json::Value;

pub(crate) use crate::bot_lease::Role;

/// Whether this computer may answer for the default profile's Discord bot.
pub(crate) fn active() -> bool {
    crate::bot_lease::active(DEFAULT_PROFILE_ID, ConnectorKind::Discord)
}

/// Asks to run the default Discord bot here; the next check takes the lease.
pub(crate) fn request_takeover() {
    crate::bot_lease::request_takeover(DEFAULT_PROFILE_ID, ConnectorKind::Discord);
}

/// This computer's display name.
pub(crate) fn machine_name() -> String {
    crate::bot_lease::machine_name()
}

/// Seals this computer's name so only computers with the token can read it.
pub(crate) fn seal(token: &str, name: &str) -> String {
    crate::bot_lease::seal(ConnectorKind::Discord, token, name)
}

/// Opens a name sealed by [`seal`]; `None` when it was sealed with another token.
pub(crate) fn open(token: &str, sealed: &str) -> Option<String> {
    crate::bot_lease::open(ConnectorKind::Discord, token, sealed)
}

/// What Settings shows for default profile Discord lease.
pub(crate) fn snapshot() -> Value {
    crate::bot_lease::snapshot(DEFAULT_PROFILE_ID, ConnectorKind::Discord)
}

/// One check: claim, renew, take over or just look, and update the role.
pub(crate) async fn tick(client: &reqwest::Client, api: &str, home: &std::path::Path, token: &str) {
    crate::bot_lease::tick(
        None,
        client,
        api,
        home,
        DEFAULT_PROFILE_ID,
        ConnectorKind::Discord,
        token,
    )
    .await;
}

/// Puts this computer in a role directly, for tests that are not about the lease.
pub(crate) fn set_role(role: Role) {
    crate::bot_lease::reset_default_discord_for_role(role);
}
