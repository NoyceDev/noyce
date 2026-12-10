//! Per-session proof attachments with review state and path confinement.

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::IntoResponse;
use noyce_store::{
    Database, NewProofAttachment, ProofAttachment, ProofKind, ProofReviewState, ProofSource,
};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use thiserror::Error;

/// Maximum allowed size of a single proof attachment (10 MiB).
pub const MAX_PROOF_BYTES: usize = 10 * 1024 * 1024;

/// Errors returned by proof attachment operations.
#[derive(Debug, Error)]
pub enum ProofError {
    /// Invalid input or unsupported kind/state.
    #[error("{0}")]
    InvalidInput(String),
    /// Path traversal or symlink escape rejected.
    #[error("{0}")]
    UnsafePath(String),
    /// Proof item or source file not found.
    #[error("{0}")]
    NotFound(String),
    /// Attachment exceeds size cap.
    #[error("{0}")]
    TooLarge(String),
    /// Filesystem I/O failure.
    #[error("{0}")]
    Io(String),
    /// SQLite store failure.
    #[error(
        "Could not save proof metadata because the local database returned an error ({0}). Retry in a moment or restart Noyce."
    )]
    Store(#[from] noyce_store::Error),
}

impl ProofError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::InvalidInput(_) | Self::UnsafePath(_) => StatusCode::BAD_REQUEST,
            Self::NotFound(_) => StatusCode::NOT_FOUND,
            Self::TooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            Self::Io(_) | Self::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// Resolves the root proof directory under `~/.noyce/proof` (never inside a user repo).
///
/// # Errors
/// Returns [`ProofError::Io`] if the Noyce home directory cannot be resolved or created.
pub fn proof_root_dir() -> Result<PathBuf, ProofError> {
    let home = noyce_platform::noyce_home();
    let root = home.join("proof");
    fs::create_dir_all(&root).map_err(|e| {
        ProofError::Io(format!(
            "Could not create the proof storage folder at {} ({e}). Check folder permissions and retry.",
            root.display()
        ))
    })?;
    Ok(root)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn next_proof_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("proof_{nanos:x}_{seq:x}")
}

fn decode_base64(input: &str) -> Result<Vec<u8>, ProofError> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        return Err(ProofError::InvalidInput(
            "Could not decode the uploaded proof file because the base64 payload is invalid. Re-select the file and retry.".to_string(),
        ));
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    #[allow(clippy::chunks_exact_to_as_chunks)]
    for chunk in clean.chunks_exact(4) {
        let a = val(chunk[0]).ok_or_else(|| {
            ProofError::InvalidInput(
                "Could not decode the uploaded proof file because it contains invalid base64 characters. Re-select the file and retry.".to_string(),
            )
        })?;
        let b = val(chunk[1]).ok_or_else(|| {
            ProofError::InvalidInput(
                "Could not decode the uploaded proof file because it contains invalid base64 characters. Re-select the file and retry.".to_string(),
            )
        })?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2]).ok_or_else(|| {
                ProofError::InvalidInput(
                    "Could not decode the uploaded proof file because it contains invalid base64 characters. Re-select the file and retry.".to_string(),
                )
            })?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3]).ok_or_else(|| {
                    ProofError::InvalidInput(
                        "Could not decode the uploaded proof file because it contains invalid base64 characters. Re-select the file and retry.".to_string(),
                    )
                })?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

/// Sanitizes a session ID into a safe single directory component.
///
/// # Errors
/// Returns [`ProofError::UnsafePath`] if the session ID is empty or contains null bytes.
pub fn sanitize_session_id(session_id: &str) -> Result<String, ProofError> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(ProofError::UnsafePath(
            "Could not resolve the session proof folder because the session ID is empty or contains invalid characters. Select a valid session and retry.".to_string(),
        ));
    }
    let mut cleaned: String = trimmed
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
        cleaned = "session".to_string();
    }
    if cleaned != trimmed {
        let mut hasher = Sha256::new();
        hasher.update(trimmed.as_bytes());
        let digest = hex_encode(&hasher.finalize());
        cleaned.push('-');
        cleaned.push_str(&digest[..10]);
    }
    Ok(cleaned)
}

/// Sanitizes an arbitrary filename into a safe single filename component.
#[must_use]
pub fn sanitize_filename(name: &str, kind: ProofKind) -> String {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let cleaned = cleaned.trim_matches('.');
    if cleaned.is_empty() {
        match kind {
            ProofKind::Screenshot => "screenshot.png".to_string(),
            ProofKind::Test => "test-output.txt".to_string(),
            ProofKind::Log => "output.log".to_string(),
            ProofKind::Trace => "trace.txt".to_string(),
        }
    } else {
        cleaned.to_string()
    }
}

/// Resolves a stored relative path strictly inside `root`, rejecting traversal and symlink escapes.
///
/// # Errors
/// Returns [`ProofError::UnsafePath`] or [`ProofError::NotFound`] if the path is unsafe or missing.
pub fn resolve_confined_proof_path(
    root: &Path,
    relative_path: &str,
) -> Result<PathBuf, ProofError> {
    if relative_path.is_empty()
        || relative_path.contains('\0')
        || relative_path.contains('\\')
        || relative_path.starts_with('/')
    {
        return Err(ProofError::UnsafePath(
            "Blocked access to proof file because its path is not a safe relative path. Re-attach the proof item and retry.".to_string(),
        ));
    }
    let rel = Path::new(relative_path);
    let mut normal_count = 0usize;
    for comp in rel.components() {
        match comp {
            Component::Normal(_) => normal_count += 1,
            _ => {
                return Err(ProofError::UnsafePath(
                    "Blocked access to proof file because its path attempts to leave the Noyce proof folder. Re-attach the proof item and retry.".to_string(),
                ));
            }
        }
    }
    if normal_count < 2 {
        return Err(ProofError::UnsafePath(
            "Blocked access to proof file because its path is malformed. Re-attach the proof item and retry.".to_string(),
        ));
    }
    let canonical_root = fs::canonicalize(root).map_err(|e| {
        ProofError::Io(format!(
            "Could not open the proof storage folder ({e}). Check folder permissions and retry."
        ))
    })?;
    let candidate = canonical_root.join(rel);
    let canonical_target = fs::canonicalize(&candidate).map_err(|_| {
        ProofError::NotFound(
            "Proof file is missing from the local proof folder. It may have been deleted outside Noyce; re-attach the evidence and retry.".to_string(),
        )
    })?;
    if !canonical_target.starts_with(&canonical_root) {
        return Err(ProofError::UnsafePath(
            "Blocked access to proof file because a symlink points outside the Noyce proof folder. Attach a regular file instead.".to_string(),
        ));
    }
    Ok(canonical_target)
}

fn infer_mime_type(filename: &str, kind: ProofKind) -> String {
    let lower = filename.to_ascii_lowercase();
    if lower.ends_with(".png") {
        "image/png".to_string()
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg".to_string()
    } else if lower.ends_with(".webp") {
        "image/webp".to_string()
    } else if lower.ends_with(".gif") {
        "image/gif".to_string()
    } else if lower.ends_with(".json") {
        "application/json".to_string()
    } else if kind == ProofKind::Screenshot {
        "image/png".to_string()
    } else {
        "text/plain; charset=utf-8".to_string()
    }
}

/// Tells the running app that proof changed, so an open proof list refreshes. Proof the agent
/// tool server or `noyce proof add` writes goes straight to the database, which the app does not
/// watch. Best effort and bounded by the hook-client budgets: with no app running there is
/// nothing open to refresh.
pub fn announce_change(endpoint: &crate::approvals::client::Endpoint) {
    let _ = crate::approvals::client::call(
        endpoint,
        "POST",
        "/api/v1/command",
        Some(&json!({ "type": "proof_changed" })),
        crate::approvals::client::REPLY_BUDGET,
    );
}

/// Copies a local file into the session's proof folder under `root` and stores metadata in `db`.
///
/// # Errors
/// Returns [`ProofError`] if the file is missing, unreadable, too large, or cannot be saved.
#[allow(clippy::too_many_arguments)]
pub fn attach_proof_from_file(
    db: &Database,
    root: &Path,
    session_id: &str,
    file_path: &Path,
    kind: ProofKind,
    title: Option<&str>,
    note: Option<&str>,
    source: ProofSource,
) -> Result<ProofAttachment, ProofError> {
    let meta = fs::metadata(file_path).map_err(|e| {
        ProofError::NotFound(format!(
            "Could not read proof file '{}' ({e}). Check that the file exists and is readable, then retry.",
            file_path.display()
        ))
    })?;
    if !meta.is_file() {
        return Err(ProofError::InvalidInput(format!(
            "Could not attach '{}' because it is not a regular file. Pass a path to an image, log, test output, or trace file.",
            file_path.display()
        )));
    }
    if meta.len() as usize > MAX_PROOF_BYTES {
        return Err(ProofError::TooLarge(format!(
            "Could not attach '{}' because it is larger than the 10 MiB limit. Trim or compress the file and retry.",
            file_path.display()
        )));
    }
    let read_err = |e: std::io::Error| {
        ProofError::Io(format!(
            "Could not read proof file '{}' ({e}). Check file permissions and retry.",
            file_path.display()
        ))
    };
    let mut bytes = Vec::new();
    fs::File::open(file_path)
        .map_err(read_err)?
        .take(MAX_PROOF_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(read_err)?;
    let fallback_name = file_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("proof");
    attach_proof_from_bytes(
        db,
        root,
        session_id,
        &bytes,
        fallback_name,
        kind,
        title,
        note,
        source,
    )
}

/// Writes raw bytes into the session's proof folder under `root` and stores metadata in `db`.
///
/// # Errors
/// Returns [`ProofError`] if the payload is empty/too large or cannot be written.
#[allow(clippy::too_many_arguments)]
pub fn attach_proof_from_bytes(
    db: &Database,
    root: &Path,
    session_id: &str,
    bytes: &[u8],
    filename: &str,
    kind: ProofKind,
    title: Option<&str>,
    note: Option<&str>,
    source: ProofSource,
) -> Result<ProofAttachment, ProofError> {
    if bytes.is_empty() {
        return Err(ProofError::InvalidInput(
            "Could not attach proof because the content is empty. Provide a non-empty file or output and retry.".to_string(),
        ));
    }
    if bytes.len() > MAX_PROOF_BYTES {
        return Err(ProofError::TooLarge(
            "Could not attach proof because it exceeds the 10 MiB size limit. Trim or compress the content and retry.".to_string(),
        ));
    }
    let safe_session = sanitize_session_id(session_id)?;
    let safe_name = sanitize_filename(filename, kind);
    let id = next_proof_id();
    let stored_name = format!("{id}-{safe_name}");
    let session_dir = root.join(&safe_session);
    fs::create_dir_all(&session_dir).map_err(|e| {
        ProofError::Io(format!(
            "Could not create the session proof folder ({e}). Check permissions on ~/.noyce and retry."
        ))
    })?;
    let dest = session_dir.join(&stored_name);
    fs::write(&dest, bytes).map_err(|e| {
        ProofError::Io(format!(
            "Could not write proof file ({e}). Check free disk space and permissions, then retry."
        ))
    })?;
    let relative_path = format!("{safe_session}/{stored_name}");
    let display_title = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(&safe_name)
        .to_string();
    let mime_type = infer_mime_type(&safe_name, kind);
    db.insert_proof(&NewProofAttachment {
        id,
        session_id: session_id.to_string(),
        kind,
        title: display_title,
        relative_path,
        mime_type,
        byte_size: bytes.len() as u64,
        source,
        note: note.map(ToString::to_string),
    })
    .map_err(|e| {
        let _ = fs::remove_file(&dest);
        ProofError::from(e)
    })
}

/// Reads the stored bytes of a proof attachment after verifying path confinement.
///
/// # Errors
/// Returns [`ProofError`] if the path is unsafe, missing, or unreadable.
pub fn read_proof_bytes(root: &Path, item: &ProofAttachment) -> Result<Vec<u8>, ProofError> {
    let path = resolve_confined_proof_path(root, &item.relative_path)?;
    fs::read(&path).map_err(|e| {
        ProofError::Io(format!(
            "Could not read proof file ({e}). Check permissions on ~/.noyce/proof and retry."
        ))
    })
}

/// Deletes a proof attachment from `db` and removes its file from `root` if present.
///
/// # Errors
/// Returns [`ProofError`] if the database delete fails.
pub fn delete_proof_item(
    db: &Database,
    root: &Path,
    id: &str,
) -> Result<Option<ProofAttachment>, ProofError> {
    let removed = db.delete_proof(id)?;
    if let Some(ref item) = removed
        && let Ok(path) = resolve_confined_proof_path(root, &item.relative_path)
    {
        let _ = fs::remove_file(path);
    }
    Ok(removed)
}

/// Request payload for `POST /api/v1/sessions/{id}/proof`.
#[derive(Debug, Deserialize)]
pub struct AddProofRequest {
    /// Evidence kind: `screenshot`, `test`, `log`, or `trace`.
    pub kind: String,
    /// Optional human-readable title.
    pub title: Option<String>,
    /// Optional review/context note.
    pub note: Option<String>,
    /// Optional source: `agent`, `terminal`, or `user`.
    pub source: Option<String>,
    /// Optional UTF-8 text payload (e.g. terminal test output or logs).
    pub text: Option<String>,
    /// Optional base64-encoded binary payload (e.g. screenshot upload from UI).
    pub data_base64: Option<String>,
    /// Optional filename hint when providing `text` or `data_base64`.
    pub filename: Option<String>,
}

/// Request payload for `PATCH /api/v1/sessions/{id}/proof/{proof_id}/review`.
#[derive(Debug, Deserialize)]
pub struct ReviewProofRequest {
    /// New review state: `unreviewed`, `looks_good`, or `needs_work`.
    pub review_state: String,
    /// Optional review note.
    pub review_note: Option<String>,
}

fn error_response(err: &ProofError) -> (StatusCode, Json<serde_json::Value>) {
    (err.status_code(), Json(json!({ "error": err.to_string() })))
}

/// `GET /api/v1/sessions/{id}/proof`
pub async fn list_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(session_id): AxumPath<String>,
) -> impl IntoResponse {
    if let Err(resp) = validate_auth(&headers, &state.bearer_token) {
        return resp.into_response();
    }
    let db = state.db.lock().await;
    match (db.list_proof(&session_id), db.proof_summary(&session_id)) {
        (Ok(items), Ok(summary)) => Json(json!({
            "session_id": session_id,
            "summary": summary,
            "items": items,
        }))
        .into_response(),
        (Err(e), _) | (_, Err(e)) => error_response(&ProofError::from(e)).into_response(),
    }
}

/// `POST /api/v1/sessions/{id}/proof`
pub async fn add_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath(session_id): AxumPath<String>,
    Json(body): Json<AddProofRequest>,
) -> impl IntoResponse {
    if let Err(resp) = validate_auth(&headers, &state.bearer_token) {
        return resp.into_response();
    }
    let Some(kind) = ProofKind::parse_str(&body.kind) else {
        return error_response(&ProofError::InvalidInput(format!(
            "Could not attach proof because '{}' is not a supported kind. Choose screenshot, test, log, or trace.",
            body.kind
        )))
        .into_response();
    };
    let source = body
        .source
        .as_deref()
        .and_then(ProofSource::parse_str)
        .unwrap_or(ProofSource::User);
    let root = match proof_root_dir() {
        Ok(r) => r,
        Err(e) => return error_response(&e).into_response(),
    };
    let db = state.db.lock().await;
    let result = if let Some(ref b64) = body.data_base64 {
        let stripped = b64.split_once(",").map_or(b64.as_str(), |(_, rest)| rest);
        match decode_base64(stripped.trim()) {
            Ok(bytes) => attach_proof_from_bytes(
                &db,
                &root,
                &session_id,
                &bytes,
                body.filename.as_deref().unwrap_or("screenshot.png"),
                kind,
                body.title.as_deref(),
                body.note.as_deref(),
                source,
            ),
            Err(e) => Err(e),
        }
    } else if let Some(ref text) = body.text {
        attach_proof_from_bytes(
            &db,
            &root,
            &session_id,
            text.as_bytes(),
            body.filename.as_deref().unwrap_or("output.txt"),
            kind,
            body.title.as_deref(),
            body.note.as_deref(),
            source,
        )
    } else {
        Err(ProofError::InvalidInput(
            "Could not attach proof because no text output or image data was provided. Paste output or choose an image and retry. To attach a file from disk, run `noyce proof add <FILE>`.".to_string(),
        ))
    };
    match result {
        Ok(item) => {
            let summary = db.proof_summary(&session_id).unwrap_or_default();
            (
                StatusCode::CREATED,
                Json(json!({ "item": item, "summary": summary })),
            )
                .into_response()
        }
        Err(e) => error_response(&e).into_response(),
    }
}

/// `GET /api/v1/sessions/{id}/proof/{proof_id}/content`
pub async fn content_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((session_id, proof_id)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    if let Err(resp) = validate_auth(&headers, &state.bearer_token) {
        return resp.into_response();
    }
    let root = match proof_root_dir() {
        Ok(r) => r,
        Err(e) => return error_response(&e).into_response(),
    };
    let item = {
        let db = state.db.lock().await;
        match db.get_proof(&proof_id) {
            Ok(Some(item))
                if db
                    .proof_in_chat(&item.session_id, &session_id)
                    .unwrap_or(false) =>
            {
                item
            }
            Ok(_) => {
                return error_response(&ProofError::NotFound(
                    "Proof attachment was not found in this session. Refresh the proof list and try again.".to_string(),
                ))
                .into_response();
            }
            Err(e) => return error_response(&ProofError::from(e)).into_response(),
        }
    };
    match read_proof_bytes(&root, &item) {
        Ok(bytes) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, item.mime_type),
                (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                (header::CACHE_CONTROL, "private, max-age=60".to_string()),
            ],
            bytes,
        )
            .into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

/// `PATCH /api/v1/sessions/{id}/proof/{proof_id}/review`
pub async fn review_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((session_id, proof_id)): AxumPath<(String, String)>,
    Json(body): Json<ReviewProofRequest>,
) -> impl IntoResponse {
    if let Err(resp) = validate_auth(&headers, &state.bearer_token) {
        return resp.into_response();
    }
    let Some(review_state) = ProofReviewState::parse_str(&body.review_state) else {
        return error_response(&ProofError::InvalidInput(format!(
            "Could not update review state because '{}' is not valid. Choose unreviewed, looks_good, or needs_work.",
            body.review_state
        )))
        .into_response();
    };
    let db = state.db.lock().await;
    match db.get_proof(&proof_id) {
        Ok(Some(existing))
            if db
                .proof_in_chat(&existing.session_id, &session_id)
                .unwrap_or(false) => {}
        Ok(_) => {
            return error_response(&ProofError::NotFound(
                "Could not update review state because this proof attachment no longer exists. Refresh the proof list.".to_string(),
            ))
            .into_response();
        }
        Err(e) => return error_response(&ProofError::from(e)).into_response(),
    }
    match db.update_proof_review(&proof_id, review_state, body.review_note.as_deref()) {
        Ok(Some(item)) => {
            let summary = db.proof_summary(&session_id).unwrap_or_default();
            Json(json!({ "item": item, "summary": summary })).into_response()
        }
        Ok(None) => error_response(&ProofError::NotFound(
            "Could not update review state because this proof attachment was deleted. Refresh the proof list.".to_string(),
        ))
        .into_response(),
        Err(e) => error_response(&ProofError::from(e)).into_response(),
    }
}

/// `DELETE /api/v1/sessions/{id}/proof/{proof_id}`
pub async fn delete_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    AxumPath((session_id, proof_id)): AxumPath<(String, String)>,
) -> impl IntoResponse {
    if let Err(resp) = validate_auth(&headers, &state.bearer_token) {
        return resp.into_response();
    }
    let root = match proof_root_dir() {
        Ok(r) => r,
        Err(e) => return error_response(&e).into_response(),
    };
    let db = state.db.lock().await;
    match db.get_proof(&proof_id) {
        Ok(Some(existing))
            if db
                .proof_in_chat(&existing.session_id, &session_id)
                .unwrap_or(false) => {}
        Ok(_) => {
            return error_response(&ProofError::NotFound(
                "Could not remove proof attachment because it was not found in this session. Refresh the proof list.".to_string(),
            ))
            .into_response();
        }
        Err(e) => return error_response(&ProofError::from(e)).into_response(),
    }
    match delete_proof_item(&db, &root, &proof_id) {
        Ok(Some(_)) => {
            let summary = db.proof_summary(&session_id).unwrap_or_default();
            Json(json!({ "deleted": true, "summary": summary })).into_response()
        }
        Ok(None) => error_response(&ProofError::NotFound(
            "Proof attachment was already removed.".to_string(),
        ))
        .into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_add_request_ignores_file_path_so_host_files_cannot_be_read() {
        let req: AddProofRequest =
            serde_json::from_str(r#"{"kind":"log","file_path":"/etc/passwd"}"#).expect("parse");
        assert!(req.text.is_none() && req.data_base64.is_none());
    }

    #[test]
    fn path_safety_rejects_traversal_and_absolute_paths() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path();

        assert!(matches!(
            resolve_confined_proof_path(root, "../secret.txt"),
            Err(ProofError::UnsafePath(_))
        ));
        assert!(matches!(
            resolve_confined_proof_path(root, "s1/../../etc/passwd"),
            Err(ProofError::UnsafePath(_))
        ));
        assert!(matches!(
            resolve_confined_proof_path(root, "/etc/passwd"),
            Err(ProofError::UnsafePath(_))
        ));
        assert!(matches!(
            resolve_confined_proof_path(root, "s1\\file.txt"),
            Err(ProofError::UnsafePath(_))
        ));
        assert!(matches!(
            resolve_confined_proof_path(root, "single_component.txt"),
            Err(ProofError::UnsafePath(_))
        ));
    }

    #[test]
    fn sanitize_session_id_prevents_traversal() {
        let safe = sanitize_session_id("../../evil:session").expect("sanitized");
        assert!(!safe.contains(".."));
        assert!(!safe.contains('/'));
        assert!(!safe.contains('\\'));
        assert!(sanitize_session_id("").is_err());
        assert!(sanitize_session_id("bad\0id").is_err());
    }

    #[test]
    fn attach_read_and_delete_proof_roundtrip() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("proof");
        fs::create_dir_all(&root).expect("mkdir");
        let src_file = dir.path().join("test-run.log");
        fs::write(&src_file, b"ok 12 tests passed\n").expect("write");

        let db = Database::open_in_memory().expect("db");
        let item = attach_proof_from_file(
            &db,
            &root,
            "claude:session-1",
            &src_file,
            ProofKind::Test,
            Some("Unit test output"),
            Some("All green"),
            ProofSource::Agent,
        )
        .expect("attach");

        assert_eq!(item.kind, ProofKind::Test);
        assert_eq!(item.review_state, ProofReviewState::Unreviewed);
        assert_eq!(item.review_note.as_deref(), Some("All green"));

        let bytes = read_proof_bytes(&root, &item).expect("read");
        assert_eq!(bytes, b"ok 12 tests passed\n");

        let stored_path = resolve_confined_proof_path(&root, &item.relative_path).expect("path");
        assert!(stored_path.exists());

        delete_proof_item(&db, &root, &item.id).expect("delete");
        assert!(!stored_path.exists());
        assert!(db.get_proof(&item.id).expect("get").is_none());
    }
}
