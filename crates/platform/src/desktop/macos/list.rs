//! The windows a person can see, and whether this is a desktop a person can see.

use std::time::{Duration, Instant};

use noyce_core::desktop::{AppId, Rect, WindowInfo, WindowRef};
use objc2_app_kit::NSRunningApplication;
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType,
};
use objc2_core_graphics::{
    CGSessionCopyCurrentDictionary, CGWindowListCopyWindowInfo, CGWindowListOption,
};

use super::super::macos_rules::{self as rules, APP_LEVELS, Place, match_window, session_state};
use super::ax;
use crate::Error;
use crate::desktop::DesktopSession;
use crate::desktop::on_top::{self, Stacked};

const MODAL_LEVEL: i32 = 8;
/// The level of menus.
const MENU_LEVEL: i32 = 101;
/// Smaller ones are helpers nobody sees.
const SMALLEST: i32 = 40;
/// Longest the window list waits for titles in all.
const TITLES_BUDGET: Duration = Duration::from_secs(3);

/// A window as the window server lists it.
pub(super) struct Listed {
    pub(super) id: u32,
    pub(super) pid: u32,
    owner: String,
    /// Empty without the Screen Recording permission.
    title: String,
    pub(super) bounds: Rect,
    level: i32,
}

type Dictionary = CFDictionary<CFString, CFType>;

fn typed(dictionary: &CFDictionary) -> &Dictionary {
    // SAFETY: the window list and the session dictionary have strings as keys and Core
    // Foundation objects as values, and `CFType` is any of them; it is only read.
    unsafe { &*std::ptr::from_ref(dictionary).cast::<Dictionary>() }
}

fn value(d: &Dictionary, key: &'static str) -> Option<CFRetained<CFType>> {
    d.get(&CFString::from_static_str(key))
}

fn number(d: &Dictionary, key: &'static str) -> Option<f64> {
    value(d, key)?.downcast_ref::<CFNumber>()?.as_f64()
}

fn text(d: &Dictionary, key: &'static str) -> String {
    value(d, key)
        .and_then(|v| v.downcast_ref::<CFString>().map(ToString::to_string))
        .unwrap_or_default()
}

fn flag(d: &Dictionary, key: &'static str) -> Option<bool> {
    let v = value(d, key)?;
    v.downcast_ref::<CFBoolean>()
        .map(CFBoolean::as_bool)
        .or_else(|| Some(v.downcast_ref::<CFNumber>()?.as_i64()? != 0))
}

pub(super) fn session() -> DesktopSession {
    let (on_console, locked) = match CGSessionCopyCurrentDictionary() {
        Some(session) => {
            let session = typed(&session);
            (
                // A session that does not say is taken to be the one on the screen.
                Some(flag(session, "kCGSSessionOnConsoleKey").unwrap_or(true)),
                flag(session, "CGSSessionScreenIsLocked").unwrap_or(false),
            )
        }
        None => (None, false),
    };
    session_state(on_console, locked, ax::trusted())
}

fn parse(d: &Dictionary) -> Option<Listed> {
    if number(d, "kCGWindowAlpha").is_some_and(|alpha| alpha <= 0.0) {
        return None;
    }
    let bounds = value(d, "kCGWindowBounds")?;
    let bounds = typed(bounds.downcast_ref::<CFDictionary>()?);
    let side = |key| number(bounds, key);
    let bounds = rules::rect(side("X")?, side("Y")?, side("Width")?, side("Height")?);
    let level = number(d, "kCGWindowLayer")? as i32;
    Some(Listed {
        id: number(d, "kCGWindowNumber")? as u32,
        pid: number(d, "kCGWindowOwnerPID")? as u32,
        owner: text(d, "kCGWindowOwnerName"),
        title: text(d, "kCGWindowName"),
        bounds,
        level,
    })
}

fn listed(option: CGWindowListOption, id: u32) -> Vec<Listed> {
    let Some(all) = CGWindowListCopyWindowInfo(option, id) else {
        return Vec::new();
    };
    // SAFETY: the window list is an array of dictionaries, which are `CFType`s.
    let all: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(all) };
    all.iter()
        .filter_map(|d| parse(typed(d.downcast_ref::<CFDictionary>()?)))
        .collect()
}

/// An app's own window, and big enough for a person to see.
fn app_window(w: &Listed) -> bool {
    APP_LEVELS.contains(&w.level) && w.bounds.w >= SMALLEST && w.bounds.h >= SMALLEST
}

/// Everything drawn on the screen now, front to back.
fn drawn() -> Vec<Listed> {
    listed(
        CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements,
        0,
    )
}

/// The app windows on the screen now, front to back.
fn on_screen() -> Vec<Listed> {
    let mut all = drawn();
    all.retain(app_window);
    all
}

/// Whether the topmost window at a screen point belongs to the app `pid`.
pub(super) fn point_in_app(pid: u32, x: i32, y: i32) -> bool {
    let stack = drawn().into_iter().map(|w| (w.pid, w.level, w.bounds));
    rules::app_takes_click(stack, pid, x, y)
}

/// The window in front: a floating palette is above it but is not it.
fn front(all: &[Listed]) -> Option<u32> {
    all.iter()
        .find(|w| w.level == 0 || w.level == MODAL_LEVEL)
        .map(|w| w.id)
}

fn info(w: &Listed, front: Option<u32>) -> WindowInfo {
    // Only values that do not change are read: in a program without the app's main loop the
    // others go stale.
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(w.pid as libc::pid_t);
    let bundle = app.as_ref().and_then(|a| a.bundleIdentifier());
    WindowInfo {
        window: WindowRef(u64::from(w.id)),
        app: AppId(bundle.map_or_else(|| w.owner.to_lowercase(), |b| b.to_string())),
        app_name: w.owner.clone(),
        title: w.title.clone(),
        pid: w.pid,
        process_started: crate::process_start_time(w.pid).unwrap_or(0),
        focused: front == Some(w.id),
        // macOS lets a trusted app use every app of the same login, whoever it runs as.
        elevated: false,
        bounds: w.bounds,
    }
}

/// One window, on the screen or not, with the windows of the same app to tell it from
/// (`peers[at]` is the window itself).
pub(super) struct Found {
    pub(super) info: WindowInfo,
    pub(super) on_screen: bool,
    peers: Vec<Place>,
    at: usize,
}

/// Looks a window up. None when it is gone.
pub(super) fn find(window: WindowRef) -> Option<Found> {
    let id = u32::try_from(window.0).ok().filter(|id| *id != 0)?;
    let all = on_screen();
    let front = front(&all);
    if let Some(w) = all.iter().find(|w| w.id == id) {
        let peers = all.iter().filter(|p| p.pid == w.pid);
        return Some(Found {
            info: info(w, front),
            on_screen: true,
            at: peers.clone().position(|p| p.id == id)?,
            peers: peers.map(|p| (p.bounds, p.title.clone())).collect(),
        });
    }
    // Minimized, or on another Space.
    let w = listed(CGWindowListOption::OptionIncludingWindow, id)
        .into_iter()
        .find(|w| w.id == id && app_window(w))?;
    Some(Found {
        info: info(&w, front),
        on_screen: false,
        at: 0,
        peers: vec![(w.bounds, w.title)],
    })
}

/// What the app shows on top of this window (a sheet, a popover, an open menu), back to front:
/// the number of each and where it is.
pub(super) fn on_top_of(found: &Found) -> Vec<(u32, Rect)> {
    let (id, pid) = (found.info.window.0, found.info.pid);
    // The app's own windows and its menus, front to back. macOS does not say which window a
    // sheet or a menu belongs to.
    let mut mine = drawn();
    mine.retain(|w| w.pid == pid && (app_window(w) || w.level == MENU_LEVEL));
    let front = mine.iter().position(|w| u64::from(w.id) == id).unwrap_or(0);
    if front == 0 {
        return Vec::new();
    }
    // A window to switch to is one accessibility knows as a window; a sheet or a popover is
    // part of its window there. An app that does not answer has only windows to switch to.
    let peers: Vec<Place> = mine
        .iter()
        .filter(|w| app_window(w))
        .map(|w| (w.bounds, w.title.clone()))
        .collect();
    let known: Option<Vec<Place>> = mine[..front]
        .iter()
        .any(app_window)
        .then(|| ax::windows_of(&ax::app(pid)).ok())
        .flatten()
        .map(|windows| windows.into_iter().map(|(_, at)| at).collect());
    let mut peer = 0;
    let stack: Vec<Stacked> = mine
        .iter()
        .map(|w| {
            let listed = app_window(w) && {
                peer += 1;
                known
                    .as_ref()
                    .is_none_or(|known| match_window(&peers, peer - 1, known).is_some())
            };
            Stacked {
                id: w.id.into(),
                pid,
                bounds: w.bounds,
                shown: true,
                owner: None,
                listed,
            }
        })
        .collect();
    on_top::on_top_of(&stack, id)
        .iter()
        .map(|w| (w.id as u32, w.bounds))
        .collect()
}

/// The accessibility element of a window.
pub(super) fn element(
    found: &Found,
    app: &objc2_application_services::AXUIElement,
) -> Result<ax::El, Error> {
    let (mut elements, places): (Vec<_>, Vec<_>) = ax::windows_of(app)?.into_iter().unzip();
    match match_window(&found.peers, found.at, &places) {
        Some(at) => Ok(elements.swap_remove(at)),
        None => Err(Error::DesktopNoSession(
            "macOS does not let Noyce reach that window now. It may be on another Space or in full screen.",
        )),
    }
}

/// Every window a person can see, front to back.
pub(super) fn list_windows() -> Vec<WindowInfo> {
    let all = on_screen();
    let front = front(&all);
    let began = Instant::now();
    // The windows of the apps whose titles the list does not say, asked for once per app.
    // None: the app did not answer.
    let mut asked: Vec<(u32, Option<Vec<Place>>)> = Vec::new();
    let mut out = Vec::new();
    for w in &all {
        let mut window = info(w, front);
        if window.title.is_empty() {
            if !asked.iter().any(|(pid, _)| *pid == w.pid) {
                let places = (began.elapsed() < TITLES_BUDGET)
                    .then(|| ax::windows_of(&ax::app(w.pid)).ok())
                    .flatten();
                asked.push((
                    w.pid,
                    places.map(|p| p.into_iter().map(|(_, at)| at).collect()),
                ));
            }
            let places = asked.iter().find(|(pid, _)| *pid == w.pid);
            if let Some((_, Some(places))) = places {
                let peers = all.iter().filter(|p| p.pid == w.pid);
                let Some(at) = peers.clone().position(|p| p.id == w.id) else {
                    continue;
                };
                let peers: Vec<_> = peers.map(|p| (p.bounds, p.title.clone())).collect();
                // One accessibility does not know is a helper, not a window of the person's.
                let Some(at) = match_window(&peers, at, places) else {
                    continue;
                };
                window.title = places[at].1.clone();
            }
            if window.title.is_empty() {
                window.title = window.app_name.clone();
            }
        }
        out.push(window);
    }
    out
}
