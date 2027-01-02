//! Computer use: reading and operating desktop apps through each system's accessibility
//! interface. One sync trait, one implementation per operating system. Everything here that
//! decides (what to show an agent, who may do what) lives in `noyce_core::desktop`.

use std::sync::Arc;
use std::time::Duration;

use noyce_core::desktop::{Action, DesktopTree, Rect, WindowInfo, WindowRef};

use crate::Error;

pub mod apps;
mod held;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
#[path = "macos/rules.rs"]
mod macos_rules;
#[cfg(any(target_os = "linux", target_os = "macos", test))]
mod on_top;
#[cfg(target_os = "windows")]
mod windows;
mod worker;

/// Longest side of a screenshot handed to an agent.
pub const SCREENSHOT_MAX_EDGE: u32 = 1_280;
/// Changes closer together than this count as one.
pub const EVENT_DEBOUNCE_MS: u64 = 50;
/// A window nobody read for this long is forgotten.
pub const CACHE_IDLE_SECS: u64 = 120;
/// Most windows remembered at once.
pub const MAX_CACHED_WINDOWS: usize = 3;
/// Marks input Noyce itself sends, so it is never taken for the person's.
pub const NOYCE_INPUT_MARK: usize = 0x4E4F_5943;

/// Whether there is a desktop a person can see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSession {
    /// Yes, and it is unlocked.
    Available,
    /// There is one, but it is locked or switched away.
    Locked,
    /// No: a server, a service session, or a system Noyce has no backend for.
    Unavailable(&'static str),
}

/// Counters of what the person did since input watching began.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct InputSeq {
    /// Goes up with every key press, click or mouse move by the person.
    pub user: u64,
    /// Goes up when the person pressed Esc: stop now.
    pub stop: u64,
}

/// How long an input lock lasts unless it is asked for again. A daemon that hangs therefore
/// gives the mouse and keyboard back by itself.
pub const INPUT_LOCK_SECS: u64 = 10;

/// What Noyce does with the person's own mouse and keyboard while an agent has the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputWatch {
    /// Nothing: not watching.
    Off,
    /// Notice it (so the agent can pause), let it through.
    Watch,
    /// Hold back key presses, clicks and the wheel for [`INPUT_LOCK_SECS`]; ask again to
    /// keep it. The pointer still moves, a click inside `stop_area` (screen pixels; the Stop
    /// bar) goes through and, like Esc, ends the lock at once and counts as stop. Where the
    /// system cannot hold input back, or cannot now ([`input_hold_limit`]), this behaves as
    /// [`InputWatch::Watch`].
    Lock {
        /// Where a click goes through and stops the run.
        stop_area: Option<Rect>,
    },
}

/// A line of text read from a picture of a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OcrLine {
    /// The words.
    pub text: String,
    /// Where they are, from the window's top left corner.
    pub bounds: Rect,
}

/// A picture of a window: 8-bit RGBA, row by row. Never written to disk.
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    /// `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Pixels across.
    pub width: u32,
    /// Pixels down.
    pub height: u32,
}

/// Whether the Command key is this system's ordinary modifier, as on a Mac. Says which key
/// combinations act on the whole computer (`noyce_core::desktop::leaves_the_app`).
pub const COMMAND_KEY: bool = cfg!(target_os = "macos");

/// Whether this system is a Linux desktop, where some key combinations open a way to run
/// commands (`noyce_core::desktop::opens_a_shell`).
pub const SHELL_KEYS: bool = cfg!(target_os = "linux");

/// What a system can do for computer use. Every call may block for a short while; none is
/// async. `handle` is [`noyce_core::desktop::DesktopNode::handle`] from the latest
/// [`DesktopBackend::snapshot`] of that window; 0 is the window itself.
pub trait DesktopBackend: Send + Sync {
    /// The windows a person can see.
    fn windows(&self) -> Result<Vec<WindowInfo>, Error>;
    /// One window as it is now, without reading its controls: what
    /// [`DesktopBackend::snapshot`] would give as its window, for a step that needs to know
    /// only whose window it is, what it is called and where it is. Refuses what a snapshot
    /// refuses; [`Error::DesktopWindowGone`] when it is gone.
    fn window(&self, window: WindowRef) -> Result<WindowInfo, Error> {
        self.windows()?
            .into_iter()
            .find(|listed| listed.window == window)
            .ok_or(Error::DesktopWindowGone)
    }
    /// The controls of a window. Secure fields come without their value.
    fn snapshot(&self, window: WindowRef) -> Result<DesktopTree, Error>;
    /// Does one thing to one control.
    fn act(&self, window: WindowRef, handle: u32, action: &Action) -> Result<(), Error>;
    /// Waits until the window changed after `after_seq`; gives the new sequence number, or
    /// [`Error::DesktopTimeout`].
    fn wait_change(
        &self,
        window: WindowRef,
        after_seq: u64,
        timeout: Duration,
    ) -> Result<u64, Error>;
    /// A picture of the window, or of a part of it given from its top left corner.
    fn capture(&self, window: WindowRef, region: Option<Rect>) -> Result<Picture, Error>;
    /// The text in a picture of the window.
    fn ocr(&self, window: WindowRef, region: Option<Rect>) -> Result<Vec<OcrLine>, Error>;
    /// Puts the window in front, for steps that need the real mouse or keyboard.
    fn bring_to_front(&self, window: WindowRef) -> Result<(), Error>;
    /// Starts, changes or stops noticing (or holding back) the person's own mouse and
    /// keyboard. Returns whether input is now held back.
    fn watch_input(&self, mode: InputWatch) -> Result<bool, Error>;
    /// What the person did since watching began.
    fn input(&self) -> InputSeq;
    /// Forgets a window: its controls and its change listeners.
    fn release(&self, window: WindowRef);
    /// Whether the lock screen or a security prompt of the system has the screen right now, so
    /// that the person cannot see what is done in their apps.
    fn screen_taken(&self) -> bool {
        false
    }
}

/// Whether this computer has a desktop session computer use may run in.
#[must_use]
pub fn desktop_session() -> DesktopSession {
    if noyce_core::env::var_os("HEADLESS").is_some_and(|v| v == "1") {
        return DesktopSession::Unavailable("This machine runs Noyce without a desktop.");
    }
    #[cfg(target_os = "windows")]
    {
        windows::session()
    }
    #[cfg(target_os = "linux")]
    {
        linux::session()
    }
    #[cfg(target_os = "macos")]
    {
        macos::session()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        DesktopSession::Unavailable("Using desktop apps is not available on this system yet.")
    }
}

/// Whether apps are known to be told not to describe their controls: on Linux, the accessibility
/// setting of the desktop is off, and Chromium, Electron and Qt apps then show none. Asks the
/// desktop, so not for an async thread. `false` on the other systems, whose apps always do.
#[must_use]
pub fn accessibility_setting_off() -> bool {
    #[cfg(target_os = "linux")]
    {
        linux::accessibility_setting_off()
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// Asks the system for what computer use needs and the person has not given yet. On a Mac
/// that is the Accessibility permission, and Screen Recording for pictures of windows: macOS
/// shows its own questions and puts Noyce in the lists of System Settings. It does not wait
/// for an answer. Nothing on Windows and Linux, which have no such permission, and nothing in
/// a test, which must not put a question on somebody's screen. Call it when the person turns
/// computer use on, and not from an async thread: it talks to the system.
pub fn request_desktop_access() {
    #[cfg(target_os = "macos")]
    if !noyce_core::env::in_test_binary() {
        macos::request_access();
    }
}

/// The permission of the system that computer use still lacks, in words for the person that
/// say where to give it. None when nothing is missing, and always on Windows and Linux.
#[must_use]
pub fn desktop_permission_missing() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        macos::permission_missing()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// When the person's keyboard and mouse are not held back on this system although an agent
/// has the screen, in words for the person. None where there is nothing of the kind to tell:
/// a system that can never hold them says so with every [`DesktopBackend::watch_input`].
#[must_use]
pub fn input_hold_limit() -> Option<&'static str> {
    #[cfg(target_os = "macos")]
    {
        Some(macos_rules::SECURE_ENTRY)
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// What computer use on a Mac sees of the keyboard layout and of its own watch on the person's
/// input, in one line: for a failing test or a report of a problem. Counts and settings only,
/// nothing the person typed.
#[cfg(target_os = "macos")]
#[doc(hidden)]
#[must_use]
pub fn macos_diagnostics() -> String {
    macos::diagnostics()
}

/// The backend of this system, started on first use.
pub fn desktop_backend() -> Result<Arc<dyn DesktopBackend>, Error> {
    #[cfg(target_os = "windows")]
    {
        windows::backend()
    }
    #[cfg(target_os = "linux")]
    {
        linux::backend()
    }
    #[cfg(target_os = "macos")]
    {
        macos::backend()
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    {
        Err(Error::DesktopUnsupported)
    }
}

/// The points a drag goes through after the press, ending on the target: an app that draws or
/// drags needs the way between, not a jump.
#[cfg(any(target_os = "linux", target_os = "macos", test))]
fn drag_path(from: (i32, i32), to: (i32, i32)) -> impl Iterator<Item = (i32, i32)> {
    const STEPS: i32 = 16;
    (1..=STEPS).map(move |step| {
        let at = |from: i32, to: i32| from + (to - from) * step / STEPS;
        (at(from.0, to.0), at(from.1, to.1))
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_drag_moves_in_even_steps_to_its_end() {
        let path: Vec<_> = super::drag_path((0, 100), (160, 20)).collect();
        assert_eq!(path.len(), 16);
        assert_eq!(
            (path[0], path[7], path[15]),
            ((10, 95), (80, 60), (160, 20))
        );
    }

    use super::*;

    #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
    #[test]
    fn desktop_backend_unsupported_elsewhere() {
        assert!(matches!(desktop_backend(), Err(Error::DesktopUnsupported)));
        assert!(matches!(desktop_session(), DesktopSession::Unavailable(_)));
    }

    #[test]
    fn input_seq_starts_at_zero() {
        assert_eq!(InputSeq::default(), InputSeq { user: 0, stop: 0 });
    }
}
