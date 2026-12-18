//! Local plugins (`noyce-plugin.json`): colour themes, prompts for the "/" menu, terminal agent
//! presets and sandboxed web panels. Plugins never run code inside Noyce: a theme is a list of
//! colours, a prompt is text, an agent preset starts only the exact command the person approved,
//! and a panel is HTML served to a sandboxed frame that reaches Noyce only through `postMessage`
//! calls its manifest declared and the person approved.

mod manifest;
mod store;
#[cfg(test)]
mod tests;

use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub(crate) use store::{McpServerEntry, mcp_servers};

/// Serialises changes to `plugins.json` (staging runs outside the lock).
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// Largest zip upload accepted, in bytes of the files inside it.
const MAX_UPLOAD_BYTES: usize = 2 * 1024 * 1024;

/// The policy every panel file is served with: scripts and styles only from the panel's own
/// folder, no network, no forms, no frames, and a sandbox even when opened directly.
pub(crate) const PANEL_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'none'; media-src 'none'; object-src 'none'; frame-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; frame-ancestors 'self'; sandbox allow-scripts";

fn failure(e: &store::Failure) -> Value {
    json!({"type": "error", "message": e.message, "problems": e.problems})
}

/// The secret part of a panel's address: only the app (which knows the daemon token) can build it.
pub(crate) fn panel_key(bearer: &str, plugin: &str) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(bearer.as_bytes()) else {
        return String::new();
    };
    mac.update(b"noyce-plugin-panel:");
    mac.update(plugin.as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .take(16)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn panel_url(bearer: &str) -> impl Fn(&str, &str) -> String + '_ {
    move |plugin, entry| {
        format!(
            "/plugin-panels/{}/{plugin}/{entry}",
            panel_key(bearer, plugin)
        )
    }
}

pub(crate) fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() / 4 * 3);
    let mut acc = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        let v = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return None,
        };
        acc = ((acc << 6) | u32::from(v)) & 0x00ff_ffff;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

fn text<'a>(request: &'a Value, key: &str) -> &'a str {
    request.get(key).and_then(Value::as_str).unwrap_or_default()
}

fn stage(root: &Path, request: &Value) -> Value {
    let staged = match text(request, "source") {
        "folder" => store::stage_folder(root, text(request, "path")),
        "git" => {
            let reference = text(request, "ref").trim();
            store::stage_git(
                root,
                text(request, "url"),
                (!reference.is_empty()).then_some(reference),
            )
        }
        "zip" => {
            let unreadable = json!({"type": "error", "message": "The zip file could not be read. Choose it again."});
            let Some(files) = request.get("files").and_then(Value::as_array) else {
                return unreadable;
            };
            let mut decoded = Vec::new();
            let mut total = 0usize;
            for file in files {
                let Some(bytes) = decode_base64(text(file, "data")) else {
                    return unreadable;
                };
                total += bytes.len();
                if total > MAX_UPLOAD_BYTES {
                    return json!({"type": "error", "message": "The plugin is larger than 2 MB in total. Remove files it does not need, then zip it again."});
                }
                decoded.push((text(file, "path").to_owned(), bytes));
            }
            store::stage_files(root, text(request, "name"), &decoded)
        }
        _ => {
            return json!({"type": "error", "message": "Choose where the plugin comes from: a folder, a zip file or a git address."});
        }
    };
    staged.unwrap_or_else(|e| failure(&e))
}

fn locked<T>(f: impl FnOnce() -> T) -> T {
    let _guard = WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f()
}

/// Handles every `plugin_*` command from the desktop app (local only: adding, turning on and
/// removing plugins is never offered over Remote).
pub(crate) fn local_command_at(root: &Path, bearer: &str, request: &Value) -> Value {
    locked(|| store::recover_interrupted(root));
    let id = text(request, "id");
    let listed = |kind: &str| json!({"type": kind, "plugins": store::list(root)});
    match text(request, "type") {
        "plugin_list" => listed("plugin_list"),
        "plugin_contributions" => store::contributions(root, Some(&panel_url(bearer))),
        "plugin_stage" => stage(root, request),
        "plugin_update" => store::stage_update(root, id).unwrap_or_else(|e| failure(&e)),
        "plugin_cancel" => {
            store::cancel(root, text(request, "stage_id"));
            json!({"type": "plugin_cancelled"})
        }
        "plugin_install" => {
            let enable = request
                .get("enable")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match locked(|| store::commit(root, text(request, "stage_id"), enable)) {
                Ok(id) => {
                    json!({"type": "plugin_installed", "id": id, "plugins": store::list(root)})
                }
                Err(e) => failure(&e),
            }
        }
        "plugin_enable" => {
            let enabled = request
                .get("enabled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let approve = request
                .get("approve")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            match locked(|| store::set_enabled(root, id, enabled, approve)) {
                Ok(review) => {
                    json!({"type": "plugin_enabled", "review": review, "plugins": store::list(root)})
                }
                Err(e) => failure(&e),
            }
        }
        "plugin_remove" => match locked(|| store::remove(root, id)) {
            Ok(()) => listed("plugin_removed"),
            Err(e) => failure(&e),
        },
        _ => {
            json!({"type": "error", "message": "Noyce does not know that plugin action. Update Noyce."})
        }
    }
}

/// [`local_command_at`] on the real plugins folder, off the async runtime.
pub(crate) async fn local_command(bearer: &str, request: Value) -> Value {
    let bearer = bearer.to_owned();
    tokio::task::spawn_blocking(move || local_command_at(&store::root(), &bearer, &request))
        .await
        .unwrap_or_else(|_| {
            json!({"type": "error", "message": "The plugin action stopped unexpectedly. Try again."})
        })
}

/// Read-only plugin commands over Remote: the list, themes and prompts (agents and panels run on
/// the desktop only).
pub(crate) async fn remote_command(request: &Value) -> Value {
    let kind = text(request, "type").to_owned();
    tokio::task::spawn_blocking(move || {
        let root = store::root();
        match kind.as_str() {
            "plugin_list" => json!({"type": "plugin_list", "plugins": store::list(&root)}),
            "plugin_contributions" => store::contributions(&root, None),
            _ => {
                json!({"type": "error", "message": "Add and change plugins in Noyce on your desktop."})
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        json!({"type": "error", "message": "Reading plugins stopped unexpectedly. Try again."})
    })
}

/// Prompt snippets from plugins that are on, for the "/" menu: (plugin, name, description, prompt).
pub(crate) fn slash_commands() -> Vec<(String, String, String, String)> {
    store::commands(&store::root())
}

/// True when a plugin that is on adds an agent installed on this computer.
pub(crate) fn any_agent_installed() -> bool {
    store::any_agent_installed(&store::root())
}

/// The terminal agent profile behind a `plugin:<plugin>:<agent>` id, while its plugin is on.
pub(crate) fn agent_profile(profile_id: &str) -> Option<noyce_adapters::generic_cli::Profile> {
    store::agent_profile(&store::root(), profile_id)
}

fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [
            (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        "Not found",
    )
        .into_response()
}

/// Serves a file of a panel plugin that is on, from inside its folder only.
pub(crate) fn panel_response(
    root: &Path,
    bearer: &str,
    headers: &HeaderMap,
    key: &str,
    plugin: &str,
    path: &str,
) -> Response {
    // Same DNS-rebinding guard as the API: only this computer's own names.
    if let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) {
        let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
        if name != "127.0.0.1" && name != "localhost" {
            return not_found();
        }
    }
    let expected = panel_key(bearer, plugin);
    let matches = !expected.is_empty()
        && expected.len() == key.len()
        && expected
            .bytes()
            .zip(key.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if !matches {
        return not_found();
    }
    let Some((bytes, kind)) = store::panel_file(root, plugin, path) else {
        return not_found();
    };
    let mut response = (StatusCode::OK, bytes).into_response();
    let h = response.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(PANEL_CSP),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    h.insert(
        "cross-origin-resource-policy",
        HeaderValue::from_static("same-origin"),
    );
    response
}

/// `GET /plugin-panels/{key}/{plugin}/{*path}`.
pub(crate) async fn panel_handler(
    headers: HeaderMap,
    State(state): State<crate::api::AppState>,
    UrlPath((key, plugin, path)): UrlPath<(String, String, String)>,
) -> Response {
    let root: PathBuf = store::root();
    let bearer = state.bearer_token.clone();
    tokio::task::spawn_blocking(move || {
        panel_response(&root, &bearer, &headers, &key, &plugin, &path)
    })
    .await
    .unwrap_or_else(|_| not_found())
}
