//! Where Jake's memory is kept: `memory/<project>.md` and `memory/me.md` in Noyce's folder, for
//! the person to read and change. Never part of account sync.

use noyce_core::jake::memory_digest;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// What is known about the person.
pub(super) const ME: &str = "me";

/// Two agents may add something at the same time.
static WRITING: Mutex<()> = Mutex::new(());

fn file(name: &str) -> Result<PathBuf, String> {
    let plain = |it: char| it.is_ascii_alphanumeric() || it == '-' || it == '_';
    if name.is_empty() || name.len() > 80 || !name.chars().all(plain) {
        return Err("There is no memory of that name.".to_owned());
    }
    let folder = noyce_platform::noyce_home().join("memory");
    Ok(folder.join(format!("{name}.md")))
}

/// The memory of a project id, or of [`ME`]. Empty when there is none.
pub(super) fn read(name: &str) -> Result<String, String> {
    match std::fs::read(file(name)?) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(_) => Err("Noyce could not read that memory.".to_owned()),
    }
}

/// Every memory, by name.
pub(super) fn all() -> Vec<(String, String)> {
    let folder = noyce_platform::noyce_home().join("memory");
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let names = files.filter_map(|it| {
        let name = it.file_name().into_string().ok()?;
        name.strip_suffix(".md").map(str::to_owned)
    });
    names
        .filter_map(|it| Some((it.clone(), read(&it).ok()?)))
        .collect()
}

/// Deletes a memory.
pub(super) fn remove(name: &str) {
    if let Ok(file) = file(name) {
        let _ = std::fs::remove_file(file);
    }
}

/// Changes a memory. `work` gets what is there and gives the new text, and an answer.
pub(super) fn change<T>(
    name: &str,
    work: impl FnOnce(&str) -> Result<(Option<String>, T), String>,
) -> Result<T, String> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let (text, answer) = work(&read(name)?)?;
    if let Some(text) = text {
        noyce_platform::write_private_file(&file(name)?, text.as_bytes())
            .map_err(|_| "Noyce could not save that memory.".to_owned())?;
    }
    Ok(answer)
}

/// What an agent is told before it works on a project.
pub(super) fn digest(project: &str) -> String {
    let text = |name| read(name).unwrap_or_default();
    memory_digest(&text(project), &text(ME))
}

/// What is remembered about a project alone.
pub(super) fn project_digest(project: &str) -> String {
    memory_digest(&read(project).unwrap_or_default(), "")
}

/// The project a folder belongs to, worktrees included. Reads Git.
pub(super) fn project_of(folder: &str) -> String {
    let folder = noyce_pty::mcp_servers::main_checkout(Path::new(folder))
        .unwrap_or_else(|| PathBuf::from(folder));
    let seen = noyce_core::Project::from_origin(None, &folder.to_string_lossy(), None);
    noyce_ingest::resolve_project(&seen).id
}
