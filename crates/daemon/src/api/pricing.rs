//! Custom pricing and pricing refresh handlers.

use super::*;

pub(super) async fn custom_pricing_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    let pricings = db
        .get_custom_model_pricings()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "custom_pricing": pricings })))
}

pub(super) async fn custom_pricing_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(pricing): Json<noyce_store::CustomModelPricing>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let mut db = state.db.lock().await;
    db.set_custom_model_pricing(&pricing)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    crate::reads::forget_totals(&state.db);
    let pricings = db
        .get_custom_model_pricings()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "custom_pricing": pricings })))
}

#[derive(serde::Deserialize)]
pub(super) struct DeletePricingQuery {
    pattern: String,
}

pub(super) async fn custom_pricing_delete_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Query(query): Query<DeletePricingQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let mut db = state.db.lock().await;
    db.delete_custom_model_pricing(&query.pattern)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    crate::reads::forget_totals(&state.db);
    let pricings = db
        .get_custom_model_pricings()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(Json(json!({ "custom_pricing": pricings })))
}

pub(super) async fn pricing_models_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let list = noyce_core::pricing::current();
    let db = state.db.lock().await;
    let custom = db.get_custom_model_pricings().unwrap_or_default();
    Ok(Json(json!({
        "updated": list.updated(),
        "source_url": "https://github.com/NoyceDev/prices",
        "models": list.prices(),
        "custom_pricing": custom,
    })))
}

/// The price list in use, for Settings.
fn list_settings(db: &noyce_store::Database) -> Result<serde_json::Value, StatusCode> {
    let status = db
        .price_list_status()
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    Ok(json!({
        "updated": status.updated,
        "checked_at": status.checked_at,
        "enabled": crate::prices::enabled(db),
        "allowed": crate::prices::allowed(),
    }))
}

pub(super) async fn price_settings_get_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    list_settings(&*state.db.lock().await).map(Json)
}

#[derive(serde::Deserialize)]
pub(super) struct PriceSettingsBody {
    enabled: bool,
}

pub(super) async fn price_settings_post_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
    Json(body): Json<PriceSettingsBody>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_auth(&headers, &state.bearer_token)?;
    let db = state.db.lock().await;
    db.set_price_updates_enabled(body.enabled)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    list_settings(&db).map(Json)
}

pub(super) async fn pricing_refresh_handler(
    headers: HeaderMap,
    State(state): State<AppState>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let plain = |status: StatusCode| (status, Json(json!({ "error": status.to_string() })));
    validate_auth(&headers, &state.bearer_token).map_err(plain)?;
    let changed = crate::prices::refresh(&state.db)
        .await
        .map_err(|error| (StatusCode::BAD_GATEWAY, Json(json!({ "error": error }))))?;
    let mut settings = list_settings(&*state.db.lock().await).map_err(plain)?;
    settings["changed"] = json!(changed);
    Ok(Json(settings))
}
