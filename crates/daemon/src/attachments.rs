//! Bounded, allowlisted chat attachments, kept in Noyce's own data folder
//! (`<NOYCE_HOME>/attachments/<chat>/`), never inside a project (ADR 0041, amended).
//!
//! The prompt names each file by its absolute path; Claude Code and Antigravity get the chat's
//! folder through `--add-dir` when Noyce launches them (`noyce_pty::attachment_access_args`).
//! Folders go when their chat is deleted and files are pruned 30 days after they were added.
//! Attachments older builds left in `<project>/.gnomcode/attachments/` are only listed; the owner
//! moves or deletes them from Settings.

use crate::api::{AppState, validate_auth};
use crate::workspace_files::session_workspace;
use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_store::Database;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::Mutex;

pub(crate) const MAX_FILE_BYTES: usize = 15 * 1024 * 1024;
const MAX_SESSION_BYTES: u64 = 200 * 1024 * 1024;
/// Attachments are removed this long after they were added.
pub(crate) const MAX_AGE: Duration = Duration::from_secs(30 * 24 * 60 * 60);
/// How often the automation loop prunes old attachments.
const PRUNE_EVERY: Duration = Duration::from_secs(60 * 60);
/// Where attachments moved out of project folders are kept, one folder per project.
const MOVED_FOLDER: &str = "from-project-folders";
/// Attachments older builds wrote inside a project.
const LEGACY_DIR: [&str; 2] = [".gnomcode", "attachments"];

/// Request body for local HTTP attachment upload.
#[derive(Debug, Deserialize)]
pub(crate) struct UploadAttachmentRequest {
    /// Original filename (sanitized to a safe basename on the daemon).
    pub filename: String,
    /// Optional MIME type reported by the client.
    #[serde(default)]
    pub mime_type: String,
    /// Declared byte size.
    #[serde(default)]
    pub size: Option<u64>,
    /// Base64-encoded file bytes.
    pub data_base64: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum UploadError {
    BadRequest(&'static str),
    TooLarge(&'static str),
    Io,
}

impl UploadError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Io => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn message(&self) -> &'static str {
        match self {
            Self::BadRequest(msg) => msg,
            Self::TooLarge(msg) => msg,
            Self::Io => {
                "Could not save the attachment in Noyce's data folder. Check that the disk has free space, then attach the file again"
            }
        }
    }
}

/// A safe file name and the decoded bytes of one attachment, with the same rules as an
/// upload; for copying attachments to an SSH host.
pub(crate) fn decode_named(filename: &str, data_base64: &str) -> Result<(String, Vec<u8>), String> {
    let name = sanitize_filename(filename).map_err(|e| format!("{filename}: {}", e.message()))?;
    let bytes = decode_base64(data_base64).map_err(|e| format!("{filename}: {}", e.message()))?;
    Ok((name, bytes))
}

/// The bytes of something sent as base64, up to the size of one attachment.
pub(crate) fn decode(data: &str) -> Result<Vec<u8>, String> {
    decode_base64(data).map_err(|error| error.message().to_owned())
}

fn sanitize_filename(raw: &str) -> Result<String, UploadError> {
    let base = raw
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or("")
        .trim()
        .to_owned();
    if base.is_empty() || base == "." || base == ".." {
        return Err(UploadError::BadRequest("Invalid attachment filename"));
    }
    let clean = |text: &str, most: usize| -> String {
        let keep = |it: char| it.is_ascii_alphanumeric() || matches!(it, '.' | '-' | '_');
        let all = text.chars().take(most);
        all.map(|it| if keep(it) { it } else { '_' }).collect()
    };
    // A long name keeps its end, which says what kind of file it is.
    let clean = match base.rsplit_once('.') {
        Some((stem, end)) if end.len() <= 20 => {
            format!("{}.{}", clean(stem, 119 - end.len()), clean(end, 20))
        }
        _ => clean(&base, 120),
    };
    Ok(clean)
}

fn decode_base64(input: &str) -> Result<Vec<u8>, UploadError> {
    let stripped = input
        .trim()
        .split_once(";base64,")
        .map_or(input.trim(), |(_, rest)| rest);
    if stripped.is_empty() {
        return Err(UploadError::BadRequest("Attachment is empty"));
    }
    // Quick upper-bound check before allocating.
    if stripped.len() > MAX_FILE_BYTES.div_ceil(3) * 4 + 64 {
        return Err(UploadError::TooLarge(
            "Attachment exceeds 15 MiB per-file limit",
        ));
    }
    let mut out = Vec::with_capacity((stripped.len() / 4) * 3);
    let mut buf = [0u8; 4];
    let mut count = 0usize;
    let mut pad = 0usize;
    for byte in stripped.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        let val = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                pad += 1;
                0
            }
            _ => return Err(UploadError::BadRequest("Invalid base64 attachment payload")),
        };
        if pad > 0 && byte != b'=' {
            return Err(UploadError::BadRequest("Invalid base64 attachment payload"));
        }
        buf[count] = val;
        count += 1;
        if count == 4 {
            out.push((buf[0] << 2) | (buf[1] >> 4));
            if pad < 2 {
                out.push((buf[1] << 4) | (buf[2] >> 2));
            }
            if pad == 0 {
                out.push((buf[2] << 6) | buf[3]);
            }
            if out.len() > MAX_FILE_BYTES {
                return Err(UploadError::TooLarge(
                    "Attachment exceeds 15 MiB per-file limit",
                ));
            }
            count = 0;
            pad = 0;
        }
    }
    if count != 0 || out.is_empty() {
        return Err(UploadError::BadRequest("Invalid base64 attachment payload"));
    }
    Ok(out)
}

fn dir_used_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .filter(|meta| meta.is_file())
        .map(|meta| meta.len())
        .sum()
}

fn random_prefix() -> Result<String, UploadError> {
    let mut bytes = [0u8; 6];
    getrandom::fill(&mut bytes).map_err(|_| UploadError::Io)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A saved attachment: its clean name, the path the agent reads, and its size.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Staged {
    name: String,
    path: String,
    size: u64,
    /// Where it is for this computer.
    file: PathBuf,
}

impl Staged {
    /// Saves what the agent needs of it beside it and says so in `reply`. A video or a
    /// recording is read in the background; its text says so until that is done.
    async fn name_made(&self, mut reply: Value) -> Value {
        let made = if crate::media::attach(&self.file, &self.path).await {
            vec![crate::documents::TEXT_SUFFIX]
        } else {
            crate::documents::save_made(&self.file).await
        };
        let made: Vec<_> = made
            .iter()
            .map(|end| format!("{}{end}", self.path))
            .collect();
        crate::documents::name_made(&mut reply, &made);
        reply
    }
}

/// The attachment folder for `chat_id`: the chat's durable conversation id, so one chat keeps
/// one folder whichever host or native session runs it. Every host Noyce starts for the chat
/// is told this key (`noyce_pty::set_attachment_folder_key`) and grants that folder.
fn folder_key(db: &Database, chat_id: &str) -> String {
    db.conversation_id(chat_id)
        .unwrap_or_else(|_| chat_id.to_owned())
}

/// The spelling of `path` the agent working in `workspace` can open: `/mnt/<drive>/...` for an
/// agent inside WSL, the native path otherwise.
fn agent_path(path: &Path, workspace: &Path) -> String {
    if noyce_pty::wsl::target(workspace).is_some()
        && let Some(linux) = noyce_platform::wsl::windows_to_wsl_path(&path.to_string_lossy())
    {
        return linux;
    }
    path.display().to_string()
}

/// Saves one upload into `root/<folder>/`, never inside the project.
fn stage_attachment(
    root: &Path,
    folder: &str,
    workspace: &Path,
    filename: &str,
    declared_size: Option<u64>,
    data_base64: &str,
) -> Result<Staged, UploadError> {
    let clean_name = sanitize_filename(filename)?;
    let bytes = decode_base64(data_base64)?;
    let actual_size = bytes.len() as u64;
    if let Some(expected) = declared_size
        && expected != actual_size
    {
        return Err(UploadError::BadRequest("Attachment size mismatch"));
    }

    let dir = noyce_platform::session_attachments_dir_in(root, folder);
    std::fs::create_dir_all(&dir).map_err(|_| UploadError::Io)?;
    let canonical_root = root.canonicalize().map_err(|_| UploadError::Io)?;
    let canonical_dir = dir.canonicalize().map_err(|_| UploadError::Io)?;
    if !canonical_dir.starts_with(&canonical_root) || canonical_dir == canonical_root {
        return Err(UploadError::BadRequest(
            "Attachment folder escapes Noyce's data folder",
        ));
    }

    let used = dir_used_bytes(&canonical_dir);
    if used.saturating_add(actual_size) > MAX_SESSION_BYTES {
        return Err(UploadError::TooLarge(
            "Session attachments exceed 200 MiB limit",
        ));
    }

    let stored_name = format!("{}-{clean_name}", random_prefix()?);
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(canonical_dir.join(&stored_name))
        .map_err(|_| UploadError::Io)?;
    std::io::Write::write_all(&mut file, &bytes).map_err(|_| UploadError::Io)?;
    Ok(Staged {
        name: clean_name,
        path: agent_path(&dir.join(&stored_name), workspace),
        size: actual_size,
        file: dir.join(&stored_name),
    })
}

/// Saves an upload for `session_id`; the reply's `workspace_path` is the path the agent reads.
async fn upload(
    db: &Arc<Mutex<Database>>,
    root: PathBuf,
    session_id: &str,
    filename: String,
    declared_size: Option<u64>,
    data_base64: String,
) -> Result<Staged, String> {
    let workspace = session_workspace(db, session_id)
        .await
        .map_err(str::to_owned)?;
    let folder = folder_key(&*db.lock().await, session_id);
    tokio::task::spawn_blocking(move || {
        stage_attachment(
            &root,
            &folder,
            &workspace,
            &filename,
            declared_size,
            &data_base64,
        )
    })
    .await
    .map_err(|_| UploadError::Io.message().to_owned())?
    .map_err(|err| err.message().to_owned())
}

/// Stages an uploaded attachment in Noyce's data folder for a session.
pub(crate) async fn post_handler(
    headers: HeaderMap,
    AxumPath(session_id): AxumPath<String>,
    State(state): State<AppState>,
    Json(payload): Json<UploadAttachmentRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let workspace = session_workspace(&state.db, &session_id)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let folder = folder_key(&*state.db.lock().await, &session_id);
    let root = noyce_platform::attachments_root();
    let staged = tokio::task::spawn_blocking(move || {
        stage_attachment(
            &root,
            &folder,
            &workspace,
            &payload.filename,
            payload.size,
            &payload.data_base64,
        )
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|err| err.status_code())?;

    let reply = json!({
        "session_id": session_id,
        "filename": staged.name,
        "mime_type": payload.mime_type,
        "size": staged.size,
        "workspace_path": staged.path,
    });
    Ok(Json(staged.name_made(reply).await))
}

/// Handles E2EE Remote `upload_attachment` requests.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    remote_command_in(db, noyce_platform::attachments_root(), request).await
}

async fn remote_command_in(db: &Arc<Mutex<Database>>, root: PathBuf, request: &Value) -> Value {
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session"});
    };
    let request_id = request
        .get("request_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let Some(filename) = request.get("filename").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing filename", "request_id": request_id});
    };
    let Some(data_base64) = request.get("data_base64").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing attachment payload", "request_id": request_id});
    };
    let mime_type = request
        .get("mime_type")
        .and_then(Value::as_str)
        .unwrap_or("application/octet-stream")
        .to_owned();
    let declared_size = request.get("size").and_then(Value::as_u64);
    match upload(
        db,
        root,
        session_id,
        filename.to_owned(),
        declared_size,
        data_base64.to_owned(),
    )
    .await
    {
        // What a document says, for agents that cannot open it. The message names both.
        Ok(staged) => {
            staged
                .name_made(json!({
                    "type": "attachment_ack",
                    "session_id": session_id,
                    "request_id": request_id,
                    "filename": staged.name,
                    "mime_type": mime_type,
                    "size": staged.size,
                    "workspace_path": staged.path,
                }))
                .await
        }
        Err(message) => json!({
            "type": "error",
            "message": message,
            "request_id": request_id,
        }),
    }
}

/// True for a real folder (not a link or junction) at `path`.
fn real_dir(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir())
}

/// Removes the attachment folders of a deleted chat (each ID it went by). Returns how many
/// folders were removed. Only plain folders directly inside `root` are touched.
pub(crate) fn remove_chat_attachments(root: &Path, ids: &[&str]) -> usize {
    let Ok(canonical_root) = root.canonicalize() else {
        return 0;
    };
    let mut removed = 0;
    for id in ids {
        if id.trim().is_empty() {
            continue;
        }
        let dir = noyce_platform::session_attachments_dir_in(root, id);
        if !real_dir(&dir)
            || dir
                .canonicalize()
                .map_or(true, |dir| dir.parent() != Some(canonical_root.as_path()))
        {
            continue;
        }
        if std::fs::remove_dir_all(&dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

/// Every ID whose attachment folder belongs to chat `id` (also known as `native`): its durable
/// conversation id (where uploads go), each host and each native session. Read it before the
/// chat's records are deleted.
pub(crate) fn chat_attachment_ids(db: &Database, id: &str, native: &str) -> Vec<String> {
    let mut ids = db.conversation_member_ids(id).unwrap_or_default();
    ids.extend([folder_key(db, id), id.to_owned(), native.to_owned()]);
    ids.sort();
    ids.dedup();
    ids
}

/// [`remove_chat_attachments`] in Noyce's data folder, off the async runtime.
pub(crate) async fn remove_chat_attachments_everywhere(ids: Vec<String>) {
    let _ = tokio::task::spawn_blocking(move || {
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        remove_chat_attachments(&noyce_platform::attachments_root(), &ids)
    })
    .await;
}

/// Deletes attachment files last changed before `now - max_age` anywhere under `root`, then
/// any folder left empty (never `root`). Links are never followed. Returns files removed.
pub(crate) fn prune_attachments(root: &Path, max_age: Duration, now: SystemTime) -> usize {
    fn walk(dir: &Path, cutoff: SystemTime, depth: usize) -> usize {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return 0;
        };
        let old = |entry: &std::fs::DirEntry| {
            let changed = entry.metadata().and_then(|meta| meta.modified());
            changed.is_ok_and(|changed| changed < cutoff)
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                if depth < 4 {
                    let found = walk(&path, cutoff, depth + 1);
                    removed += found;
                    // One made a moment ago is empty because its first file is still coming.
                    if found > 0 || old(&entry) {
                        let _ = std::fs::remove_dir(&path); // only succeeds when empty
                    }
                }
            } else if kind.is_file() && old(&entry) && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
        removed
    }
    if !real_dir(root) {
        return 0;
    }
    let Some(cutoff) = now.checked_sub(max_age) else {
        return 0;
    };
    walk(root, cutoff, 0)
}

/// Prunes old attachments at most once an hour; called from the automation loop.
pub(crate) async fn prune_if_due() {
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    {
        let Ok(mut last) = LAST.lock() else { return };
        if last.is_some_and(|at| at.elapsed() < PRUNE_EVERY) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let _ = tokio::task::spawn_blocking(|| {
        prune_attachments(
            &noyce_platform::attachments_root(),
            MAX_AGE,
            SystemTime::now(),
        )
    })
    .await;
}

/// Reads `raw` back as a native path: on Windows a WSL agent's `/mnt/c/...` is `C:\...`.
pub(crate) fn from_agent_path(raw: &str) -> PathBuf {
    #[cfg(windows)]
    if let Some(rest) = raw.strip_prefix("/mnt/")
        && rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && rest.as_bytes().get(1) == Some(&b'/')
    {
        return PathBuf::from(format!(
            "{}:\\{}",
            rest[..1].to_ascii_uppercase(),
            rest[2..].replace('/', "\\")
        ));
    }
    PathBuf::from(raw)
}

/// The attachment file a chat message names, for preview: an absolute path or `file://` URL
/// inside `root`, or an older `.gnomcode/attachments/<name>` reference whose file was moved
/// out of `workspace`. `None` when `raw` is not an attachment reference or not inside `root`.
pub(crate) fn resolve_reference(root: &Path, workspace: &Path, raw: &str) -> Option<PathBuf> {
    let (decoded, _) = crate::workspace_files::decode_file_link(raw)?;
    let candidate = if let Some(name) = decoded.strip_prefix(".gnomcode/attachments/") {
        if workspace
            .join(".gnomcode")
            .join("attachments")
            .join(name)
            .exists()
            || name.contains(['/', '\\'])
        {
            return None;
        }
        moved_dir(root, workspace).join(name)
    } else {
        let path = from_agent_path(&decoded);
        if !path.is_absolute() {
            return None;
        }
        path
    };
    let canonical_root = root.canonicalize().ok()?;
    let file = candidate.canonicalize().ok()?;
    (file.starts_with(&canonical_root) && file.is_file()).then_some(file)
}

/// One chat's attachment folders under `root`: one for each id its conversation goes by (`ids`),
/// and the folder its attachments moved out of `workspace` went to.
pub(crate) fn chat_folders(root: &Path, ids: &[String], workspace: &Path) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = ids
        .iter()
        .map(|id| root.join(noyce_platform::attachment_folder_name(id)))
        .collect();
    folders.push(moved_dir(root, workspace));
    folders
}

/// Where attachments moved out of `workspace` are kept: `root/from-project-folders/<name>-<hash>`.
fn moved_dir(root: &Path, workspace: &Path) -> PathBuf {
    let text = workspace.to_string_lossy();
    let digest = Sha256::digest(text.as_bytes());
    let hash: String = digest.iter().take(6).map(|b| format!("{b:02x}")).collect();
    let name = workspace
        .file_name()
        .map(|n| noyce_platform::attachment_folder_name(&n.to_string_lossy()))
        .unwrap_or_else(|| "project".to_owned());
    root.join(MOVED_FOLDER).join(format!("{name}-{hash}"))
}

/// A project folder that still holds attachments from Gnomcode builds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct LegacyFolder {
    /// The project folder.
    pub path: String,
    /// Total bytes of the files in its `.gnomcode/attachments` folder.
    pub bytes: u64,
    /// Number of files there.
    pub files: u64,
}

/// `<workspace>/.gnomcode/attachments` when it is a real folder inside the workspace.
fn legacy_dir(workspace: &Path) -> Option<PathBuf> {
    let noyce = workspace.join(LEGACY_DIR[0]);
    let dir = noyce.join(LEGACY_DIR[1]);
    if !real_dir(&noyce) || !real_dir(&dir) {
        return None;
    }
    let canonical_workspace = workspace.canonicalize().ok()?;
    dir.canonicalize()
        .ok()
        .filter(|canonical| canonical.starts_with(&canonical_workspace))
        .map(|_| dir)
}

/// Plain files directly in `dir` (links and folders are left alone).
fn plain_files(dir: &Path) -> Vec<(PathBuf, u64)> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| {
            let len = entry.metadata().map_or(0, |meta| meta.len());
            (entry.path(), len)
        })
        .collect()
}

/// Most project folders one listing looks at, so a long history cannot stall Settings.
const MAX_LEGACY_CANDIDATES: usize = 500;

/// False for a folder inside a WSL distro that is not running: looking there would boot it.
fn worth_scanning(candidate: &str, running: &[String]) -> bool {
    noyce_core::wsl::distro_of(candidate)
        .is_none_or(|distro| running.iter().any(|name| name.eq_ignore_ascii_case(distro)))
}

/// Project folders among `candidates` that still contain `.gnomcode/attachments`, once each.
/// Folders in WSL distros that are not in `running` are skipped, never probed.
pub(crate) fn list_legacy(candidates: &[String], running: &[String]) -> Vec<LegacyFolder> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for candidate in candidates.iter().take(MAX_LEGACY_CANDIDATES) {
        let path = Path::new(candidate);
        if candidate.trim().is_empty() || !path.is_absolute() || !worth_scanning(candidate, running)
        {
            continue;
        }
        let Some(dir) = legacy_dir(path) else {
            continue;
        };
        if !seen.insert(path.canonicalize().unwrap_or_else(|_| path.to_path_buf())) {
            continue;
        }
        let files = plain_files(&dir);
        out.push(LegacyFolder {
            path: candidate.clone(),
            bytes: files.iter().map(|(_, len)| len).sum(),
            files: files.len() as u64,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// What a move or delete did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct LegacyOutcome {
    /// Files moved or deleted.
    pub done: u64,
    /// Files that could not be moved or deleted.
    pub failed: u64,
    /// Links or folders inside that were left alone.
    pub skipped: u64,
}

/// Removes `<workspace>/.gnomcode/attachments` and then `.gnomcode` when each is empty.
fn remove_if_empty(workspace: &Path) {
    let noyce = workspace.join(LEGACY_DIR[0]);
    let _ = std::fs::remove_dir(noyce.join(LEGACY_DIR[1]));
    let _ = std::fs::remove_dir(noyce);
}

fn legacy_counts(dir: &Path) -> (Vec<(PathBuf, u64)>, u64) {
    let files = plain_files(dir);
    let all = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .count() as u64;
    let skipped = all.saturating_sub(files.len() as u64);
    (files, skipped)
}

/// Moves the plain files of `<workspace>/.gnomcode/attachments` into Noyce's data folder.
/// Moved files count from now for the 30-day prune.
pub(crate) fn move_legacy(root: &Path, workspace: &Path) -> Result<LegacyOutcome, String> {
    let dir = legacy_dir(workspace).ok_or_else(no_legacy_message)?;
    let dest = moved_dir(root, workspace);
    std::fs::create_dir_all(&dest).map_err(|err| {
        format!(
            "Could not create {} ({err}). Check that the disk has free space and that Noyce's data folder is writable, then try again.",
            dest.display()
        )
    })?;
    let (files, skipped) = legacy_counts(&dir);
    let mut outcome = LegacyOutcome {
        done: 0,
        failed: 0,
        skipped,
    };
    for (file, _) in files {
        let Some(name) = file.file_name() else {
            outcome.failed += 1;
            continue;
        };
        let mut target = dest.join(name);
        let mut n = 1;
        while target.exists() {
            target = dest.join(format!("{n}-{}", name.to_string_lossy()));
            n += 1;
        }
        let moved = std::fs::rename(&file, &target).is_ok()
            || copy_then_remove(&file, &target, |path| std::fs::remove_file(path));
        if moved {
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .open(&target)
                .and_then(|handle| handle.set_modified(SystemTime::now()));
            outcome.done += 1;
        } else {
            outcome.failed += 1;
        }
    }
    remove_if_empty(workspace);
    Ok(outcome)
}

/// Copies `file` to `target` and removes `file` with `remove`. If either step fails the copy is
/// deleted again, so the file is left only in the project and a retry does not duplicate it.
fn copy_then_remove(
    file: &Path,
    target: &Path,
    remove: impl FnOnce(&Path) -> std::io::Result<()>,
) -> bool {
    if std::fs::copy(file, target).is_ok() && remove(file).is_ok() {
        return true;
    }
    let _ = std::fs::remove_file(target);
    false
}

/// Deletes the plain files of `<workspace>/.gnomcode/attachments`.
pub(crate) fn delete_legacy(workspace: &Path) -> Result<LegacyOutcome, String> {
    let dir = legacy_dir(workspace).ok_or_else(no_legacy_message)?;
    let (files, skipped) = legacy_counts(&dir);
    let mut outcome = LegacyOutcome {
        done: 0,
        failed: 0,
        skipped,
    };
    for (file, _) in files {
        if std::fs::remove_file(&file).is_ok() {
            outcome.done += 1;
        } else {
            outcome.failed += 1;
        }
    }
    remove_if_empty(workspace);
    Ok(outcome)
}

fn no_legacy_message() -> String {
    "This project no longer has older attachments saved in it, so there was nothing to change. Refresh the list.".to_owned()
}

/// Body of the move and delete requests.
#[derive(Debug, Deserialize)]
pub(crate) struct LegacyRequest {
    /// A project folder from the listing.
    pub path: String,
}

async fn known_folders(state: &AppState) -> Vec<String> {
    let db = state.db.lock().await;
    db.known_workspace_folders().unwrap_or_default()
}

/// `GET /api/v1/attachments/project-folders`: project folders still holding old attachments.
pub(crate) async fn legacy_list_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let candidates = known_folders(&state).await;
    let folders = tokio::task::spawn_blocking(move || {
        let running = if candidates
            .iter()
            .any(|candidate| noyce_core::wsl::distro_of(candidate).is_some())
        {
            noyce_platform::wsl::running_distros()
        } else {
            Vec::new()
        };
        list_legacy(&candidates, &running)
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({
        "folders": folders,
        "data_folder": noyce_platform::attachments_root().display().to_string(),
    })))
}

/// Runs a move or delete on a folder from the listing, never on any other path.
async fn legacy_action(
    state: &AppState,
    path: String,
    action: fn(&Path) -> Result<LegacyOutcome, String>,
) -> (StatusCode, Json<Value>) {
    let candidates = known_folders(state).await;
    if !candidates.contains(&path) {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                json!({"ok": false, "message": "That folder is not one of your Noyce projects, so nothing was changed. Refresh the list and try again."}),
            ),
        );
    }
    match tokio::task::spawn_blocking(move || action(Path::new(&path))).await {
        Ok(Ok(outcome)) if outcome.failed > 0 => (
            StatusCode::CONFLICT,
            Json(json!({"ok": false, "outcome": outcome, "message": format!(
                "{} of {} files could not be changed. Another app may have them open. Close it, then try again.",
                outcome.failed, outcome.failed + outcome.done
            )})),
        ),
        Ok(Ok(outcome)) => (
            StatusCode::OK,
            Json(json!({"ok": true, "outcome": outcome})),
        ),
        Ok(Err(message)) => (
            StatusCode::CONFLICT,
            Json(json!({"ok": false, "message": message})),
        ),
        Err(_) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(
                json!({"ok": false, "message": "Noyce stopped while changing the files. Refresh the list to see what is left, then try again."}),
            ),
        ),
    }
}

/// `POST /api/v1/attachments/project-folders/move`.
pub(crate) async fn legacy_move_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<LegacyRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(legacy_action(&state, body.path, |workspace| {
        move_legacy(&noyce_platform::attachments_root(), workspace)
    })
    .await)
}

/// `POST /api/v1/attachments/project-folders/delete`.
pub(crate) async fn legacy_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<LegacyRequest>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(legacy_action(&state, body.path, delete_legacy).await)
}

#[cfg(test)]
mod tests {
    use super::*;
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
            title: Some("Attachment Test".to_owned()),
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
    async fn remote_accepts_full_fifteen_mib_and_rejects_one_byte_more() {
        let repo = tempfile::tempdir().expect("repo");
        let home = tempfile::tempdir().expect("home");
        let db = seeded_db_with_session("codex:large-attachment", repo.path());
        let request = json!({"type":"upload_attachment","session_id":"codex:large-attachment","request_id":"large","filename":"large.txt","mime_type":"text/plain","size":MAX_FILE_BYTES,"data_base64":"A".repeat(MAX_FILE_BYTES / 3 * 4)});
        let ack = remote_command_in(&db, home.path().to_path_buf(), &request).await;
        assert_eq!(ack["type"], "attachment_ack");
        let bytes = std::fs::read(ack["workspace_path"].as_str().expect("path")).expect("saved");
        assert_eq!(bytes.len(), MAX_FILE_BYTES);
        assert!(bytes.iter().all(|byte| *byte == 0));
        let mut oversized = request;
        oversized["size"] = json!(MAX_FILE_BYTES + 1);
        oversized["data_base64"] = json!(format!("{}AA==", "A".repeat(MAX_FILE_BYTES / 3 * 4)));
        let rejected = remote_command_in(&db, home.path().to_path_buf(), &oversized).await;
        assert_eq!(rejected["type"], "error");
        assert!(
            rejected["message"]
                .as_str()
                .expect("reason")
                .contains("15 MiB")
        );
    }

    #[tokio::test]
    async fn uploads_go_to_the_data_folder_never_the_project() {
        let repo = tempfile::tempdir().expect("repo");
        let home = tempfile::tempdir().expect("home");
        let db = seeded_db_with_session("codex:attach-test", repo.path());

        let ack = remote_command_in(
            &db,
            home.path().to_path_buf(),
            &json!({
                "type": "upload_attachment",
                "session_id": "codex:attach-test",
                "request_id": "req-1",
                "filename": "../../evil path/note.txt",
                "mime_type": "text/plain",
                "size": 5,
                "data_base64": "aGVsbG8="
            }),
        )
        .await;
        assert_eq!(ack["type"], "attachment_ack");
        assert_eq!(ack["request_id"], "req-1");
        assert_eq!(ack["filename"], "note.txt");
        let saved = PathBuf::from(ack["workspace_path"].as_str().expect("workspace_path"));
        assert!(saved.is_absolute(), "the agent gets a path it can open");
        assert_eq!(
            saved.parent(),
            Some(home.path().join("codex_attach-test").as_path())
        );
        assert!(
            saved
                .file_name()
                .unwrap()
                .to_string_lossy()
                .ends_with("-note.txt")
        );
        assert_eq!(std::fs::read_to_string(&saved).expect("saved"), "hello");
        assert!(
            !repo.path().join(".noyce").exists(),
            "nothing is written inside the project"
        );

        // A program is a file like any other: it is kept, never started.
        let program = remote_command_in(
            &db,
            home.path().to_path_buf(),
            &json!({
                "type": "upload_attachment",
                "session_id": "codex:attach-test",
                "request_id": "req-2",
                "filename": "payload.exe",
                "mime_type": "application/octet-stream",
                "size": 5,
                "data_base64": "aGVsbG8="
            }),
        )
        .await;
        assert_eq!(program["type"], "attachment_ack");
        assert_eq!(program["request_id"], "req-2");
    }

    #[tokio::test]
    async fn one_chat_keeps_one_folder_and_deleting_it_removes_that_folder() {
        let repo = tempfile::tempdir().expect("repo");
        let home = tempfile::tempdir().expect("home");
        let db = seeded_db_with_session("codex:root-native", repo.path());
        let upload = |chat: &'static str| {
            let db = Arc::clone(&db);
            let home = home.path().to_path_buf();
            async move {
                let ack = remote_command_in(&db, home, &json!({"type":"upload_attachment","session_id":chat,"request_id":"r","filename":"a.txt","mime_type":"text/plain","size":5,"data_base64":"aGVsbG8="})).await;
                assert_eq!(ack["type"], "attachment_ack", "{ack}");
                PathBuf::from(ack["workspace_path"].as_str().expect("path"))
            }
        };
        // Attached before any Noyce host runs the chat.
        let before_launch = upload("codex:root-native").await;
        {
            let guard = db.lock().await;
            // Sending resumes it under a new host, as `ensure_conversation_running` does.
            guard
                .reattach_conversation("codex:root-native", "host-a", Some("codex:root-native"))
                .expect("resume");
            guard
                .continue_conversation("host-a", "host-b")
                .expect("continue");
        }
        // Attached again after the chat moved to another host: same folder.
        let after_continue = upload("host-b").await;
        assert_eq!(before_launch.parent(), after_continue.parent());
        let folder = before_launch.parent().expect("folder").to_path_buf();
        assert_eq!(
            folder,
            home.path().join(noyce_platform::attachment_folder_name(
                &db.lock().await.conversation_id("host-b").expect("root")
            ))
        );

        let ids = chat_attachment_ids(&*db.lock().await, "host-b", "codex:root-native");
        assert_eq!(
            remove_chat_attachments(
                home.path(),
                &ids.iter().map(String::as_str).collect::<Vec<_>>()
            ),
            1
        );
        assert!(!folder.exists(), "the deleted chat's attachments are gone");
    }

    #[test]
    fn a_wsl_agent_gets_the_mnt_spelling() {
        let wsl = Path::new(r"\\wsl.localhost\Ubuntu\home\me\proj");
        assert_eq!(
            agent_path(Path::new(r"C:\Users\me\.noyce\attachments\h\a-x.png"), wsl),
            "/mnt/c/Users/me/.noyce/attachments/h/a-x.png"
        );
        let native = Path::new("/home/me/proj");
        assert_eq!(
            agent_path(Path::new("/data/a-x.png"), native),
            "/data/a-x.png"
        );
    }

    #[test]
    fn deleting_a_chat_removes_only_its_folders() {
        let home = tempfile::tempdir().expect("home");
        for id in ["host-1", "claude-code_abc", "other"] {
            std::fs::create_dir_all(home.path().join(id)).unwrap();
            std::fs::write(home.path().join(id).join("f.txt"), "x").unwrap();
        }
        let removed = remove_chat_attachments(
            home.path(),
            &["host-1", "claude-code:abc", "", "missing", "..", "."],
        );
        assert_eq!(removed, 2);
        assert!(!home.path().join("host-1").exists());
        assert!(!home.path().join("claude-code_abc").exists());
        assert!(home.path().join("other").join("f.txt").exists());
        assert!(home.path().exists());
    }

    #[test]
    fn prune_removes_files_older_than_thirty_days_and_empty_folders() {
        let home = tempfile::tempdir().expect("home");
        let old_dir = home.path().join("old-chat");
        let mixed = home.path().join("mixed-chat");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&mixed).unwrap();
        std::fs::write(old_dir.join("a.txt"), "a").unwrap();
        std::fs::write(mixed.join("b.txt"), "b").unwrap();
        std::fs::write(mixed.join("c.txt"), "c").unwrap();
        let now = SystemTime::now();
        let aged = now - MAX_AGE - Duration::from_secs(60);
        for file in [old_dir.join("a.txt"), mixed.join("b.txt")] {
            std::fs::OpenOptions::new()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(aged)
                .unwrap();
        }
        let new_dir = home.path().join("new-chat");
        std::fs::create_dir(&new_dir).unwrap();
        assert_eq!(prune_attachments(home.path(), MAX_AGE, now), 2);
        assert!(!old_dir.exists(), "an emptied chat folder goes too");
        assert!(new_dir.exists(), "a file may be on its way into it");
        assert!(!mixed.join("b.txt").exists());
        assert!(mixed.join("c.txt").exists(), "recent files stay");
        assert!(home.path().exists(), "the root itself stays");
        assert_eq!(
            prune_attachments(&home.path().join("missing"), MAX_AGE, now),
            0
        );
    }

    #[test]
    fn previews_resolve_only_inside_the_attachment_root() {
        let home = tempfile::tempdir().expect("home");
        let repo = tempfile::tempdir().expect("repo");
        let outside = tempfile::tempdir().expect("outside");
        std::fs::create_dir_all(home.path().join("chat")).unwrap();
        let file = home.path().join("chat").join("a-x.txt");
        std::fs::write(&file, "x").unwrap();
        std::fs::write(outside.path().join("secret.txt"), "s").unwrap();
        let found = resolve_reference(home.path(), repo.path(), &file.display().to_string());
        assert_eq!(found, Some(file.canonicalize().unwrap()));
        let escape = home.path().join("chat").join("..").join("..");
        for raw in [
            outside.path().join("secret.txt").display().to_string(),
            escape.display().to_string(),
            "src/main.rs".to_owned(),
            "/".to_owned(),
        ] {
            assert_eq!(
                resolve_reference(home.path(), repo.path(), &raw),
                None,
                "{raw}"
            );
        }
    }

    #[test]
    fn legacy_folders_are_listed_with_size_and_never_touched_by_listing() {
        let a = tempfile::tempdir().expect("a");
        let b = tempfile::tempdir().expect("b");
        let legacy = a.path().join(".gnomcode").join("attachments");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("p-photo.png"), [0u8; 10]).unwrap();
        std::fs::write(legacy.join("q-notes.md"), "12345").unwrap();
        let a_path = a.path().display().to_string();
        let listed = list_legacy(
            &[
                a_path.clone(),
                a_path.clone(),
                b.path().display().to_string(),
                "relative/folder".to_owned(),
                String::new(),
            ],
            &[],
        );
        assert_eq!(
            listed,
            vec![LegacyFolder {
                path: a_path,
                bytes: 15,
                files: 2
            }]
        );
        assert!(legacy.join("p-photo.png").exists());
    }

    #[test]
    fn folders_in_a_stopped_wsl_distro_are_not_probed() {
        let running = ["Ubuntu".to_owned()];
        assert!(worth_scanning(r"C:\work\proj", &running));
        assert!(worth_scanning(
            r"\\wsl.localhost\Ubuntu\home\me\proj",
            &running
        ));
        assert!(worth_scanning(r"\\wsl$\ubuntu\home\me\proj", &running));
        assert!(!worth_scanning(
            r"\\wsl.localhost\Debian\home\me\proj",
            &running
        ));
        assert!(!worth_scanning(r"\\wsl.localhost\Ubuntu\home\me", &[]));
    }

    #[test]
    fn a_file_that_cannot_leave_the_project_is_not_copied_twice() {
        let from_dir = tempfile::tempdir().expect("from");
        let to_dir = tempfile::tempdir().expect("to");
        let file = from_dir.path().join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let target = to_dir.path().join("a.txt");
        // The project copy is locked (for example open in another app on Windows).
        let locked = |_: &Path| Err(std::io::Error::other("in use"));
        assert!(!copy_then_remove(&file, &target, locked));
        assert!(file.exists(), "the file stays in the project");
        assert!(
            !target.exists(),
            "no copy is left behind for a retry to duplicate"
        );
        assert!(copy_then_remove(&file, &target, |path| {
            std::fs::remove_file(path)
        }));
        assert!(!file.exists());
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "a");
    }

    #[test]
    fn moving_legacy_attachments_empties_the_project_and_keeps_old_links_working() {
        let home = tempfile::tempdir().expect("home");
        let repo = tempfile::tempdir().expect("repo");
        let legacy = repo.path().join(".gnomcode").join("attachments");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("p-photo.png"), "img").unwrap();
        let outcome = move_legacy(home.path(), repo.path()).expect("moved");
        assert_eq!(
            outcome,
            LegacyOutcome {
                done: 1,
                failed: 0,
                skipped: 0
            }
        );
        assert!(!repo.path().join(".gnomcode").exists());
        let moved = resolve_reference(
            home.path(),
            repo.path(),
            ".gnomcode/attachments/p-photo.png",
        )
        .expect("old message link opens the moved file");
        assert_eq!(std::fs::read_to_string(&moved).unwrap(), "img");
        // Counted from the move, so the 30-day prune does not take it straight away.
        assert_eq!(
            prune_attachments(home.path(), MAX_AGE, SystemTime::now()),
            0
        );
        assert!(move_legacy(home.path(), repo.path()).is_err());
    }

    #[test]
    fn deleting_legacy_attachments_keeps_other_gnomcode_files() {
        let repo = tempfile::tempdir().expect("repo");
        let gnomcode = repo.path().join(".gnomcode");
        std::fs::create_dir_all(gnomcode.join("attachments")).unwrap();
        std::fs::write(gnomcode.join("attachments").join("a.txt"), "a").unwrap();
        std::fs::write(gnomcode.join("HANDOFF.md"), "h").unwrap();
        let outcome = delete_legacy(repo.path()).expect("deleted");
        assert_eq!(outcome.done, 1);
        assert!(!gnomcode.join("attachments").exists());
        assert!(gnomcode.join("HANDOFF.md").exists());
        assert!(delete_legacy(repo.path()).is_err());
    }

    #[test]
    fn resolve_reference_decodes_file_urls_and_fragments() {
        let home = tempfile::tempdir().expect("home");
        let repo = tempfile::tempdir().expect("repo");
        let outside = tempfile::tempdir().expect("outside");
        let att_dir = home.path().join("chat-1");
        std::fs::create_dir_all(&att_dir).unwrap();
        let target = att_dir.join("shot 1.png");
        std::fs::write(&target, b"png").unwrap();
        let secret = outside.path().join("secret.png");
        std::fs::write(&secret, b"secret").unwrap();

        let raw_url = format!(
            "file:///{}#L1-L5",
            target
                .to_string_lossy()
                .replace('\\', "/")
                .replace(' ', "%20")
        );
        let resolved = resolve_reference(home.path(), repo.path(), &raw_url)
            .expect("file:/// attachment URL resolves");
        assert_eq!(std::fs::read(&resolved).unwrap(), b"png");

        let outside_url = format!("file:///{}", secret.to_string_lossy().replace('\\', "/"));
        assert!(resolve_reference(home.path(), repo.path(), &outside_url).is_none());
    }
}
