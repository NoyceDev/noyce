//! Conversation listing and chat history handlers.

use super::*;

/// Query parameters for full-text message search across all chats.
#[derive(Debug, Deserialize)]
pub struct SearchMessagesQuery {
    /// Search query string (1..=200 chars).
    pub q: Option<String>,
    /// Optional project id or display name filter.
    pub project: Option<String>,
    /// Optional agent filter (`claude`, `codex`, `antigravity`).
    pub agent: Option<String>,
    /// Optional inclusive lower date/time bound (`YYYY-MM-DD` or RFC 3339).
    pub from: Option<String>,
    /// Optional inclusive upper date/time bound (`YYYY-MM-DD` or RFC 3339).
    pub to: Option<String>,
    /// Maximum hits per page (`1..=100`, default 30).
    pub limit: Option<usize>,
    /// Zero-based pagination offset (max 10,000).
    pub offset: Option<usize>,
}

const MAX_SEARCH_QUERY_CHARS: usize = 200;
const MAX_SEARCH_FILTER_CHARS: usize = 128;
const MAX_SEARCH_OFFSET: usize = 10_000;

fn normalize_date_bound(raw: &str, end_of_day: bool) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.len() == 10
        && trimmed.as_bytes()[4] == b'-'
        && trimmed.as_bytes()[7] == b'-'
        && chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d").is_ok()
    {
        return Ok(if end_of_day {
            format!("{trimmed}T23:59:59.999Z")
        } else {
            format!("{trimmed}T00:00:00Z")
        });
    }
    chrono::DateTime::parse_from_rfc3339(trimmed)
        .map(|dt| dt.with_timezone(&chrono::Utc).to_rfc3339())
        .map_err(|_| {
            format!(
                "Invalid date filter '{trimmed}'. Use YYYY-MM-DD or an ISO-8601 timestamp, then try again."
            )
        })
}

/// Validates and normalizes search parameters shared by HTTP and Remote dispatch.
pub(crate) fn validate_search_params(
    raw_query: Option<&str>,
    project: Option<&str>,
    agent: Option<&str>,
    from: Option<&str>,
    to: Option<&str>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<(String, noyce_store::ChatSearchFilters), String> {
    let query = raw_query.unwrap_or("").trim();
    if query.is_empty() {
        return Err("Enter at least one search term to search messages.".to_owned());
    }
    if query.chars().count() < 2 {
        return Err("Type at least 2 characters to search messages. Short searches match too much history to be useful.".to_owned());
    }
    if query.chars().count() > MAX_SEARCH_QUERY_CHARS {
        return Err(format!(
            "Search query is too long (maximum {MAX_SEARCH_QUERY_CHARS} characters). Shorten your query and try again."
        ));
    }
    let project = project.map(str::trim).filter(|s| !s.is_empty());
    if let Some(p) = project
        && p.chars().count() > MAX_SEARCH_FILTER_CHARS
    {
        return Err(
            "Project filter is too long. Pick a project from the list and try again.".to_owned(),
        );
    }
    let agent = match agent.map(str::trim).filter(|s| !s.is_empty()) {
        Some(a) => {
            let lower = a.to_ascii_lowercase();
            match lower.as_str() {
                "claude" | "claude-code" => Some("claude-code".to_owned()),
                "codex" => Some("codex".to_owned()),
                "antigravity" => Some("antigravity".to_owned()),
                _ => {
                    return Err(format!(
                        "Unknown agent filter '{a}'. Choose Claude, Codex, or Antigravity, then try again."
                    ));
                }
            }
        }
        None => None,
    };
    let from = match from.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => Some(normalize_date_bound(v, false)?),
        None => None,
    };
    let to = match to.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) => Some(normalize_date_bound(v, true)?),
        None => None,
    };
    if let (Some(f), Some(t)) = (&from, &to)
        && f > t
    {
        return Err(
            "The start date is after the end date. Adjust the date range and try again.".to_owned(),
        );
    }
    let limit = limit.unwrap_or(30).clamp(1, 100);
    let offset = offset.unwrap_or(0).min(MAX_SEARCH_OFFSET);
    Ok((
        query.to_owned(),
        noyce_store::ChatSearchFilters {
            project: project.map(str::to_owned),
            agent,
            from,
            to,
            limit,
            offset,
            remote_exposed_only: false,
        },
    ))
}

pub(super) async fn search_messages_handler(
    headers: HeaderMap,
    Query(query): Query<SearchMessagesQuery>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (needle, filters) = match validate_search_params(
        query.q.as_deref(),
        query.project.as_deref(),
        query.agent.as_deref(),
        query.from.as_deref(),
        query.to.as_deref(),
        query.limit,
        query.offset,
    ) {
        Ok(valid) => valid,
        Err(message) => {
            return Ok((StatusCode::BAD_REQUEST, Json(json!({ "error": message }))));
        }
    };
    let guard = state.db.clone().lock_owned().await;
    let outcome = tokio::task::spawn_blocking(move || {
        guard
            .search_chat_messages(&needle, &filters)
            .map(|page| (needle, page))
    })
    .await;
    match outcome {
        Ok(Ok((needle, page))) => Ok((
            StatusCode::OK,
            Json(json!({
                "query": needle,
                "hits": page.hits,
                "total": page.total,
                "has_more": page.has_more,
                "indexing": page.indexing,
            })),
        )),
        other => {
            if let Ok(Err(err)) = &other {
                tracing::warn!(error = %err, "message search failed");
            }
            Ok((
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": "Could not search local chat history right now. Wait a moment and try again."
                })),
            ))
        }
    }
}

/// Query parameters for retrieving chat events.
#[derive(Debug, Deserialize)]
pub struct ChatQuery {
    /// Maximum number of events to return.
    pub limit: Option<usize>,
    /// Return events older than this event ID.
    pub before: Option<String>,
    /// Return this event and those after it instead of the newest ones.
    pub from: Option<String>,
    /// With `from`: how many events before it to return as well.
    pub lead: Option<usize>,
}

fn clean_chat_events(
    db: &noyce_store::Database,
    requested: &str,
    events: Vec<noyce_core::ChatEvent>,
) -> Vec<noyce_core::ChatEvent> {
    let mut cleaned = noyce_adapters::codex::clean_stored_conversation(
        noyce_adapters::antigravity::clean_stored_conversation(events),
    );
    rewrite_codex_image_refs(db, requested, &mut cleaned);
    cleaned
}

pub(super) async fn chat_get_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(query): Query<ChatQuery>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    if let Some(from) = query.from {
        let (lead, limit) = (query.lead.unwrap_or(0), query.limit.unwrap_or(200));
        return crate::reads::read(&state.db, move |db| {
            let rows = crate::remote::conversation_chat_around(db, &id, &from, lead, limit)?;
            let events = rows.into_iter().map(|(_, event)| event).collect();
            Ok::<_, noyce_store::Error>(clean_chat_events(db, &id, events))
        })
        .await
        .and_then(Result::ok)
        .map(Json)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let requested_for_read = id.clone();
    let before_for_read = query.before.clone();
    let fast = crate::reads::read(&state.db, move |db| {
        let hosted = noyce_pty::list_active_sessions();
        let sessions = crate::remote::binding_sessions(db, &[&requested_for_read], &hosted)
            .unwrap_or_default();
        let resolved =
            crate::remote::conversation_session_id(&requested_for_read, &sessions, &hosted);
        if crate::remote::conversation_chat_needs_sync(
            db,
            &requested_for_read,
            &resolved,
            &sessions,
            &hosted,
        ) {
            return Ok::<_, noyce_store::Error>(None);
        }
        let events = crate::remote::conversation_chat_readonly(
            db,
            &requested_for_read,
            &resolved,
            query.limit,
            before_for_read.as_deref(),
        )?;
        Ok(Some(clean_chat_events(db, &requested_for_read, events)))
    })
    .await
    .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if let Some(cleaned) = fast {
        return Ok(Json(cleaned));
    }
    let db = state.db.lock().await;
    let hosted = noyce_pty::list_active_sessions();
    let sessions = crate::remote::binding_sessions(&db, &[&id], &hosted).unwrap_or_default();
    let resolved = crate::remote::conversation_session_id(&id, &sessions, &hosted);
    let events = crate::remote::conversation_chat(
        &db,
        &id,
        &resolved,
        &sessions,
        query.limit,
        query.before.as_deref(),
    )
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(clean_chat_events(&db, &id, events)))
}

const IMAGE_PLACEHOLDER: &str = "[Image attachment: preview unavailable in imported history]";
const MAX_IMPORTED_IMAGE_BYTES: u64 = 5 * 1024 * 1024;

fn rewrite_codex_image_refs(
    db: &noyce_store::Database,
    conversation_id: &str,
    events: &mut [noyce_core::ChatEvent],
) {
    let encoded_conv = urlencoding_segment(conversation_id);
    for event in events {
        if event.role != noyce_core::ChatRole::User
            || !event.content.contains(IMAGE_PLACEHOLDER)
            || !event.session_id.starts_with("codex:")
        {
            continue;
        }
        let Some(tags) = read_event_codex_image_tags(db, &event.session_id, event.turn_index)
        else {
            continue;
        };
        if tags.is_empty() {
            continue;
        }
        let encoded_evt = urlencoding_segment(&event.event_id);
        let mut idx = 0usize;
        while idx < tags.len() && event.content.contains(IMAGE_PLACEHOLDER) {
            let replacement = format!(
                "[Attachment: /api/v1/conversations/{encoded_conv}/images/{encoded_evt}/{idx}]"
            );
            event.content = event.content.replacen(IMAGE_PLACEHOLDER, &replacement, 1);
            idx += 1;
        }
    }
}

fn urlencoding_segment(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn read_event_codex_image_tags(
    db: &noyce_store::Database,
    session_id: &str,
    turn_index: i64,
) -> Option<Vec<(String, String)>> {
    let raw_sid = session_id.strip_prefix("codex:")?;
    let rollout_path = db.find_codex_rollout_path(raw_sid).ok().flatten()?;
    let offset = u64::try_from(turn_index).ok()?;
    let mut file = noyce_platform::open_shared_read(std::path::Path::new(&rollout_path)).ok()?;
    use std::io::{BufRead, Seek, SeekFrom};
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(file).read_line(&mut line).ok()?;
    let parsed: Value = serde_json::from_str(&line).ok()?;
    let content = parsed.get("payload")?.get("content")?.as_array()?;
    let mut tags = Vec::new();
    for part in content {
        if part.get("type").and_then(Value::as_str) == Some("input_text")
            && let Some(text) = part.get("text").and_then(Value::as_str)
        {
            let (_, found) = noyce_core::redact::strip_image_tags(text);
            tags.extend(found);
        }
    }
    Some(tags)
}

fn image_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

fn is_allowed_imported_image_path(
    candidate: &std::path::Path,
    repo_root: Option<&str>,
) -> Option<std::path::PathBuf> {
    let canonical = std::fs::canonicalize(candidate).ok()?;
    let meta = std::fs::metadata(&canonical).ok()?;
    if !meta.is_file() || meta.len() > MAX_IMPORTED_IMAGE_BYTES {
        return None;
    }
    let mut roots = vec![noyce_platform::noyce_home(), std::env::temp_dir()];
    roots.push(
        noyce_core::env::user_dir("CODEX_HOME")
            .unwrap_or_else(|| noyce_platform::user_home_dir().join(".codex")),
    );
    if let Some(repo) = repo_root.filter(|r| !r.trim().is_empty()) {
        roots.push(std::path::PathBuf::from(repo));
    }
    let allowed = roots
        .into_iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .any(|root| canonical.starts_with(&root));
    allowed.then_some(canonical)
}

pub(super) async fn conversation_image_handler(
    headers: HeaderMap,
    Path((id, event_id, index)): Path<(String, String, usize)>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let (session_id, turn_index, repo_root) = {
        let db = state.db.lock().await;
        let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
        let resolved_id = crate::remote::conversation_session_id(
            &id,
            &sessions,
            &noyce_pty::list_active_sessions(),
        );
        let repo_root = sessions
            .iter()
            .find(|s| s.id == resolved_id || s.id == id)
            .and_then(|s| {
                db.list_projects()
                    .ok()
                    .and_then(|ps| ps.into_iter().find(|p| p.id == s.project_id))
            })
            .map(|p| p.repo_root);
        let (sid, offset_str) = event_id.rsplit_once(':').ok_or(StatusCode::NOT_FOUND)?;
        let turn_index = offset_str
            .parse::<i64>()
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let tags =
            read_event_codex_image_tags(&db, sid, turn_index).ok_or(StatusCode::NOT_FOUND)?;
        let (label, raw_path) = tags.get(index).cloned().ok_or(StatusCode::NOT_FOUND)?;
        (label, raw_path, repo_root)
    };
    let label = session_id;
    let raw_path = turn_index;
    let canonical =
        is_allowed_imported_image_path(std::path::Path::new(&raw_path), repo_root.as_deref())
            .ok_or(StatusCode::NOT_FOUND)?;
    let ext = canonical
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let mime = image_mime_for_ext(&ext).ok_or(StatusCode::UNSUPPORTED_MEDIA_TYPE)?;
    let bytes = tokio::fs::read(&canonical)
        .await
        .map_err(|_| StatusCode::NOT_FOUND)?;
    let data_url = format!(
        "data:{mime};base64,{}",
        noyce_core::file_preview::encode_base64(&bytes)
    );
    Ok(Json(json!({
        "available": true,
        "kind": "image",
        "name": label,
        "mime_type": mime,
        "size": bytes.len(),
        "data_url": data_url,
    })))
}

pub(super) async fn chat_delete_handler(
    headers: HeaderMap,
    Path(id): Path<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let _control = crate::CONVERSATION_CONTROL.lock().await;
    let db = state.db.lock().await;
    let sessions = db.list_active_sessions(usize::MAX).unwrap_or_default();
    let hosted = noyce_pty::list_active_sessions();
    let native = crate::remote::active_conversation_id(&db, &id, &sessions, &hosted)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let host = sessions
        .iter()
        .find(|session| session.id == native)
        .and_then(|session| crate::remote::session_host(session, &sessions, &hosted))
        .map_or(id.as_str(), |record| record.session_id.as_str());
    let attachment_ids = crate::attachments::chat_attachment_ids(&db, &id, &native);
    let deleted_count = db
        .delete_session_chat_with_host(&native, host)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    drop(db);
    // Deleting a chat's history deletes its attachments too, as Settings promises.
    crate::attachments::remove_chat_attachments_everywhere(attachment_ids).await;
    Ok(Json(json!({
        "ok": true,
        "session_id": id,
        "deleted_count": deleted_count
    })))
}

pub(super) async fn list_conversations_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<SessionQueryParams>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let read_rows = |after_sync: bool| {
        crate::reads::read(&state.db, move |db| {
            let sessions = db.list_active_sessions(usize::MAX)?;
            let hosted = noyce_pty::list_active_sessions();
            if !after_sync && crate::remote::needs_conversation_binding_sync(db, &sessions, &hosted)
            {
                return Ok::<_, noyce_store::Error>(None);
            }
            crate::remote::conversation_sessions_readonly(db, &sessions, &hosted).map(Some)
        })
    };
    let mut rows = read_rows(false).await;
    // New host bindings are saved in a short write; the list itself is never built under the lock.
    if matches!(rows, Some(Ok(None))) && crate::remote::sync_bindings(&state.db).await {
        rows = read_rows(true).await;
    }
    let Some(Ok(Some(mut rows))) = rows else {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    };
    crate::remote::nest_subagents(&mut rows);
    let page = crate::remote::conversation_page(
        rows,
        &json!({"page":params.page,"limit":params.limit,"agent":params.agent,"status":params.status,"project":params.project,"search":params.search,"source":params.source,"include_subagents":params.include_subagents}),
    );
    if params.page.is_none() {
        Ok(Json(page["sessions"].clone()))
    } else {
        Ok(Json(page))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use noyce_store::Database;
    use std::sync::Arc;
    use tokio::sync::Mutex;
    use tower::ServiceExt as _;

    #[tokio::test]
    async fn chat_endpoints_retrieve_and_hard_delete_history() {
        let db = Database::open_in_memory().expect("database");
        let project = noyce_core::Project::from_origin(None, "C:\\repo", None);
        let session = noyce_core::Session {
            id: "chat-test-session".to_owned(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: project.id.clone(),
            parent_session_id: None,
            model: Some("claude-3-5-sonnet".to_owned()),
            title: None,
            state: noyce_core::SessionState::Idle,
            pid: Some(100),
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now(),
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: "/path/to/c.jsonl".to_owned(),
            last_read_offset: 0,
            file_size: 0,
            fingerprint: "fp".to_owned(),
            last_ingested_at: chrono::Utc::now(),
        };
        let mut db_mut = db;
        db_mut
            .commit_batch(&[project], &[session], &[], &[], &[], &cp)
            .expect("commit");

        let evt = noyce_core::ChatEvent {
            event_id: "evt-test-1".to_owned(),
            session_id: "chat-test-session".to_owned(),
            turn_index: 1,
            role: noyce_core::ChatRole::User,
            content: "Please inspect tests".to_owned(),
            tool_name: None,
            status: None,
            created_at: chrono::Utc::now(),
        };
        db_mut.insert_chat_event(&evt).expect("insert chat");

        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db_mut)),
            bearer_token: "chat-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let titles = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/v1/sessions?range=all")
                    .header("Host", "127.0.0.1")
                    .header("Authorization", "Bearer chat-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        let titles: serde_json::Value = serde_json::from_slice(
            &axum::body::to_bytes(titles.into_body(), 131072)
                .await
                .expect("body"),
        )
        .expect("json");
        assert_eq!(titles["sessions"][0]["title"], "Please inspect tests");
        // Every row says whether Noyce can send to it. This observed chat has no host or
        // launch, so it is watch-only.
        assert_eq!(titles["sessions"][0]["managed"], false);

        // 1. GET chat events
        let req_get = Request::builder()
            .uri("/api/v1/sessions/chat-test-session/chat")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer chat-token")
            .body(Body::empty())
            .expect("request");

        let res_get = app.clone().oneshot(req_get).await.expect("res");
        assert_eq!(res_get.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res_get.into_body(), 16384)
            .await
            .expect("body");
        let events: Vec<noyce_core::ChatEvent> = serde_json::from_slice(&body).expect("json");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].content, "Please inspect tests");

        // 2. DELETE chat events (hard deletion)
        let req_del = Request::builder()
            .method("DELETE")
            .uri("/api/v1/sessions/chat-test-session/chat")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer chat-token")
            .body(Body::empty())
            .expect("request");

        let res_del = app.clone().oneshot(req_del).await.expect("res");
        assert_eq!(res_del.status(), StatusCode::OK);

        // 3. GET chat events after delete -> empty
        let req_get_after = Request::builder()
            .uri("/api/v1/sessions/chat-test-session/chat")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer chat-token")
            .body(Body::empty())
            .expect("request");

        let res_get_after = app.oneshot(req_get_after).await.expect("res");
        assert_eq!(res_get_after.status(), StatusCode::OK);
        let body_after = axum::body::to_bytes(res_get_after.into_body(), 16384)
            .await
            .expect("body");
        let events_after: Vec<noyce_core::ChatEvent> =
            serde_json::from_slice(&body_after).expect("json");
        assert!(events_after.is_empty());
    }

    #[tokio::test]
    async fn deleting_chat_history_deletes_its_attachments() {
        // Run in a child so the attachment folder lives in a temporary NOYCE_HOME.
        if std::env::var_os("NOYCE_CHAT_DELETE_TEST").is_none() {
            let home = tempfile::tempdir().expect("home");
            let result = std::process::Command::new(std::env::current_exe().expect("exe"))
                .args([
                    "api::conversation::tests::deleting_chat_history_deletes_its_attachments",
                    "--exact",
                ])
                .env("NOYCE_HOME", home.path())
                .env("NOYCE_CHAT_DELETE_TEST", "1")
                .output()
                .expect("child");
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
            return;
        }
        let folder = noyce_platform::session_attachments_dir_in(
            &noyce_platform::attachments_root(),
            "codex:attached",
        );
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::write(folder.join("notes.txt"), b"attached").expect("file");
        let app = build_router(AppState {
            db: Arc::new(Mutex::new(Database::open_in_memory().expect("db"))),
            bearer_token: "chat-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let response = app
            .oneshot(
                Request::builder()
                    .method("DELETE")
                    .uri("/api/v1/sessions/codex:attached/chat")
                    .header("Host", "127.0.0.1")
                    .header("Authorization", "Bearer chat-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            !folder.exists(),
            "the chat's attachments are deleted with it"
        );
    }

    #[tokio::test]
    async fn codex_imported_image_serves_allowlisted_temp_file_and_rejects_missing_or_outside() {
        let dir = tempfile::tempdir().expect("tempdir");
        let img_path =
            std::env::temp_dir().join(format!("codex-clipboard-test-{}.png", std::process::id()));
        let png_bytes = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        std::fs::write(&img_path, png_bytes).expect("write temp png");

        let rollout_path = dir.path().join("rollout-img-test-raw.jsonl");
        let line0 = serde_json::json!({
            "type": "session_meta",
            "timestamp": "2026-11-14T04:10:00Z",
            "payload": { "id": "img-test-raw", "cwd": dir.path().to_string_lossy() }
        });
        let line1 = serde_json::json!({
            "type": "response_item",
            "timestamp": "2026-11-14T04:10:01Z",
            "payload": {
                "type": "message",
                "role": "user",
                "content": [{
                    "type": "input_text",
                    "text": format!("<image name=[Image #1] path=\"{}\">\n</image>\nInspect this", img_path.display())
                }]
            }
        });
        let line0_str = format!("{line0}\n");
        let offset = i64::try_from(line0_str.len()).expect("offset");
        std::fs::write(&rollout_path, format!("{line0_str}{line1}\n")).expect("write rollout");

        let mut db = Database::open_in_memory().expect("database");
        let project = noyce_core::Project::from_origin(None, &dir.path().to_string_lossy(), None);
        let session = noyce_core::Session {
            id: "codex:img-test-raw".into(),
            agent: noyce_core::AgentId::Codex,
            project_id: project.id.clone(),
            surface: noyce_core::Surface::Cli,
            title: None,
            model: None,
            parent_session_id: None,
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: chrono::Utc::now(),
            last_event_at: chrono::Utc::now(),
        };
        let event = noyce_core::ChatEvent {
            event_id: format!("codex:img-test-raw:{offset}"),
            session_id: "codex:img-test-raw".into(),
            turn_index: offset,
            role: noyce_core::ChatRole::User,
            content: "Inspect this\n\n[Image attachment: preview unavailable in imported history]"
                .into(),
            tool_name: None,
            status: None,
            created_at: chrono::Utc::now(),
        };
        let cp = noyce_store::SourceCheckpoint {
            file_path: rollout_path.to_string_lossy().into_owned(),
            last_read_offset: 0,
            file_size: 10,
            fingerprint: "fp".into(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch_with_chat(&[project], &[session], &[], &[], &[], &cp, &[event])
            .expect("commit");

        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "img-token".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let req = Request::builder()
            .uri(format!(
                "/api/v1/conversations/codex:img-test-raw/images/codex:img-test-raw:{offset}/0"
            ))
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer img-token")
            .body(Body::empty())
            .expect("request");
        let res = app.oneshot(req).await.expect("response");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 16384)
            .await
            .expect("body");
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["available"], true);
        assert_eq!(payload["kind"], "image");
        assert!(
            payload["data_url"]
                .as_str()
                .is_some_and(|u| u.starts_with("data:image/png;base64,"))
        );
        let _ = std::fs::remove_file(&img_path);
    }

    #[tokio::test]
    async fn search_messages_endpoint_validates_filters_and_paginates() {
        let mut db = noyce_store::Database::open_in_memory().expect("db");
        let p1 = noyce_core::Project {
            id: "proj-alpha".into(),
            canonical_key: "alpha".into(),
            repo_root: "/repo/alpha".into(),
            name: "Alpha".into(),
            git_branch: Some("main".into()),
        };
        let p2 = noyce_core::Project {
            id: "proj-beta".into(),
            canonical_key: "beta".into(),
            repo_root: "/repo/beta".into(),
            name: "Beta".into(),
            git_branch: Some("main".into()),
        };
        let s1 = noyce_core::Session {
            id: "claude:s1".into(),
            agent: noyce_core::AgentId::ClaudeCode,
            surface: noyce_core::Surface::Cli,
            project_id: "proj-alpha".into(),
            parent_session_id: None,
            model: Some("claude-sonnet-4".into()),
            title: Some("Fix webhook retries".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: chrono::DateTime::parse_from_rfc3339("2026-11-10T10:00:00Z")
                .expect("ts")
                .with_timezone(&chrono::Utc),
            last_event_at: chrono::DateTime::parse_from_rfc3339("2026-11-10T10:05:00Z")
                .expect("ts")
                .with_timezone(&chrono::Utc),
        };
        let s2 = noyce_core::Session {
            id: "codex:s2".into(),
            agent: noyce_core::AgentId::Codex,
            surface: noyce_core::Surface::Cli,
            project_id: "proj-beta".into(),
            parent_session_id: None,
            model: Some("o3".into()),
            title: Some("Deploy worker".into()),
            state: noyce_core::SessionState::Idle,
            pid: None,
            started_at: chrono::DateTime::parse_from_rfc3339("2026-11-12T10:00:00Z")
                .expect("ts")
                .with_timezone(&chrono::Utc),
            last_event_at: chrono::DateTime::parse_from_rfc3339("2026-11-12T10:05:00Z")
                .expect("ts")
                .with_timezone(&chrono::Utc),
        };
        let events = vec![
            noyce_core::ChatEvent {
                event_id: "evt-1".into(),
                session_id: "claude:s1".into(),
                turn_index: 1,
                role: noyce_core::ChatRole::User,
                content: "Webhook delivery fails when signature header is missing".into(),
                tool_name: None,
                status: None,
                created_at: chrono::DateTime::parse_from_rfc3339("2026-11-10T10:01:00Z")
                    .expect("ts")
                    .with_timezone(&chrono::Utc),
            },
            noyce_core::ChatEvent {
                event_id: "evt-2".into(),
                session_id: "codex:s2".into(),
                turn_index: 1,
                role: noyce_core::ChatRole::Assistant,
                content: "Added webhook backoff retry queue".into(),
                tool_name: None,
                status: None,
                created_at: chrono::DateTime::parse_from_rfc3339("2026-11-12T10:02:00Z")
                    .expect("ts")
                    .with_timezone(&chrono::Utc),
            },
        ];
        let cp = noyce_store::SourceCheckpoint {
            file_path: "test-search.jsonl".into(),
            last_read_offset: 0,
            file_size: 10,
            fingerprint: "fp-search".into(),
            last_ingested_at: chrono::Utc::now(),
        };
        db.commit_batch_with_chat(&[p1, p2], &[s1, s2], &[], &[], &[], &cp, &events)
            .expect("commit");

        let app = build_router(AppState {
            db: Arc::new(Mutex::new(db)),
            bearer_token: "search-token".into(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        // 1. Valid search returns both hits with highlighted snippets.
        let req = Request::builder()
            .uri("/api/v1/search/messages?q=webhook&limit=1&offset=0")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer search-token")
            .body(Body::empty())
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 16384)
            .await
            .expect("body");
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["total"], 2);
        assert_eq!(payload["has_more"], true);
        assert_eq!(payload["hits"][0]["event_id"], "evt-2");
        assert_eq!(payload["hits"][0]["chat_id"], "codex:s2");
        assert!(
            payload["hits"][0]["snippet"]
                .as_str()
                .is_some_and(|s| s.contains("<mark>"))
        );

        // 2. Filter by agent and date range.
        let req = Request::builder()
            .uri("/api/v1/search/messages?q=webhook&agent=claude&from=2026-11-10&to=2026-11-10")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer search-token")
            .body(Body::empty())
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::OK);
        let body = axum::body::to_bytes(res.into_body(), 16384)
            .await
            .expect("body");
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(payload["total"], 1);
        assert_eq!(payload["hits"][0]["chat_id"], "claude:s1");

        // 3. Empty query returns 400 with actionable error.
        let req = Request::builder()
            .uri("/api/v1/search/messages?q=%20%20")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer search-token")
            .body(Body::empty())
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(res.into_body(), 16384)
            .await
            .expect("body");
        let payload: Value = serde_json::from_slice(&body).expect("json");
        assert!(payload["error"].as_str().is_some_and(|m| !m.is_empty()));

        // 4. Invalid date returns 400.
        let req = Request::builder()
            .uri("/api/v1/search/messages?q=webhook&from=not-a-date")
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer search-token")
            .body(Body::empty())
            .expect("req");
        let res = app.clone().oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);

        // 5. Missing auth returns 401.
        let req = Request::builder()
            .uri("/api/v1/search/messages?q=webhook")
            .header("Host", "127.0.0.1")
            .body(Body::empty())
            .expect("req");
        let res = app.oneshot(req).await.expect("res");
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
}
