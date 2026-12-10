//! Pure Spotify domain types, PKCE URL helpers, URI/image validation, and error classification.
//!
//! No I/O, no async, no network calls.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Full set of 8 OAuth scopes requested during PKCE sign-in.
pub const SPOTIFY_SCOPES: &[&str] = &[
    "user-read-playback-state",
    "user-modify-playback-state",
    "user-read-currently-playing",
    "user-read-recently-played",
    "user-library-read",
    "user-library-modify",
    "playlist-read-private",
    "playlist-read-collaborative",
];

/// Spotify OAuth authorize endpoint.
pub const SPOTIFY_AUTHORIZE_URL: &str = "https://accounts.spotify.com/authorize";

/// Spotify OAuth token endpoint.
pub const SPOTIFY_TOKEN_URL: &str = "https://accounts.spotify.com/api/token";

/// Spotify Web API base URL.
pub const SPOTIFY_API_BASE: &str = "https://api.spotify.com/v1";

/// Public view of Spotify configuration returned over HTTP (never includes tokens).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyConfigPublic {
    /// Bring-your-own Spotify Developer App Client ID.
    pub client_id: String,
    /// Optional preferred Spotify Connect device ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preferred_device_id: Option<String>,
    /// Whether OAuth tokens are currently saved in the private credential file.
    pub has_tokens: bool,
    /// Whether Spotify is configured and has valid/refreshable tokens.
    pub connected: bool,
    /// Exact loopback redirect URI for the running daemon port.
    pub redirect_uri: String,
}

/// Spotify Connect device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyDevice {
    /// Device ID (may be absent for some restricted devices).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Human-readable device name.
    pub name: String,
    /// Device type (e.g. `Computer`, `Smartphone`, `Speaker`).
    #[serde(rename = "type")]
    pub device_type: String,
    /// Whether this device is currently active.
    pub is_active: bool,
    /// Whether remote control is restricted on this device.
    #[serde(default)]
    pub is_restricted: bool,
    /// Current volume percentage (0..=100), if supported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_percent: Option<u8>,
    /// Whether the device supports remote volume changes.
    #[serde(default)]
    pub supports_volume: bool,
}

/// Normalized Spotify track or episode summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyTrack {
    /// Spotify item ID.
    pub id: String,
    /// Spotify URI (e.g. `spotify:track:...`).
    pub uri: String,
    /// Track title.
    pub name: String,
    /// Comma-joined artist names.
    pub artist: String,
    /// Album name, if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    /// Validated Spotify CDN album art URL, if available.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_url: Option<String>,
    /// Track duration in milliseconds.
    pub duration_ms: u64,
}

/// Normalized Spotify album summary for search results.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyAlbum {
    /// Spotify album ID.
    pub id: String,
    /// Spotify album URI (`spotify:album:...`).
    pub uri: String,
    /// Album title.
    pub name: String,
    /// Artist names.
    pub artist: String,
    /// Validated Spotify CDN cover art URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_url: Option<String>,
}

/// Normalized Spotify playlist summary.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyPlaylist {
    /// Spotify playlist ID.
    pub id: String,
    /// Spotify playlist URI (`spotify:playlist:...`).
    pub uri: String,
    /// Playlist name.
    pub name: String,
    /// Owner display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Total track count, if reported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_count: Option<u32>,
    /// Validated Spotify CDN cover art URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub art_url: Option<String>,
}

/// Normalized search results across tracks, albums, and playlists.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifySearchResults {
    /// Matching tracks.
    pub tracks: Vec<SpotifyTrack>,
    /// Matching albums.
    pub albums: Vec<SpotifyAlbum>,
    /// Matching playlists.
    pub playlists: Vec<SpotifyPlaylist>,
}

/// Repeat mode normalized across Spotify Web API and UI.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyRepeatState {
    /// Repeat off.
    Off,
    /// Repeat current track.
    Track,
    /// Repeat current context/list.
    Context,
}

/// Normalized playback state from `GET /v1/me/player`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpotifyPlaybackState {
    /// Whether playback is currently active (not idle/204).
    pub is_playing: bool,
    /// Current playback position in milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress_ms: Option<u64>,
    /// Shuffle enabled state.
    pub shuffle_state: bool,
    /// Repeat state.
    pub repeat_state: SpotifyRepeatState,
    /// Currently playing track, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<SpotifyTrack>,
    /// Active Connect device, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<SpotifyDevice>,
}

/// Spotify's own explanation in an error reply (`error.message`), cleaned up for showing: one
/// line, at most 160 characters. `None` when the reply has none.
#[must_use]
pub fn api_error_reason(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let message = value.get("error")?.get("message")?.as_str()?;
    let clean: String = message
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .take(160)
        .collect();
    (!clean.is_empty()).then_some(clean)
}

/// Classified Spotify Web API / transport error kind.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SpotifyErrorKind {
    /// `401` expired or invalid token.
    Unauthorized,
    /// `403` with `PREMIUM_REQUIRED` reason.
    PremiumRequired,
    /// `404` with `NO_ACTIVE_DEVICE` reason.
    NoActiveDevice,
    /// `404` "Device not found": the chosen device went idle or closed Spotify.
    DeviceNotFound,
    /// `429` rate limited.
    RateLimited,
    /// Other `403` forbidden (e.g. dev mode / allowlist restriction).
    Forbidden,
    /// Network / transport / unexpected upstream failure.
    Network,
}

/// Computes the PKCE S256 code challenge for a verifier string.
#[must_use]
pub fn pkce_challenge(verifier: &str) -> String {
    crate::file_preview::encode_base64(&Sha256::digest(verifier.as_bytes()))
        .replace('+', "-")
        .replace('/', "_")
        .trim_end_matches('=')
        .to_owned()
}

/// Validates a Spotify Developer App Client ID (alphanumeric, 16..=64 chars).
#[must_use]
pub fn is_valid_client_id(client_id: &str) -> bool {
    (16..=64).contains(&client_id.len()) && client_id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// Builds the Spotify OAuth 2.0 PKCE authorize URL.
#[must_use]
pub fn build_authorize_url(
    client_id: &str,
    redirect_uri: &str,
    code_challenge: &str,
    state: &str,
) -> Option<String> {
    if !is_valid_client_id(client_id)
        || redirect_uri.is_empty()
        || code_challenge.is_empty()
        || state.is_empty()
    {
        return None;
    }
    let scopes = SPOTIFY_SCOPES.join(" ");
    let params = [
        ("response_type", "code"),
        ("client_id", client_id),
        ("scope", scopes.as_str()),
        ("redirect_uri", redirect_uri),
        ("state", state),
        ("code_challenge_method", "S256"),
        ("code_challenge", code_challenge),
    ];
    let query = params
        .iter()
        .map(|(k, v)| format!("{}={}", percent_encode(k), percent_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    Some(format!("{SPOTIFY_AUTHORIZE_URL}?{query}"))
}

/// Compares two byte slices in constant time.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Validates callback query parameters (`code`, `state`) from `/spotify/callback`.
#[must_use]
pub fn validate_callback_query<'a>(
    code: Option<&'a str>,
    state: Option<&'a str>,
    error: Option<&str>,
    expected_state: &str,
) -> Option<&'a str> {
    if error.is_some_and(|e| !e.is_empty()) {
        return None;
    }
    let code = code.filter(|c| !c.is_empty() && c.len() <= 2048)?;
    let state = state.filter(|s| !s.is_empty() && s.len() <= 256)?;
    if !constant_time_eq(state.as_bytes(), expected_state.as_bytes()) {
        return None;
    }
    Some(code)
}

/// Returns true when `url` is an HTTPS URL on an allowlisted Spotify image CDN host.
#[must_use]
pub fn is_allowed_image_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || url.len() > 2048 {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || authority.contains(':') {
        return false;
    }
    let host = authority.to_ascii_lowercase();
    matches!(host.as_str(), "i.scdn.co" | "mosaic.scdn.co")
        || (host.starts_with("image-cdn-")
            && host.ends_with(".spotifycdn.com")
            && host.len() > "image-cdn-.spotifycdn.com".len()
            && host["image-cdn-".len()..host.len() - ".spotifycdn.com".len()]
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'))
}

/// Validates a Spotify resource ID (1..=64 ASCII alphanumeric characters).
#[must_use]
pub fn is_valid_spotify_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Validates a Spotify URI (`spotify:track:...`, `spotify:album:...`, `spotify:playlist:...`,
/// `spotify:artist:...`, `spotify:episode:...`, `spotify:show:...`).
#[must_use]
pub fn is_valid_spotify_uri(uri: &str) -> bool {
    let Some(rest) = uri.strip_prefix("spotify:") else {
        return false;
    };
    let Some((kind, id)) = rest.split_once(':') else {
        return false;
    };
    matches!(
        kind,
        "track" | "album" | "playlist" | "artist" | "episode" | "show"
    ) && is_valid_spotify_id(id)
}

/// Picks the Spotify Connect device that is this computer's Spotify app: a
/// controllable `Computer` device named like `hostname`, else the only controllable
/// `Computer` device. Returns `None` when Spotify is not running here or it is ambiguous.
#[must_use]
pub fn pick_local_device<'a>(
    devices: &'a [SpotifyDevice],
    hostname: &str,
) -> Option<&'a SpotifyDevice> {
    let computers: Vec<&SpotifyDevice> = devices
        .iter()
        .filter(|d| d.id.is_some() && !d.is_restricted)
        .filter(|d| d.device_type.eq_ignore_ascii_case("computer"))
        .collect();
    computers
        .iter()
        .find(|d| d.name.trim().eq_ignore_ascii_case(hostname.trim()))
        .or_else(|| (computers.len() == 1).then(|| &computers[0]))
        .copied()
}

/// True when Spotify's `401` body says the token lacks a scope, not that it expired.
#[must_use]
pub fn is_missing_permission(body: &str) -> bool {
    let lower = body.to_ascii_lowercase();
    lower.contains("permissions missing") || lower.contains("insufficient client scope")
}

/// Classifies an HTTP status and optional response body from Spotify Web API.
#[must_use]
pub fn classify_api_error(status: u16, body: &str) -> SpotifyErrorKind {
    match status {
        401 => SpotifyErrorKind::Unauthorized,
        429 => SpotifyErrorKind::RateLimited,
        403 => {
            if body.contains("PREMIUM_REQUIRED") {
                SpotifyErrorKind::PremiumRequired
            } else {
                SpotifyErrorKind::Forbidden
            }
        }
        404 => {
            if body.contains("NO_ACTIVE_DEVICE") {
                SpotifyErrorKind::NoActiveDevice
            } else if api_error_reason(body)
                .is_some_and(|reason| reason.to_ascii_lowercase().contains("device not found"))
            {
                SpotifyErrorKind::DeviceNotFound
            } else {
                SpotifyErrorKind::Network
            }
        }
        _ => SpotifyErrorKind::Network,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_include_all_eight_required_scopes() {
        assert_eq!(SPOTIFY_SCOPES.len(), 8);
        assert!(SPOTIFY_SCOPES.contains(&"user-read-playback-state"));
        assert!(SPOTIFY_SCOPES.contains(&"user-modify-playback-state"));
        assert!(SPOTIFY_SCOPES.contains(&"user-read-currently-playing"));
        assert!(SPOTIFY_SCOPES.contains(&"user-read-recently-played"));
        assert!(SPOTIFY_SCOPES.contains(&"user-library-read"));
        assert!(SPOTIFY_SCOPES.contains(&"user-library-modify"));
        assert!(SPOTIFY_SCOPES.contains(&"playlist-read-private"));
        assert!(SPOTIFY_SCOPES.contains(&"playlist-read-collaborative"));
    }

    #[test]
    fn pkce_challenge_matches_rfc7636_s256() {
        // RFC 7636 Appendix B test vector
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce_challenge(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn client_id_validation() {
        assert!(is_valid_client_id("0123456789abcdef0123456789abcdef"));
        assert!(!is_valid_client_id(""));
        assert!(!is_valid_client_id("short"));
        assert!(!is_valid_client_id("0123456789abcdef 0123456789abcdef"));
        assert!(!is_valid_client_id("0123456789abcdef/0123456789abcdef"));
    }

    #[test]
    fn authorize_url_contains_required_pkce_params() {
        let url = build_authorize_url(
            "0123456789abcdef0123456789abcdef",
            "http://127.0.0.1:41738/spotify/callback",
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM",
            "state123",
        )
        .expect("url");
        assert!(url.starts_with("https://accounts.spotify.com/authorize?"));
        assert!(url.contains("response_type=code"));
        assert!(url.contains("client_id=0123456789abcdef0123456789abcdef"));
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"));
        assert!(url.contains("state=state123"));
        assert!(url.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A41738%2Fspotify%2Fcallback"));
        assert!(url.contains("user-read-playback-state"));
        assert!(url.contains("playlist-read-collaborative"));
    }

    #[test]
    fn authorize_url_rejects_invalid_client_id() {
        assert!(
            build_authorize_url(
                "bad id",
                "http://127.0.0.1:41738/spotify/callback",
                "challenge",
                "state123"
            )
            .is_none()
        );
    }

    #[test]
    fn callback_query_validation_checks_state_error_and_bounds() {
        assert_eq!(
            validate_callback_query(Some("abc"), Some("s1"), None, "s1"),
            Some("abc")
        );
        assert_eq!(
            validate_callback_query(Some("abc"), Some("wrong"), None, "s1"),
            None
        );
        assert_eq!(
            validate_callback_query(Some("abc"), Some("s1"), Some("access_denied"), "s1"),
            None
        );
        assert_eq!(validate_callback_query(None, Some("s1"), None, "s1"), None);
        assert_eq!(
            validate_callback_query(Some(""), Some("s1"), None, "s1"),
            None
        );
        let too_long = "a".repeat(2049);
        assert_eq!(
            validate_callback_query(Some(&too_long), Some("s1"), None, "s1"),
            None
        );
    }

    #[test]
    fn image_url_allowlist_accepts_only_spotify_cdns() {
        assert!(is_allowed_image_url(
            "https://i.scdn.co/image/ab67616d0000b273"
        ));
        assert!(is_allowed_image_url("https://mosaic.scdn.co/640/abc"));
        assert!(is_allowed_image_url(
            "https://image-cdn-ak.spotifycdn.com/image/abc"
        ));
        assert!(is_allowed_image_url(
            "https://image-cdn-fa.spotifycdn.com/image/abc"
        ));
        assert!(!is_allowed_image_url("http://i.scdn.co/image/abc"));
        assert!(!is_allowed_image_url(
            "https://evil.example.com/i.scdn.co/abc"
        ));
        assert!(!is_allowed_image_url("https://i.scdn.co.evil.com/abc"));
        assert!(!is_allowed_image_url("https://i.scdn.co:8443/abc"));
        assert!(!is_allowed_image_url("https://user@i.scdn.co/abc"));
    }

    #[test]
    fn spotify_uri_and_id_validation() {
        assert!(is_valid_spotify_uri("spotify:track:4uLU6hMCjMI75M1A2tKUQC"));
        assert!(is_valid_spotify_uri("spotify:album:1ATLlwUQyS2uQ6p8dE2z4O"));
        assert!(is_valid_spotify_uri(
            "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M"
        ));
        assert!(!is_valid_spotify_uri("spotify:user:123"));
        assert!(!is_valid_spotify_uri("spotify:track:"));
        assert!(!is_valid_spotify_uri("spotify:track:bad/id"));
        assert!(!is_valid_spotify_uri("https://open.spotify.com/track/123"));

        assert!(is_valid_spotify_id("37i9dQZF1DXcBWIGoYBM5M"));
        assert!(!is_valid_spotify_id(""));
        assert!(!is_valid_spotify_id("../me"));
    }

    #[test]
    fn api_error_classification() {
        assert_eq!(classify_api_error(401, ""), SpotifyErrorKind::Unauthorized);
        assert_eq!(
            classify_api_error(
                403,
                r#"{"error":{"status":403,"message":"Player command failed: Premium required","reason":"PREMIUM_REQUIRED"}}"#
            ),
            SpotifyErrorKind::PremiumRequired
        );
        assert_eq!(
            classify_api_error(403, r#"{"error":{"status":403,"message":"Forbidden"}}"#),
            SpotifyErrorKind::Forbidden
        );
        assert_eq!(
            classify_api_error(
                404,
                r#"{"error":{"status":404,"message":"Player command failed: No active device found","reason":"NO_ACTIVE_DEVICE"}}"#
            ),
            SpotifyErrorKind::NoActiveDevice
        );
        assert_eq!(classify_api_error(429, ""), SpotifyErrorKind::RateLimited);
        assert_eq!(classify_api_error(502, ""), SpotifyErrorKind::Network);
    }

    /// Issue: the Spotify player showed only "Spotify Web API request failed." while music
    /// played on a phone; Spotify's own reason ("Device not found") was thrown away.
    #[test]
    fn device_not_found_and_spotify_reasons_are_kept() {
        let gone = r#"{"error":{"status":404,"message":"Device not found"}}"#;
        assert_eq!(
            classify_api_error(404, gone),
            SpotifyErrorKind::DeviceNotFound
        );
        assert_eq!(api_error_reason(gone).as_deref(), Some("Device not found"));
        assert_eq!(
            api_error_reason(r#"{"error":{"status":500,"message":"  Server error\n  "}}"#)
                .as_deref(),
            Some("Server error")
        );
        assert_eq!(api_error_reason("not json"), None);
        assert_eq!(api_error_reason(r#"{"error":{"message":""}}"#), None);
        let long = format!(r#"{{"error":{{"message":"{}"}}}}"#, "x".repeat(500));
        assert_eq!(
            api_error_reason(&long).map(|r| r.chars().count()),
            Some(160)
        );
    }

    fn device(id: &str, name: &str, kind: &str) -> SpotifyDevice {
        SpotifyDevice {
            id: Some(id.to_owned()),
            name: name.to_owned(),
            device_type: kind.to_owned(),
            is_active: false,
            is_restricted: false,
            volume_percent: None,
            supports_volume: true,
        }
    }

    #[test]
    fn pick_local_device_prefers_hostname_then_single_computer() {
        let phone = device("p", "Pixel", "Smartphone");
        let desk = device("d", "DESKTOP-1", "Computer");
        let laptop = device("l", "laptop", "Computer");
        let both = [phone.clone(), desk.clone(), laptop.clone()];
        assert_eq!(
            pick_local_device(&both, "desktop-1").map(|d| d.name.as_str()),
            Some("DESKTOP-1")
        );
        assert_eq!(pick_local_device(&both, "other"), None);
        let one = [phone.clone(), laptop];
        assert_eq!(
            pick_local_device(&one, "other").map(|d| d.name.as_str()),
            Some("laptop")
        );
        assert_eq!(pick_local_device(&[phone], "Pixel"), None);
        let mut restricted = desk;
        restricted.is_restricted = true;
        assert_eq!(pick_local_device(&[restricted], "DESKTOP-1"), None);
    }

    #[test]
    fn missing_permission_bodies_are_recognised() {
        assert!(is_missing_permission(
            r#"{"error":{"status":401,"message":"Permissions missing"}}"#
        ));
        assert!(is_missing_permission("Insufficient client scope"));
        assert!(!is_missing_permission(
            r#"{"error":{"status":401,"message":"The access token expired"}}"#
        ));
    }
}
