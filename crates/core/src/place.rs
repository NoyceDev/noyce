//! Where a project's folder lives, so a new chat runs where its folder is (issue #711).
//!
//! The agent launcher routes by folder: a `\\wsl.localhost\<distro>\...` folder runs in that
//! distro, any other local folder on this computer. Folders on an SSH machine (or a VM reached
//! over SSH) are not local paths at all; the daemon names their machine from the saved target.

use serde::{Deserialize, Serialize};

/// The environment a project folder belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Place {
    /// This computer (Windows, macOS or Linux), including a Linux build running inside WSL.
    Local,
    /// A WSL distribution on this Windows computer.
    Wsl {
        /// The distribution's registered name.
        distro: String,
    },
    /// A saved SSH machine or VM.
    Ssh {
        /// The saved target's id.
        machine_id: String,
        /// The machine's name, as Settings > Machines shows it.
        machine: String,
        /// The project folder on that machine.
        folder: String,
        /// How Noyce names the folder elsewhere (`ssh://user@host[:port]/folder`): the key of its
        /// project trust and the workspace its chats record.
        workspace: String,
    },
}

impl Place {
    /// The place of a folder on this computer: a WSL share path (`\\wsl.localhost\<distro>\...`
    /// or `\\wsl$\<distro>\...`, either separator) belongs to that distro, anything else to this
    /// computer.
    #[must_use]
    pub fn of_folder(folder: &str) -> Self {
        crate::wsl::distro_of(folder.trim()).map_or(Self::Local, |distro| Self::Wsl {
            distro: distro.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wsl(distro: &str) -> Place {
        Place::Wsl {
            distro: distro.to_owned(),
        }
    }

    #[test]
    fn a_folder_names_the_place_it_runs_in() {
        for (folder, place) in [
            (r"C:\work\shop", Place::Local),
            ("C:/work/shop", Place::Local),
            (r"\\server\share\shop", Place::Local),
            ("/home/a/shop", Place::Local),
            ("/Users/a/shop", Place::Local),
            ("", Place::Local),
            (
                r"\\wsl.localhost\Ubuntu-22.04\home\a\shop",
                wsl("Ubuntu-22.04"),
            ),
            (r"\\wsl$\Debian\home\a\shop", wsl("Debian")),
            ("//wsl.localhost/Ubuntu/home/a", wsl("Ubuntu")),
            (r"\\?\UNC\wsl.localhost\Ubuntu\home\a", wsl("Ubuntu")),
            (r"  \\WSL.LOCALHOST\Ubuntu\home\a  ", wsl("Ubuntu")),
        ] {
            assert_eq!(Place::of_folder(folder), place, "{folder}");
        }
    }

    #[test]
    fn places_serialize_with_their_kind() {
        assert_eq!(
            serde_json::to_value(Place::Local).expect("json"),
            serde_json::json!({"kind": "local"})
        );
        assert_eq!(
            serde_json::to_value(wsl("Ubuntu")).expect("json"),
            serde_json::json!({"kind": "wsl", "distro": "Ubuntu"})
        );
        assert_eq!(
            serde_json::to_value(Place::Ssh {
                machine_id: "t1".into(),
                machine: "oci-vm".into(),
                folder: "/home/dev/app".into(),
                workspace: "ssh://dev@oci/home/dev/app".into(),
            })
            .expect("json"),
            serde_json::json!({"kind": "ssh", "machine_id": "t1", "machine": "oci-vm", "folder": "/home/dev/app", "workspace": "ssh://dev@oci/home/dev/app"})
        );
    }
}
