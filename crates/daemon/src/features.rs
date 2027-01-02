//! Off-by-default feature toggles API and Remote RPC handlers (E3, ADR 0049).

use crate::api::{AppState, validate_auth};
use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use noyce_core::FeatureToggles;
use noyce_store::Database;
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::Mutex;

/// Returns the current E3 feature toggles.
///
/// # Errors
/// Returns `StatusCode::UNAUTHORIZED` on invalid auth or `StatusCode::INTERNAL_SERVER_ERROR` on DB failure.
pub(crate) async fn get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = Arc::clone(&state.db);
    let toggles = tokio::task::spawn_blocking(move || db.blocking_lock().get_feature_toggles())
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(toggles))
}

/// Persists updated E3 feature toggles.
///
/// # Errors
/// Returns `StatusCode::UNAUTHORIZED` on invalid auth or `StatusCode::INTERNAL_SERVER_ERROR` on DB failure.
pub(crate) async fn post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(toggles): Json<FeatureToggles>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    save(&state.db, toggles)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(toggles))
}

/// Saves the toggles and undoes what a setting that is off now had put on this computer. The one
/// way to save them, so the desktop and a phone do the same. Computer use that was off and is on
/// now asks the system for the permissions it needs.
async fn save(db: &Arc<Mutex<Database>>, toggles: FeatureToggles) -> Result<(), String> {
    let shared = Arc::clone(db);
    let desktop_turned_on = tokio::task::spawn_blocking(move || {
        let before = {
            let db = shared.blocking_lock();
            let before = db.get_feature_toggles().ok();
            db.set_feature_toggles(&toggles)?;
            before
        };
        // Turning agent tools off also takes Noyce's entry out of Antigravity's own MCP config
        // (a WSL distro's copy goes at its next launch from Noyce).
        if !toggles.agent_tools_enabled {
            noyce_pty::agent_tools::remove_antigravity_entry(&noyce_platform::user_home_dir());
        }
        Ok::<_, noyce_store::Error>(turned_on(before.as_ref(), &toggles))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    if desktop_turned_on {
        crate::desktop::ask_for_access();
    }
    if !toggles.turn_pictures_enabled {
        while crate::turn_files::clean(db).await > 0 {}
    }
    Ok(())
}

/// Whether this save turns computer use on: it is on now and was off, or what it was cannot be
/// read. Saving the toggles again while it stays on is not that, so the system's question comes
/// when the person turns it on and not with every other switch.
fn turned_on(before: Option<&FeatureToggles>, now: &FeatureToggles) -> bool {
    now.agent_desktop_control_enabled && before.is_none_or(|was| !was.agent_desktop_control_enabled)
}

/// Handles E2EE Remote `features.get` and `features.set` requests.
pub(crate) async fn handle_remote(
    db: &Arc<Mutex<Database>>,
    request: &Value,
    from_phone: bool,
) -> Value {
    match request.get("type").and_then(Value::as_str) {
        Some("features.get") => match db.lock().await.get_feature_toggles() {
            Ok(toggles) => json!({ "type": "features", "features": toggles }),
            Err(err) => {
                json!({ "type": "error", "message": format!("Failed to load feature toggles: {err}") })
            }
        },
        Some("features.set") => {
            let Some(raw) = request.get("features") else {
                return json!({ "type": "error", "message": "Missing features payload" });
            };
            let Ok(mut toggles) = serde_json::from_value::<FeatureToggles>(raw.clone()) else {
                return json!({ "type": "error", "message": "Invalid features payload" });
            };
            // Letting agents use this computer's apps is turned on at this computer only. A
            // phone can turn it off.
            if from_phone && toggles.agent_desktop_control_enabled {
                let on_here = db.lock().await.get_feature_toggles();
                toggles.agent_desktop_control_enabled =
                    on_here.is_ok_and(|now| now.agent_desktop_control_enabled);
            }
            match save(db, toggles).await {
                Ok(()) => json!({ "type": "features", "features": toggles }),
                Err(err) => {
                    json!({ "type": "error", "message": format!("Failed to save feature toggles: {err}") })
                }
            }
        }
        _ => json!({ "type": "error", "message": "Unsupported feature toggle request" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{AppState, build_router};
    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use tempfile::tempdir;
    use tower::ServiceExt;

    #[test]
    fn the_system_is_asked_when_computer_use_goes_from_off_to_on() {
        let off = FeatureToggles::default();
        let on = FeatureToggles {
            agent_desktop_control_enabled: true,
            ..off
        };
        assert!(!off.agent_desktop_control_enabled);
        assert!(turned_on(Some(&off), &on));
        // Another switch saved while it stays on, or it goes off: no question.
        assert!(!turned_on(Some(&on), &on));
        assert!(!turned_on(Some(&on), &off));
        assert!(!turned_on(Some(&off), &off));
        // What it was could not be read: on counts as turned on, off never does.
        assert!(turned_on(None, &on));
        assert!(!turned_on(None, &off));
    }

    #[tokio::test]
    async fn feature_defaults_and_roundtrip() {
        let dir = tempdir().expect("tempdir");
        let db = Arc::new(Mutex::new(
            Database::open(&dir.path().join("state.db")).expect("open db"),
        ));

        let initial = handle_remote(&db, &json!({ "type": "features.get" }), false).await;
        assert_eq!(initial["type"], "features");
        assert_eq!(initial["features"]["scheduled_messages_enabled"], true);
        assert_eq!(
            initial["features"]["account_sync_enabled"], false,
            "signing in never starts account sync on its own"
        );
        assert_eq!(initial["features"]["usage_history_sync_enabled"], false);
        assert_eq!(initial["features"]["agent_tools_enabled"], true);
        // Toggles saved before this setting existed keep agent tools on.
        let older: FeatureToggles =
            serde_json::from_str(r#"{"scheduled_messages_enabled":false}"#).expect("older");
        assert!(older.agent_tools_enabled);
        assert_eq!(initial["features"]["agent_web_enabled"], true);
        assert!(
            older.agent_web_enabled,
            "agents keep the web after an update"
        );
        assert_eq!(initial["features"]["agent_browser_control_enabled"], true);
        assert!(older.agent_browser_control_enabled);
        assert_eq!(initial["features"]["suggested_messages_enabled"], true);
        assert!(older.suggested_messages_enabled);
        assert_eq!(initial["features"]["turn_pictures_enabled"], true);
        assert!(older.turn_pictures_enabled);

        // Turning one off is saved, and turning it back on is saved too.
        let off = FeatureToggles {
            scheduled_messages_enabled: false,
            account_sync_enabled: false,
            usage_history_sync_enabled: false,
            keep_awake_for_remote: false,
            agent_tools_enabled: false,
            agent_web_enabled: false,
            agent_browser_control_enabled: false,
            agent_device_control_enabled: false,
            agent_desktop_control_enabled: false,
            suggested_messages_enabled: false,
            turn_pictures_enabled: false,
        };
        let stored = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": off }),
            false,
        )
        .await;
        assert_eq!(stored["features"]["scheduled_messages_enabled"], false);
        assert_eq!(stored["features"]["agent_web_enabled"], false);
        assert!(
            !db.lock()
                .await
                .get_feature_toggles()
                .expect("toggles")
                .agent_web_enabled,
            "turning the web off is saved"
        );
        assert_eq!(
            handle_remote(&db, &json!({ "type": "features.get" }), false).await["features"]["account_sync_enabled"],
            false,
            "an explicit choice is never overwritten by the default"
        );

        let updated = FeatureToggles {
            scheduled_messages_enabled: true,
            account_sync_enabled: true,
            usage_history_sync_enabled: true,
            keep_awake_for_remote: true,
            agent_tools_enabled: true,
            agent_web_enabled: true,
            agent_browser_control_enabled: true,
            agent_device_control_enabled: true,
            agent_desktop_control_enabled: true,
            suggested_messages_enabled: true,
            turn_pictures_enabled: true,
        };
        // A phone cannot turn on the use of this computer's apps; it can turn it off.
        let off_here = FeatureToggles {
            agent_desktop_control_enabled: false,
            ..updated
        };
        handle_remote(
            &db,
            &json!({ "type": "features.set", "features": off_here }),
            false,
        )
        .await;
        let from_phone = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": updated }),
            true,
        )
        .await;
        assert_eq!(
            from_phone["features"]["agent_desktop_control_enabled"],
            false
        );
        assert_eq!(from_phone["features"]["agent_web_enabled"], true);
        let remote_set = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": updated }),
            false,
        )
        .await;
        assert_eq!(
            remote_set["features"]["agent_desktop_control_enabled"],
            true
        );
        let still_on = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": updated }),
            true,
        )
        .await;
        assert_eq!(still_on["features"]["agent_desktop_control_enabled"], true);
        let phone_off = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": off_here }),
            true,
        )
        .await;
        assert_eq!(
            phone_off["features"]["agent_desktop_control_enabled"],
            false
        );
        let remote_set = handle_remote(
            &db,
            &json!({ "type": "features.set", "features": updated }),
            false,
        )
        .await;
        assert_eq!(remote_set["features"]["scheduled_messages_enabled"], true);
        assert_eq!(remote_set["features"]["account_sync_enabled"], true);

        let app = build_router(AppState {
            db: Arc::clone(&db),
            bearer_token: "test-token".to_owned(),
            orchestrator: None,
            remote: Arc::new(crate::remote::RemoteManager::new()),
        });
        let resp = app
            .oneshot(
                Request::builder()
                    .uri("/api/v1/settings/features")
                    .header("authorization", "Bearer test-token")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = to_bytes(resp.into_body(), 8192).await.expect("body");
        let parsed: FeatureToggles = serde_json::from_slice(&bytes).expect("json");
        assert_eq!(parsed, updated);
    }
}
