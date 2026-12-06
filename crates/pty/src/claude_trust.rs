//! Claude Code (2.1.336 and later) stops at an "Adding a new directory ... Yes, add it" screen for
//! every `--add-dir` folder it was not trusted in. Noyce passes one such folder itself: its own
//! attachments folder (see `attachment_access_args`). Claude records trust per folder in its own
//! config (`projects["C:/path"].hasTrustDialogAccepted`), and trust in a folder covers everything
//! below it, so marking Noyce's attachments folder there once means the screen never appears.
//!
//! Only that one entry is ever written, only when it is missing, and only into a config file
//! Claude already created. Any other folder, including the person's projects, is left to them.

use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The config file the Claude Code that this process starts reads: `$CLAUDE_CONFIG_DIR/.claude.json`
/// (a Noyce account profile sets it), else `~/.claude.json`.
pub(crate) fn config_path() -> PathBuf {
    match std::env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(".claude.json"),
        None => noyce_platform::user_home_dir().join(".claude.json"),
    }
}

/// A folder the way Claude keys it: forward slashes, no `\\?\` prefix, no trailing slash.
pub(crate) fn config_key(dir: &Path) -> String {
    let text = dir.to_string_lossy().replace('\\', "/");
    let text = text.strip_prefix("//?/").unwrap_or(&text);
    let trimmed = text.trim_end_matches('/');
    if trimmed.is_empty() { "/" } else { trimmed }.to_owned()
}

fn covers(parent: &str, child: &str) -> bool {
    let (parent, child) = if cfg!(windows) {
        (parent.to_ascii_lowercase(), child.to_ascii_lowercase())
    } else {
        (parent.to_owned(), child.to_owned())
    };
    child == parent
        || child
            .strip_prefix(&parent)
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether `config` already trusts `key` or a folder above it.
fn trusted(config: &Value, key: &str) -> bool {
    config
        .get("projects")
        .and_then(Value::as_object)
        .is_some_and(|projects| {
            projects.iter().any(|(folder, entry)| {
                entry.get("hasTrustDialogAccepted") == Some(&Value::Bool(true))
                    && covers(folder, key)
            })
        })
}

/// Marks `dir` trusted in the Claude config at `path`. `Ok(true)` when it wrote, `Ok(false)` when
/// there was nothing to do (already trusted, or no config yet: Claude asks its first-run
/// questions then, and Noyce does not write a config it never saw).
pub(crate) fn trust_folder_in(path: &Path, dir: &Path) -> std::io::Result<bool> {
    let Ok(before) = std::fs::read(path) else {
        return Ok(false);
    };
    let mut config: Value = serde_json::from_slice(&before).map_err(std::io::Error::other)?;
    let key = config_key(dir);
    if trusted(&config, &key) {
        return Ok(false);
    }
    let Some(root) = config.as_object_mut() else {
        return Ok(false);
    };
    let projects = root.entry("projects").or_insert_with(|| json!({}));
    let Some(projects) = projects.as_object_mut() else {
        return Ok(false);
    };
    let entry = projects.entry(key).or_insert_with(|| json!({}));
    let Some(entry) = entry.as_object_mut() else {
        return Ok(false);
    };
    entry.insert("hasTrustDialogAccepted".to_owned(), Value::Bool(true));
    let bytes = serde_json::to_vec_pretty(&config).map_err(std::io::Error::other)?;
    // Written beside it and moved into place, and only if Claude did not rewrite the file in the
    // meantime: a running Claude saves this file too, and its version must win.
    let pending = path.with_extension(format!("json.noyce-{}", std::process::id()));
    std::fs::write(&pending, bytes)?;
    if std::fs::read(path).ok().as_deref() != Some(before.as_slice()) {
        let _ = std::fs::remove_file(&pending);
        return Ok(false);
    }
    std::fs::rename(&pending, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&pending);
    })?;
    Ok(true)
}

/// Marks Noyce's attachments folder trusted for the Claude Code this process starts.
pub(crate) fn trust_attachments_folder() {
    let root = noyce_platform::attachments_root();
    let root = root.canonicalize().unwrap_or(root);
    trust_attachments_folder_when(
        noyce_platform::is_isolated_or_dev_copy(),
        &config_path(),
        &root,
    );
}

fn trust_attachments_folder_when(isolated_or_dev: bool, path: &Path, root: &Path) {
    if isolated_or_dev {
        tracing::info!(
            path = %path.display(),
            "Claude Code config left alone: running an isolated NOYCE_HOME or dev copy"
        );
        return;
    }
    match trust_folder_in(path, root) {
        Ok(true) => tracing::info!("marked Noyce's attachments folder trusted for Claude Code"),
        Ok(false) => {}
        Err(error) => {
            tracing::warn!(%error, "could not mark the attachments folder trusted for Claude Code")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_match_how_claude_writes_folders() {
        assert_eq!(
            config_key(Path::new(r"\\?\C:\Users\Me\.noyce\attachments\")),
            "C:/Users/Me/.noyce/attachments"
        );
        assert_eq!(
            config_key(Path::new("/home/me/.noyce/attachments/")),
            "/home/me/.noyce/attachments"
        );
    }

    #[test]
    fn only_noyces_folder_is_added_once_and_nothing_else_changes() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(".claude.json");
        let attachments = Path::new("/home/me/.noyce/attachments");
        // No config yet: Claude has not run, so nothing is written.
        assert!(!trust_folder_in(&path, attachments).expect("missing"));
        assert!(!path.exists());

        let original = json!({
            "numStartups": 3,
            "projects": {
                "/home/me/app": {"hasTrustDialogAccepted": false, "allowedTools": ["Bash"]},
                "/home/me/other": {"hasTrustDialogAccepted": true}
            }
        });
        std::fs::write(&path, original.to_string()).expect("write");
        assert!(trust_folder_in(&path, attachments).expect("first"));
        let saved: Value =
            serde_json::from_slice(&std::fs::read(&path).expect("read")).expect("json");
        assert_eq!(
            saved["projects"]["/home/me/.noyce/attachments"],
            json!({"hasTrustDialogAccepted": true})
        );
        assert_eq!(
            saved["projects"]["/home/me/app"], original["projects"]["/home/me/app"],
            "another folder is untouched"
        );
        assert_eq!(
            saved["projects"]["/home/me/other"],
            original["projects"]["/home/me/other"]
        );
        assert_eq!(saved["numStartups"], 3);
        assert_eq!(
            saved["projects"].as_object().map(serde_json::Map::len),
            Some(3)
        );
        // Already trusted: no second write.
        assert!(!trust_folder_in(&path, attachments).expect("again"));
        assert!(!trust_folder_in(&path, &attachments.join("chat-1")).expect("below"));
        // No stray files are left beside the config.
        assert_eq!(std::fs::read_dir(dir.path()).expect("list").count(), 1);
    }

    #[test]
    fn a_trusted_parent_already_covers_it_and_a_neighbour_does_not() {
        let config = json!({"projects": {"/home/me": {"hasTrustDialogAccepted": true}, "/srv/x": {"hasTrustDialogAccepted": true}}});
        assert!(trusted(&config, "/home/me/.noyce/attachments"));
        assert!(!trusted(&config, "/srv/xy/attachments"));
        assert!(!trusted(
            &json!({"projects": {"/home/me": {}}}),
            "/home/me/a"
        ));
    }

    #[test]
    fn an_unreadable_config_is_never_overwritten() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(".claude.json");
        std::fs::write(&path, "{ not json").expect("write");
        assert!(trust_folder_in(&path, Path::new("/a")).is_err());
        assert_eq!(std::fs::read_to_string(&path).expect("read"), "{ not json");
    }

    #[test]
    fn isolated_or_dev_copy_skips_claude_config() {
        let dir = tempfile::tempdir().expect("dir");
        let path = dir.path().join(".claude.json");
        let original = r#"{"numStartups":1,"projects":{"/repo":{"hasTrustDialogAccepted":true}}}"#;
        std::fs::write(&path, original).expect("write");
        let attachments = dir.path().join("noyce-home").join("attachments");
        trust_attachments_folder_when(true, &path, &attachments);
        assert_eq!(std::fs::read_to_string(&path).expect("read"), original);
    }
}
