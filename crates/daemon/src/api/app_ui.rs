//! The rebuilt shared app (`web/app-ui`): the one UI that desktop, web and phone load.

use axum::{http::header, response::IntoResponse};

const APP_HTML: &str = include_str!("../app-ui.html");
const CSP: &str = "default-src 'self'; script-src 'self'; worker-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; media-src 'self' blob:; font-src 'self' data:; frame-src 'self' data: blob:; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'";

/// Serves the app page with the marketing site address injected.
pub(super) async fn page_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_SECURITY_POLICY, CSP)],
        axum::response::Html(APP_HTML.replace(
            "__NOYCE_BASE_URL__",
            noyce_core::branding::branding().map_or("", |branding| branding.base_url.as_str()),
        )),
    )
}

/// Serves the compiled app bundle.
pub(super) async fn script_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/javascript; charset=utf-8")],
        include_str!("../app-ui.js"),
    )
}

/// Serves the app stylesheet.
pub(super) async fn style_handler() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "text/css; charset=utf-8")],
        include_str!("../../../../web/app-ui/app.css"),
    )
}
