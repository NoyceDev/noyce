//! "Report a problem": opt-in diagnostics for the preview, and delivery to noyce.dev.

use super::*;

#[derive(Debug, Deserialize, Default)]
pub(super) struct DiagnosticsQuery {
    /// The reply address, which is the one email the redactor leaves in place.
    reply_email: Option<String>,
}

fn error_response(status: u16, code: &str, message: &str) -> axum::response::Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_GATEWAY),
        Json(json!({ "error": message, "code": code })),
    )
        .into_response()
}

/// `GET /api/v1/support/diagnostics?reply_email=`: the exact redacted text a report would attach.
/// Nothing is sent anywhere by this call.
pub(super) async fn support_diagnostics_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(params): Query<DiagnosticsQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let settings = {
        let db = state.db.lock().await;
        db.get_user_settings().unwrap_or_default()
    };
    let logs_dir = noyce_platform::noyce_home().join("logs");
    Ok(Json(
        crate::support::diagnostics(&settings, &logs_dir, params.reply_email.as_deref()).await,
    ))
}

/// `POST /api/v1/support/report`: validates, redacts again and posts the report to noyce.dev.
/// Answers 200 only when the site accepted and emailed it.
pub(super) async fn support_report_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<crate::support::ReportInput>,
) -> Result<axum::response::Response, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let payload = match crate::support::build_payload(input) {
        Ok(payload) => payload,
        Err(e) => return Ok(error_response(e.status, e.code, &e.message)),
    };
    match crate::support::send_report(&crate::support::report_url(), &payload).await {
        Ok(body) => Ok(Json(json!({
            "ok": true,
            "confirmation_sent": body.get("confirmation_sent").and_then(Value::as_bool).unwrap_or(false),
        }))
        .into_response()),
        Err(e) => Ok(error_response(e.status, e.code, &e.message)),
    }
}

/// `POST /api/v1/support/screen-error`: notes in the local log that a console screen failed to draw.
/// Nothing is sent anywhere by this call.
pub(super) async fn support_screen_error_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(input): Json<crate::support::ScreenError>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let line = input.line().ok_or(StatusCode::BAD_REQUEST)?;
    tracing::warn!("console: {line}");
    Ok(Json(json!({ "ok": true })))
}
