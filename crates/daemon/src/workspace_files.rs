//! Read-only workspace file listing and reading confined to a session's workspace.

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::Mutex;

pub(crate) const MAX_LIST_ENTRIES: usize = 200;
/// Most directories one recursive listing reads before it reports truncation.
const MAX_RECURSIVE_DIRS: usize = 5_000;
/// Most directory entries one recursive listing examines before it reports truncation.
const MAX_RECURSIVE_ITEMS: usize = 50_000;
static SAVE_LOCK: StdMutex<()> = StdMutex::new(());

/// Query parameters for listing a directory inside a workspace.
#[derive(Debug, Deserialize)]
pub(crate) struct RepoFilesQuery {
    /// Workspace root path.
    pub repo: String,
    /// Optional relative subdirectory path inside the workspace.
    #[serde(default)]
    pub path: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct WorkspaceEntry {
    name: String,
    path: String,
    kind: &'static str,
    size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct WorkspaceListing {
    path: String,
    entries: Vec<WorkspaceEntry>,
    truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileAccessError {
    BadPath(&'static str),
    Conflict,
    NotFound,
    Io,
}

impl FileAccessError {
    pub(crate) fn status_code(&self) -> StatusCode {
        match self {
            Self::BadPath(_) => StatusCode::BAD_REQUEST,
            Self::Conflict => StatusCode::CONFLICT,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Io => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub(crate) fn message(&self) -> &'static str {
        match self {
            Self::BadPath(msg) => msg,
            Self::Conflict => "File changed on disk. Review the latest version before saving.",
            Self::NotFound => "Path not found in workspace",
            Self::Io => "Could not read workspace path",
        }
    }
}

pub(crate) fn validate_relative_path(
    raw: &str,
    allow_empty: bool,
) -> Result<PathBuf, FileAccessError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "." {
        return if allow_empty {
            Ok(PathBuf::new())
        } else {
            Err(FileAccessError::BadPath("File path is required"))
        };
    }
    if trimmed.len() > 1024 || trimmed.chars().any(char::is_control) {
        return Err(FileAccessError::BadPath("Invalid workspace path"));
    }
    let normalized = trimmed.replace('\\', "/");
    let mut clean = PathBuf::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => {
                let name = part.to_string_lossy();
                if name.eq_ignore_ascii_case(".git") || (cfg!(windows) && name.contains(':')) {
                    return Err(FileAccessError::BadPath("Invalid workspace path"));
                }
                clean.push(part);
            }
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(FileAccessError::BadPath(
                    "Path must stay within the session workspace",
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() && !allow_empty {
        return Err(FileAccessError::BadPath("File path is required"));
    }
    Ok(clean)
}

/// Strips at most two trailing `:<digits>` suffixes (line / column), never touching a leading Windows drive (`C:`).
fn strip_line_suffix(mut text: &str) -> &str {
    for _ in 0..2 {
        let Some((head, tail)) = text.rsplit_once(':') else {
            break;
        };
        if head.len() >= 2
            && !head.ends_with(['/', '\\'])
            && !tail.is_empty()
            && tail.bytes().all(|b| b.is_ascii_digit())
        {
            text = head;
        } else {
            break;
        }
    }
    text
}

/// Decodes a file reference or `file://` URL (stripping `#fragment`, `?query`, and trailing
/// `:line[:col]`) and returns `(normalized_forward_slash_path, was_file_url)`.
pub(crate) fn decode_file_link(raw: &str) -> Option<(String, bool)> {
    let trimmed = raw.trim();
    let without_fragment = trimmed.split('#').next().unwrap_or(trimmed);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    let is_url = without_query.len() > 5 && without_query[..5].eq_ignore_ascii_case("file:");
    let mut target = if is_url {
        let stripped = without_query[5..].trim_start_matches('/');
        let mut decoded = percent_decode(stripped)?;
        // `file:///C:/x` is a drive path; `file:///home/x` a POSIX one.
        if !has_drive(&decoded) {
            decoded.insert(0, '/');
        }
        decoded
    } else {
        without_query.to_owned()
    };
    target = strip_line_suffix(&target).replace('\\', "/");
    Some((target, is_url))
}

/// Resolves an agent file path or `file://` URL against extra trusted read-only roots
/// (such as Antigravity's `brain` directories). Relative paths and paths outside every
/// canonical root return `None`.
pub(crate) fn resolve_extra_roots(roots: &[PathBuf], raw: &str) -> Option<PathBuf> {
    let (decoded, _) = decode_file_link(raw)?;
    let candidate = crate::attachments::from_agent_path(&decoded);
    if !candidate.is_absolute() {
        return None;
    }
    let file = candidate.canonicalize().ok()?;
    if !file.is_file() {
        return None;
    }
    roots
        .iter()
        .any(|root| root.canonicalize().is_ok_and(|cr| file.starts_with(&cr)))
        .then_some(file)
}

/// A link the agent wrote as a `file:` URL or an absolute path (Antigravity does), turned into a
/// path inside the chat's folder. Relative paths pass through unchanged (minus `#fragment` / `:line`).
/// Windows (`C:/...`), POSIX and WSL spellings (`/home/a/x` for a `\\wsl.localhost\<distro>` folder)
/// are matched, separators and (on Windows) case ignored. Anything outside the folder is refused.
pub(crate) fn workspace_relative(root: &Path, raw: &str) -> Result<String, FileAccessError> {
    const OUTSIDE: FileAccessError =
        FileAccessError::BadPath("That file is outside this chat's folder, so it cannot open here");
    let (target, is_url) =
        decode_file_link(raw).ok_or(FileAccessError::BadPath("Invalid workspace path"))?;
    let wsl_root = noyce_core::wsl::unc_to_linux(&root.to_string_lossy()).is_some();
    // In a WSL chat a path starting with one `/` is a Linux absolute path the agent wrote.
    let linux_absolute = wsl_root && target.starts_with('/') && !target.starts_with("//");
    // Relative paths (and paths rooted at the chat folder, as the app sends them) pass through.
    if !(is_url || linux_absolute || has_drive(&target) || target.starts_with("//")) {
        return Ok(target);
    }
    let root_text = root.to_string_lossy().replace('\\', "/");
    let mut roots = vec![root_text.clone()];
    if let Some((_, linux)) = noyce_core::wsl::unc_to_linux(&root.to_string_lossy()) {
        roots.push(linux);
    }
    let fold = |s: &str| {
        if cfg!(windows) || has_drive(s) {
            s.to_lowercase()
        } else {
            s.to_owned()
        }
    };
    for base in roots {
        let base = base.trim_end_matches('/');
        let (t, b) = (fold(&target), fold(base));
        if t == b {
            return Ok(String::new());
        }
        if let Some(rest) = t.strip_prefix(&format!("{b}/")) {
            // Keep the original spelling of the rest of the path.
            let start = target.len() - rest.len();
            return Ok(target[start..].to_owned());
        }
    }
    Err(OUTSIDE)
}

fn has_drive(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

pub(crate) fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

pub(crate) fn canonical_confined_path(
    root: &Path,
    rel: &Path,
) -> Result<(PathBuf, PathBuf), FileAccessError> {
    let canonical_root = root
        .canonicalize()
        .map_err(|_| FileAccessError::BadPath("Workspace folder is unavailable"))?;
    if !canonical_root.is_dir() {
        return Err(FileAccessError::BadPath("Workspace folder is unavailable"));
    }
    let target = if rel.as_os_str().is_empty() {
        canonical_root.clone()
    } else {
        canonical_root.join(rel)
    };
    let canonical_target = target
        .canonicalize()
        .map_err(|_| FileAccessError::NotFound)?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(FileAccessError::BadPath(
            "Path escapes the session workspace",
        ));
    }
    Ok((canonical_root, canonical_target))
}

fn list_workspace_dir(root: &Path, rel_raw: &str) -> Result<WorkspaceListing, FileAccessError> {
    let rel = validate_relative_path(rel_raw, true)?;
    let (canonical_root, canonical_dir) = canonical_confined_path(root, &rel)?;
    if !canonical_dir.is_dir() {
        return Err(FileAccessError::BadPath("Target is not a directory"));
    }
    let read_dir = std::fs::read_dir(&canonical_dir).map_err(|_| FileAccessError::Io)?;
    let mut entries = Vec::new();
    for item in read_dir.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name == ".git" {
            continue;
        }
        let Ok(canonical_entry) = item.path().canonicalize() else {
            continue;
        };
        if !canonical_entry.starts_with(&canonical_root) {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&canonical_entry) else {
            continue;
        };
        let is_dir = metadata.is_dir();
        if !is_dir && !metadata.is_file() {
            continue;
        }
        let entry_rel = if rel.as_os_str().is_empty() {
            name.clone()
        } else {
            format!("{}/{}", rel.to_string_lossy().replace('\\', "/"), name)
        };
        entries.push(WorkspaceEntry {
            name,
            path: entry_rel,
            kind: if is_dir { "dir" } else { "file" },
            size: (!is_dir).then_some(metadata.len()),
        });
    }
    entries.sort_by(|a, b| {
        let a_dir = a.kind == "dir";
        let b_dir = b.kind == "dir";
        b_dir.cmp(&a_dir).then_with(|| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        })
    });
    let truncated = entries.len() > MAX_LIST_ENTRIES;
    entries.truncate(MAX_LIST_ENTRIES);
    Ok(WorkspaceListing {
        path: rel.to_string_lossy().replace('\\', "/"),
        entries,
        truncated,
    })
}

fn list_workspace_files_recursive(
    root: &Path,
    rel_raw: &str,
) -> Result<WorkspaceListing, FileAccessError> {
    let rel = validate_relative_path(rel_raw, true)?;
    let (canonical_root, canonical_dir) = canonical_confined_path(root, &rel)?;
    if !canonical_dir.is_dir() {
        return Err(FileAccessError::BadPath("Target is not a directory"));
    }
    let mut entries = Vec::new();
    // Directory links may point back at an ancestor or alias a sibling, so a
    // canonical directory is listed once (under the first path reaching it),
    // and the total number of directories and entries examined is capped so a
    // directory-only tree cannot keep this blocking worker busy.
    let mut visited = std::collections::HashSet::new();
    visited.insert(canonical_dir.clone());
    let mut queue = std::collections::VecDeque::new();
    queue.push_back((canonical_dir, rel.to_string_lossy().replace('\\', "/")));
    let mut truncated = false;
    let mut dirs_read = 0usize;
    let mut items_seen = 0usize;
    while let Some((dir_path, dir_rel)) = queue.pop_front() {
        dirs_read += 1;
        if dirs_read > MAX_RECURSIVE_DIRS {
            truncated = true;
            break;
        }
        let Ok(read_dir) = std::fs::read_dir(&dir_path) else {
            continue;
        };
        for item in read_dir.flatten() {
            items_seen += 1;
            if items_seen > MAX_RECURSIVE_ITEMS {
                truncated = true;
                break;
            }
            let name = item.file_name().to_string_lossy().into_owned();
            if matches!(
                name.as_str(),
                ".git" | "node_modules" | "target" | ".next" | "dist"
            ) {
                continue;
            }
            let Ok(canonical_entry) = item.path().canonicalize() else {
                continue;
            };
            if !canonical_entry.starts_with(&canonical_root) {
                continue;
            }
            let Ok(metadata) = std::fs::metadata(&canonical_entry) else {
                continue;
            };
            let entry_rel = if dir_rel.is_empty() {
                name.clone()
            } else {
                format!("{dir_rel}/{name}")
            };
            if metadata.is_dir() {
                if visited.insert(canonical_entry.clone()) {
                    queue.push_back((canonical_entry, entry_rel));
                }
            } else if metadata.is_file() {
                if entries.len() >= MAX_LIST_ENTRIES {
                    truncated = true;
                    break;
                }
                entries.push(WorkspaceEntry {
                    name,
                    path: entry_rel,
                    kind: "file",
                    size: Some(metadata.len()),
                });
            }
        }
        if truncated {
            break;
        }
    }
    entries.sort_by(|a, b| {
        a.path
            .to_ascii_lowercase()
            .cmp(&b.path.to_ascii_lowercase())
    });
    Ok(WorkspaceListing {
        path: rel.to_string_lossy().replace('\\', "/"),
        entries,
        truncated,
    })
}

/// Largest file the editor saves; bigger files are only previewed.
pub(crate) const MAX_SAVE_BYTES: usize = 1024 * 1024;

pub(crate) fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
fn save_workspace_file(root: &Path, rel_raw: &str, content: &str) -> Result<(), FileAccessError> {
    save_workspace_file_versioned(root, rel_raw, content, None).map(|_| ())
}

/// Replaces a complete UTF-8 workspace file when its revision still matches the opened copy.
pub(crate) fn save_workspace_file_versioned(
    root: &Path,
    rel_raw: &str,
    content: &str,
    expected_revision: Option<&str>,
) -> Result<String, FileAccessError> {
    use noyce_core::file_preview::{PreviewKind, classify};
    if content.len() > MAX_SAVE_BYTES {
        return Err(FileAccessError::BadPath("File is too large to edit here"));
    }
    let rel = validate_relative_path(rel_raw, false)?;
    let (_, canonical_file) = canonical_confined_path(root, &rel)?;
    if !canonical_file.is_file() {
        return Err(FileAccessError::BadPath("Target is not a file"));
    }
    let name = rel
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let _guard = SAVE_LOCK.lock().map_err(|_| FileAccessError::Io)?;
    let current = std::fs::read(&canonical_file).map_err(|_| FileAccessError::Io)?;
    if current.len() > MAX_SAVE_BYTES || std::str::from_utf8(&current).is_err() {
        return Err(FileAccessError::BadPath(
            "Only complete UTF-8 text files can be edited",
        ));
    }
    let head = &current[..current.len().min(8 * 1024)];
    if !matches!(
        classify(&name, head).kind,
        PreviewKind::Text
            | PreviewKind::Code
            | PreviewKind::Markdown
            | PreviewKind::Json
            | PreviewKind::Csv
    ) {
        return Err(FileAccessError::BadPath("Only text files can be edited"));
    }
    if expected_revision.is_some_and(|expected| expected != revision(&current)) {
        return Err(FileAccessError::Conflict);
    }
    let parent = canonical_file.parent().ok_or(FileAccessError::Io)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| FileAccessError::Io)?;
    temp.write_all(content.as_bytes())
        .and_then(|()| temp.flush())
        .map_err(|_| FileAccessError::Io)?;
    if expected_revision.is_some_and(|expected| {
        std::fs::read(&canonical_file)
            .map(|bytes| revision(&bytes) != expected)
            .unwrap_or(true)
    }) {
        return Err(FileAccessError::Conflict);
    }
    temp.persist(&canonical_file)
        .map_err(|_| FileAccessError::Io)?;
    Ok(revision(content.as_bytes()))
}

/// What a bare filename resolved to inside a workspace.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NameLookup {
    /// One file has this name. `complete` is false when the search budget ran out after finding
    /// it, so another copy deeper in the tree is possible.
    Found { path: String, complete: bool },
    /// More than one file has this name: their workspace paths, shallowest first.
    Ambiguous(Vec<String>),
}

/// Finds a bare filename in a workspace, deterministically: a breadth-first search in name
/// order (shallow folders first, so a root file is seen first), skipping dependency, build and
/// hidden folders and any folder that cannot be read. Never picks between duplicates.
pub(crate) fn find_workspace_filename(
    root: &Path,
    name: &str,
) -> Result<NameLookup, FileAccessError> {
    const MAX_SEARCH_ENTRIES: usize = 20_000;
    const MAX_CANDIDATES: usize = 10;
    const SKIP: &[&str] = &[
        "node_modules",
        "target",
        "dist",
        "build",
        "out",
        "vendor",
        "__pycache__",
        "venv",
        "bower_components",
        "Pods",
        "DerivedData",
    ];
    let rel = validate_relative_path(name, false)?;
    if rel.components().count() != 1 {
        return Err(FileAccessError::BadPath("A single filename is required"));
    }
    let (root, _) = canonical_confined_path(root, Path::new(""))?;
    let mut queue = std::collections::VecDeque::from([root.clone()]);
    let mut found: Vec<String> = Vec::new();
    let mut scanned = 0;
    let mut complete = true;
    'search: while let Some(dir) = queue.pop_front() {
        // A folder that cannot be read (permissions, a vanished worktree) is skipped, not fatal.
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for entry in entries {
            scanned += 1;
            if scanned > MAX_SEARCH_ENTRIES {
                complete = false;
                break 'search;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let entry_name = entry.file_name();
            let path = entry.path();
            if kind.is_dir() {
                let hidden = entry_name.to_string_lossy().starts_with('.');
                // Avoid traversing symlinks or junctions, including aliases to a workspace subtree.
                if !hidden
                    && !SKIP
                        .iter()
                        .any(|skip| entry_name.eq_ignore_ascii_case(skip))
                    && path.canonicalize().is_ok_and(|canonical| canonical == path)
                {
                    queue.push_back(path);
                }
            } else if kind.is_file() && entry_name == rel.as_os_str() {
                let relative = path.strip_prefix(&root).map_err(|_| FileAccessError::Io)?;
                found.push(relative.to_string_lossy().replace('\\', "/"));
                if found.len() > MAX_CANDIDATES {
                    break 'search;
                }
            }
        }
    }
    match found.len() {
        0 if complete => Err(FileAccessError::NotFound),
        0 => Err(FileAccessError::BadPath(
            "This workspace is too large to search for that name. Open it from Files, or use its workspace path.",
        )),
        1 => Ok(NameLookup::Found {
            path: found.remove(0),
            complete,
        }),
        _ => Ok(NameLookup::Ambiguous(found)),
    }
}

/// Reads a confined workspace file for preview using the `core::file_preview` policy.
///
/// Text is capped and flagged `truncated`; images, PDFs and other binaries are inlined as a
/// `data_url` only up to the inline cap, otherwise only name and size are returned.
pub(crate) fn preview_workspace_file(root: &Path, rel_raw: &str) -> Result<Value, FileAccessError> {
    use noyce_core::file_preview::{PreviewKind, classify, encode_base64, read_budget};
    let rel = validate_relative_path(rel_raw, false)?;
    let (_, canonical_file) = canonical_confined_path(root, &rel)?;
    if !canonical_file.is_file() {
        return Err(FileAccessError::BadPath("Target is not a file"));
    }
    let size = std::fs::metadata(&canonical_file)
        .map_err(|_| FileAccessError::Io)?
        .len();
    let rel_display = rel.to_string_lossy().replace('\\', "/");
    let name = rel
        .file_name()
        .map_or_else(|| rel_display.clone(), |n| n.to_string_lossy().into_owned());
    let read = |limit: u64| -> Result<Vec<u8>, FileAccessError> {
        let mut bytes = Vec::new();
        std::fs::File::open(&canonical_file)
            .and_then(|file| {
                std::io::Read::read_to_end(&mut std::io::Read::take(file, limit), &mut bytes)
            })
            .map_err(|_| FileAccessError::Io)?;
        Ok(bytes)
    };
    let head = read(8 * 1024)?;
    let policy = classify(&name, &head);
    let (budget, truncated) = read_budget(&policy, size);
    let mut out = json!({
        "path": rel_display,
        "name": name,
        "size": size,
        "kind": policy.kind,
        "mime_type": policy.mime_type,
        "language": policy.language,
        "truncated": truncated,
    });
    if policy.is_inline_binary() {
        if budget > 0 || size == 0 {
            let bytes = read(budget)?;
            out["data_url"] = json!(format!(
                "data:{};base64,{}",
                policy.mime_type,
                encode_base64(&bytes)
            ));
        }
    } else {
        let mut bytes = read(budget)?;
        if truncated {
            // Cut back to a character boundary so the preview stays valid UTF-8.
            while !bytes.is_empty()
                && std::str::from_utf8(&bytes).is_err_and(|e| e.error_len().is_none())
            {
                bytes.pop();
            }
        }
        let lossy = std::str::from_utf8(&bytes).is_err();
        out["content"] = json!(crate::documents::text::decode(&bytes).0);
        out["lossy"] = json!(lossy || policy.kind == PreviewKind::Binary);
        if !truncated && !lossy && policy.kind != PreviewKind::Binary {
            out["revision"] = json!(revision(&bytes));
        }
    }
    Ok(out)
}

/// Builds the same preview as [`preview_workspace_file`] from bytes read elsewhere (a file on
/// an SSH host): `bytes` is the start of the file, at least the read budget long.
pub(crate) fn preview_from_bytes(rel_display: &str, size: u64, bytes: &[u8]) -> Value {
    use noyce_core::file_preview::{PreviewKind, classify, encode_base64, read_budget};
    let name = rel_display
        .rsplit('/')
        .next()
        .unwrap_or(rel_display)
        .to_owned();
    let policy = classify(&name, &bytes[..bytes.len().min(8 * 1024)]);
    let (budget, truncated) = read_budget(&policy, size);
    let take = |limit: u64| {
        &bytes[..bytes
            .len()
            .min(usize::try_from(limit).unwrap_or(usize::MAX))]
    };
    let mut out = json!({
        "path": rel_display,
        "name": name,
        "size": size,
        "kind": policy.kind,
        "mime_type": policy.mime_type,
        "language": policy.language,
        "truncated": truncated,
    });
    if policy.is_inline_binary() {
        if budget > 0 || size == 0 {
            out["data_url"] = json!(format!(
                "data:{};base64,{}",
                policy.mime_type,
                encode_base64(take(budget))
            ));
        }
    } else {
        let mut bytes = take(budget).to_vec();
        if truncated {
            while !bytes.is_empty()
                && std::str::from_utf8(&bytes).is_err_and(|e| e.error_len().is_none())
            {
                bytes.pop();
            }
        }
        let lossy = std::str::from_utf8(&bytes).is_err();
        out["content"] = json!(crate::documents::text::decode(&bytes).0);
        out["lossy"] = json!(lossy || policy.kind == PreviewKind::Binary);
        if !truncated && !lossy && policy.kind != PreviewKind::Binary {
            out["revision"] = json!(revision(&bytes));
        }
    }
    out
}

/// Whether a file of this name and content may be edited and saved as text.
pub(crate) fn editable_text(name: &str, current: &[u8]) -> Result<(), FileAccessError> {
    use noyce_core::file_preview::{PreviewKind, classify};
    if current.len() > MAX_SAVE_BYTES || std::str::from_utf8(current).is_err() {
        return Err(FileAccessError::BadPath(
            "Only complete UTF-8 text files can be edited",
        ));
    }
    let head = &current[..current.len().min(8 * 1024)];
    if !matches!(
        classify(name, head).kind,
        PreviewKind::Text
            | PreviewKind::Code
            | PreviewKind::Markdown
            | PreviewKind::Json
            | PreviewKind::Csv
    ) {
        return Err(FileAccessError::BadPath("Only text files can be edited"));
    }
    Ok(())
}

/// Previews a chat attachment already confined to Noyce's attachment folder
/// ([`crate::attachments::resolve_reference`]). The reply keeps the path the chat message named
/// and is marked `attachment` (read-only: it is not a workspace file).
fn preview_attachment(file: &Path, named: &str) -> Result<Value, FileAccessError> {
    let parent = file.parent().ok_or(FileAccessError::NotFound)?;
    let name = file
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or(FileAccessError::NotFound)?;
    let mut preview = preview_workspace_file(parent, &name)?;
    preview["path"] = json!(named);
    preview["attachment"] = json!(true);
    preview.as_object_mut().map(|map| map.remove("revision"));
    Ok(preview)
}

tokio::task_local! {
    static PROJECT: PathBuf;
}

/// Runs a command of the app for a project's `folder` where it otherwise asks for a chat. Only
/// Jake's tool does: an id from outside never names a folder.
pub(crate) async fn in_project<T>(folder: PathBuf, command: impl Future<Output = T>) -> T {
    PROJECT.scope(folder, command).await
}

/// [`resolve_session_workspace`] on a worker thread and without the shared database lock. The
/// folder can be on a disk that takes seconds to answer (WSL, a network drive), and every write
/// and many reads of Noyce wait for that lock.
pub(crate) async fn session_workspace(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
) -> Result<PathBuf, &'static str> {
    // Folders in scope belong to this task: a worker thread does not see them.
    if let Some(folder) = scoped_workspace(session_id) {
        return folder;
    }
    let (db, id) = (Arc::clone(db), session_id.to_owned());
    tokio::task::spawn_blocking(move || {
        crate::reads::read_blocking(&db, |db| resolve_session_workspace(db, &id))
    })
    .await
    .unwrap_or(Err("Session workspace is unavailable"))
}

/// [`folder_named_by`] without the shared database lock (see [`session_workspace`]).
pub(crate) async fn folder_named(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
    folder: &str,
) -> String {
    session_workspace(db, session_id).await.map_or_else(
        |_| folder.to_owned(),
        |chat| noyce_core::wsl::folder_named_in(&chat.to_string_lossy(), folder),
    )
}

/// `folder` as an agent named it in the chat `session_id`, spelled for this computer.
pub(crate) fn folder_named_by(db: &Database, session_id: &str, folder: &str) -> String {
    resolve_session_workspace(db, session_id).map_or_else(
        |_| folder.to_owned(),
        |chat| noyce_core::wsl::folder_named_in(&chat.to_string_lossy(), folder),
    )
}

/// The answer that needs neither the database nor a disk.
fn scoped_workspace(session_id: &str) -> Option<Result<PathBuf, &'static str>> {
    if let Ok(folder) = PROJECT.try_with(Clone::clone) {
        return Some(Ok(folder));
    }
    if session_id.trim().is_empty() || session_id.len() > 128 {
        return Some(Err("Invalid session"));
    }
    // A remote chat in scope: its folder on the SSH target (git runs there).
    if let Some(folder) = crate::ssh_host::scoped_folder() {
        return Some(Ok(folder));
    }
    (session_id == crate::jake::HERE).then(|| Ok(crate::jake::folder()))
}

/// Whether `path` is a folder. Asks the disk, which can take seconds.
fn is_folder(path: &Path) -> bool {
    // Tests stand in for such a disk by a folder of this name.
    #[cfg(test)]
    if path.iter().any(|part| part == "slow-disk") {
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    path.is_dir()
}

/// The folder a chat works in. Code that holds the shared database lock must not call this: see
/// [`session_workspace`].
pub(crate) fn resolve_session_workspace(
    db: &Database,
    session_id: &str,
) -> Result<PathBuf, &'static str> {
    if let Some(folder) = scoped_workspace(session_id) {
        return folder;
    }
    let hosted = noyce_pty::list_active_sessions();
    if let Some(record) = hosted.iter().find(|r| r.session_id == session_id) {
        let path = PathBuf::from(&record.repo_path);
        if is_folder(&path) {
            return Ok(path);
        }
    }
    let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
    if let Some(record) = crate::remote::conversation_host(db, session_id, &sessions, &hosted)
        .ok()
        .flatten()
    {
        let path = PathBuf::from(&record.repo_path);
        if is_folder(&path) {
            return Ok(path);
        }
    }
    let native_id = crate::remote::active_conversation_id(db, session_id, &sessions, &hosted)
        .unwrap_or_else(|_| {
            // A read connection cannot save a new tie between a chat and its host; the next
            // sweep does. What is running and what was saved before still say which chat it is.
            let bound = crate::remote::conversation_session_id(session_id, &sessions, &hosted);
            match db.conversation_target(session_id) {
                Ok(Some((host, native, _))) if bound == session_id => native.unwrap_or(host),
                _ => bound,
            }
        });
    if let Some(record) = hosted.iter().find(|r| {
        sessions
            .iter()
            .find(|s| s.id == native_id)
            .is_some_and(|s| Some(r.child_pid) == s.pid || r.session_id == s.id)
    }) {
        let path = PathBuf::from(&record.repo_path);
        if is_folder(&path) {
            return Ok(path);
        }
    }
    let source_id = db
        .conversation_source(session_id)
        .unwrap_or_else(|_| session_id.to_owned());
    let mut focus_found = false;
    for id in [&native_id, &source_id] {
        let target = db
            .get_session_focus_target(id)
            .map_err(|_| "Session workspace is unavailable")?;
        if let Some(target) = target {
            focus_found = true;
            if let Some(folder) = target.repo_root.filter(|path| !path.trim().is_empty()) {
                let path = PathBuf::from(folder);
                return if is_folder(&path) {
                    Ok(path)
                } else {
                    Err(
                        "This chat's project folder is missing or cannot be opened. Restore or reconnect the folder, then retry",
                    )
                };
            }
        }
    }
    for id in [session_id, source_id.as_str()] {
        if let Ok(Some(launch)) = db.conversation_launch(id)
            && !launch.repo.trim().is_empty()
        {
            let path = PathBuf::from(launch.repo);
            return if is_folder(&path) {
                Ok(path)
            } else {
                Err(
                    "This chat's project folder is missing or cannot be opened. Restore or reconnect the folder, then retry",
                )
            };
        }
    }
    Err(if focus_found {
        "Session has no workspace folder"
    } else {
        "Session not found"
    })
}

/// A file the console asked to open: already confined to the workspace or the attachments folder.
pub(crate) struct OpenRequest {
    /// Canonical path of the file.
    pub file: PathBuf,
}

/// The files outside its folder that one chat may read on a paired phone: its attachment folders
/// under every id its conversation goes by (a model switch keeps the conversation), the folder
/// its older attachments moved to, and the brain folders of its own Antigravity sessions.
pub(crate) struct ChatFiles {
    attachments: Vec<PathBuf>,
    brains: Vec<PathBuf>,
}

impl ChatFiles {
    /// What `chat` (working in `workspace`) may read outside its folder.
    pub(crate) fn of(db: &Database, chat: &str, workspace: &Path) -> Self {
        Self::in_roots(
            db,
            chat,
            workspace,
            &noyce_platform::attachments_root(),
            &noyce_platform::antigravity_brain_roots(),
        )
    }

    fn in_roots(
        db: &Database,
        chat: &str,
        workspace: &Path,
        attachments_root: &Path,
        brain_roots: &[PathBuf],
    ) -> Self {
        let mut ids = db.conversation_member_ids(chat).unwrap_or_default();
        ids.push(chat.to_owned());
        let attachments = crate::attachments::chat_folders(attachments_root, &ids, workspace);
        let conversations: Vec<&str> = ids
            .iter()
            .filter_map(|id| id.strip_prefix("antigravity:"))
            .filter(|id| !id.is_empty() && *id != ".." && !id.contains(['/', '\\']))
            .collect();
        let brains = brain_roots
            .iter()
            .flat_map(|root| conversations.iter().map(|id| root.join(id)))
            .collect();
        Self {
            attachments,
            brains,
        }
    }
}

/// An attachment (under `attachments`, and for a phone inside one of the chat's own folders) or
/// an agent file under `extra_roots` (for a phone, the chat's own brain folders) named by `raw`.
fn outside_file(
    attachments: &Path,
    workspace: &Path,
    chat_files: Option<&ChatFiles>,
    extra_roots: &[PathBuf],
    raw: &str,
) -> Option<PathBuf> {
    let own = |file: &PathBuf| {
        chat_files.is_none_or(|chat| {
            chat.attachments
                .iter()
                .any(|dir| dir.canonicalize().is_ok_and(|dir| file.starts_with(dir)))
        })
    };
    crate::attachments::resolve_reference(attachments, workspace, raw)
        .filter(own)
        .or_else(|| resolve_extra_roots(chat_files.map_or(extra_roots, |chat| &chat.brains), raw))
}

/// The file `rel_raw` names inside the workspace, or an attachment or agent file outside it.
fn named_file(
    workspace: &Path,
    attachments: &Path,
    chat_files: Option<&ChatFiles>,
    extra_roots: &[PathBuf],
    rel_raw: &str,
) -> Result<PathBuf, FileAccessError> {
    match outside_file(attachments, workspace, chat_files, extra_roots, rel_raw) {
        Some(file) => Ok(file),
        None => workspace_relative(workspace, rel_raw)
            .and_then(|rel| validate_relative_path(&rel, false))
            .and_then(|rel| canonical_confined_path(workspace, &rel))
            .map(|(_, file)| file),
    }
}

/// Resolves `rel_raw` to a file inside the workspace (or an attachment / trusted root)
/// and hands it to `launcher`. Paths outside allowed roots and traversal are refused first.
pub(crate) fn open_workspace_file_in_roots(
    workspace: &Path,
    attachments: &Path,
    chat_files: Option<&ChatFiles>,
    extra_roots: &[PathBuf],
    rel_raw: &str,
    kind: noyce_platform::editor::OpenKind,
    launcher: &mut dyn FnMut(&OpenRequest) -> std::io::Result<()>,
) -> Result<(), String> {
    let file = named_file(workspace, attachments, chat_files, extra_roots, rel_raw)
        .map_err(|e| e.message().to_owned())?;
    if !file.is_file() {
        return Err(
            "That is not a file Noyce can open. Pick a file in the project and try again.".into(),
        );
    }
    if kind == noyce_platform::editor::OpenKind::Open && noyce_platform::editor::is_runnable(&file)
    {
        return Err("Noyce does not launch programs and scripts from the file viewer. Use Show in folder instead.".into());
    }
    launcher(&OpenRequest { file }).map_err(|_| {
        "No app on this computer could open the file. Install an app for this file type, or use Show in folder.".to_owned()
    })
}

/// Resolves `rel_raw` to a file inside the workspace (or an attachment of this chat) and hands it
/// to `launcher`. Paths outside both, and traversal, are refused before anything is launched.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn open_workspace_file(
    workspace: &Path,
    attachments: &Path,
    rel_raw: &str,
    kind: noyce_platform::editor::OpenKind,
    launcher: &mut dyn FnMut(&OpenRequest) -> std::io::Result<()>,
) -> Result<(), String> {
    open_workspace_file_in_roots(workspace, attachments, None, &[], rel_raw, kind, launcher)
}

/// Lists directory entries inside a workspace, confined to the workspace root.
pub(crate) async fn list_handler(
    headers: HeaderMap,
    Query(query): Query<RepoFilesQuery>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if query.repo.trim().is_empty() {
        return Err(StatusCode::BAD_REQUEST);
    }
    let root = PathBuf::from(&query.repo);
    let path = query.path.clone();
    let listing = tokio::task::spawn_blocking(move || list_workspace_dir(&root, &path))
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|err| err.status_code())?;
    Ok(Json(json!({
        "repo": query.repo,
        "path": listing.path,
        "entries": listing.entries,
        "truncated": listing.truncated,
    })))
}

/// Handles E2EE Remote `repo_files` and `repo_file` requests confined to the session workspace.
/// A paired phone (`remote`) reads only its chat's own attachments and Antigravity files.
pub(crate) async fn remote_command(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    remote: bool,
) -> Value {
    let request_type = request.get("type").and_then(Value::as_str).unwrap_or("");
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session"});
    };
    // A chat whose agent runs on an SSH target: its files are on that host.
    if let Some(reply) = crate::ssh_host::files_command(db, session_id, request).await {
        return reply;
    }
    let named = request.get("path").and_then(Value::as_str).unwrap_or("");
    let saves = request_type == "save_repo_file";
    let (workspace, rel_path) =
        match crate::working_folder::of_file(db, session_id, named, saves).await {
            Ok(found) => found,
            Err(message) => return json!({"type": "error", "message": message}),
        };
    let chat_files = if remote {
        // Older attachments moved out of the folder the chat was opened in.
        let opened = session_workspace(db, session_id).await;
        let opened = opened.unwrap_or_else(|_| workspace.clone());
        let chat = session_id.to_owned();
        let read = crate::reads::read(db, move |db| ChatFiles::of(db, &chat, &opened));
        let Some(files) = read.await else {
            return json!({"type": "error", "message": "Could not read this chat's files"});
        };
        Some(Arc::new(files))
    } else {
        None
    };
    let session_owned = session_id.to_owned();
    match request_type {
        "repo_files" => {
            let recursive = request["recursive"].as_bool() == Some(true);
            match tokio::task::spawn_blocking(move || {
                if recursive {
                    list_workspace_files_recursive(&workspace, &rel_path)
                } else {
                    list_workspace_dir(&workspace, &rel_path)
                }
            })
            .await
            {
                Ok(Ok(listing)) => json!({
                    "type": "repo_files",
                    "session_id": session_owned,
                    "path": listing.path,
                    "entries": listing.entries,
                    "truncated": listing.truncated,
                }),
                Ok(Err(err)) => json!({"type": "error", "message": err.message()}),
                Err(_) => json!({"type": "error", "message": "Could not list workspace files"}),
            }
        }
        "repo_file" => {
            let lookup_by_name = request["lookup_by_name"].as_bool() == Some(true);
            let extra_roots = noyce_platform::antigravity_brain_roots();
            match tokio::task::spawn_blocking(move || {
                // Attachments and Antigravity brain artifacts live outside the workspace folder.
                if !lookup_by_name
                    && let Some(file) = outside_file(
                        &noyce_platform::attachments_root(),
                        &workspace,
                        chat_files.as_deref(),
                        &extra_roots,
                        &rel_path,
                    )
                {
                    return preview_attachment(&file, &rel_path);
                }
                let (path, complete) = if lookup_by_name {
                    match find_workspace_filename(&workspace, &rel_path)? {
                        NameLookup::Found { path, complete } => (path, complete),
                        // The person picks; the console lists the paths to open.
                        NameLookup::Ambiguous(paths) => {
                            return Ok(json!({"type": "error", "ambiguous": true, "candidates": paths,
                                "message": "More than one file has this name. Use its workspace path."}));
                        }
                    }
                } else {
                    (workspace_relative(&workspace, &rel_path)?, true)
                };
                let mut preview = preview_workspace_file(&workspace, &path)?;
                preview["path"] = json!(path);
                if !complete {
                    preview["search_incomplete"] = json!(true);
                }
                Ok(preview)
            })
            .await
            {
                Ok(Ok(mut preview)) => {
                    if preview["ambiguous"] != true {
                        preview["type"] = json!("repo_file");
                    }
                    preview["session_id"] = json!(session_owned);
                    preview
                }
                Ok(Err(err)) => json!({"type": "error", "message": err.message()}),
                Err(_) => json!({"type": "error", "message": "Could not read workspace file"}),
            }
        }
        // What a document says or a video shows, for the viewer.
        "read_document" | "read_media" => {
            let shown = rel_path.clone();
            let media = request_type == "read_media";
            let file = tokio::task::spawn_blocking(move || {
                named_file(
                    &workspace,
                    &noyce_platform::attachments_root(),
                    chat_files.as_deref(),
                    &noyce_platform::antigravity_brain_roots(),
                    &rel_path,
                )
            });
            match file.await {
                Ok(Ok(file)) if media => crate::media::reply(&file, &shown, request).await,
                Ok(Ok(file)) => crate::documents::reply(&file, request).await,
                Ok(Err(err)) => json!({"type": "error", "message": err.message()}),
                Err(_) => json!({"type": "error", "message": "Could not read workspace file"}),
            }
        }
        "save_repo_file" => {
            let content = request
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let expected_revision = request
                .get("expected_revision")
                .and_then(Value::as_str)
                .map(str::to_owned);
            let path = rel_path.clone();
            match tokio::task::spawn_blocking(move || {
                save_workspace_file_versioned(
                    &workspace,
                    &rel_path,
                    &content,
                    expected_revision.as_deref(),
                )
            })
            .await
            {
                Ok(Ok(revision)) => {
                    json!({"type": "save_repo_file_ack", "session_id": session_owned, "path": path, "revision": revision})
                }
                Ok(Err(FileAccessError::Conflict)) => json!({
                    "type": "error",
                    "code": "file_conflict",
                    "session_id": session_owned,
                    "path": path,
                    "message": FileAccessError::Conflict.message(),
                }),
                Ok(Err(err)) => json!({"type": "error", "message": err.message()}),
                Err(_) => json!({"type": "error", "message": "Could not save workspace file"}),
            }
        }
        "lsp_diagnostics" => {
            let content = request
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let request_id = request
                .get("request_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            let document_revision = request
                .get("document_revision")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if request_id.is_empty() || request_id.len() > 128 || content.len() > MAX_SAVE_BYTES {
                return json!({"type":"error","message":"Invalid diagnostics request"});
            }
            let path = match validate_relative_path(&rel_path, false)
                .and_then(|rel| canonical_confined_path(&workspace, &rel).map(|(_, file)| file))
            {
                Ok(path) if path.is_file() => path,
                Ok(_) => return json!({"type":"error","message":"File does not exist"}),
                Err(error) => return json!({"type":"error","message":error.message()}),
            };
            let request_id_for_task = request_id.clone();
            match tokio::task::spawn_blocking(move || {
                crate::lsp::diagnostics(workspace, path, content, request_id_for_task)
            })
            .await
            {
                Ok(Ok(diagnostics)) => {
                    json!({"type":"lsp_diagnostics","request_id":request_id,"document_revision":document_revision,"diagnostics":diagnostics})
                }
                Ok(Err(message)) => json!({"type":"error","message":message}),
                Err(_) => json!({"type":"error","message":"Could not run local diagnostics"}),
            }
        }
        "lsp_cancel" => {
            let request_id = request
                .get("request_id")
                .and_then(Value::as_str)
                .unwrap_or("");
            json!({"type":"lsp_cancel_ack","request_id":request_id,"cancelled":crate::lsp::cancel(request_id)})
        }
        "open_in_editor" => {
            let path = rel_path.clone();
            let opened = validate_relative_path(&rel_path, false)
                .and_then(|rel| canonical_confined_path(&workspace, &rel))
                .and_then(|(root, file)| {
                    noyce_platform::editor::open_in_editor(&root, &file)
                        .map_err(|_| FileAccessError::BadPath("No app could open this file"))
                });
            match opened {
                Ok(app) => {
                    json!({"type": "open_in_editor_ack", "session_id": session_owned, "path": path, "app": app})
                }
                Err(err) => json!({"type": "error", "message": err.message()}),
            }
        }
        "open_file" | "reveal_file" => {
            let kind = if request_type == "open_file" {
                noyce_platform::editor::OpenKind::Open
            } else {
                noyce_platform::editor::OpenKind::Reveal
            };
            let path = rel_path.clone();
            let extra_roots = noyce_platform::antigravity_brain_roots();
            let opened = tokio::task::spawn_blocking(move || {
                open_workspace_file_in_roots(
                    &workspace,
                    &noyce_platform::attachments_root(),
                    chat_files.as_deref(),
                    &extra_roots,
                    &rel_path,
                    kind,
                    &mut |launch| noyce_platform::editor::open_path(kind, &launch.file),
                )
            })
            .await;
            match opened {
                Ok(Ok(())) => {
                    json!({"type": "open_file_ack", "session_id": session_owned, "path": path})
                }
                Ok(Err(message)) => json!({"type": "error", "message": message}),
                Err(_) => json!({"type": "error", "message": "Could not open the file"}),
            }
        }
        _ => json!({"type": "error", "message": "Unsupported workspace file command"}),
    }
}

#[cfg(test)]
mod workspace_relative_tests {
    use super::{
        OpenRequest, open_workspace_file_in_roots, preview_attachment, resolve_extra_roots,
        workspace_relative,
    };
    use std::path::Path;

    #[test]
    fn file_urls_and_absolute_paths_inside_the_folder_become_relative() {
        let root = Path::new("C:/Users/a/proj");
        assert_eq!(
            workspace_relative(root, "src/main.rs").as_deref(),
            Ok("src/main.rs")
        );
        assert_eq!(
            workspace_relative(root, "file:///C:/Users/a/proj/load%20pipeline.py#L10-L20")
                .as_deref(),
            Ok("load pipeline.py")
        );
        assert_eq!(
            workspace_relative(root, "file:///C:/Users/a/proj/src/lib.rs?raw=1#L5").as_deref(),
            Ok("src/lib.rs")
        );
        assert_eq!(
            workspace_relative(root, r"c:\users\A\proj\docs\x.md:42:7").as_deref(),
            Ok("docs/x.md")
        );
        assert!(workspace_relative(root, "file:///C:/Users/a/other/x.py#L10").is_err());
        assert!(workspace_relative(root, "C:/Users/a/project/x.py").is_err());
        let wsl = Path::new(r"\\wsl.localhost\Ubuntu\home\a\proj");
        assert_eq!(
            workspace_relative(wsl, "file:///home/a/proj/app.py").as_deref(),
            Ok("app.py")
        );
        // A Linux absolute path an agent wrote in a WSL chat maps into the folder.
        assert_eq!(
            workspace_relative(wsl, "/home/a/proj/src/app.py:12").as_deref(),
            Ok("src/app.py")
        );
        assert!(workspace_relative(wsl, "/home/a/other/app.py").is_err());
        assert!(workspace_relative(wsl, "file:///etc/passwd").is_err());
    }

    #[test]
    fn a_phone_reads_only_its_own_chats_attachments_and_antigravity_files() {
        use super::{ChatFiles, outside_file};
        let dir = tempfile::tempdir().expect("dir");
        let (root, brain, workspace) = (
            dir.path().join("attachments"),
            dir.path().join("brain"),
            dir.path().join("project"),
        );
        let file = |path: std::path::PathBuf| {
            std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
            std::fs::write(&path, [0x89, b'P', b'N', b'G']).expect("file");
            path.to_string_lossy().into_owned()
        };
        let own = file(root.join("chat-a").join("own.png"));
        let before_switch = file(root.join("codex_native-a").join("before.png"));
        let after_switch = file(root.join("chat-b").join("after.png"));
        let other = file(root.join("chat-z").join("secret.png"));
        let own_brain = file(brain.join("uuid-b").join("plan.png"));
        let other_brain = file(brain.join("uuid-z").join("plan.png"));
        std::fs::create_dir_all(&workspace).expect("workspace");
        let db = noyce_store::Database::open_in_memory().expect("db");
        // chat-a ran as a Codex session, then switched into chat-b, an Antigravity session.
        db.bind_conversation_host("chat-a", "codex:native-a")
            .expect("bind");
        db.continue_conversation("chat-a", "chat-b")
            .expect("switch");
        db.bind_conversation_host("chat-b", "antigravity:uuid-b")
            .expect("bind agy");
        let brains = vec![brain.clone()];
        let phone = ChatFiles::in_roots(&db, "chat-b", &workspace, &root, &brains);
        let read = |raw: &str, chat: Option<&ChatFiles>| {
            outside_file(&root, &workspace, chat, &brains, raw).is_some()
        };
        for allowed in [&own, &before_switch, &after_switch, &own_brain] {
            assert!(read(allowed, Some(&phone)), "{allowed}");
        }
        assert!(read(
            &format!("file:///{}", own.trim_start_matches('/')),
            Some(&phone)
        ));
        for refused in [&other, &other_brain] {
            assert!(!read(refused, Some(&phone)), "{refused}");
            // The computer itself still previews every chat's files.
            assert!(read(refused, None), "{refused}");
        }
        let climb = root
            .join("chat-a")
            .join("..")
            .join("chat-z")
            .join("secret.png");
        assert!(!read(&climb.to_string_lossy(), Some(&phone)));
        let climb_brain = brain
            .join("uuid-b")
            .join("..")
            .join("uuid-z")
            .join("plan.png");
        assert!(!read(&climb_brain.to_string_lossy(), Some(&phone)));
    }

    #[test]
    fn antigravity_brain_roots_allow_artifact_preview_and_open_but_block_escape_and_scripts() {
        use noyce_platform::editor::OpenKind;
        let root = tempfile::tempdir().expect("root");
        let att = tempfile::tempdir().expect("att");
        let outside = tempfile::tempdir().expect("outside");
        let brain = tempfile::tempdir().expect("brain");
        let artifact_dir = brain.path().join("conv-123").join("pr40-screenshots");
        std::fs::create_dir_all(&artifact_dir).unwrap();
        let shot = artifact_dir.join("normal-chat-1440-dark.png");
        let notes = artifact_dir.join("plan.md");
        let script = artifact_dir.join("evil.sh");
        std::fs::write(&shot, [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(&notes, "# Plan\n").unwrap();
        std::fs::write(&script, "#!/bin/sh\n").unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "top-secret").unwrap();

        let extra = vec![brain.path().to_path_buf()];
        let shot_url = format!("file:///{}", shot.to_string_lossy().replace('\\', "/"));
        let notes_url = format!(
            "file:///{}#L1-L3",
            notes.to_string_lossy().replace('\\', "/")
        );
        let script_url = format!("file:///{}", script.to_string_lossy().replace('\\', "/"));
        let escape_url = format!(
            "file:///{}/../../{}",
            artifact_dir.to_string_lossy().replace('\\', "/"),
            secret.file_name().unwrap().to_string_lossy()
        );

        let resolved_shot =
            resolve_extra_roots(&extra, &shot_url).expect("brain PNG resolves via file:///");
        let preview = preview_attachment(&resolved_shot, &shot_url).expect("preview_attachment");
        assert_eq!(preview["kind"], "image");
        assert_eq!(preview["attachment"], true);

        let resolved_notes =
            resolve_extra_roots(&extra, &notes_url).expect("brain markdown resolves with fragment");
        let md_preview =
            preview_attachment(&resolved_notes, &notes_url).expect("markdown preview_attachment");
        assert_eq!(md_preview["kind"], "markdown");

        assert!(resolve_extra_roots(&extra, &escape_url).is_none());
        assert!(resolve_extra_roots(&extra, &secret.to_string_lossy()).is_none());

        let seen = std::cell::RefCell::new(Vec::new());
        let mut rec = |r: &OpenRequest| {
            seen.borrow_mut().push(r.file.clone());
            Ok(())
        };
        open_workspace_file_in_roots(
            root.path(),
            att.path(),
            None,
            &extra,
            &shot_url,
            OpenKind::Open,
            &mut rec,
        )
        .expect("brain image opens cleanly");
        assert_eq!(seen.borrow().len(), 1);
        assert!(
            open_workspace_file_in_roots(
                root.path(),
                att.path(),
                None,
                &extra,
                &script_url,
                OpenKind::Open,
                &mut rec,
            )
            .is_err()
        );
        assert!(
            open_workspace_file_in_roots(
                root.path(),
                att.path(),
                None,
                &extra,
                &secret.to_string_lossy(),
                OpenKind::Open,
                &mut rec,
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_bare_filename_resolves_deterministically_in_large_workspaces() {
        use super::{NameLookup, find_workspace_filename};
        let dir = tempfile::tempdir().expect("dir");
        let root = dir.path();
        std::fs::write(root.join("README.md"), "root").expect("root file");
        std::fs::create_dir_all(root.join("docs/deep")).expect("docs");
        std::fs::write(root.join("docs/deep/README.md"), "nested").expect("nested");
        // A root copy does not hide a nested one.
        assert_eq!(
            find_workspace_filename(root, "README.md").expect("both"),
            NameLookup::Ambiguous(vec!["README.md".into(), "docs/deep/README.md".into()])
        );
        // A unique file near the top is found even when the tree is larger than the budget.
        std::fs::create_dir_all(root.join("a")).expect("a");
        std::fs::write(root.join("a/FYT-196-linear-update.md"), "x").expect("target");
        std::fs::create_dir_all(root.join("zz/bulk")).expect("bulk");
        for n in 0..20_100 {
            std::fs::write(root.join(format!("zz/bulk/f{n}.txt")), "").expect("filler");
        }
        std::fs::create_dir_all(root.join("zz/bulk/more")).expect("more");
        std::fs::write(root.join("zz/bulk/more/FYT-196-linear-update.md"), "y").expect("late copy");
        assert_eq!(
            find_workspace_filename(root, "FYT-196-linear-update.md").expect("found early"),
            NameLookup::Found {
                path: "a/FYT-196-linear-update.md".into(),
                complete: false
            }
        );
        // Duplicates are never picked between.
        std::fs::create_dir_all(root.join("b")).expect("b");
        std::fs::write(root.join("b/notes.md"), "1").expect("one");
        std::fs::create_dir_all(root.join("c")).expect("c");
        std::fs::write(root.join("c/notes.md"), "2").expect("two");
        assert_eq!(
            find_workspace_filename(root, "notes.md").expect("ambiguous"),
            NameLookup::Ambiguous(vec!["b/notes.md".into(), "c/notes.md".into()])
        );
        // Hidden and dependency folders are not searched.
        std::fs::create_dir_all(root.join(".cache")).expect("hidden");
        std::fs::write(root.join(".cache/only.md"), "").expect("hidden file");
        std::fs::create_dir_all(root.join("node_modules/x")).expect("deps");
        std::fs::write(root.join("node_modules/x/dep.md"), "").expect("dep file");
        assert!(find_workspace_filename(root, "only.md").is_err());
        assert!(find_workspace_filename(root, "dep.md").is_err());
    }

    use super::*;

    #[test]
    fn open_file_stays_inside_the_project_and_launches_through_the_injected_launcher() {
        use noyce_platform::editor::OpenKind;
        let root = tempfile::tempdir().expect("root");
        let outside = tempfile::tempdir().expect("outside");
        let att = tempfile::tempdir().expect("att");
        std::fs::create_dir(root.path().join("docs")).expect("dir");
        std::fs::write(root.path().join("docs/a.bin"), [0u8, 1, 2]).expect("file");
        std::fs::write(outside.path().join("secret.txt"), "x").expect("secret");
        std::fs::write(root.path().join("run.sh"), "echo").expect("script");
        let seen = std::cell::RefCell::new(Vec::new());
        let mut rec = |r: &OpenRequest| {
            seen.borrow_mut().push(r.file.clone());
            Ok(())
        };
        open_workspace_file(
            root.path(),
            att.path(),
            "docs/a.bin",
            OpenKind::Open,
            &mut rec,
        )
        .expect("inside");
        assert_eq!(seen.borrow().len(), 1);
        assert!(seen.borrow()[0].ends_with("docs/a.bin"));
        for bad in ["../x", "docs/../../secret.txt", "", "docs"] {
            assert!(
                open_workspace_file(root.path(), att.path(), bad, OpenKind::Open, &mut rec)
                    .is_err(),
                "{bad}"
            );
        }
        let abs = outside.path().join("secret.txt");
        assert!(
            open_workspace_file(
                root.path(),
                att.path(),
                &abs.to_string_lossy(),
                OpenKind::Open,
                &mut rec
            )
            .is_err()
        );
        assert!(
            open_workspace_file(root.path(), att.path(), "run.sh", OpenKind::Open, &mut rec)
                .is_err()
        );
        open_workspace_file(
            root.path(),
            att.path(),
            "run.sh",
            OpenKind::Reveal,
            &mut rec,
        )
        .expect("reveal script");
        assert_eq!(seen.borrow().len(), 2);
        let mut fail = |_: &OpenRequest| Err(std::io::Error::other("none"));
        let err = open_workspace_file(
            root.path(),
            att.path(),
            "docs/a.bin",
            OpenKind::Open,
            &mut fail,
        )
        .unwrap_err();
        assert!(err.contains("Show in folder"));
    }

    #[test]
    fn save_replaces_text_files_inside_the_workspace_only() {
        let root = tempfile::tempdir().expect("root");
        std::fs::write(root.path().join("notes.md"), "old").expect("seed");
        std::fs::write(
            root.path().join("logo.png"),
            [0x89, b'P', b'N', b'G', 0, 1, 2],
        )
        .expect("png");
        save_workspace_file(
            root.path(),
            "notes.md",
            "new text
",
        )
        .expect("save");
        assert_eq!(
            std::fs::read_to_string(root.path().join("notes.md")).expect("read"),
            "new text
"
        );
        assert!(save_workspace_file(root.path(), "../outside.md", "x").is_err());
        assert!(save_workspace_file(root.path(), "missing.md", "x").is_err());
        assert!(save_workspace_file(root.path(), "logo.png", "x").is_err());
        assert!(
            save_workspace_file(root.path(), "notes.md", &"a".repeat(MAX_SAVE_BYTES + 1)).is_err()
        );
        assert!(!root.path().join(".notes.md.noyce-save").exists());
    }

    #[test]
    fn versioned_save_rejects_an_external_change_without_losing_either_copy() {
        let root = tempfile::tempdir().expect("root");
        let path = root.path().join("notes.md");
        std::fs::write(&path, "opened text").expect("seed");
        let opened = preview_workspace_file(root.path(), "notes.md").expect("preview");
        let revision = opened["revision"].as_str().expect("revision");

        std::fs::write(&path, "external text").expect("external edit");
        let result =
            save_workspace_file_versioned(root.path(), "notes.md", "local draft", Some(revision));

        assert_eq!(result, Err(FileAccessError::Conflict));
        assert_eq!(
            std::fs::read_to_string(path).expect("read"),
            "external text"
        );
    }

    #[test]
    fn versioned_save_returns_the_revision_of_the_complete_saved_text() {
        let root = tempfile::tempdir().expect("root");
        std::fs::write(root.path().join("notes.md"), "opened text").expect("seed");
        let opened = preview_workspace_file(root.path(), "notes.md").expect("preview");

        let revision = save_workspace_file_versioned(
            root.path(),
            "notes.md",
            "saved text",
            opened["revision"].as_str(),
        )
        .expect("save");
        let saved = preview_workspace_file(root.path(), "notes.md").expect("saved preview");

        assert_eq!(saved["content"], "saved text");
        assert_eq!(saved["revision"], revision);
    }
    use noyce_core::{AgentId, Project, Session, SessionState, Surface};

    fn seeded_db_with_session(session_id: &str, repo: &Path) -> Arc<Mutex<Database>> {
        let mut db = Database::open_in_memory().expect("in-memory db");
        let project = Project::from_origin(None, &repo.to_string_lossy(), None);
        let now = chrono::Utc::now();
        let session = Session {
            id: session_id.to_owned(),
            agent: AgentId::Codex,
            surface: Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            pid: None,
            title: Some("Test".to_owned()),
            model: None,
            state: SessionState::Idle,
            started_at: now,
            last_event_at: now,
        };
        let checkpoint = noyce_store::SourceCheckpoint {
            file_path: "fixture".into(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fixture".into(),
            last_ingested_at: now,
        };
        db.commit_batch(&[project], &[session], &[], &[], &[], &checkpoint)
            .expect("commit");
        db.record_session_cwd(session_id, &repo.to_string_lossy())
            .expect("cwd");
        Arc::new(Mutex::new(db))
    }

    #[tokio::test]
    async fn remote_repo_files_and_file_stay_confined_and_enforce_size_limit() {
        let root = tempfile::tempdir().expect("workspace");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::create_dir_all(root.path().join("src")).expect("src");
        std::fs::write(root.path().join("src").join("lib.rs"), "pub fn ok() {}\n").expect("lib");
        std::fs::write(outside.path().join("secret.txt"), "top-secret").expect("secret");
        let huge = vec![b'a'; (noyce_core::file_preview::TEXT_PREVIEW_CAP as usize) + 1];
        std::fs::write(root.path().join("huge.txt"), huge).expect("huge");

        let db = seeded_db_with_session("codex:files-test", root.path());

        let list = remote_command(
            &db,
            &json!({"type": "repo_files", "session_id": "codex:files-test", "path": ""}),
            true,
        )
        .await;
        assert_eq!(list["type"], "repo_files");
        let entries = list["entries"].as_array().expect("entries");
        assert!(
            entries
                .iter()
                .any(|e| e["name"] == "src" && e["kind"] == "dir")
        );

        let read_ok = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "src/lib.rs"}),
            true,
        )
        .await;
        assert_eq!(read_ok["type"], "repo_file");
        assert_eq!(read_ok["content"], "pub fn ok() {}\n");
        let revision = read_ok["revision"].as_str().expect("revision");
        std::fs::write(root.path().join("src").join("lib.rs"), "external\n")
            .expect("external edit");
        let conflict = remote_command(
            &db,
            &json!({
                "type": "save_repo_file",
                "session_id": "codex:files-test",
                "path": "src/lib.rs",
                "content": "local draft\n",
                "expected_revision": revision,
            }),
            true,
        )
        .await;
        assert_eq!(conflict["type"], "error");
        assert_eq!(conflict["code"], "file_conflict");
        assert_eq!(conflict["path"], "src/lib.rs");
        assert_eq!(
            std::fs::read_to_string(root.path().join("src").join("lib.rs")).expect("read"),
            "external\n"
        );

        let by_name = json!({"type": "repo_file", "session_id": "codex:files-test", "path": "lib.rs", "lookup_by_name": true});
        let found = remote_command(&db, &by_name, true).await;
        assert_eq!(found["path"], "src/lib.rs");
        std::fs::write(root.path().join("lib.rs"), "another file").expect("duplicate");
        let ambiguous = remote_command(&db, &by_name, true).await;
        assert_eq!(ambiguous["type"], "error");
        assert_eq!(
            ambiguous["message"],
            "More than one file has this name. Use its workspace path."
        );
        assert_eq!(ambiguous["candidates"], json!(["lib.rs", "src/lib.rs"]));

        let traversal = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "../secret.txt"}),
            true,
        )
        .await;
        assert_eq!(traversal["type"], "error");

        std::fs::create_dir_all(root.path().join(".git")).expect("git dir");
        std::fs::write(root.path().join(".git").join("config"), "token").expect("git config");
        let git = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": ".git/config"}),
            true,
        )
        .await;
        assert_eq!(git["type"], "error", "git metadata must stay unreadable");

        let too_big = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "huge.txt"}),
            true,
        )
        .await;
        assert_eq!(too_big["type"], "repo_file");
        assert_eq!(too_big["truncated"], true);
        assert_eq!(
            too_big["content"].as_str().map(str::len),
            Some(noyce_core::file_preview::TEXT_PREVIEW_CAP as usize)
        );

        std::fs::write(root.path().join("pixel.png"), [0x89, b'P', b'N', b'G']).expect("png");
        let image = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "pixel.png"}),
            true,
        )
        .await;
        assert_eq!(image["kind"], "image");
        assert_eq!(image["data_url"], "data:image/png;base64,iVBORw==");
        assert!(image.get("content").is_none());

        let big_image = vec![0_u8; (noyce_core::file_preview::INLINE_BYTES_CAP as usize) + 1];
        std::fs::write(root.path().join("big.png"), big_image).expect("big png");
        let big = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "big.png"}),
            true,
        )
        .await;
        assert_eq!(big["truncated"], true);
        assert!(
            big.get("data_url").is_none(),
            "over-cap bytes are never sent"
        );

        std::fs::write(root.path().join("blob.bin"), [1_u8, 0, 2, 3]).expect("bin");
        let binary = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "blob.bin"}),
            true,
        )
        .await;
        assert_eq!(binary["kind"], "binary");
        assert_eq!(binary["size"], 4);
        assert!(binary.get("content").is_none());

        std::fs::write(
            root.path().join("evil.svg"),
            "<svg><script>x</script></svg>",
        )
        .expect("svg");
        let svg = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:files-test", "path": "evil.svg"}),
            true,
        )
        .await;
        assert_eq!(svg["kind"], "svg");
        assert!(
            svg.get("content").is_none(),
            "SVG is only sent as image data"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn remote_repo_files_rejects_symlinks_escaping_workspace() {
        let root = tempfile::tempdir().expect("workspace");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::write(outside.path().join("secret.txt"), "secret").expect("secret");
        std::os::unix::fs::symlink(
            outside.path().join("secret.txt"),
            root.path().join("leak.txt"),
        )
        .expect("symlink");
        let db = seeded_db_with_session("codex:sym-test", root.path());
        let list = remote_command(
            &db,
            &json!({"type": "repo_files", "session_id": "codex:sym-test", "path": ""}),
            true,
        )
        .await;
        let entries = list["entries"].as_array().expect("entries");
        assert!(!entries.iter().any(|e| e["name"] == "leak.txt"));
        let read = remote_command(
            &db,
            &json!({"type": "repo_file", "session_id": "codex:sym-test", "path": "leak.txt"}),
            true,
        )
        .await;
        assert_eq!(read["type"], "error");
    }

    /// Links `link` to the directory `target`: a symlink on Unix, a junction on
    /// Windows (junctions need no extra privilege). Returns false when the OS
    /// refuses, so the caller can skip instead of failing for the environment.
    fn link_dir(target: &Path, link: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::process::Command::new("cmd")
                .arg("/C")
                .arg("mklink")
                .arg("/J")
                .arg(link)
                .arg(target)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        }
    }

    fn run_with_deadline<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        rx.recv_timeout(std::time::Duration::from_secs(20))
            .expect("recursive listing finished in time")
    }

    #[test]
    fn recursive_listing_survives_self_ancestor_and_alias_directory_links() {
        let root = tempfile::tempdir().expect("workspace");
        let src = root.path().join("src");
        std::fs::create_dir_all(src.join("deep")).expect("dirs");
        std::fs::write(root.path().join("README.md"), "hi").expect("readme");
        std::fs::write(src.join("lib.rs"), "x").expect("lib");
        std::fs::write(src.join("deep").join("mod.rs"), "y").expect("mod");
        if !link_dir(root.path(), &root.path().join("self"))
            || !link_dir(root.path(), &src.join("deep").join("up"))
            || !link_dir(&src, &root.path().join("alias"))
        {
            eprintln!("directory links unavailable here; skipping");
            return;
        }
        let path = root.path().to_path_buf();
        let listing =
            run_with_deadline(move || list_workspace_files_recursive(&path, "")).expect("listing");
        let mut paths: Vec<_> = listing.entries.iter().map(|e| e.path.clone()).collect();
        paths.sort();
        // Each real file appears once, under the first path that reached it.
        assert_eq!(paths.len(), 3, "{paths:?}");
        assert!(paths.contains(&"README.md".to_string()));
        assert!(paths.iter().any(|p| p.ends_with("lib.rs")));
        assert!(paths.iter().any(|p| p.ends_with("mod.rs")));
        assert!(!listing.truncated);
    }

    #[test]
    fn recursive_listing_of_a_root_holding_only_a_self_link_terminates() {
        let root = tempfile::tempdir().expect("workspace");
        if !link_dir(root.path(), &root.path().join("loop")) {
            eprintln!("directory links unavailable here; skipping");
            return;
        }
        let path = root.path().to_path_buf();
        let listing =
            run_with_deadline(move || list_workspace_files_recursive(&path, "")).expect("listing");
        assert!(listing.entries.is_empty());
    }

    #[test]
    fn recursive_listing_bounds_a_large_directory_only_tree() {
        let root = tempfile::tempdir().expect("workspace");
        for i in 0..(MAX_RECURSIVE_DIRS + 10) {
            std::fs::create_dir(root.path().join(format!("d{i}"))).expect("dir");
        }
        std::fs::write(root.path().join("top.txt"), "t").expect("file");
        let listing = list_workspace_files_recursive(root.path(), "").expect("listing");
        assert!(listing.truncated, "a capped walk must say it is partial");
        assert_eq!(listing.entries.len(), 1);
        assert_eq!(listing.entries[0].path, "top.txt");
    }
}
