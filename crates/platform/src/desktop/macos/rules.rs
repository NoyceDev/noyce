//! The decisions of the macOS backend that need no system call, so their tests run anywhere:
//! roles, actions, errors, which event is the person's, keys and coordinates.
//!
//! Lengths are points, macOS's own unit, measured from the top left corner of the main
//! screen. Accessibility, mouse events and the window list all use them, whatever the scale
//! of a screen, so a "screen pixel" of `noyce_core::desktop` is a point here.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use noyce_core::desktop::{ActionKind, DesktopNode, Rect, Role, ScrollDir};

use crate::Error;
use crate::desktop::DesktopSession;
use crate::desktop::held::Event;

/// Where to allow what Noyce needs. macOS asks about the app that started the daemon.
pub(super) const ACCESSIBILITY: &str = "Noyce may not use other apps yet. Allow Noyce (or the terminal you started it from) in System Settings > Privacy & Security > Accessibility.";
/// As [`ACCESSIBILITY`], for pictures of windows.
pub(super) const SCREEN_RECORDING: &str = "Noyce may not take pictures of windows yet. Allow Noyce (or the terminal you started it from) in System Settings > Privacy & Security > Screen Recording, then restart Noyce.";

/// The permission computer use still lacks, in words for the person: Accessibility first,
/// which everything needs, then Screen Recording, which only pictures of windows need.
pub(super) fn permission_missing(trusted: bool, pictures: bool) -> Option<&'static str> {
    match (trusted, pictures) {
        (false, _) => Some(ACCESSIBILITY),
        (true, false) => Some(SCREEN_RECORDING),
        (true, true) => None,
    }
}

/// What the person is told about the hold on their keyboard and mouse.
pub(super) const SECURE_ENTRY: &str = "While a password field has the keyboard, or Secure Keyboard Entry is on in Terminal, macOS shows key presses to no other app: the keyboard and mouse are then not held back, and Esc does not stop the agent. Click Stop.";

/// Whether the person's keyboard and mouse can be held back now. Not while an app has secure
/// keyboard entry on: macOS then shows key presses to no tap, so they would be neither held
/// back nor noticed, and Esc would not stop the run. Nothing is held then, as on a system
/// that cannot hold input back: the person's mouse pauses the run and Stop ends it.
pub(super) fn lock_holds(tap_works: bool, secure_entry: bool) -> bool {
    tap_works && !secure_entry
}

/// What `CGSessionCopyCurrentDictionary` and the Accessibility permission say together.
/// `on_console` is none when there is no login session at all.
pub(super) fn session_state(
    on_console: Option<bool>,
    locked: bool,
    trusted: bool,
) -> DesktopSession {
    match on_console {
        None => DesktopSession::Unavailable("Noyce runs here without a desktop."),
        Some(false) => DesktopSession::Locked,
        Some(true) if locked => DesktopSession::Locked,
        Some(true) if !trusted => DesktopSession::Unavailable(ACCESSIBILITY),
        Some(true) => DesktopSession::Available,
    }
}

/// The accessibility API's errors, by their numbers in `AXError.h`.
pub(super) const AX_INVALID_ELEMENT: i32 = -25202;
pub(super) const AX_CANNOT_COMPLETE: i32 = -25204;
pub(super) const AX_ATTRIBUTE_UNSUPPORTED: i32 = -25205;
pub(super) const AX_ACTION_UNSUPPORTED: i32 = -25206;
pub(super) const AX_API_DISABLED: i32 = -25211;
pub(super) const AX_NO_VALUE: i32 = -25212;

/// What an accessibility error means to an agent.
pub(super) fn ax_error(call: &'static str, code: i32) -> Error {
    match code {
        AX_INVALID_ELEMENT => Error::DesktopElementGone,
        // The app did not answer within the messaging timeout, or has just quit.
        AX_CANNOT_COMPLETE => Error::DesktopTimeout,
        AX_ATTRIBUTE_UNSUPPORTED | AX_ACTION_UNSUPPORTED | AX_NO_VALUE => Error::DesktopNoPattern,
        AX_API_DISABLED => Error::DesktopPermission(ACCESSIBILITY),
        code => Error::DesktopOs { call, code },
    }
}

/// The kind of control behind an accessibility role and subrole.
pub(super) fn role_of(role: &str, subrole: Option<&str>) -> Role {
    match (role, subrole.unwrap_or_default()) {
        ("AXWindow", "AXDialog" | "AXSystemDialog") | ("AXSheet", _) => Role::Dialog,
        ("AXWindow", _) => Role::Window,
        ("AXButton" | "AXCheckBox", "AXSwitch" | "AXToggle") | ("AXCheckBox", _) => Role::CheckBox,
        ("AXRadioButton", "AXTabButton") => Role::TabItem,
        ("AXRadioButton", _) => Role::RadioButton,
        ("AXButton" | "AXMenuButton" | "AXDisclosureTriangle" | "AXColorWell", _) => Role::Button,
        ("AXTextField" | "AXTextArea" | "AXDateField" | "AXTimeField" | "AXSearchField", _) => {
            Role::Edit
        }
        ("AXStaticText" | "AXHeading", _) => Role::Text,
        ("AXPopUpButton" | "AXComboBox", _) => Role::ComboBox,
        ("AXList", _) => Role::List,
        ("AXMenu", _) => Role::Menu,
        ("AXMenuBar", _) => Role::MenuBar,
        ("AXMenuItem" | "AXMenuBarItem", _) => Role::MenuItem,
        ("AXTabGroup", _) => Role::Tab,
        ("AXOutline" | "AXBrowser", _) => Role::Tree,
        ("AXRow", "AXOutlineRow") => Role::TreeItem,
        ("AXRow", _) => Role::Row,
        ("AXTable" | "AXGrid", _) => Role::Table,
        ("AXCell", _) => Role::Cell,
        ("AXLink", _) => Role::Link,
        ("AXImage", _) => Role::Image,
        ("AXGroup" | "AXRadioGroup", _) => Role::Group,
        ("AXScrollArea" | "AXSplitGroup" | "AXDrawer" | "AXLayoutArea", _) => Role::Pane,
        ("AXToolbar", _) => Role::ToolBar,
        ("AXScrollBar", _) => Role::ScrollBar,
        ("AXSlider", _) => Role::Slider,
        ("AXIncrementor", _) => Role::Spinner,
        ("AXProgressIndicator" | "AXBusyIndicator" | "AXLevelIndicator", _) => Role::ProgressBar,
        ("AXWebArea", _) => Role::Document,
        _ => Role::Other,
    }
}

/// What reading one attribute gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Read {
    /// Its text.
    Text(String),
    /// The control does not have it.
    Absent,
    /// The app did not say.
    Failed,
}

/// Whether a control holds a secret. An app that does not say which kind of field it is
/// counts as yes: its value is then not asked for, and nothing is typed into it.
pub(super) fn is_secure(role: &Read, subrole: &Read) -> bool {
    match (role, subrole) {
        (_, Read::Text(subrole)) => subrole == "AXSecureTextField",
        (Read::Text(role), Read::Absent) => role == "AXSecureTextField",
        (Read::Text(role), Read::Failed) => role_of(role, None) == Role::Edit,
        (Read::Absent | Read::Failed, _) => true,
    }
}

/// What a control said about how it can be used.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Offers {
    pub(super) secure: bool,
    /// It has one of [`PRESS_ACTIONS`].
    pub(super) press: bool,
    pub(super) set_value: bool,
    pub(super) set_selected: bool,
    /// It opens: an expanded state, or a menu of its own.
    pub(super) expands: bool,
    pub(super) scrolls: bool,
    pub(super) set_focus: bool,
}

/// The ways a control can be used without the mouse or keyboard.
pub(super) fn action_kinds(role: Role, offers: Offers) -> Vec<ActionKind> {
    let pick = matches!(role, Role::RadioButton | Role::TabItem);
    [
        (
            offers.press && !pick && !matches!(role, Role::CheckBox | Role::ComboBox),
            ActionKind::Invoke,
        ),
        (offers.set_value && !offers.secure, ActionKind::SetValue),
        (offers.press && role == Role::CheckBox, ActionKind::Toggle),
        (
            offers.set_selected || (pick && offers.press),
            ActionKind::Select,
        ),
        (offers.expands, ActionKind::ExpandCollapse),
        (offers.scrolls, ActionKind::Scroll),
        (offers.set_focus, ActionKind::Focus),
    ]
    .into_iter()
    .filter_map(|(on, kind)| on.then_some(kind))
    .collect()
}

/// Actions that press a control, best first.
const PRESS_ACTIONS: [&str; 4] = ["AXPress", "AXConfirm", "AXPick", "AXOpen"];

/// The action that presses this control.
pub(super) fn press_action(actions: &[String]) -> Option<&'static str> {
    PRESS_ACTIONS
        .into_iter()
        .find(|wanted| actions.iter().any(|a| a == wanted))
}

/// The action that scrolls this control by a page, when it has one.
pub(super) fn scroll_action(actions: &[String], dir: ScrollDir) -> Option<&'static str> {
    let wanted = match dir {
        ScrollDir::Up => "AXScrollUpByPage",
        ScrollDir::Down => "AXScrollDownByPage",
        ScrollDir::Left => "AXScrollLeftByPage",
        ScrollDir::Right => "AXScrollRightByPage",
    };
    actions.iter().any(|a| a == wanted).then_some(wanted)
}

/// Where a scroll bar (0 to 1) goes for one step in this direction.
// shortcut: a tenth of the way, whatever the page size; upgrade when an app without page
// actions skips content.
pub(super) fn scrolled(now: f64, dir: ScrollDir) -> f64 {
    let step = match dir {
        ScrollDir::Up | ScrollDir::Left => -0.1,
        ScrollDir::Down | ScrollDir::Right => 0.1,
    };
    (now + step).clamp(0.0, 1.0)
}

/// A number as a control shows it: whole when it is whole.
pub(super) fn number_text(n: f64) -> String {
    if n.fract() == 0.0 {
        format!("{n:.0}")
    } else {
        format!("{n:.2}")
    }
}

/// Puts nodes read level by level back into a tree. Each comes with its parent's position in
/// the list, which is always earlier; the first has none.
pub(super) fn assemble(mut flat: Vec<(usize, DesktopNode)>) -> Option<DesktopNode> {
    while flat.len() > 1 {
        let (parent, mut node) = flat.pop()?;
        node.children.reverse();
        if let Some((_, above)) = flat.get_mut(parent) {
            above.children.push(node);
        }
    }
    let (_, mut root) = flat.pop()?;
    root.children.reverse();
    Some(root)
}

fn close(a: &Rect, b: &Rect) -> bool {
    [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
        .iter()
        .all(|d| d.abs() <= 2)
}

/// Where a window is and what its title says; an empty title is an unknown one.
pub(super) type Place = (Rect, String);

/// Which accessibility window is the window `target` of the window list. macOS has no public
/// call for this. Both lists are of one app, front to back.
/// None when it cannot be told for sure: acting on the wrong window is worse than not acting.
pub(super) fn match_window(listed: &[Place], target: usize, accessible: &[Place]) -> Option<usize> {
    let (bounds, title) = listed.get(target)?;
    let same =
        |(b, t): &Place| close(b, bounds) && (t.is_empty() || title.is_empty() || t == title);
    // Two windows that look the same are in the same order in both lists.
    let rank = listed[..target].iter().filter(|w| same(w)).count();
    let found = accessible.iter().enumerate().filter(|(_, w)| same(w));
    if let Some((at, _)) = found.clone().nth(rank) {
        return Some(at);
    }
    if found.count() > 0 {
        return None;
    }
    // A title can read differently in the two lists (" - Edited"); the place then decides.
    let mut placed = accessible.iter().enumerate();
    let (at, _) = placed.find(|(_, (b, _))| close(b, bounds))?;
    let alone = !placed.any(|(_, (b, _))| close(b, bounds))
        && listed.iter().filter(|(b, _)| close(b, bounds)).count() == 1;
    alone.then_some(at)
}

/// A rectangle in whole points.
pub(super) fn rect(x: f64, y: f64, w: f64, h: f64) -> Rect {
    let whole = |v: f64| v.round() as i32;
    Rect {
        x: whole(x),
        y: whole(y),
        w: whole(w),
        h: whole(h),
    }
}

/// The part two rectangles share; empty (no width or height) when they do not meet.
pub(super) fn overlap(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let right = a.x.saturating_add(a.w).min(b.x.saturating_add(b.w));
    let bottom = a.y.saturating_add(a.h).min(b.y.saturating_add(b.h));
    Rect {
        x,
        y,
        w: right.saturating_sub(x).max(0),
        h: bottom.saturating_sub(y).max(0),
    }
}

/// The asked part of a window of this size, or none when nothing of it is inside.
pub(super) fn part(w: i32, h: i32, region: Option<Rect>) -> Option<Rect> {
    let whole = Rect { x: 0, y: 0, w, h };
    let part = region.map_or(whole, |r| overlap(whole, r));
    (part.w > 0 && part.h > 0).then_some(part)
}

/// Where a line of text is, from the window's top left corner. Vision counts from the bottom
/// left of the picture it was given, from 0 to 1; that picture showed `part` of the window.
pub(super) fn text_bounds(part: Rect, x: f64, y: f64, w: f64, h: f64) -> Rect {
    let (pw, ph) = (f64::from(part.w), f64::from(part.h));
    rect(
        f64::from(part.x) + x * pw,
        f64::from(part.y) + (1.0 - y - h) * ph,
        w * pw,
        h * ph,
    )
}

/// Event numbers of `CGEventTypes.h`.
pub(super) const LEFT_DOWN: u32 = 1;
pub(super) const LEFT_UP: u32 = 2;
pub(super) const RIGHT_DOWN: u32 = 3;
pub(super) const RIGHT_UP: u32 = 4;
pub(super) const MOVED: u32 = 5;
pub(super) const LEFT_DRAGGED: u32 = 6;
pub(super) const RIGHT_DRAGGED: u32 = 7;
pub(super) const KEY_DOWN: u32 = 10;
pub(super) const KEY_UP: u32 = 11;
pub(super) const FLAGS_CHANGED: u32 = 12;
pub(super) const SCROLLED: u32 = 22;
pub(super) const OTHER_DOWN: u32 = 25;
pub(super) const OTHER_UP: u32 = 26;
pub(super) const OTHER_DRAGGED: u32 = 27;

/// Every event the watcher asks for.
pub(super) fn watched_events() -> u64 {
    [
        LEFT_DOWN,
        LEFT_UP,
        RIGHT_DOWN,
        RIGHT_UP,
        MOVED,
        LEFT_DRAGGED,
        RIGHT_DRAGGED,
        KEY_DOWN,
        KEY_UP,
        FLAGS_CHANGED,
        SCROLLED,
        OTHER_DOWN,
        OTHER_UP,
        OTHER_DRAGGED,
    ]
    .iter()
    .fold(0, |mask, kind| mask | 1 << kind)
}

const ESC: i64 = 53;

/// The flag that is set while this modifier key is down: its own bit for the keys there are
/// two of, so letting one go while the other is held is not taken for a press.
fn modifier_flag(keycode: i64) -> u64 {
    match keycode {
        59 => 0x1,       // left control
        56 => 0x2,       // left shift
        60 => 0x4,       // right shift
        55 => 0x8,       // left command
        54 => 0x10,      // right command
        58 => 0x20,      // left option
        61 => 0x40,      // right option
        62 => 0x2000,    // right control
        57 => 0x1_0000,  // caps lock
        63 => 0x80_0000, // fn
        _ => 0,
    }
}

/// Reads an event of the tap.
pub(super) fn event(kind: u32, keycode: i64, flags: u64, x: f64, y: f64) -> Event {
    match kind {
        KEY_DOWN => Event::KeyDown {
            esc: keycode == ESC,
        },
        FLAGS_CHANGED if flags & modifier_flag(keycode) != 0 => Event::KeyDown { esc: false },
        LEFT_DOWN | RIGHT_DOWN | OTHER_DOWN | SCROLLED => Event::Press {
            x: x.floor() as i32,
            y: y.floor() as i32,
        },
        _ => Event::Other,
    }
}

/// The key code of a named key. These are places on the keyboard, the same on every layout.
pub(super) fn named_key(name: &str) -> Option<u16> {
    Some(match name {
        "enter" => 36,
        "tab" => 48,
        "space" => 49,
        "backspace" => 51,
        "escape" => 53,
        // The Help key sits where Insert is on other keyboards.
        "insert" => 114,
        "home" => 115,
        "pageup" => 116,
        "delete" => 117,
        "end" => 119,
        "pagedown" => 121,
        "left" => 123,
        "right" => 124,
        "down" => 125,
        "up" => 126,
        "f1" => 122,
        "f2" => 120,
        "f3" => 99,
        "f4" => 118,
        "f5" => 96,
        "f6" => 97,
        "f7" => 98,
        "f8" => 100,
        "f9" => 101,
        "f10" => 109,
        "f11" => 103,
        "f12" => 111,
        _ => return None,
    })
}

/// The key of a letter, a digit or a common sign where a US keyboard has it (`kVK_ANSI_*` of
/// `Events.h`).
fn us_key(c: char) -> Option<u16> {
    const KEYS: [(char, u16); 45] = [
        ('a', 0),
        ('s', 1),
        ('d', 2),
        ('f', 3),
        ('h', 4),
        ('g', 5),
        ('z', 6),
        ('x', 7),
        ('c', 8),
        ('v', 9),
        ('b', 11),
        ('q', 12),
        ('w', 13),
        ('e', 14),
        ('r', 15),
        ('y', 16),
        ('t', 17),
        ('1', 18),
        ('2', 19),
        ('3', 20),
        ('4', 21),
        ('6', 22),
        ('5', 23),
        ('=', 24),
        ('9', 25),
        ('7', 26),
        ('-', 27),
        ('8', 28),
        ('0', 29),
        (']', 30),
        ('o', 31),
        ('u', 32),
        ('[', 33),
        ('i', 34),
        ('p', 35),
        ('l', 37),
        ('j', 38),
        ('\'', 39),
        ('k', 40),
        (';', 41),
        (',', 43),
        ('/', 44),
        ('n', 45),
        ('m', 46),
        ('.', 47),
    ];
    let c = c.to_ascii_lowercase();
    KEYS.iter()
        .find(|(key, _)| *key == c)
        .map(|(_, code)| *code)
}

/// Whether the layout macOS names `id` (as `com.apple.keylayout.US`) has the letters, digits
/// and signs of [`us_key`] where a US keyboard has them. A Mac that does not say which layout
/// is on is taken to have one of these, as most do.
pub(super) fn us_letters(id: Option<&str>) -> bool {
    const SAME: [&str; 9] = [
        "US",
        "ABC",
        "USExtended",
        "USInternational-PC",
        "British",
        "British-PC",
        "Australian",
        "Canadian",
        "Irish",
    ];
    id.is_none_or(|id| {
        id.strip_prefix("com.apple.keylayout.")
            .is_some_and(|name| SAME.contains(&name))
    })
}

/// What one key gives on the keyboard layout: its code, whether with Shift, and the text.
pub(super) type KeyText = (u16, bool, String);

/// Whether the layout could be read at all: some key gives a letter or a digit.
pub(super) fn layout_was_read(read: &[KeyText]) -> bool {
    let mut texts = read.iter().map(|(_, _, text)| text);
    texts.any(|text| text.chars().any(char::is_alphanumeric))
}

/// The key a shortcut presses for a character: its code, and whether Shift is held with it.
/// `read` is what the keys give on the layout that is on now.
///
/// A character one of the keys gives is pressed there. A layout with Latin letters that does
/// not have the character has no key for it (none): it is not guessed from a US keyboard,
/// because on a French one the key of Command+A would be the one of Command+Q. On a layout
/// without Latin letters (Russian) a shortcut goes by the key a US keyboard has for it, as it
/// does for the person's own hand. When nothing could be read, that key is used too, but only
/// where `us_letters` says the layout has its letters there.
pub(super) fn chord_key(c: char, read: &[KeyText], us_letters: bool) -> Option<(u16, bool)> {
    let mut wanted = [0; 4];
    let wanted = &*c.encode_utf8(&mut wanted);
    // Without Shift before with it.
    let found = read
        .iter()
        .filter(|(_, _, text)| text == wanted)
        .min_by_key(|(code, shift, _)| (*shift, *code));
    if let Some((code, shift, _)) = found {
        return Some((*code, *shift));
    }
    let latin = |text: &String| text.chars().any(|c| c.is_ascii_alphabetic());
    if read.iter().any(|(_, _, text)| latin(text)) {
        return None;
    }
    (layout_was_read(read) || us_letters)
        .then(|| us_key(c))
        .flatten()
        .map(|code| (code, false))
}

/// Window levels that are an app's own windows: normal (0), floating (3) and modal (8).
/// The Dock, the menu bar and overlays are above.
pub(super) const APP_LEVELS: std::ops::RangeInclusive<i32> = 0..=8;
/// The level of menus.
const MENU_LEVEL: i32 = 101;

/// From this level up a window is an overlay that takes no clicks: Noyce's own edge light and
/// Stop bar, the pointer.
const OVERLAY_LEVEL: i32 = 1000;

/// Whether a click at a point reaches the app `pid`. `stack` is the windows on the screen, front
/// to back: owner, level and bounds.
///
/// The system keeps windows above every app: the Dock, the menu bar, a notification. One that
/// spans the whole window under the point (the Dock's layer over the screen) lets clicks through
/// where it shows nothing; a smaller one (the Dock itself, a notification banner) takes them.
pub(super) fn app_takes_click(
    stack: impl IntoIterator<Item = (u32, i32, Rect)>,
    pid: u32,
    x: i32,
    y: i32,
) -> bool {
    let spans = |outer: &Rect, inner: &Rect| {
        outer.x <= inner.x
            && outer.y <= inner.y
            && outer.x + outer.w >= inner.x + inner.w
            && outer.y + outer.h >= inner.y + inner.h
    };
    let mut above: Vec<Rect> = Vec::new();
    for (owner, level, bounds) in stack {
        if !bounds.contains(x, y) {
            continue;
        }
        if APP_LEVELS.contains(&level) || level == MENU_LEVEL {
            return owner == pid && above.iter().all(|over| spans(over, &bounds));
        }
        if level < OVERLAY_LEVEL && owner != pid {
            above.push(bounds);
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    fn text(t: &str) -> Read {
        Read::Text(t.into())
    }

    #[test]
    fn session_cases() {
        let state = session_state;
        assert!(matches!(
            state(None, false, true),
            DesktopSession::Unavailable(_)
        ));
        assert_eq!(state(Some(true), false, true), DesktopSession::Available);
        assert_eq!(state(Some(true), true, true), DesktopSession::Locked);
        // Switched to another user.
        assert_eq!(state(Some(false), false, true), DesktopSession::Locked);
        // Locked is said first: the permission cannot be given on a locked screen.
        assert_eq!(state(Some(true), true, false), DesktopSession::Locked);
        assert_eq!(
            state(Some(true), false, false),
            DesktopSession::Unavailable(ACCESSIBILITY)
        );
        assert!(ACCESSIBILITY.contains("Privacy & Security > Accessibility"));
        assert!(SCREEN_RECORDING.contains("Privacy & Security > Screen Recording"));
    }

    #[test]
    fn the_permission_everything_needs_is_named_first() {
        assert_eq!(permission_missing(false, false), Some(ACCESSIBILITY));
        assert_eq!(permission_missing(false, true), Some(ACCESSIBILITY));
        assert_eq!(permission_missing(true, false), Some(SCREEN_RECORDING));
        assert_eq!(permission_missing(true, true), None);
        // The same words that make the session unavailable: the daemon tells the two apart
        // by them.
        assert_eq!(
            session_state(Some(true), false, false),
            DesktopSession::Unavailable(ACCESSIBILITY)
        );
    }

    #[test]
    fn nothing_is_held_while_keys_cannot_be_seen() {
        assert!(lock_holds(true, false));
        // A password field has the keyboard: Esc would not be seen, so nothing is held.
        assert!(!lock_holds(true, true));
        // The tap is off: the permission was taken away meanwhile.
        assert!(!lock_holds(false, false));
        assert!(!lock_holds(false, true));
        assert!(SECURE_ENTRY.contains("Esc does not stop the agent. Click Stop."));
    }

    #[test]
    fn errors_say_what_happened() {
        let e = |code| ax_error("call", code);
        assert!(matches!(e(AX_INVALID_ELEMENT), Error::DesktopElementGone));
        assert!(matches!(e(AX_CANNOT_COMPLETE), Error::DesktopTimeout));
        assert!(matches!(e(AX_ACTION_UNSUPPORTED), Error::DesktopNoPattern));
        assert!(matches!(e(AX_API_DISABLED), Error::DesktopPermission(_)));
        assert!(matches!(
            e(-25200),
            Error::DesktopOs {
                call: "call",
                code: -25200
            }
        ));
    }

    #[test]
    fn role_of_table() {
        for (role, subrole, expected) in [
            ("AXWindow", Some("AXStandardWindow"), Role::Window),
            ("AXWindow", Some("AXDialog"), Role::Dialog),
            ("AXSheet", None, Role::Dialog),
            ("AXButton", Some("AXCloseButton"), Role::Button),
            ("AXButton", Some("AXToggle"), Role::CheckBox),
            ("AXCheckBox", Some("AXSwitch"), Role::CheckBox),
            ("AXTextField", Some("AXSecureTextField"), Role::Edit),
            ("AXTextArea", None, Role::Edit),
            ("AXPopUpButton", None, Role::ComboBox),
            ("AXRadioButton", None, Role::RadioButton),
            ("AXRadioButton", Some("AXTabButton"), Role::TabItem),
            ("AXRow", Some("AXOutlineRow"), Role::TreeItem),
            ("AXRow", Some("AXTableRow"), Role::Row),
            ("AXMenuBarItem", None, Role::MenuItem),
            ("AXStaticText", None, Role::Text),
            ("AXWebArea", None, Role::Document),
            ("AXSomethingNew", None, Role::Other),
        ] {
            assert_eq!(role_of(role, subrole), expected, "{role} {subrole:?}");
        }
    }

    #[test]
    fn secure_fields_are_known_and_doubt_counts_as_secure() {
        let field = text("AXTextField");
        assert!(is_secure(&field, &text("AXSecureTextField")));
        assert!(!is_secure(&field, &Read::Absent));
        assert!(!is_secure(&field, &text("AXSearchField")));
        // The app did not say: a text field may be a password, a button is not.
        assert!(is_secure(&field, &Read::Failed));
        assert!(!is_secure(&text("AXButton"), &Read::Failed));
        assert!(is_secure(&Read::Failed, &Read::Absent));
        assert!(is_secure(&Read::Absent, &Read::Failed));
    }

    #[test]
    fn offers_become_actions() {
        let press = Offers {
            press: true,
            ..Offers::default()
        };
        assert_eq!(action_kinds(Role::Button, press), [ActionKind::Invoke]);
        assert_eq!(action_kinds(Role::CheckBox, press), [ActionKind::Toggle]);
        assert_eq!(action_kinds(Role::RadioButton, press), [ActionKind::Select]);
        assert_eq!(action_kinds(Role::TabItem, press), [ActionKind::Select]);
        assert!(action_kinds(Role::ComboBox, press).is_empty());
        let field = Offers {
            set_value: true,
            set_focus: true,
            ..Offers::default()
        };
        assert_eq!(
            action_kinds(Role::Edit, field),
            [ActionKind::SetValue, ActionKind::Focus]
        );
        let secure = Offers {
            secure: true,
            ..field
        };
        assert_eq!(action_kinds(Role::Edit, secure), [ActionKind::Focus]);
        assert!(action_kinds(Role::Text, Offers::default()).is_empty());
    }

    #[test]
    fn actions_by_name() {
        let has = |names: &[&str]| names.iter().map(|n| (*n).to_string()).collect::<Vec<_>>();
        assert_eq!(
            press_action(&has(&["AXShowMenu", "AXPress"])),
            Some("AXPress")
        );
        assert_eq!(
            press_action(&has(&["AXOpen", "AXConfirm"])),
            Some("AXConfirm")
        );
        assert_eq!(press_action(&has(&["AXShowMenu", "AXRaise"])), None);
        let pages = has(&["AXScrollDownByPage"]);
        assert_eq!(
            scroll_action(&pages, ScrollDir::Down),
            Some("AXScrollDownByPage")
        );
        assert_eq!(scroll_action(&pages, ScrollDir::Up), None);
    }

    #[test]
    fn scroll_bars_stay_in_range() {
        assert!((scrolled(0.5, ScrollDir::Down) - 0.6).abs() < 1e-9);
        assert!((scrolled(0.05, ScrollDir::Up)).abs() < 1e-9);
        assert!((scrolled(0.95, ScrollDir::Right) - 1.0).abs() < 1e-9);
        assert_eq!(number_text(3.0), "3");
        assert_eq!(number_text(0.256), "0.26");
    }

    #[test]
    fn assemble_keeps_order_and_handles() {
        let node = |handle: u32| {
            let mut n = DesktopNode::new(Role::Group, &handle.to_string());
            n.handle = handle;
            n
        };
        // 0 holds 1 and 2; 1 holds 3 and 4; 2 holds 5.
        let flat = [0, 0, 0, 1, 1, 2].into_iter().zip((0..6).map(node));
        let root = assemble(flat.collect()).unwrap();
        let handles = |n: &DesktopNode| n.children.iter().map(|c| c.handle).collect::<Vec<_>>();
        assert_eq!(root.handle, 0);
        assert_eq!(handles(&root), [1, 2]);
        assert_eq!(handles(&root.children[0]), [3, 4]);
        assert_eq!(handles(&root.children[1]), [5]);
        assert_eq!(assemble(Vec::new()), None);
    }

    #[test]
    fn windows_are_matched_or_refused() {
        let w = |x: i32, title: &str| (r(x, 0, 400, 300), title.to_string());
        // By title and place, a point of rounding apart.
        let ax = [w(0, "One"), w(501, "Two")];
        assert_eq!(match_window(&[w(0, "One"), w(500, "Two")], 1, &ax), Some(1));
        // Without Screen Recording the list has no titles.
        assert_eq!(match_window(&[w(0, ""), w(500, "")], 1, &ax), Some(1));
        // Two that look the same: their order decides.
        let twins = [w(0, "Untitled"), w(0, "Untitled")];
        assert_eq!(match_window(&twins, 0, &twins), Some(0));
        assert_eq!(match_window(&twins, 1, &twins), Some(1));
        // One behind a window accessibility does not know: not guessed.
        assert_eq!(match_window(&twins, 1, &twins[..1]), None);
        // The title differs but nothing else is there.
        let edited = [w(0, "One - Edited"), w(500, "Two")];
        assert_eq!(match_window(&[w(0, "One")], 0, &edited), Some(0));
        let two = [w(0, "A"), w(0, "B")];
        assert_eq!(match_window(&[w(0, "C")], 0, &two), None);
        assert_eq!(match_window(&[w(900, "One")], 0, &ax), None);
        assert_eq!(match_window(&[], 0, &ax), None);
    }

    #[test]
    fn parts_and_text_places() {
        assert_eq!(part(100, 50, None), Some(r(0, 0, 100, 50)));
        assert_eq!(
            part(100, 50, Some(r(90, -5, 40, 20))),
            Some(r(90, 0, 10, 15))
        );
        assert_eq!(part(100, 50, Some(r(200, 0, 10, 10))), None);
        assert_eq!(part(0, 0, None), None);
        assert_eq!(part(100, 50, Some(r(0, 0, i32::MAX, 9))).unwrap().w, 100);
        // The top left quarter of the picture is the upper half of Vision's range.
        let whole = r(0, 0, 200, 100);
        assert_eq!(text_bounds(whole, 0.0, 0.5, 0.5, 0.5), r(0, 0, 100, 50));
        assert_eq!(
            text_bounds(r(10, 20, 200, 100), 0.5, 0.0, 0.25, 0.1),
            r(110, 110, 50, 10)
        );
        assert_eq!(rect(-0.4, 1.5, 2.49, 3.5), r(0, 2, 2, 4));
    }

    #[test]
    fn events_are_read() {
        let key = |kind, code, flags| event(kind, code, flags, 0.0, 0.0);
        assert_eq!(key(KEY_DOWN, 53, 0), Event::KeyDown { esc: true });
        assert_eq!(key(KEY_DOWN, 0, 0), Event::KeyDown { esc: false });
        assert_eq!(key(KEY_UP, 53, 0), Event::Other);
        // Left shift down, then up; then up while the right one is still held.
        assert_eq!(
            key(FLAGS_CHANGED, 56, 0x2_0002),
            Event::KeyDown { esc: false }
        );
        assert_eq!(key(FLAGS_CHANGED, 56, 0), Event::Other);
        assert_eq!(key(FLAGS_CHANGED, 56, 0x2_0004), Event::Other);
        for down in [LEFT_DOWN, RIGHT_DOWN, OTHER_DOWN, SCROLLED] {
            assert_eq!(event(down, 0, 0, 4.9, -0.5), Event::Press { x: 4, y: -1 });
        }
        for other in [MOVED, LEFT_UP, RIGHT_UP, OTHER_UP, LEFT_DRAGGED] {
            assert_eq!(event(other, 0, 0, 1.0, 1.0), Event::Other);
        }
        let mask = watched_events();
        assert!(mask & (1 << KEY_DOWN) != 0 && mask & (1 << SCROLLED) != 0);
        assert_eq!(mask.count_ones(), 14);
    }

    #[test]
    fn every_key_name_has_a_code() {
        let mut codes = Vec::new();
        for name in noyce_core::desktop::KEY_NAMES {
            codes.push(named_key(name).expect(name));
        }
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "two keys share a code");
        assert_eq!(named_key("escape").map(i64::from), Some(ESC));
        assert_eq!(named_key("a"), None);
    }

    #[test]
    fn a_shortcut_finds_its_key_on_the_layout_or_refuses() {
        let keys = |keys: &[(u16, bool, &str)]| -> Vec<KeyText> {
            keys.iter()
                .map(|(code, shift, text)| (*code, *shift, (*text).to_string()))
                .collect()
        };
        // French: A is where a US keyboard has Q, and the digits need Shift.
        let french = keys(&[
            (12, false, "a"),
            (0, false, "q"),
            (18, false, "&"),
            (18, true, "1"),
        ]);
        assert_eq!(chord_key('a', &french, false), Some((12, false)));
        assert_eq!(chord_key('1', &french, false), Some((18, true)));
        // Not on it: never the key of a US keyboard, whatever is said about the layout.
        assert_eq!(chord_key('z', &french, false), None);
        assert_eq!(chord_key('z', &french, true), None);
        // A key that gives the character with and without Shift is pressed without.
        let both = keys(&[(5, true, "g"), (5, false, "g"), (9, false, "g")]);
        assert_eq!(chord_key('g', &both, false), Some((5, false)));
        // Russian: no Latin letter anywhere, so the US key, as for the person's own hand.
        let russian = keys(&[(0, false, "ф"), (43, false, "б"), (18, false, "1")]);
        assert_eq!(chord_key('a', &russian, false), Some((0, false)));
        assert_eq!(chord_key('ф', &russian, false), Some((0, false)));
        assert_eq!(chord_key('1', &russian, false), Some((18, false)));
        assert_eq!(chord_key('é', &russian, false), None);
        // Nothing could be read: the US key where the layout has its letters there, else none.
        for unread in [keys(&[]), keys(&[(49, false, " "), (36, false, "\r")])] {
            assert!(!layout_was_read(&unread));
            assert_eq!(chord_key('a', &unread, true), Some((0, false)));
            assert_eq!(chord_key('A', &unread, true), Some((0, false)));
            assert_eq!(chord_key('q', &unread, true), Some((12, false)));
            assert_eq!(chord_key(',', &unread, true), Some((43, false)));
            assert_eq!(chord_key('é', &unread, true), None);
            assert_eq!(chord_key('a', &unread, false), None);
        }
        assert!(layout_was_read(&french) && layout_was_read(&russian));
    }

    #[test]
    fn us_keys_are_where_a_us_keyboard_has_them() {
        let mut codes = Vec::new();
        for c in ('a'..='z').chain('0'..='9') {
            codes.push(us_key(c).expect("a key for every letter and digit"));
        }
        let count = codes.len();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), count, "two characters share a key");
        assert_eq!(
            [us_key('a'), us_key('z'), us_key('m'), us_key('0')],
            [Some(0), Some(6), Some(46), Some(29)]
        );
        // None is a key with a name (Return, Tab, Space, Esc).
        for name in noyce_core::desktop::KEY_NAMES {
            assert!(!codes.contains(&named_key(name).expect(name)), "{name}");
        }
        assert_eq!(us_key('é'), None);

        assert!(us_letters(None));
        assert!(us_letters(Some("com.apple.keylayout.US")));
        assert!(us_letters(Some("com.apple.keylayout.British")));
        for other in [
            "com.apple.keylayout.French",
            "com.apple.keylayout.German",
            "com.apple.keylayout.Dvorak",
            "com.apple.keylayout.Russian",
            "org.unknown.US",
            "US",
            "",
        ] {
            assert!(!us_letters(Some(other)), "{other}");
        }
    }

    #[test]
    fn a_click_goes_only_to_the_app_on_top_there() {
        let at = |x, y, w, h| Rect { x, y, w, h };
        let mine = (7, 0, at(0, 0, 100, 100));
        let other = (9, 0, at(50, 0, 100, 100));
        let ok = |stack: &[(u32, i32, Rect)], x| app_takes_click(stack.iter().copied(), 7, x, 10);
        assert!(ok(&[mine, other], 60));
        assert!(!ok(&[other, mine], 60));
        assert!(ok(&[other, mine], 49));
        // Bounds end one before their width.
        assert!(!ok(&[mine], 100));
        assert!(!ok(&[], 10));
        // A floating window and a menu of another app cover; the app's own menu does not.
        assert!(!ok(&[(9, 3, other.2), mine], 60));
        assert!(!ok(&[(9, 101, other.2), mine], 60));
        assert!(ok(&[(7, 101, other.2), other], 120));
        // The Dock keeps a window over the whole screen.
        assert!(ok(&[(9, 20, at(0, 0, 999, 999)), mine], 10));
        // The Dock itself, or a notification, lies over a part of the window and takes the
        // click there; beside it the app still does.
        let banner = (9, 21, at(0, 0, 40, 40));
        assert!(!ok(&[banner, mine], 10));
        assert!(ok(&[banner, mine], 45));
        // Noyce's own edge light and Stop bar take no clicks.
        assert!(ok(&[(5, 1000, at(0, 0, 40, 40)), mine], 10));
    }
}
