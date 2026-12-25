//! Read-only previews of files linked by the assistant in a conversation.

use crate::api::{AppState, validate_auth};
use crate::workspace_files::session_workspace;
use axum::Json;
use axum::extract::{Path as AxumPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_store::Database;
use serde::Serialize;
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use tokio::sync::Mutex;

const MAX_ARTIFACTS: usize = 30;
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
struct ArtifactItem {
    id: String,
    title: String,
    path: String,
    kind: &'static str,
    mime_type: &'static str,
    /// Highlighter language for code artifacts, from `core::file_preview`.
    language: &'static str,
    status: &'static str,
    truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_url: Option<String>,
}

fn classify_path(rel_path: &str) -> (&'static str, &'static str) {
    let lower = rel_path.to_ascii_lowercase();
    if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".xhtml") {
        ("html", "text/html")
    } else if lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mdx") {
        ("markdown", "text/markdown")
    } else if lower.ends_with(".png") {
        ("image", "image/png")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        ("image", "image/jpeg")
    } else if lower.ends_with(".webp") {
        ("image", "image/webp")
    } else if lower.ends_with(".gif") {
        ("image", "image/gif")
    } else if lower.ends_with(".svg") {
        ("image", "image/svg+xml")
    } else {
        use noyce_core::file_preview::{PreviewKind, classify};
        let policy = classify(&lower, b"");
        match policy.kind {
            PreviewKind::Document => ("document", "application/octet-stream"),
            PreviewKind::Image => ("image", policy.mime_type),
            PreviewKind::Video => ("video", policy.mime_type),
            PreviewKind::Audio => ("audio", policy.mime_type),
            _ => ("other", "text/plain"),
        }
    }
}

struct ReferencedFile {
    path: String,
    root: std::path::PathBuf,
    relative: String,
}

/// The links agents wrote in a conversation, oldest first and each once. Looking at the files they
/// name takes long on a slow disk, so that happens after this, without a database connection.
fn linked_paths(db: &Database, session_id: &str) -> Result<Vec<String>, &'static str> {
    let events = db
        .conversation_chat(session_id, Some(5000), None)
        .map_err(|_| "Could not read conversation file links")?;
    let mut seen = std::collections::HashSet::new();
    Ok(events
        .iter()
        .filter(|event| event.role == noyce_core::ChatRole::Assistant)
        .flat_map(|event| noyce_core::file_preview::linked_file_paths(&event.content))
        .filter(|path| seen.insert(path.clone()))
        .collect())
}

fn referenced_files(
    links: &[String],
    workspace: &Path,
    roots: &[std::path::PathBuf],
) -> Result<Vec<ReferencedFile>, &'static str> {
    let root = workspace
        .canonicalize()
        .map_err(|_| "Workspace folder is unavailable")?;
    let mut paths: Vec<ReferencedFile> = Vec::new();
    let document_roots: Vec<_> = roots
        .iter()
        .cloned()
        .filter_map(|path| path.canonicalize().ok())
        .collect();
    for raw in links {
        let candidate = if raw.starts_with("file:") {
            let Ok(url) = reqwest::Url::parse(raw) else {
                continue;
            };
            let Ok(path) = url.to_file_path() else {
                continue;
            };
            path
        } else {
            root.join(raw)
        };
        let Ok(file) = candidate.canonicalize() else {
            continue;
        };
        let allowed = if file.starts_with(&root) {
            Some(&root)
        } else {
            document_roots
                .iter()
                .find(|allowed| file.starts_with(allowed))
        };
        let Some(allowed) = allowed else {
            continue;
        };
        let Ok(relative) = file.strip_prefix(allowed) else {
            continue;
        };
        let relative = relative.to_string_lossy().replace('\\', "/");
        let path = if allowed == &root {
            relative.clone()
        } else {
            raw.clone()
        };
        if file.is_file() && !paths.iter().any(|item| item.path == path) {
            paths.push(ReferencedFile {
                path,
                root: allowed.clone(),
                relative,
            });
        }
        if paths.len() >= MAX_ARTIFACTS {
            return Ok(paths);
        }
    }
    Ok(paths)
}

fn preview_references(paths: Vec<ReferencedFile>) -> Vec<ArtifactItem> {
    let mut artifacts = Vec::new();
    for reference in paths {
        let path = reference.path;
        let Ok(preview) =
            crate::workspace_files::preview_workspace_file(&reference.root, &reference.relative)
        else {
            continue;
        };
        let (kind, mime_type) = classify_path(&path);
        artifacts.push(ArtifactItem {
            id: path.clone(),
            title: Path::new(&path)
                .file_name()
                .map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned()),
            language: noyce_core::file_preview::classify(&path, b"").language,
            path,
            kind,
            mime_type,
            status: "referenced",
            truncated: preview
                .get("truncated")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            content: preview
                .get("content")
                .and_then(Value::as_str)
                .map(str::to_owned),
            data_url: preview
                .get("data_url")
                .and_then(Value::as_str)
                .map(str::to_owned),
        });
    }
    artifacts
}

async fn session_artifacts(
    db: &Arc<Mutex<Database>>,
    session_id: &str,
) -> Result<Vec<ArtifactItem>, (StatusCode, &'static str)> {
    let workspace = crate::working_folder::shown(db, session_id)
        .await
        .map_err(|message| (StatusCode::NOT_FOUND, message))?;
    // Documents written before the agent moved to a worktree of its own.
    let opened = session_workspace(db, session_id).await.ok();
    let id = session_id.to_owned();
    let failed = |message| (StatusCode::INTERNAL_SERVER_ERROR, message);
    let links = crate::reads::read(db, move |db| linked_paths(db, &id))
        .await
        .unwrap_or(Err("Could not read conversation file links"))
        .map_err(failed)?;
    tokio::task::spawn_blocking(move || {
        let roots = noyce_platform::agent_document_roots();
        let mut references = referenced_files(&links, &workspace, &roots).map_err(failed)?;
        if let Some(opened) = opened.filter(|opened| *opened != workspace) {
            for file in referenced_files(&links, &opened, &roots).map_err(failed)? {
                if references.len() < MAX_ARTIFACTS
                    && !references.iter().any(|f| f.path == file.path)
                {
                    references.push(file);
                }
            }
        }
        Ok(preview_references(references))
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not inspect session documents",
        )
    })?
}

/// Returns read-only workspace artifacts, including documents referenced in this conversation.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    AxumPath(session_id): AxumPath<String>,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match session_artifacts(&state.db, &session_id).await {
        Ok(artifacts) => {
            Json(json!({"session_id": session_id, "artifacts": artifacts})).into_response()
        }
        Err((status, message)) => {
            (status, Json(json!({"ok": false, "message": message}))).into_response()
        }
    })
}

/// The files the person sent in a conversation, oldest first: from every agent it ran on, however
/// long ago, which the page of messages on screen does not hold.
pub(crate) async fn sources_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session"});
    };
    let (db, id) = (Arc::clone(db), session_id.to_owned());
    let read = tokio::task::spawn_blocking(move || {
        let mut files: Vec<String> = Vec::new();
        let texts =
            crate::reads::read_blocking(&db, |db| db.conversation_messages_with_files(&id))?;
        for text in texts {
            for path in noyce_core::file_preview::attached_files(&text) {
                // Its document is in the list too.
                if noyce_core::file_preview::is_made(path) {
                    continue;
                }
                if !files.iter().any(|it| it == path) {
                    files.push(path.to_owned());
                }
            }
        }
        Ok::<_, noyce_store::Error>(files)
    });
    match read.await {
        Ok(Ok(files)) => json!({"type": "chat_sources", "session_id": session_id, "files": files}),
        _ => json!({"type": "error", "message": "Could not read this chat's sources"}),
    }
}

/// Handles E2EE Remote artifacts with the same session and filesystem checks as the local API.
pub(crate) async fn remote_command(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let Some(session_id) = request.get("session_id").and_then(Value::as_str) else {
        return json!({"type": "error", "message": "Missing session"});
    };
    match session_artifacts(db, session_id).await {
        Ok(artifacts) => {
            json!({"type": "artifacts", "session_id": session_id, "artifacts": artifacts})
        }
        Err((_, message)) => json!({"type": "error", "message": message}),
    }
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
            title: Some("Artifacts Test".to_owned()),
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

    #[test]
    fn conversation_documents_are_listed_for_every_provider_without_reading_outside_workspace() {
        let repo = tempfile::tempdir().expect("workspace");
        std::fs::create_dir(repo.path().join("localdocs")).expect("docs");
        std::fs::write(
            repo.path().join("localdocs").join("handoff.md"),
            "# Handoff",
        )
        .expect("document");
        let outside = tempfile::NamedTempFile::new().expect("outside");
        let agent_docs = tempfile::tempdir().expect("agent docs");
        let plan = agent_docs.path().join("plan.md");
        std::fs::write(&plan, "# Agent plan").expect("plan");
        let plan_url = reqwest::Url::from_file_path(&plan).expect("file URL");
        for provider in ["claude-code", "codex", "antigravity"] {
            let id = format!("{provider}:documents");
            let db = seeded_db_with_session(&id, repo.path());
            let guard = db.blocking_lock();
            guard
                .insert_chat_event(&noyce_core::ChatEvent {
                    event_id: format!("{provider}-document"),
                    session_id: id.clone(),
                    turn_index: 1,
                    role: noyce_core::ChatRole::Assistant,
                    content: format!(
                        "[Handoff](localdocs/handoff.md) [Plan]({plan_url}) [outside]({})",
                        outside.path().display()
                    ),
                    tool_name: None,
                    status: None,
                    created_at: chrono::Utc::now(),
                })
                .expect("event");
            let links = linked_paths(&guard, &id).expect("links");
            let paths = referenced_files(&links, repo.path(), &[agent_docs.path().to_path_buf()])
                .expect("linked files");
            assert_eq!(paths.len(), 2);
            assert_eq!(paths[0].path, "localdocs/handoff.md");
            assert_eq!(paths[1].path, plan_url.as_str());
            let artifacts = preview_references(paths);
            assert_eq!(artifacts[0].content.as_deref(), Some("# Handoff"));
            assert_eq!(artifacts[0].status, "referenced");
            assert_eq!(artifacts[1].content.as_deref(), Some("# Agent plan"));
        }
    }

    #[tokio::test]
    async fn remote_artifacts_only_lists_files_linked_by_the_assistant() {
        let repo = tempfile::tempdir().expect("repo");
        let git = |args: &[&str]| {
            assert!(
                std::process::Command::new("git")
                    .args(args)
                    .current_dir(repo.path())
                    .status()
                    .expect("git")
                    .success()
            );
        };
        git(&["init"]);
        git(&["config", "user.email", "test@example.com"]);
        git(&["config", "user.name", "Test"]);
        std::fs::write(repo.path().join("notes.md"), "# Before\n").expect("md");
        git(&["add", "notes.md"]);
        git(&["commit", "-m", "init"]);

        std::fs::write(repo.path().join("notes.md"), "# After\n").expect("md edit");
        std::fs::write(repo.path().join("report.html"), "<h1>Hi</h1>").expect("html");
        std::fs::write(repo.path().join("chart.png"), [137u8, 80, 78, 71]).expect("png");

        let db = seeded_db_with_session("codex:artifacts-test", repo.path());
        db.lock()
            .await
            .insert_chat_event(&noyce_core::ChatEvent {
                event_id: "report-link".into(),
                session_id: "codex:artifacts-test".into(),
                turn_index: 1,
                role: noyce_core::ChatRole::Assistant,
                content: "[Report](report.html)".into(),
                tool_name: None,
                status: None,
                created_at: chrono::Utc::now(),
            })
            .expect("event");
        let response = remote_command(
            &db,
            &json!({"type": "artifacts", "session_id": "codex:artifacts-test"}),
        )
        .await;
        assert_eq!(response["type"], "artifacts");
        let items = response["artifacts"].as_array().expect("artifacts");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["path"], "report.html");
        assert_eq!(items[0]["status"], "referenced");
        assert_eq!(items[0]["content"], "<h1>Hi</h1>");
    }
}
