//! What the computer is playing, read from the OS media controls, and play, pause, skip, seek,
//! shuffle and repeat for it. Windows uses the system media sessions through one long-lived
//! PowerShell helper, Linux uses MPRIS through `playerctl`, and macOS asks Spotify and Music
//! through AppleScript. Nothing here opens a network connection, and track names are never
//! logged or stored.

use serde_json::{Value, json};
use std::time::Duration;

/// One app that has a media session the OS can control.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// Stable id to pass back to [`status`] and [`control`].
    pub id: String,
    /// Name to show, such as `Spotify`.
    pub name: String,
}

/// Repeat setting of a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    /// Play through once.
    Off,
    /// Repeat the current track.
    Track,
    /// Repeat the playlist or album.
    List,
}

impl Repeat {
    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Track => "track",
            Self::List => "list",
        }
    }

    /// Reads `off`, `track` or `list`.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "track" => Some(Self::Track),
            "list" => Some(Self::List),
            _ => None,
        }
    }
}

/// The track the chosen player has loaded.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct NowPlaying {
    /// Player id, as in [`Player::id`].
    pub player: String,
    /// Track title.
    pub title: String,
    /// Artist, empty when unknown.
    pub artist: String,
    /// Album, empty when unknown.
    pub album: String,
    /// True while playing, false when paused or stopped.
    pub playing: bool,
    /// Seconds into the track, when the player reports it.
    pub position: Option<f64>,
    /// Track length in seconds, when the player reports it.
    pub duration: Option<f64>,
    /// Shuffle state, `None` when the player does not support it.
    pub shuffle: Option<bool>,
    /// Repeat state, `None` when the player does not support it.
    pub repeat: Option<Repeat>,
    /// Cover art as a `data:` URL; never a web address, so showing it opens no connection.
    pub art: Option<String>,
    /// Whether seeking works for this track.
    pub can_seek: bool,
    /// Whether play/pause is supported for this track.
    pub can_play_pause: bool,
    /// Whether skipping to the previous track is supported.
    pub can_previous: bool,
    /// Whether skipping to the next track is supported.
    pub can_next: bool,
    /// Volume percentage (0..=100), when the OS backend exposes it.
    pub volume: Option<u8>,
}

/// Players the OS knows about and what the chosen one is playing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MediaStatus {
    /// False when this computer has no way to read media controls (for example Linux without
    /// `playerctl`).
    pub supported: bool,
    /// Every player with a media session.
    pub players: Vec<Player>,
    /// The chosen player's track; `None` when nothing is loaded.
    pub now: Option<NowPlaying>,
}

impl MediaStatus {
    /// JSON for the console. Callers must not log it: it holds track names.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "supported": self.supported,
            "players": self.players.iter().map(|p| json!({"id": p.id, "name": p.name})).collect::<Vec<_>>(),
            "now": self.now.as_ref().map(|n| json!({
                "player": n.player,
                "player_name": player_name(&n.player),
                "title": n.title,
                "artist": n.artist,
                "album": n.album,
                "playing": n.playing,
                "position": n.position,
                "duration": n.duration,
                "shuffle": n.shuffle,
                "repeat": n.repeat.map(Repeat::as_str),
                "art": n.art,
                "can_seek": n.can_seek,
                "can_play_pause": n.can_play_pause,
                "can_previous": n.can_previous,
                "can_next": n.can_next,
                "volume": n.volume,
            })),
        })
    }
}

/// A playback command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// Toggle play and pause.
    PlayPause,
    /// Skip to the next track.
    Next,
    /// Go to the previous track.
    Previous,
    /// Jump to this many seconds into the track.
    Seek(f64),
    /// Turn shuffle on or off.
    Shuffle(bool),
    /// Change the repeat setting.
    Repeat(Repeat),
    /// Set volume percentage (0..=100).
    Volume(u8),
}

/// Why a playback command did not run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MediaError {
    /// This computer cannot control media.
    #[error("media controls are not available on this computer")]
    Unsupported,
    /// Nothing is playing, or the player refused the command.
    #[error("the player did not accept the command")]
    Refused,
}

const TIMEOUT: Duration = Duration::from_secs(6);

/// Lists players and reads the track of `player` (or the one the OS considers current).
/// Never fails: anything unreadable comes back as "nothing playing".
#[must_use]
pub fn status(player: Option<&str>) -> MediaStatus {
    os::status(player.filter(|p| valid_id(p)))
}

/// Sends `action` to `player` (or the current one).
///
/// # Errors
/// [`MediaError::Unsupported`] without a backend, [`MediaError::Refused`] when the player
/// does not take the command.
pub fn control(player: Option<&str>, action: Action) -> Result<(), MediaError> {
    if let Action::Seek(at) = action
        && !(at.is_finite() && at >= 0.0)
    {
        return Err(MediaError::Refused);
    }
    if let Action::Volume(pct) = action
        && pct > 100
    {
        return Err(MediaError::Refused);
    }
    os::control(player.filter(|p| valid_id(p)), action)
}

/// Player ids go into a helper's command line or input; keep them to one short printable line.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 200 && !id.chars().any(char::is_control)
}

/// Readable name for a player id: `Spotify.exe`, `SpotifyAB.SpotifyMusic_x!Spotify`,
/// `org.mpris.MediaPlayer2.vlc` and `spotify.instance123` all become a plain app name.
#[must_use]
pub fn player_name(id: &str) -> String {
    let lower = id.to_ascii_lowercase();
    for (needle, name) in [
        ("spotify", "Spotify"),
        ("zunemusic", "Media Player"),
        ("applemusic", "Apple Music"),
        ("music", "Music"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("vlc", "VLC"),
        ("brave", "Brave"),
        ("opera", "Opera"),
    ] {
        if lower.contains(needle) {
            return name.into();
        }
    }
    let tail = id.rsplit(['!', '\\', '/']).next().unwrap_or(id);
    let tail = tail.strip_suffix(".exe").unwrap_or(tail);
    let tail = tail.strip_prefix("org.mpris.MediaPlayer2.").unwrap_or(tail);
    let base = tail.split('.').next().unwrap_or(tail);
    let mut chars = base.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => "Player".into(),
    }
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn number(value: &Value) -> Option<f64> {
    value.as_f64().filter(|v| v.is_finite() && *v >= 0.0)
}

/// Reads one reply of the Windows helper.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn parse_windows(reply: &str) -> MediaStatus {
    let Ok(value) = serde_json::from_str::<Value>(reply) else {
        return MediaStatus {
            supported: true,
            ..MediaStatus::default()
        };
    };
    let players = match &value["players"] {
        Value::Array(list) => list.as_slice(),
        single @ Value::Object(_) => std::slice::from_ref(single),
        _ => &[],
    };
    let players = players
        .iter()
        .filter_map(|p| p["id"].as_str())
        .map(|id| Player {
            id: id.into(),
            name: player_name(id),
        })
        .collect();
    let now = value["now"].as_object().map(|n| {
        let text = |key: &str| n.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
        let flag = |key: &str| n.get(key).and_then(Value::as_bool).unwrap_or(false);
        let duration = n.get("duration").and_then(number).filter(|d| *d > 0.0);
        NowPlaying {
            player: text("id"),
            title: text("title"),
            artist: text("artist"),
            album: text("album"),
            playing: text("status") == "Playing",
            position: duration.and(n.get("position").and_then(number)),
            duration,
            shuffle: flag("can_shuffle")
                .then(|| n.get("shuffle").and_then(Value::as_bool).unwrap_or(false)),
            repeat: flag("can_repeat").then(|| match text("repeat").as_str() {
                "Track" => Repeat::Track,
                "List" => Repeat::List,
                _ => Repeat::Off,
            }),
            art: n
                .get("art")
                .and_then(Value::as_str)
                .filter(|a| a.starts_with("data:image/"))
                .map(str::to_owned),
            can_seek: flag("can_seek") && duration.is_some(),
            can_play_pause: flag("can_play_pause"),
            can_previous: flag("can_previous"),
            can_next: flag("can_next"),
            volume: None,
        }
    });
    MediaStatus {
        supported: true,
        players,
        now: now.filter(|n| !n.title.is_empty() || !n.artist.is_empty()),
    }
}

/// Reads `playerctl metadata --format` output: status, title, artist, album, position (us),
/// length (us), art URL, separated by tabs.
#[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
fn parse_playerctl(player: &str, line: &str) -> Option<NowPlaying> {
    let mut f = line.trim_end_matches(['\r', '\n']).split('\t');
    let status = f.next()?;
    let title = f.next().unwrap_or("").to_owned();
    let artist = f.next().unwrap_or("").to_owned();
    let album = f.next().unwrap_or("").to_owned();
    let position = f
        .next()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|us| us / 1_000_000.0);
    let duration = f
        .next()
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|us| us / 1_000_000.0)
        .filter(|d| d.is_finite() && *d > 0.0);
    let art = f.next().unwrap_or("").trim().to_owned();
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    Some(NowPlaying {
        player: player.into(),
        title,
        artist,
        album,
        playing: status == "Playing",
        position: duration.and(position.filter(|p| p.is_finite() && *p >= 0.0)),
        duration,
        shuffle: None,
        repeat: None,
        art: (!art.is_empty()).then_some(art),
        can_seek: duration.is_some(),
        can_play_pause: true,
        can_previous: true,
        can_next: true,
        volume: None,
    })
}

#[derive(Debug, Default, PartialEq, Eq)]
#[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
struct MprisCaps {
    can_play_pause: Option<bool>,
    can_previous: Option<bool>,
    can_next: Option<bool>,
    can_seek: Option<bool>,
}

/// Extracts MPRIS capability booleans from `gdbus ... GetAll org.mpris.MediaPlayer2.Player`.
#[cfg_attr(any(target_os = "windows", target_os = "macos"), allow(dead_code))]
fn parse_mpris_caps(output: &str) -> MprisCaps {
    let flag = |key: &str| -> Option<bool> {
        let needle = format!("'{key}': <");
        let rest = output.split_once(&needle)?.1;
        if rest.starts_with("true>") {
            Some(true)
        } else if rest.starts_with("false>") {
            Some(false)
        } else {
            None
        }
    };
    let can_play_pause = match (flag("CanPlay"), flag("CanPause")) {
        (Some(a), Some(b)) => Some(a || b),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    };
    MprisCaps {
        can_play_pause,
        can_previous: flag("CanGoPrevious"),
        can_next: flag("CanGoNext"),
        can_seek: flag("CanSeek"),
    }
}

/// Reads the macOS script's line: player, state, title, artist, album, position (s),
/// duration (s), shuffle, repeat (`off`/`track`/`list`), separated by tabs.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_osascript(line: &str) -> Option<NowPlaying> {
    let f: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
    if f.len() < 9 || (f[2].is_empty() && f[3].is_empty()) {
        return None;
    }
    let num = |v: &str| {
        v.trim()
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.0)
    };
    let duration = num(f[6]).filter(|d| *d > 0.0);
    Some(NowPlaying {
        player: f[0].into(),
        title: f[2].into(),
        artist: f[3].into(),
        album: f[4].into(),
        playing: f[1] == "playing",
        position: duration.and(num(f[5])),
        duration,
        shuffle: Some(f[7] == "true"),
        repeat: Repeat::parse(f[8].trim()),
        art: None,
        can_seek: duration.is_some(),
        can_play_pause: true,
        can_previous: true,
        can_next: true,
        volume: f
            .get(9)
            .and_then(|v| v.trim().parse::<u16>().ok())
            .filter(|v| *v <= 100)
            .map(|v| v as u8),
    })
}

/// Spotify AppleScript only exposes a boolean `repeating` (`off` vs `list`), so cycling past
/// `list` (which arrives as `Repeat::Track`) turns repeating back off.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn spotify_repeat_flag(mode: Repeat) -> bool {
    mode == Repeat::List
}

/// Standard base64, used to pass the Windows helper script and to inline local cover art.
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Runs a short helper with a time limit and returns its stdout when it succeeds.
#[cfg(not(target_os = "windows"))]
fn run(program: &str, args: &[&str]) -> Option<String> {
    use std::process::{Command, Stdio};
    use std::sync::mpsc;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut stdout, &mut text);
        let _ = tx.send(text);
    });
    let Ok(text) = rx.recv_timeout(TIMEOUT) else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    child.wait().ok()?.success().then_some(text)
}

#[cfg(target_os = "windows")]
mod os {
    use super::{Action, MediaError, MediaStatus, Repeat, TIMEOUT, base64, parse_windows};
    use std::io::{BufRead, BufReader, Write};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, channel};

    const SCRIPT: &str = include_str!("media.ps1");

    struct Helper {
        child: Child,
        stdin: ChildStdin,
        lines: Receiver<String>,
    }

    impl Drop for Helper {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    static HELPER: Mutex<Option<Helper>> = Mutex::new(None);

    fn start() -> Option<Helper> {
        let utf16: Vec<u8> = SCRIPT.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut child = Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-EncodedCommand",
                &base64(&utf16),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let stdout = child.stdout.take()?;
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Some(Helper {
            child,
            stdin,
            lines,
        })
    }

    /// Sends one request line to the helper, starting it if needed; a helper that stops
    /// answering is killed and started again on the next request.
    fn ask(request: &str) -> Option<String> {
        let mut guard = HELPER
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 0..2 {
            if guard.is_none() {
                *guard = start();
            }
            let helper = guard.as_mut()?;
            while helper.lines.try_recv().is_ok() {}
            if writeln!(helper.stdin, "{request}").is_ok() && helper.stdin.flush().is_ok() {
                // The first request also waits for PowerShell to start.
                // PowerShell may print its own stream markers first; replies are JSON objects.
                while let Ok(reply) = helper.lines.recv_timeout(TIMEOUT * 2) {
                    if reply.starts_with('{') {
                        return Some(reply);
                    }
                }
            }
            tracing::warn!("media helper stopped answering; restarting it");
            *guard = None;
        }
        None
    }

    pub(super) fn status(player: Option<&str>) -> MediaStatus {
        match ask(&format!("status\t{}", player.unwrap_or(""))) {
            Some(reply) => parse_windows(&reply),
            None => MediaStatus::default(),
        }
    }

    pub(super) fn control(player: Option<&str>, action: Action) -> Result<(), MediaError> {
        let (name, arg) = match action {
            Action::Volume(_) => return Err(MediaError::Unsupported),
            Action::PlayPause => ("play_pause", String::new()),
            Action::Next => ("next", String::new()),
            Action::Previous => ("previous", String::new()),
            Action::Seek(at) => ("seek", format!("{at:.3}")),
            Action::Shuffle(on) => ("shuffle", on.to_string()),
            Action::Repeat(mode) => (
                "repeat",
                match mode {
                    Repeat::Off => "None",
                    Repeat::Track => "Track",
                    Repeat::List => "List",
                }
                .into(),
            ),
        };
        let reply = ask(&format!("control\t{}\t{name}\t{arg}", player.unwrap_or("")))
            .ok_or(MediaError::Unsupported)?;
        if reply.contains("\"ok\":true") {
            Ok(())
        } else {
            Err(MediaError::Refused)
        }
    }
}

#[cfg(target_os = "macos")]
mod os {
    use super::{Action, MediaError, MediaStatus, Player, Repeat, parse_osascript};

    const APPS: [&str; 2] = ["Spotify", "Music"];

    /// One line per running app; `is running` does not launch an app that is closed.
    const STATUS: &str = r#"
set out to ""
if application "Spotify" is running then
  tell application "Spotify"
    try
      set t to current track
      set out to out & "Spotify" & tab & (player state as text) & tab & (name of t) & tab & (artist of t) & tab & (album of t) & tab & (player position as text) & tab & (((duration of t) / 1000) as text) & tab & (shuffling as text) & tab & (my rep(repeating, false)) & tab & (sound volume as text) & linefeed
    on error
      set out to out & "Spotify" & tab & "stopped" & tab & tab & tab & tab & tab & tab & tab & linefeed
    end try
  end tell
end if
if application "Music" is running then
  tell application "Music"
    try
      set t to current track
      set r to "off"
      if song repeat is one then set r to "track"
      if song repeat is all then set r to "list"
      set out to out & "Music" & tab & (player state as text) & tab & (name of t) & tab & (artist of t) & tab & (album of t) & tab & (player position as text) & tab & ((duration of t) as text) & tab & (shuffle enabled as text) & tab & r & tab & (sound volume as text) & linefeed
    on error
      set out to out & "Music" & tab & "stopped" & tab & tab & tab & tab & tab & tab & tab & linefeed
    end try
  end tell
end if
return out
on rep(on_, x)
  if on_ then return "list"
  return "off"
end rep
"#;

    pub(super) fn status(player: Option<&str>) -> MediaStatus {
        let Some(text) = super::run("osascript", &["-e", STATUS]) else {
            return MediaStatus {
                supported: true,
                ..MediaStatus::default()
            };
        };
        let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        let players = lines
            .iter()
            .filter_map(|l| l.split('\t').next())
            .filter(|id| APPS.contains(id))
            .map(|id| Player {
                id: id.into(),
                name: if id == "Music" {
                    "Apple Music".into()
                } else {
                    id.into()
                },
            })
            .collect();
        let tracks: Vec<_> = lines.iter().filter_map(|l| parse_osascript(l)).collect();
        let now = player
            .and_then(|p| tracks.iter().find(|t| t.player == p))
            .or_else(|| tracks.iter().find(|t| t.playing))
            .or_else(|| tracks.first())
            .cloned();
        MediaStatus {
            supported: true,
            players,
            now,
        }
    }

    pub(super) fn control(player: Option<&str>, action: Action) -> Result<(), MediaError> {
        let app = match player {
            Some(p) if APPS.contains(&p) => p.to_owned(),
            _ => status(None)
                .now
                .map(|n| n.player)
                .ok_or(MediaError::Refused)?,
        };
        let spotify = app == "Spotify";
        let command = match action {
            Action::PlayPause => "playpause".into(),
            Action::Next => "next track".into(),
            Action::Previous => "previous track".into(),
            Action::Seek(at) => format!("set player position to {at:.1}"),
            Action::Shuffle(on) if spotify => format!("set shuffling to {on}"),
            Action::Shuffle(on) => format!("set shuffle enabled to {on}"),
            Action::Repeat(mode) if spotify => {
                format!("set repeating to {}", super::spotify_repeat_flag(mode))
            }
            Action::Repeat(mode) => format!(
                "set song repeat to {}",
                match mode {
                    Repeat::Off => "off",
                    Repeat::Track => "one",
                    Repeat::List => "all",
                }
            ),
            Action::Volume(pct) => format!("set sound volume to {}", pct.min(100)),
        };
        let script = format!(
            "if application \"{app}\" is running then tell application \"{app}\" to {command}"
        );
        super::run("osascript", &["-e", &script])
            .map(|_| ())
            .ok_or(MediaError::Refused)
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
mod os {
    use super::{
        Action, MediaError, MediaStatus, Player, Repeat, base64, parse_mpris_caps, parse_playerctl,
        run,
    };
    use std::sync::Mutex;

    const FORMAT: &str = "{{status}}\t{{title}}\t{{artist}}\t{{album}}\t{{position}}\t{{mpris:length}}\t{{mpris:artUrl}}";

    static ART_CACHE: Mutex<Option<(String, Option<String>)>> = Mutex::new(None);

    fn available() -> bool {
        crate::executables::executable_available("playerctl")
    }

    fn cached_art(key: &str, url: &str) -> Option<String> {
        let mut guard = ART_CACHE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((cached_key, cached_art)) = guard.as_ref()
            && cached_key == key
        {
            return cached_art.clone();
        }
        let art = local_art(url);
        *guard = Some((key.to_owned(), art.clone()));
        art
    }

    /// Only local `file://` art is inlined; web addresses are dropped so nothing is fetched.
    fn local_art(url: &str) -> Option<String> {
        let path = url.strip_prefix("file://")?;
        let path = path.replace("%20", " ");
        let bytes = std::fs::read(&path).ok().filter(|b| b.len() <= 2_000_000)?;
        let kind = if bytes.starts_with(b"\x89PNG") {
            "png"
        } else {
            "jpeg"
        };
        Some(format!("data:image/{kind};base64,{}", base64(&bytes)))
    }

    pub(super) fn status(player: Option<&str>) -> MediaStatus {
        if !available() {
            return MediaStatus::default();
        }
        let players: Vec<Player> = run("playerctl", &["--list-all"])
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(|id| Player {
                id: id.into(),
                name: super::player_name(id),
            })
            .collect();
        let read = |id: &str| -> Option<super::NowPlaying> {
            let line = run("playerctl", &["-p", id, "metadata", "--format", FORMAT])?;
            let mut now = parse_playerctl(id, &line)?;
            let art_key = format!(
                "{}\t{}\t{}\t{}",
                now.player, now.title, now.artist, now.album
            );
            now.art = now.art.as_deref().and_then(|url| cached_art(&art_key, url));
            now.shuffle = run("playerctl", &["-p", id, "shuffle"]).map(|s| s.trim() == "On");
            now.repeat = run("playerctl", &["-p", id, "loop"]).and_then(|s| match s.trim() {
                "None" => Some(Repeat::Off),
                "Track" => Some(Repeat::Track),
                "Playlist" => Some(Repeat::List),
                _ => None,
            });
            now.volume = run("playerctl", &["-p", id, "volume"]).and_then(|s| {
                s.trim()
                    .parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite() && (0.0..=1.0).contains(v))
                    .map(|v| (v * 100.0).round() as u8)
            });
            if crate::executables::executable_available("gdbus") {
                let dest = format!("org.mpris.MediaPlayer2.{id}");
                if let Some(raw) = run(
                    "gdbus",
                    &[
                        "call",
                        "--session",
                        "--dest",
                        &dest,
                        "--object-path",
                        "/org/mpris/MediaPlayer2",
                        "--method",
                        "org.freedesktop.DBus.Properties.GetAll",
                        "org.mpris.MediaPlayer2.Player",
                    ],
                ) {
                    let caps = parse_mpris_caps(&raw);
                    if let Some(v) = caps.can_play_pause {
                        now.can_play_pause = v;
                    }
                    if let Some(v) = caps.can_previous {
                        now.can_previous = v;
                    }
                    if let Some(v) = caps.can_next {
                        now.can_next = v;
                    }
                    if let Some(v) = caps.can_seek {
                        now.can_seek = v && now.duration.is_some();
                    }
                }
            }
            Some(now)
        };
        let order: Vec<&str> = player
            .into_iter()
            .chain(players.iter().map(|p| p.id.as_str()))
            .collect();
        let mut first = None;
        for id in order {
            if let Some(now) = read(id) {
                if now.playing || player == Some(id) {
                    first = Some(now);
                    break;
                }
                first.get_or_insert(now);
            }
        }
        MediaStatus {
            supported: true,
            players,
            now: first,
        }
    }

    pub(super) fn control(player: Option<&str>, action: Action) -> Result<(), MediaError> {
        if !available() {
            return Err(MediaError::Unsupported);
        }
        let target = match player {
            Some(p) => p.to_owned(),
            None => status(None)
                .now
                .map(|n| n.player)
                .ok_or(MediaError::Refused)?,
        };
        let arg;
        let args: Vec<&str> = match action {
            Action::PlayPause => vec!["play-pause"],
            Action::Next => vec!["next"],
            Action::Previous => vec!["previous"],
            Action::Seek(at) => {
                arg = format!("{at:.3}");
                vec!["position", &arg]
            }
            Action::Shuffle(on) => vec!["shuffle", if on { "On" } else { "Off" }],
            Action::Repeat(mode) => vec![
                "loop",
                match mode {
                    Repeat::Off => "None",
                    Repeat::Track => "Track",
                    Repeat::List => "Playlist",
                },
            ],
            Action::Volume(pct) => {
                arg = format!("{:.2}", f64::from(pct.min(100)) / 100.0);
                vec!["volume", &arg]
            }
        };
        let mut full = vec!["-p", target.as_str()];
        full.extend(args);
        run("playerctl", &full)
            .map(|_| ())
            .ok_or(MediaError::Refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_players() {
        assert_eq!(player_name("Spotify.exe"), "Spotify");
        assert_eq!(
            player_name("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify"),
            "Spotify"
        );
        assert_eq!(
            player_name("Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic"),
            "Media Player"
        );
        assert_eq!(player_name("org.mpris.MediaPlayer2.rhythmbox"), "Rhythmbox");
        assert_eq!(player_name("foobar2000.exe"), "Foobar2000");
        assert_eq!(player_name(""), "Player");
    }

    #[test]
    fn encodes_base64() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn reads_windows_reply() {
        let reply = r#"{"players":{"id":"Spotify.exe"},"now":{"id":"Spotify.exe","title":"Song","artist":"Band","album":"LP","status":"Playing","position":12.5,"duration":200,"shuffle":true,"repeat":"List","can_seek":true,"can_shuffle":true,"can_repeat":true,"art":"data:image/png;base64,AAAA"}}"#;
        let status = parse_windows(reply);
        assert!(status.supported);
        assert_eq!(status.players.len(), 1);
        assert_eq!(status.players[0].name, "Spotify");
        let now = status.now.unwrap();
        assert!(now.playing);
        assert_eq!(now.position, Some(12.5));
        assert_eq!(now.shuffle, Some(true));
        assert_eq!(now.repeat, Some(Repeat::List));
        assert!(now.can_seek);
        assert!(now.art.is_some());
    }

    #[test]
    fn windows_reply_without_track_or_with_bad_art() {
        assert_eq!(parse_windows(r#"{"now":null,"players":[]}"#).now, None);
        assert_eq!(parse_windows("garbage").now, None);
        let reply = r#"{"players":[],"now":{"id":"x","title":"T","status":"Paused","duration":0,"position":5,"can_seek":true,"art":"https://example.com/a.png"}}"#;
        let now = parse_windows(reply).now.unwrap();
        assert!(!now.playing);
        assert_eq!(now.duration, None);
        assert_eq!(now.position, None);
        assert!(!now.can_seek);
        assert_eq!(now.art, None);
        assert_eq!(now.shuffle, None);
        assert_eq!(now.repeat, None);
    }

    #[test]
    fn reads_playerctl_line() {
        let now = parse_playerctl(
            "vlc",
            "Paused\tSong\tBand\tLP\t30000000\t180000000\tfile:///a.jpg\n",
        )
        .unwrap();
        assert!(!now.playing);
        assert_eq!(now.duration, Some(180.0));
        assert_eq!(now.position, Some(30.0));
        assert_eq!(now.art.as_deref(), Some("file:///a.jpg"));
        assert!(parse_playerctl("vlc", "Stopped\t\t\t\t\t\t").is_none());
    }

    #[test]
    fn reads_osascript_line() {
        let now =
            parse_osascript("Music\tplaying\tSong\tBand\tLP\t3,5\t200\tfalse\toff\t72").unwrap();
        assert!(now.playing);
        assert_eq!(now.position, Some(3.5));
        assert_eq!(now.shuffle, Some(false));
        assert_eq!(now.repeat, Some(Repeat::Off));
        assert_eq!(now.volume, Some(72));
        assert!(parse_osascript("Spotify\tstopped\t\t\t\t\t\t\t").is_none());
        assert_eq!(control(None, Action::Volume(101)), Err(MediaError::Refused));
    }

    #[test]
    fn rejects_bad_seek() {
        assert_eq!(
            control(None, Action::Seek(f64::NAN)),
            Err(MediaError::Refused)
        );
        assert_eq!(control(None, Action::Seek(-1.0)), Err(MediaError::Refused));
    }

    #[test]
    fn json_has_no_web_art() {
        let status = MediaStatus {
            supported: true,
            players: vec![],
            now: Some(NowPlaying {
                player: "Spotify.exe".into(),
                title: "T".into(),
                ..NowPlaying::default()
            }),
        };
        let json = status.to_json();
        assert_eq!(json["now"]["player_name"], "Spotify");
        assert!(json["now"]["art"].is_null());
    }

    #[test]
    fn windows_propagates_playback_capabilities() {
        let reply = r#"{"players":[],"now":{"id":"Spotify.exe","title":"Song","status":"Playing","can_play_pause":true,"can_previous":true,"can_next":false}}"#;
        let now = parse_windows(reply).now.unwrap();
        assert!(now.can_play_pause);
        assert!(now.can_previous);
        assert!(!now.can_next);

        let json = MediaStatus {
            supported: true,
            players: vec![],
            now: Some(now),
        }
        .to_json();
        assert_eq!(json["now"]["can_play_pause"], true);
        assert_eq!(json["now"]["can_previous"], true);
        assert_eq!(json["now"]["can_next"], false);
    }

    #[test]
    fn parses_mpris_capabilities() {
        let gdbus = "({'CanGoNext': <true>, 'CanGoPrevious': <false>, 'CanPlay': <true>, 'CanPause': <false>, 'CanSeek': <true>},)";
        let caps = parse_mpris_caps(gdbus);
        assert_eq!(caps.can_play_pause, Some(true));
        assert_eq!(caps.can_previous, Some(false));
        assert_eq!(caps.can_next, Some(true));
        assert_eq!(caps.can_seek, Some(true));
    }

    #[test]
    fn macos_spotify_repeat_toggles_off_and_list() {
        assert!(!spotify_repeat_flag(Repeat::Off));
        assert!(spotify_repeat_flag(Repeat::List));
        assert!(!spotify_repeat_flag(Repeat::Track));

        let now =
            parse_osascript("Spotify\tplaying\tSong\tBand\tLP\t10\t200\tfalse\tlist").unwrap();
        assert!(now.can_play_pause);
        assert!(now.can_previous);
        assert!(now.can_next);
    }
}
