//! The copies of the database that Noyce keeps around updates: how much room they take, going back
//! to one of them, deleting one.

use super::*;
use noyce_store::{Copies, DatabaseCopy};

static STOP: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// Resolves when the person chose a copy. Noyce goes back to it at its next start, before
/// anything reads or writes the database, so it has to end now.
pub async fn stop_asked() {
    STOP.notified().await;
}

#[derive(Serialize)]
struct CopiesView {
    /// The newest first.
    copies: Vec<DatabaseCopy>,
    /// The room all of them take.
    bytes: u64,
    /// A newer version changed the database, and this is the copy from before that.
    offer: Option<String>,
    /// The copy that fits the version Settings > About can go back to.
    back: Option<String>,
    /// Noyce goes back to this one at its next start.
    waiting: Option<String>,
    /// Why going back did not work.
    problem: Option<String>,
}

#[derive(Deserialize)]
pub(super) struct CopyBody {
    name: String,
}

pub(super) fn copies_of(state: &AppState) -> Copies {
    state.orchestrator.as_ref().map_or_else(
        || Copies::of(&noyce_platform::default_db_path()),
        |it| it.copies(),
    )
}

pub(super) async fn copies_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let copies = copies_of(&state);
    let schema = crate::reads::read(&state.db, Database::schema_version)
        .await
        .and_then(Result::ok)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let back_to = crate::update::shared_state().read().await.back_to.clone();
    let list = copies.list();
    Ok(Json(CopiesView {
        bytes: list.iter().map(|copy| copy.bytes).sum(),
        copies: list,
        offer: copies.offer(schema).map(|copy| copy.name),
        back: back_to
            .and_then(|version| copies.fitting(&version))
            .map(|copy| copy.name),
        waiting: copies.waiting(),
        problem: copies.problem(),
    }))
}

/// Ends Noyce and goes back to a copy when it starts again. The app starts it by itself.
pub(super) async fn copy_use_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<CopyBody>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match copies_of(&state).ask(&body.name, None) {
        Ok(()) => {
            tokio::spawn(async {
                // The answer goes out first.
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                STOP.notify_one();
            });
            Json(json!({ "stopping": true })).into_response()
        }
        Err(error) => refused(&error),
    })
}

pub(super) async fn copy_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<CopyBody>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    Ok(match copies_of(&state).delete(&body.name) {
        Ok(()) => Json(json!({ "deleted": true })).into_response(),
        Err(error) => refused(&error),
    })
}

/// `{type: "chat_copies", session_ids}`: how many copies still hold messages of these chats, said
/// before a chat is deleted for good.
pub(crate) async fn chat_copies(db: &Arc<Mutex<Database>>, request: &Value) -> Value {
    let ids = request["session_ids"].as_array().into_iter().flatten();
    let ids = ids.filter_map(Value::as_str).map(str::to_owned).collect();
    match copies_holding(db, ids).await {
        Some(copies) => json!({ "type": "chat_copies", "copies": copies }),
        None => {
            json!({ "type": "error", "message": "Noyce could not look into the copies of your chats." })
        }
    }
}

/// How many copies still hold messages of `chats`.
pub(crate) async fn copies_holding(db: &Arc<Mutex<Database>>, chats: Vec<String>) -> Option<usize> {
    crate::reads::read(db, move |db| db.copies_holding(&chats))
        .await?
        .ok()
}

fn refused(error: &noyce_store::Error) -> axum::response::Response {
    (
        StatusCode::CONFLICT,
        Json(json!({ "error": error.to_string() })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use tower::ServiceExt as _;

    async fn ask(app: &Router, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(if body.is_some() { "POST" } else { "GET" })
            .uri(path)
            .header("Host", "127.0.0.1")
            .header("Authorization", "Bearer copies-token")
            .header("Content-Type", "application/json")
            .body(body.map_or_else(Body::empty, |it| Body::from(it.to_string())))
            .expect("request");
        let answer = app.clone().oneshot(request).await.expect("answer");
        let status = answer.status();
        let bytes = axum::body::to_bytes(answer.into_body(), 64 * 1024)
            .await
            .expect("body");
        (status, serde_json::from_slice(&bytes).unwrap_or_default())
    }

    #[tokio::test]
    async fn copies_are_listed_offered_chosen_and_deleted() {
        let home = tempfile::tempdir().expect("home");
        let path = home.path().join("state.db");
        let orchestrator =
            crate::DaemonOrchestrator::new(&path, std::time::Duration::from_secs(60))
                .expect("orchestrator");
        // What a newer version leaves: its own number, and the copy it made first.
        rusqlite::Connection::open(&path)
            .expect("open")
            .execute(
                "INSERT INTO schema_migrations(version, applied_at) VALUES (999, 'later')",
                [],
            )
            .expect("newer");
        let folder = home.path().join("state.db-copies");
        std::fs::create_dir(&folder).expect("folder");
        let mine = "before_99.0.0_30_20261225T140300123Z.db";
        let theirs = "before_99.1.0_999_20261226T140300123Z.db";
        std::fs::write(folder.join(mine), "1234").expect("copy");
        std::fs::write(folder.join(theirs), "123456").expect("copy");
        let app = build_router(AppState {
            db: orchestrator.db(),
            bearer_token: "copies-token".to_owned(),
            orchestrator: Some(Arc::new(orchestrator)),
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });

        let (status, view) = ask(&app, "/api/v1/update/copies", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(view["bytes"], 10);
        assert_eq!(view["copies"][0]["name"], theirs);
        assert_eq!(view["copies"][0]["readable"], false);
        assert_eq!(view["copies"][1]["made_at"], "2026-12-25T14:03:00.123Z");
        assert_eq!(view["offer"], mine);
        assert_eq!(view["waiting"], Value::Null);

        let choose = |name: &str| Some(json!({ "name": name }));
        let (status, no) = ask(&app, "/api/v1/update/copies/use", choose(theirs)).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(
            no["error"]
                .as_str()
                .is_some_and(|it| it.contains("newer version"))
        );
        let (status, _) = ask(&app, "/api/v1/update/copies/use", choose(mine)).await;
        assert_eq!(status, StatusCode::OK);
        tokio::time::timeout(std::time::Duration::from_secs(10), stop_asked())
            .await
            .expect("Noyce ends");
        let (_, view) = ask(&app, "/api/v1/update/copies", None).await;
        assert_eq!(view["waiting"], mine);

        let (status, _) = ask(&app, "/api/v1/update/copies/delete", choose(theirs)).await;
        assert_eq!(status, StatusCode::OK);
        let (status, _) = ask(&app, "/api/v1/update/copies/delete", choose("../state.db")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(path.exists() && !folder.join(theirs).exists());
    }

    #[tokio::test]
    async fn a_phone_hears_about_copies_of_shared_chats_only() {
        use crate::remote::{CommandOrigin, dispatch_with_origin};
        let home = tempfile::tempdir().expect("home");
        let path = home.path().join("state.db");
        let db = Database::open(&path).expect("database");
        rusqlite::Connection::open(&path)
            .expect("open")
            .execute_batch(
                "INSERT INTO project(id,canonical_key,repo_root,name) VALUES ('p','k','/repo','repo');
                 INSERT INTO session(id,agent,surface,project_id,state,started_at,last_event_at)
                     VALUES ('codex:a','codex','cli','p','idle','2026-11-10T09:00:00Z','2026-11-10T10:00:00Z');
                 INSERT INTO chat_event(event_id,session_id,turn_index,role,content,created_at)
                     VALUES ('e','codex:a',0,'user','words','2026-11-10T09:00:00Z');
                 DELETE FROM schema_migrations WHERE version = (SELECT max(version) FROM schema_migrations);",
            )
            .expect("chat");
        drop(db);
        let db = Database::open(&path).expect("update");
        assert_eq!(Copies::of(&path).list().len(), 1);
        let db = Arc::new(Mutex::new(db));
        let ask = |origin| {
            let ids = json!({"type":"chat_copies","session_ids":["codex:a"]});
            dispatch_with_origin(&db, ids, origin)
        };
        assert_eq!(ask(CommandOrigin::Local).await["copies"], 1);
        assert_eq!(ask(CommandOrigin::Remote).await["type"], "error");
        db.lock()
            .await
            .set_conversation_remote_exposed("codex:a", true)
            .expect("share");
        assert_eq!(ask(CommandOrigin::Remote).await["copies"], 1);
    }
}
