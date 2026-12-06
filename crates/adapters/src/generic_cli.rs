//! User-defined launch metadata for terminal agents.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A terminal agent's local launch configuration.
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Profile {
    /// Stable profile ID assigned by the daemon.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Executable name or absolute path.
    pub command: String,
    /// Literal arguments.
    pub args: Vec<String>,
    /// Optional relative directory within the selected workspace.
    pub directory: String,
    /// Explicit child environment overrides.
    pub env: BTreeMap<String, String>,
    /// Alternate executable followed by its arguments.
    pub resume: Vec<String>,
    /// Optional short display mark.
    pub icon: String,
    /// Option after which the program takes a Claude-style MCP config file (`--mcp-config`),
    /// or empty when it has none.
    pub mcp_config_flag: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_argument_boundaries() {
        let profile: Profile =
            serde_json::from_str(r#"{"command":"example","args":["two words","","--model=test"]}"#)
                .expect("profile");
        assert_eq!(profile.args, ["two words", "", "--model=test"]);
    }
}
